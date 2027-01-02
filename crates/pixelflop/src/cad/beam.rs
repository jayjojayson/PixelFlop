//! Rendert auf der Grafikkarte (`beam.wgsl`). Das Bild entsteht in vielen kurzen Aufträgen, damit die Oberfläche
//! dazwischen weiterzeichnet. Glätten und Entwickeln bleibt beim Prozessor, und was hier nicht geht, rechnet er ganz.

use crate::gpu::now;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::*;
use pixelflop_cad::trace::{Dot, Film, Job, More, Pack, Part, Shot, Tree};
use pixelflop_cad::view::Camera;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// So lange soll ein Auftrag die Grafikkarte höchstens belegen.
const SLICE: f64 = 0.02;
/// Größter Puffer für einen Streifen des Bildes.
const BAND: u64 = 96 << 20;

struct Pipe {
    layout: BindGroupLayout,
    main: ComputePipeline,
}
pub struct Beam {
    device: Device,
    queue: Queue,
    pub name: String,
    pipe: OnceLock<Option<Pipe>>,
    dead: AtomicBool,
    /// Gemessene Strahlen je Sekunde, damit der nächste Auftrag gleich die richtige Größe hat.
    speed: Mutex<f64>,
    runs: AtomicU64,
}
struct Loaded {
    look: Buffer,
    turn: Buffer,
    lists: [Buffer; 4],
}
/// Knoten und Dreiecke auf der Grafikkarte; sie gelten, solange sich nur Blick und Licht ändern.
pub type Kept = Option<[Buffer; 2]>;
fn bytes(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_ne_bytes()).collect()
}
impl Beam {
    /// `None`, wenn die Grafikkarte nicht rechnen kann oder nur nachgebildet ist.
    pub fn new(r: &RenderState) -> Option<Arc<Beam>> {
        let (info, l) = (r.adapter.get_info(), r.device.limits());
        if info.device_type == DeviceType::Cpu || !r.adapter.get_downlevel_capabilities().flags.contains(DownlevelFlags::COMPUTE_SHADERS) || l.max_storage_buffers_per_shader_stage < 5 {
            return None;
        }
        Some(Arc::new(Beam { device: r.device.clone(), queue: r.queue.clone(), name: info.name, pipe: OnceLock::new(), dead: AtomicBool::new(false), speed: Mutex::new(2e7), runs: AtomicU64::new(0) }))
    }
    pub fn alive(&self) -> bool {
        !self.dead.load(Ordering::Relaxed)
    }
    /// Wie viele Belichtungen hier gerechnet wurden.
    pub fn runs(&self) -> u64 {
        self.runs.load(Ordering::Relaxed)
    }
    /// Das Programm wird erst übersetzt, wenn zum ersten Mal gerendert wird.
    fn pipe(&self) -> Option<&Pipe> {
        self.pipe
            .get_or_init(|| {
                let d = &self.device;
                let scopes = [ErrorFilter::Validation, ErrorFilter::Internal].map(|f| d.push_error_scope(f));
                let module = d.create_shader_module(ShaderModuleDescriptor { label: Some("Rendern"), source: ShaderSource::Wgsl(concat!(include_str!("beam.wgsl"), include_str!("grain.wgsl")).into()) });
                let entry = |binding: u32| {
                    let ty = if binding < 2 { BufferBindingType::Uniform } else { BufferBindingType::Storage { read_only: binding < 6 } };
                    BindGroupLayoutEntry { binding, visibility: ShaderStages::COMPUTE, ty: BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None }
                };
                let entries: [_; 7] = std::array::from_fn(|i| entry(i as u32));
                let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &entries });
                let pl = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
                let main = d.create_compute_pipeline(&ComputePipelineDescriptor { label: Some("Rendern"), layout: Some(&pl), module: &module, entry_point: Some("main"), compilation_options: Default::default(), cache: None });
                let mut bad = false;
                for s in scopes.into_iter().rev() {
                    if let Some(e) = now(s.pop()).flatten() {
                        bad = true;
                        eprintln!("Rendern auf der Grafikkarte: {e}");
                    }
                }
                (!bad).then_some(Pipe { layout, main })
            })
            .as_ref()
    }
    fn buffer(&self, size: u64, usage: BufferUsages) -> Buffer {
        self.device.create_buffer(&BufferDescriptor { label: None, size: size.next_multiple_of(16).max(64), usage, mapped_at_creation: false })
    }
    /// `None`, wenn das Modell nicht in den Speicher passt.
    fn load(&self, p: &Pack, kept: &mut Kept) -> Option<Loaded> {
        let l = self.device.limits();
        let most = l.max_storage_buffer_binding_size.min(l.max_buffer_size);
        let lists = [&p.nodes, &p.tris, &p.data, &p.image];
        if lists.iter().any(|v| v.len() as u64 * 4 > most) {
            return None;
        }
        let up = |v: &[u32], usage: BufferUsages| {
            let b = self.buffer(v.len() as u64 * 4, usage | BufferUsages::COPY_DST);
            self.queue.write_buffer(&b, 0, &bytes(v));
            b
        };
        let list = |v: &[u32]| up(v, BufferUsages::STORAGE);
        let [nodes, tris] = kept.get_or_insert_with(|| [list(&p.nodes), list(&p.tris)]).clone();
        Some(Loaded { look: up(&p.look, BufferUsages::UNIFORM), turn: self.buffer(32, BufferUsages::UNIFORM | BufferUsages::COPY_DST), lists: [nodes, tris, list(&p.data), list(&p.image)] })
    }
    /// Belichtet den Film weiter. `None`, wenn die Grafikkarte das nicht kann, sonst ob es ohne Abbruch zu Ende ging.
    fn expose(&self, on: &Loaded, film: &mut Film, rays: usize, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<bool> {
        let pipe = self.pipe()?;
        let scopes = [ErrorFilter::Validation, ErrorFilter::OutOfMemory, ErrorFilter::Internal].map(|f| self.device.push_error_scope(f));
        let r = self.bands(pipe, on, film, rays, go);
        let mut bad = r.is_none();
        for s in scopes.into_iter().rev() {
            bad |= now(s.pop()).flatten().is_some();
        }
        if bad {
            self.dead.store(true, Ordering::Relaxed);
            return None;
        }
        self.runs.fetch_add(1, Ordering::Relaxed);
        r
    }
    fn bands(&self, pipe: &Pipe, on: &Loaded, film: &mut Film, rays: usize, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<bool> {
        let (w, h, layers) = (film.w, film.h, !film.more.is_empty());
        let l = self.device.limits();
        let wide = (w * if layers { 96 } else { 48 }) as u64;
        let tall = ((BAND.min(l.max_storage_buffer_binding_size).min(l.max_buffer_size) / wide) as usize).clamp(1, h);
        let out = self.buffer(wide * tall as u64, BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let read = self.buffer(wide * tall as u64, BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let all = [&on.look, &on.turn, &on.lists[0], &on.lists[1], &on.lists[2], &on.lists[3], &out];
        let entries: [_; 7] = std::array::from_fn(|i| BindGroupEntry { binding: i as u32, resource: all[i].as_entire_binding() });
        let group = self.device.create_bind_group(&BindGroupDescriptor { label: None, layout: &pipe.layout, entries: &entries });
        let wait = |id| self.device.poll(PollType::Wait { submission_index: Some(id), timeout: Some(Duration::from_secs(20)) }).ok();
        let total = (w * h * rays) as f64;
        let mut done = 0.0;
        for top in (0..h).step_by(tall) {
            let n = tall.min(h - top);
            let mut pass_ = 0;
            while pass_ < rays {
                // So viele Strahlen und Zeilen, wie in einen kurzen Auftrag passen.
                let speed = self.speed.lock().map_or(2e7, |s| *s);
                let budget = (speed * SLICE).max(64.0);
                let k = ((budget / (w * n) as f64) as usize).clamp(1, rays - pass_).min(32);
                let mut y = 0;
                while y < n {
                    let speed = self.speed.lock().map_or(2e7, |s| *s);
                    let rows = ((speed * SLICE / (w * k) as f64) as usize).next_multiple_of(8).clamp(8, n - y + 7).min(n - y);
                    let turn = [(top + y) as u32, rows as u32, k as u32, (film.rays + pass_) as u32, top as u32, u32::from(layers), u32::from(pass_ == 0), 0];
                    self.queue.write_buffer(&on.turn, 0, &bytes(&turn));
                    let mut enc = self.device.create_command_encoder(&Default::default());
                    {
                        let mut pass = enc.begin_compute_pass(&Default::default());
                        pass.set_pipeline(&pipe.main);
                        pass.set_bind_group(0, &group, &[]);
                        pass.dispatch_workgroups((w as u32).div_ceil(8), (rows as u32).div_ceil(8), 1);
                    }
                    let start = Instant::now();
                    wait(self.queue.submit([enc.finish()]))?;
                    let count = (w * rows * k) as f64;
                    if let Ok(mut s) = self.speed.lock() {
                        // Nur langsam schneller werden: Ein leerer Himmel sagt nichts über das Modell darunter.
                        *s = (count / start.elapsed().as_secs_f64().max(1e-5)).clamp(*s * 0.2, *s * 1.5).max(1e4);
                    }
                    done += count;
                    if !go((done / total) as f32) {
                        return Some(false);
                    }
                    y += rows;
                }
                pass_ += k;
            }
            let size = wide * n as u64;
            let mut enc = self.device.create_command_encoder(&Default::default());
            enc.copy_buffer_to_buffer(&out, 0, &read, 0, size);
            let id = self.queue.submit([enc.finish()]);
            let ok = Arc::new(AtomicBool::new(false));
            let flag = ok.clone();
            read.map_async(MapMode::Read, ..size, move |r| flag.store(r.is_ok(), Ordering::Release));
            wait(id)?;
            if !ok.load(Ordering::Acquire) {
                return None;
            }
            {
                let data = read.get_mapped_range(..size).ok()?;
                let data: &[u8] = &data;
                let at = |p: &[u8], i: usize| f32::from_ne_bytes([p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]]);
                let four = |p: &[u8], i: usize| ([at(p, i), at(p, i + 1), at(p, i + 2)], at(p, i + 3));
                let sum = |a: &mut [f32; 3], b: [f32; 3]| (0..3).for_each(|k| a[k] += b[k]);
                let (from, to, step) = (top * w, (top + n) * w, wide as usize / w);
                film.dots[from..to].par_iter_mut().zip(data.par_chunks_exact(step)).for_each(|(d, p): (&mut Dot, &[u8])| {
                    let ((c, a), (n, z), (k, v)) = (four(p, 0), four(p, 4), four(p, 8));
                    sum(&mut d.c, c);
                    sum(&mut d.n, n);
                    sum(&mut d.k, k);
                    (d.a, d.z, d.v) = (d.a + a, d.z + z, d.v + v);
                });
                if layers {
                    film.more[from..to].par_iter_mut().zip(data.par_chunks_exact(step)).for_each(|(m, p): (&mut More, &[u8])| {
                        let ((g, w), (s, c), (b, d)) = (four(p, 12), four(p, 16), four(p, 20));
                        sum(&mut m.glow, g);
                        sum(&mut m.shine, s);
                        sum(&mut m.body, b);
                        (m.wide, m.cover, m.shade) = (m.wide + w, m.cover + c, m.shade + d);
                    });
                }
            }
            read.unmap();
        }
        film.rays += rays;
        Some(true)
    }
}

/// Belichtet ein vorbereitetes Bild, auf der Grafikkarte oder auf dem Prozessor.
pub struct Studio<'a> {
    pub job: Job<'a>,
    fast: Option<(&'a Beam, Loaded)>,
}
impl<'a> Studio<'a> {
    pub fn new(beam: Option<&'a Beam>, parts: &'a [Part], cam: &Camera, shot: &'a Shot) -> Studio<'a> {
        Self::on(beam, Job::tree(parts), &mut None, parts, cam, shot)
    }
    /// Wie `new`, mit dem Suchbaum und den Puffern des vorigen Bildes.
    pub fn on(beam: Option<&'a Beam>, tree: Arc<Tree>, kept: &mut Kept, parts: &'a [Part], cam: &Camera, shot: &'a Shot) -> Studio<'a> {
        let job = Job::on(tree, parts, cam, shot);
        let fast = beam.filter(|b| b.alive()).and_then(|b| { b.pipe()?; Some((b, b.load(&job.pack(kept.is_none())?, kept)?)) });
        Studio { job, fast }
    }
    /// Rechnet die Grafikkarte?
    pub fn fast(&self) -> bool {
        self.fast.is_some()
    }
    pub fn expose(&mut self, film: &mut Film, rays: usize, go: &(dyn Fn(f32) -> bool + Sync)) -> bool {
        if let Some((b, on)) = &self.fast {
            if let Some(r) = b.expose(on, film, rays, go) {
                return r;
            }
            // Mitten im Bild ausgefallen: Der Prozessor beginnt von vorn.
            let all = film.rays + rays;
            *film = Film::new(film.w, film.h, !film.more.is_empty());
            self.fast = None;
            return self.job.expose(film, all, go);
        }
        self.job.expose(film, rays, go)
    }
}
/// Ganzes Bild auf einmal.
pub fn render(beam: Option<&Beam>, parts: &[Part], cam: &Camera, shot: &Shot, go: &(dyn Fn(f32) -> bool + Sync)) -> Option<Vec<u8>> {
    let mut s = Studio::new(beam, parts, cam, shot);
    let [w, h] = s.job.size();
    let mut film = Film::new(w, h, false);
    s.expose(&mut film, shot.rays.max(1), go).then(|| s.job.develop(&film))
}
