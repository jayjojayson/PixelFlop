//! Filter und Pinsel auf der Grafikkarte (`work.wgsl`). Große Bilder laufen in Streifen, jeder Auftrag bleibt so
//! klein, dass die Oberfläche dazwischen weiterzeichnen kann.

use crate::gpu::now;
use eframe::wgpu::*;
use pixelflop_core::buffer::{IRect, PixelBuf};
use pixelflop_core::kernel::{Dab, Kernel, Path, widths};
use rayon::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Gelesene Punkte, die ein Auftrag höchstens braucht.
const WORK: u64 = 400_000_000;
/// Darunter lohnt sich der Weg hin und zurück nicht.
const WORTH: u64 = 40_000_000;
const SLAB: u64 = 256 << 20;

pub struct Work {
    layout: BindGroupLayout,
    main: ComputePipeline,
    dabs: ComputePipeline,
    align: u64,
    limit: u64,
}

struct Job {
    size: [i32; 4],
    part: [i32; 4],
    kind: [u32; 4],
    a: [f32; 4],
}
impl Job {
    const SIZE: u64 = 64;
    fn bytes(&self) -> Vec<u8> {
        let mut o = vec![];
        self.size.iter().chain(&self.part).for_each(|v| o.extend(v.to_ne_bytes()));
        self.kind.iter().for_each(|v| o.extend(v.to_ne_bytes()));
        self.a.iter().for_each(|v| o.extend(v.to_ne_bytes()));
        o
    }
}

impl Work {
    pub fn new(d: &Device) -> Option<Work> {
        let l = d.limits();
        let scopes = [ErrorFilter::Validation, ErrorFilter::Internal].map(|f| d.push_error_scope(f));
        let module = d.create_shader_module(ShaderModuleDescriptor { label: Some("Filter"), source: ShaderSource::Wgsl(include_str!("work.wgsl").into()) });
        let entry = |binding: u32, ty: BufferBindingType| BindGroupLayoutEntry { binding, visibility: ShaderStages::COMPUTE, ty: BindingType::Buffer { ty, has_dynamic_offset: binding == 0, min_binding_size: None }, count: None };
        let read = BufferBindingType::Storage { read_only: true };
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &[entry(0, BufferBindingType::Uniform), entry(1, read), entry(2, read), entry(3, BufferBindingType::Storage { read_only: false })] });
        let pl = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let make = |e: &str| d.create_compute_pipeline(&ComputePipelineDescriptor { label: Some(e), layout: Some(&pl), module: &module, entry_point: Some(e), compilation_options: Default::default(), cache: None });
        let (main, dabs) = (make("main"), make("dabs"));
        let mut bad = false;
        for s in scopes.into_iter().rev() {
            bad |= now(s.pop()).flatten().is_some();
        }
        let limit = l.max_storage_buffer_binding_size.min(l.max_buffer_size).min(SLAB);
        (!bad).then(|| Work { layout, main, dabs, align: l.min_uniform_buffer_offset_alignment.max(Job::SIZE as u32) as u64, limit })
    }

    /// Führt Aufträge auf denselben Puffern nacheinander aus und reicht das Ergebnis weiter.
    #[allow(clippy::too_many_arguments)]
    fn run(&self, d: &Device, q: &Queue, pipe: &ComputePipeline, src: &[u8], pts: &[u8], start: Option<&[u8]>, out: u64, jobs: &[Job], take: impl FnOnce(&[u8])) -> Option<()> {
        let scopes = [ErrorFilter::Validation, ErrorFilter::OutOfMemory].map(|f| d.push_error_scope(f));
        let make = |size: u64, usage: BufferUsages| d.create_buffer(&BufferDescriptor { label: None, size: size.next_multiple_of(4).max(16), usage, mapped_at_creation: false });
        let up = |b: &[u8], usage: BufferUsages| {
            let t = make(b.len() as u64, usage | BufferUsages::COPY_DST);
            if !b.is_empty() {
                q.write_buffer(&t, 0, b);
            }
            t
        };
        let mut heads = vec![0u8; self.align as usize * jobs.len()];
        jobs.iter().enumerate().for_each(|(i, j)| heads[i * self.align as usize..][..Job::SIZE as usize].copy_from_slice(&j.bytes()));
        let head = up(&heads, BufferUsages::UNIFORM);
        let (src, pts) = (up(src, BufferUsages::STORAGE), up(pts, BufferUsages::STORAGE));
        let dst = make(out, BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST);
        if let Some(s) = start {
            q.write_buffer(&dst, 0, s);
        }
        let read = make(out, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let group = d.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                BindGroupEntry { binding: 0, resource: BindingResource::Buffer(BufferBinding { buffer: &head, offset: 0, size: BufferSize::new(Job::SIZE) }) },
                BindGroupEntry { binding: 1, resource: src.as_entire_binding() },
                BindGroupEntry { binding: 2, resource: pts.as_entire_binding() },
                BindGroupEntry { binding: 3, resource: dst.as_entire_binding() },
            ],
        });
        let mut bad = false;
        for s in scopes.into_iter().rev() {
            bad |= now(s.pop()).flatten().is_some();
        }
        if bad {
            return None;
        }
        let wait = |id| d.poll(PollType::Wait { submission_index: Some(id), timeout: Some(Duration::from_secs(20)) }).ok();
        for (i, j) in jobs.iter().enumerate() {
            let mut enc = d.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipe);
                pass.set_bind_group(0, &group, &[(i as u64 * self.align) as u32]);
                pass.dispatch_workgroups((j.size[0] as u32).div_ceil(8), (j.part[1] as u32).div_ceil(8), 1);
            }
            if i + 1 == jobs.len() {
                enc.copy_buffer_to_buffer(&dst, 0, &read, 0, out);
            }
            wait(q.submit([enc.finish()]))?;
        }
        let ok = Arc::new(AtomicBool::new(false));
        let flag = ok.clone();
        read.map_async(MapMode::Read, .., move |r| flag.store(r.is_ok(), Ordering::Release));
        d.poll(PollType::wait_indefinitely()).ok()?;
        if !ok.load(Ordering::Acquire) {
            return None;
        }
        let data = read.get_mapped_range(..).ok()?;
        take(&data);
        Some(())
    }

    pub fn filter(&self, d: &Device, q: &Queue, b: &PixelBuf, k: &Kernel) -> Option<PixelBuf> {
        let (w, h) = (b.w as u64, b.h as u64);
        let cost = k.cost();
        if w * h * cost < WORTH {
            return None;
        }
        let deep = b.depth() > 8;
        let bpp = if deep { 16 } else { 4 };
        let fit = self.limit / (w * bpp);
        let (reach, rows) = match k.reach() {
            Some(r) => (r as u64, fit.checked_sub(2 * r as u64).filter(|n| *n > r as u64 / 2 + 8)?),
            None => (h, Some(h).filter(|h| *h <= fit)?),
        };
        let (kind, n, r, step, form, a) = match *k {
            Kernel::Streak { n, path } => {
                let (f, a) = match path {
                    Path::Line { d } => (0, [d[0], d[1], 0.0, 0.0]),
                    Path::Spin { c, a } => (1, [c[0], c[1], a, 0.0]),
                    Path::Zoom { c, a } => (2, [c[0], c[1], a, 0.0]),
                    Path::Bend { len, bend, a } => (3, [len, bend, a, 0.0]),
                };
                (0, n as i32, 0, 0, f, a)
            }
            Kernel::Points { pts, boost } => (1, pts.len() as i32, 0, 0, 0, [boost, 0.0, 0.0, 0.0]),
            Kernel::Bilateral { r, th } => {
                let [s, t] = widths(r, th);
                (2, 0, r, (r / 7).max(1) as u32, 0, [s, t, 0.0, 0.0])
            }
            Kernel::Quadrants { r } => (3, 0, r, 0, 0, [0.0; 4]),
        };
        let pts: Vec<u8> = match k {
            Kernel::Points { pts, .. } => pts.iter().flatten().flat_map(|v| v.to_ne_bytes()).collect(),
            _ => vec![],
        };
        let mut out = b.plane_like(b.w, b.h);
        let per = (WORK / (w * cost)).max(1);
        let mut y = 0;
        while y < h {
            let end = (y + rows).min(h);
            let (s0, s1) = (y.saturating_sub(reach), (end + reach).min(h));
            let jobs: Vec<Job> = (y..end)
                .step_by(per as usize)
                .map(|t| Job { size: [w as i32, h as i32, s0 as i32, y as i32], part: [t as i32, per.min(end - t) as i32, n, r], kind: [kind, u32::from(deep), step, form], a })
                .collect();
            let range = (s0 * w * 4) as usize..(s1 * w * 4) as usize;
            let wide;
            let src: &[u8] = if deep {
                let mut v = vec![0u8; range.len() * 4];
                v.par_chunks_mut(16).enumerate().with_min_len(4096).for_each(|(i, o)| {
                    o.chunks_exact_mut(4).zip(b.at(range.start + i * 4)).for_each(|(o, v)| o.copy_from_slice(&v.to_ne_bytes()));
                });
                wide = v;
                &wide
            } else {
                &b.data[range]
            };
            let line = (w * bpp) as usize;
            let o = &mut out;
            self.run(d, q, &self.main, src, &pts, None, (end - y) * w * bpp, &jobs, |data| {
                if deep {
                    o.planes().into_par_iter().skip(y as usize).zip(data.par_chunks_exact(line)).for_each(|((mut row, _), s)| {
                        for (x, p) in s.chunks_exact(16).enumerate() {
                            row.put(x, [0, 4, 8, 12].map(|i| f32::from_ne_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]])));
                        }
                    });
                } else {
                    let n = ((end - y) * w * 4) as usize;
                    o.data[(y * w * 4) as usize..][..n].copy_from_slice(&data[..n]);
                }
            })?;
            y = end;
        }
        Some(out)
    }

    pub fn dabs(&self, d: &Device, q: &Queue, cover: &mut [f32], area: IRect, list: &[Dab]) -> Option<()> {
        let bytes = cover.len() as u64 * 4;
        if bytes > self.limit || list.is_empty() {
            return None;
        }
        let (x, y) = (area.x0 as f32, area.y0 as f32);
        let src: Vec<u8> = list.iter().flat_map(|d| [d.c[0] - x, d.c[1] - y, d.r, d.turn[0], d.turn[1], d.round, d.hard, d.flow, 0.0]).flat_map(f32::to_ne_bytes).collect();
        let job = Job { size: [area.w(), area.h(), 0, 0], part: [0, area.h(), list.len() as i32, 0], kind: [0; 4], a: [0.0; 4] };
        let start: Vec<u8> = cover.iter().flat_map(|v| v.to_ne_bytes()).collect();
        self.run(d, q, &self.dabs, &src, &[], Some(&start), bytes, &[job], |data| {
            cover.iter_mut().zip(data.chunks_exact(4)).for_each(|(c, b)| *c = f32::from_ne_bytes([b[0], b[1], b[2], b[3]]));
        })
    }
}
