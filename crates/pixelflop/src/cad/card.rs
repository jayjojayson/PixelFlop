//! Zeichnet die 3D-Ansicht auf der Grafikkarte.
//!
//! Dreiecke und Linien bleiben dort liegen, solange sich das Modell nicht ändert. Beim Drehen wandert nur der Blick
//! hinüber, deshalb bleiben auch sehr große Modelle flüssig. Was hier nicht geht, zeichnet der Prozessor wie bisher.

use super::view::Shown;
use crate::gpu::now;
use eframe::egui::TextureId;
use eframe::egui_wgpu::RenderState;
use eframe::wgpu::*;
use pixelflop_cad::math::*;
use pixelflop_cad::skin::Tex;
use pixelflop_cad::solid::Solid;
use pixelflop_cad::view::{Camera, FAR, Line, Scene};
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

const COLOR: TextureFormat = TextureFormat::Rgba8Unorm;
const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
/// Anteil des Kameraabstands, ab dem etwas zu sehen ist.
const NEAR: f64 = 0.002;
/// Dreiecke je Puffer.
const CHUNK: usize = 1 << 20;
const CORNER: usize = 24;
const STROKE: usize = 44;

/// Dreiecke eines Körpers, bezogen auf seine Mitte.
struct Mesh {
    of: Weak<Solid>,
    mid: V3,
    open: bool,
    parts: Vec<(Buffer, u32)>,
}
/// Ein Körper im Bild.
struct Drawn {
    mesh: usize,
    color: [f32; 3],
    ghost: bool,
    gloss: f32,
    metal: bool,
    clear: f32,
    /// Eigene Farben: Anzahl Flächen, auch je Dreieck, Beginn der Textur plus eins.
    marks: Option<(BindGroup, u32, bool, u32)>,
}
/// So viele Bilder nebeneinander, für mehrere Ansichten desselben Modells.
pub const PANES: usize = 4;
/// Verkleinerte Stufen einer Textur, damit sie aus der Ferne nicht flimmert.
fn levels(t: &Tex, back: &Map, mid: V3) -> Vec<[u8; 4]> {
    let o = back.at(mid);
    let mut v = vec![(t.w as u32).to_ne_bytes(), (t.h as u32).to_ne_bytes(), [0; 4], (t.size as f32).to_ne_bytes()];
    v.extend(back.c.iter().flatten().chain(&o).map(|x| (*x as f32).to_ne_bytes()));
    // Gerechnete Muster haben statt eines Bildes nur Art, Richtung, Farbe und Mitte.
    if let Some(t) = &t.wood {
        (v[1], v[2]) = ((t.along as u32 + 4 * t.trace as u32).to_ne_bytes(), [t.base[0], t.base[1], t.base[2], 255]);
        v[3] = (t.scale as f32).to_ne_bytes();
        for i in 0..3 {
            v[13 + i] = ((o[i] - t.mid[i]) as f32).to_ne_bytes();
        }
        return v;
    }
    let (mut w, mut h, mut px, mut n) = (t.w, t.h, t.px.to_vec(), 0u32);
    loop {
        v.extend(&px);
        n += 1;
        if w.min(h) <= 4 || n > 8 {
            break;
        }
        let (p, q) = ((w / 2).max(1), (h / 2).max(1));
        px = (0..p * q)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % p * 2, i / p * 2);
                let of = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(x, y)| px[y.min(h - 1) * w + x.min(w - 1)]);
                std::array::from_fn(|k| (of.iter().map(|c| c[k] as u32).sum::<u32>() / 4) as u8)
            })
            .collect();
        (w, h) = (p, q);
    }
    v[2] = n.to_ne_bytes();
    v
}
struct Target {
    size: [usize; 2],
    color: TextureView,
    depth: TextureView,
    flat: Texture,
    view: TextureView,
}
struct Pipes {
    whole: RenderPipeline,
    /// Wie `whole`, aber mit Rückseiten, für offene Flächen.
    both: RenderPipeline,
    cut: RenderPipeline,
    /// Glas: Innenseiten, dann nur die Tiefe, dann die Vorderseiten; je geschlossen, offen und geschnitten.
    inside: RenderPipeline,
    veil: [RenderPipeline; 3],
    glass: [RenderPipeline; 3],
    ghost: RenderPipeline,
    line: RenderPipeline,
}
pub struct Card {
    r: RenderState,
    pipes: Pipes,
    view: (Buffer, BindGroup),
    marks: BindGroupLayout,
    none: BindGroup,
    meshes: HashMap<usize, Mesh>,
    drawn: Vec<Drawn>,
    lines: Option<(Buffer, u32)>,
    /// Punkt, auf den sich die Linien beziehen.
    mid: V3,
    /// Umfang der Szene, für die Tiefe ohne Perspektive.
    reach: Bounds,
    clip: Option<(V3, f64)>,
    cap: [f32; 3],
    zebra: bool,
    target: [Option<Target>; PANES],
    id: [Option<TextureId>; PANES],
    /// Welche Szene geladen und welches Bild gezeichnet ist.
    loaded: Option<(u64, Shown)>,
    pub shown: [Option<(u64, Shown)>; PANES],
    dead: bool,
    pub runs: u64,
}

impl Card {
    /// `None`, wenn die Grafikkarte nicht passt oder nur nachgebildet ist.
    pub fn new(r: &RenderState) -> Option<Box<Card>> {
        let d = &r.device;
        if r.adapter.get_info().device_type == DeviceType::Cpu || !r.adapter.get_downlevel_capabilities().flags.contains(DownlevelFlags::FRAGMENT_STORAGE) || d.limits().max_storage_buffers_per_shader_stage < 1 || d.limits().max_buffer_size < (CHUNK * 3 * CORNER) as u64 {
            return None;
        }
        let scopes = [ErrorFilter::Validation, ErrorFilter::Internal].map(|f| d.push_error_scope(f));
        let module = d.create_shader_module(ShaderModuleDescriptor { label: Some("3D-Ansicht"), source: ShaderSource::Wgsl(concat!(include_str!("card.wgsl"), include_str!("grain.wgsl")).into()) });
        let group = |visibility: ShaderStages, ty: BufferBindingType| {
            d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries: &[BindGroupLayoutEntry { binding: 0, visibility, ty: BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None }, count: None }] })
        };
        let (look, marks) = (group(ShaderStages::VERTEX_FRAGMENT, BufferBindingType::Uniform), group(ShaderStages::FRAGMENT, BufferBindingType::Storage { read_only: true }));
        let layout = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&look), Some(&marks)], immediate_size: 0 });
        let corner = VertexBufferLayout { array_stride: CORNER as u64, step_mode: VertexStepMode::Vertex, attributes: &vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 2 => Uint32] };
        let body = VertexBufferLayout { array_stride: 64, step_mode: VertexStepMode::Instance, attributes: &vertex_attr_array![3 => Float32x4, 4 => Float32x4, 5 => Uint32x4, 6 => Float32x4] };
        let stroke = VertexBufferLayout { array_stride: STROKE as u64, step_mode: VertexStepMode::Instance, attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32] };
        let make = |vertex: &str, fragment: &str, buffers: &[Option<VertexBufferLayout>], solid: bool, cull_mode: Option<Face>, write_mask: ColorWrites| {
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(fragment),
                layout: Some(&layout),
                vertex: VertexState { module: &module, entry_point: Some(vertex), buffers, compilation_options: Default::default() },
                primitive: PrimitiveState { cull_mode, ..Default::default() },
                depth_stencil: Some(DepthStencilState { format: DEPTH, depth_write_enabled: Some(solid), depth_compare: Some(CompareFunction::GreaterEqual), stencil: Default::default(), bias: Default::default() }),
                multisample: MultisampleState { count: SAMPLES, ..Default::default() },
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    targets: &[Some(ColorTargetState { format: COLOR, blend: (!solid).then_some(BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let tris = [Some(corner), Some(body)];
        let body = |f: &str, solid: bool, cull: Option<Face>| make("solid", f, &tris, solid, cull, ColorWrites::ALL);
        let kinds = [("whole", Some(Face::Back)), ("whole", None), ("cut", None)];
        let pipes = Pipes {
            whole: body("whole", true, Some(Face::Back)),
            both: body("whole", true, None),
            cut: body("cut", true, None),
            inside: body("inside", false, Some(Face::Front)),
            veil: kinds.map(|(f, c)| make("solid", f, &tris, true, c, ColorWrites::empty())),
            glass: kinds.map(|(f, c)| body(f, false, c)),
            ghost: body("ghost", false, None),
            line: make("line", "stroke", &[Some(stroke)], false, None, ColorWrites::ALL),
        };
        let bind = |layout: &BindGroupLayout, b: &Buffer| d.create_bind_group(&BindGroupDescriptor { label: None, layout, entries: &[BindGroupEntry { binding: 0, resource: b.as_entire_binding() }] });
        let view = d.create_buffer(&BufferDescriptor { label: None, size: 144, usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST, mapped_at_creation: false });
        let empty = d.create_buffer(&BufferDescriptor { label: None, size: 16, usage: BufferUsages::STORAGE, mapped_at_creation: false });
        let (group, none) = (bind(&look, &view), bind(&marks, &empty));
        let mut bad = false;
        for s in scopes.into_iter().rev() {
            bad |= now(s.pop()).flatten().is_some();
        }
        (!bad).then(|| {
            Box::new(Card {
                r: r.clone(),
                pipes,
                view: (view, group),
                marks,
                none,
                meshes: HashMap::new(),
                drawn: vec![],
                lines: None,
                mid: [0.0; 3],
                reach: Bounds::default(),
                clip: None,
                cap: [0.0; 3],
                zebra: false,
                target: Default::default(),
                id: Default::default(),
                loaded: None,
                shown: Default::default(),
                dead: false,
                runs: 0,
            })
        })
    }
    fn upload(&self, bytes: &[u8], usage: BufferUsages) -> Buffer {
        let b = self.r.device.create_buffer(&BufferDescriptor { label: None, size: (bytes.len() as u64).next_multiple_of(4).max(16), usage: usage | BufferUsages::COPY_DST, mapped_at_creation: false });
        self.r.queue.write_buffer(&b, 0, bytes);
        b
    }
    fn strokes(&self, lines: &[Line], mid: V3) -> Option<(Buffer, u32)> {
        // Mehr Linien, als in einen Puffer passen, zeigt niemand an; dann bleiben die letzten weg.
        let most = self.r.device.limits().max_buffer_size as usize / STROKE;
        let lines = &lines[..lines.len().min(most)];
        let mut v = vec![0u8; lines.len() * STROKE];
        v.par_chunks_exact_mut(STROKE).zip(lines).for_each(|(o, l)| {
            let (a, b) = (sub(l.a, mid), sub(l.b, mid));
            let w = if l.over { -l.width } else { l.width };
            let n = a.iter().chain(&b).map(|v| *v as f32).chain(l.color).chain([w]);
            o.chunks_exact_mut(4).zip(n).for_each(|(o, n)| o.copy_from_slice(&n.to_ne_bytes()));
        });
        (!lines.is_empty()).then(|| (self.upload(&v, BufferUsages::VERTEX), lines.len() as u32))
    }
    fn mesh(&self, s: &Arc<Solid>) -> Mesh {
        let (mid, ns) = (s.bounds().center(), s.normals());
        let parts = (0..s.tris.len())
            .step_by(CHUNK)
            .map(|from| {
                let n = (s.tris.len() - from).min(CHUNK);
                let mut v = vec![0u8; n * 3 * CORNER];
                v.par_chunks_exact_mut(3 * CORNER).enumerate().for_each(|(i, o)| {
                    let i = from + i;
                    for ((o, p), n) in o.chunks_exact_mut(CORNER).zip(s.tri(i)).zip(ns[i]) {
                        let p = sub(p, mid);
                        (0..3).for_each(|k| o[k * 4..k * 4 + 4].copy_from_slice(&(p[k] as f32).to_ne_bytes()));
                        (0..3).for_each(|k| o[12 + k * 2..14 + k * 2].copy_from_slice(&((n[k] * 32767.0).round() as i16).to_ne_bytes()));
                        o[20..24].copy_from_slice(&s.of[i].to_ne_bytes());
                    }
                });
                (self.upload(&v, BufferUsages::VERTEX), n as u32)
            })
            .collect();
        Mesh { of: Arc::downgrade(s), mid, open: s.is_open(), parts }
    }
    /// Führt etwas aus und merkt sich, wenn die Grafikkarte dabei aufgibt.
    fn guard<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        let scopes = [ErrorFilter::Validation, ErrorFilter::OutOfMemory, ErrorFilter::Internal].map(|f| self.r.device.push_error_scope(f));
        let r = f(self);
        for s in scopes.into_iter().rev() {
            self.dead |= now(s.pop()).flatten().is_some();
        }
        (!self.dead).then_some(r)
    }

    pub fn alive(&self) -> bool {
        !self.dead
    }
    pub fn holds(&self, doc: u64, what: &Shown) -> bool {
        self.loaded.as_ref().is_some_and(|l| l.0 == doc && l.1 == *what)
    }
    /// Bringt eine Szene auf die Grafikkarte.
    pub fn load(&mut self, doc: u64, what: Option<Shown>, s: &Scene) -> Option<()> {
        self.loaded = None;
        self.guard(|c| c.fill(s))?;
        self.loaded = what.map(|w| (doc, w));
        Some(())
    }
    fn fill(&mut self, s: &Scene) {
        self.meshes.retain(|_, m| m.of.strong_count() > 0);
        (self.clip, self.cap, self.zebra) = (s.clip, s.cap, s.zebra);
        self.reach = Bounds::default();
        self.drawn.clear();
        for i in s.items.iter().filter(|i| !s.wire || i.ghost) {
            let key = Arc::as_ptr(&i.solid) as usize;
            if !self.meshes.contains_key(&key) {
                let m = self.mesh(&i.solid);
                self.meshes.insert(key, m);
            }
            let b = i.solid.bounds();
            self.reach.add(b.min);
            self.reach.add(b.max);
            let marks = (!i.ghost && (!i.tint.is_empty() || i.paint.is_some() || i.tex.is_some())).then(|| {
                let faces = i.solid.faces.len();
                let mut v = vec![[0u8; 4]; faces];
                for (f, c, k) in &i.tint {
                    let c = [c[0], c[1], c[2], *k].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
                    if let Some(v) = v.get_mut(*f as usize) {
                        *v = c;
                    }
                }
                if let Some(p) = &i.paint {
                    v.extend(p.iter());
                    v.resize(faces + i.solid.tris.len(), [0; 4]);
                }
                let mut tex = 0;
                if let Some((t, back)) = &i.tex {
                    let l = levels(t, back, i.solid.bounds().center());
                    let most = self.r.device.limits().max_storage_buffer_binding_size as usize / 4;
                    // Was nicht in einen Puffer passt, bleibt in der Farbe des Körpers.
                    if v.len() + l.len() <= most {
                        tex = v.len() as u32 + 1;
                        v.extend(l);
                    }
                }
                let b = self.upload(v.as_flattened(), BufferUsages::STORAGE);
                let g = self.r.device.create_bind_group(&BindGroupDescriptor { label: None, layout: &self.marks, entries: &[BindGroupEntry { binding: 0, resource: b.as_entire_binding() }] });
                (g, faces as u32, i.paint.is_some(), tex)
            });
            self.drawn.push(Drawn { mesh: key, color: i.color, ghost: i.ghost, gloss: i.gloss, metal: i.metal, clear: i.clear, marks });
        }
        for l in &s.lines {
            self.reach.add(l.a);
            self.reach.add(l.b);
        }
        self.mid = if self.reach.is_empty() { [0.0; 3] } else { self.reach.center() };
        self.lines = self.strokes(&s.lines, self.mid);
    }

    /// Zeichnet die geladene Szene, dazu Linien, die vom Blick abhängen.
    pub fn draw(&mut self, pane: usize, cam: &Camera, size: [usize; 2], extra: &[Line]) -> Option<TextureId> {
        let most = self.r.device.limits().max_texture_dimension_2d as usize;
        if size.iter().any(|s| *s == 0 || *s > most) {
            return None;
        }
        self.guard(|c| c.paint(pane, cam, size, extra))?;
        self.runs += 1;
        self.id[pane]
    }
    pub fn image(&self, pane: usize) -> Option<TextureId> {
        self.id[pane]
    }
    fn paint(&mut self, pane: usize, cam: &Camera, size: [usize; 2], extra: &[Line]) {
        let d = &self.r.device;
        if self.target[pane].as_ref().is_none_or(|t| t.size != size) {
            // Erst freigeben, dann neu anlegen.
            self.target[pane] = None;
            let make = |format, sample_count, usage| d.create_texture(&TextureDescriptor { label: None, size: Extent3d { width: size[0] as u32, height: size[1] as u32, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count, dimension: TextureDimension::D2, format, usage, view_formats: &[] });
            let to = TextureUsages::RENDER_ATTACHMENT;
            let see = |t: &Texture| t.create_view(&Default::default());
            let flat = make(COLOR, 1, to | TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_SRC);
            let view = see(&flat);
            let mut r = self.r.renderer.write();
            match self.id[pane] {
                Some(id) => r.update_egui_texture_from_wgpu_texture(d, &view, FilterMode::Linear, id),
                None => self.id[pane] = Some(r.register_native_texture(d, &view, FilterMode::Linear)),
            }
            self.target[pane] = Some(Target { size, color: see(&make(COLOR, SAMPLES, to)), depth: see(&make(DEPTH, SAMPLES, to)), flat, view });
        }
        // Blick
        let [r, u, b] = cam.axes();
        let light = unit(add(add(mul(b, 0.75), mul(u, 0.65)), mul(r, -0.35)));
        let half = unit(add(light, b));
        let (w, h) = (size[0] as f64, size[1] as f64);
        let far = cam.span * FAR;
        let (mut deep, mut all) = (cam.span * 10.0, self.reach);
        extra.iter().for_each(|l| {
            all.add(l.a);
            all.add(l.b);
        });
        if !all.is_empty() {
            deep = deep.max(dist(all.center(), cam.target) + len(all.size()));
        }
        let px = cam.span / h * 2.0;
        let bias = if cam.persp { NEAR * px / far } else { px / (2.0 * deep) };
        let (n, at) = self.clip.map_or(([0.0; 3], 0.0), |(n, d)| (n, d - dot(n, cam.target)));
        let off = sub(self.mid, cam.target);
        let mut v: Vec<u8> = vec![];
        let mut put = |a: V3, k: f64| a.iter().chain([&k]).for_each(|x| v.extend((*x as f32).to_ne_bytes()));
        put(r, 2.0 * h / (cam.span * w));
        put(u, 2.0 / cam.span);
        put(b, far);
        put(light, f64::from(u8::from(cam.persp)));
        put(half, deep);
        put(n, at);
        put(self.cap.map(f64::from), f64::from(u8::from(self.clip.is_some())));
        put([w, h, NEAR], bias);
        put(off, f64::from(u8::from(self.zebra)));
        self.r.queue.write_buffer(&self.view.0, 0, &v);
        // Lage und Farbe der Körper
        let mut list = vec![];
        let mut calls = vec![];
        for x in &self.drawn {
            let Some(m) = self.meshes.get(&x.mesh) else { continue };
            let mut first = 0u32;
            for (buf, n) in &m.parts {
                let o = sub(m.mid, cam.target);
                [o[0] as f32, o[1] as f32, o[2] as f32, f32::from(u8::from(m.open)), x.color[0], x.color[1], x.color[2], x.gloss].iter().for_each(|v| list.extend(v.to_ne_bytes()));
                let (faces, paint, tex) = x.marks.as_ref().map_or((0, 0, 0), |m| (m.1, u32::from(m.2), m.3));
                [first, faces, paint, tex].iter().for_each(|v| list.extend(v.to_ne_bytes()));
                [f32::from(u8::from(x.metal)), x.clear, 0.0, 0.0].iter().for_each(|v| list.extend(v.to_ne_bytes()));
                calls.push((x, buf, n * 3, m.open, dot(o, b)));
                first += n;
            }
        }
        let list = self.upload(&list, BufferUsages::VERTEX);
        let extra = self.strokes(extra, self.mid);
        let Some(t) = &self.target[pane] else { return };
        let mut e = d.create_command_encoder(&Default::default());
        {
            let mut p = e.begin_render_pass(&RenderPassDescriptor {
                label: Some("3D-Ansicht"),
                color_attachments: &[Some(RenderPassColorAttachment { view: &t.color, depth_slice: None, resolve_target: Some(&t.view), ops: Operations { load: LoadOp::Clear(Color::TRANSPARENT), store: StoreOp::Discard } })],
                depth_stencil_attachment: Some(RenderPassDepthStencilAttachment { view: &t.depth, depth_ops: Some(Operations { load: LoadOp::Clear(0.0), store: StoreOp::Discard }), stencil_ops: None }),
                ..Default::default()
            });
            p.set_bind_group(0, &self.view.1, &[]);
            let extra = extra.as_ref();
            let strokes = |p: &mut RenderPass| {
                p.set_pipeline(&self.pipes.line);
                p.set_bind_group(1, &self.none, &[]);
                for (buf, n) in extra.into_iter().chain(&self.lines) {
                    p.set_vertex_buffer(0, buf.slice(..));
                    p.draw(0..6, 0..*n);
                }
            };
            let body = |p: &mut RenderPass, i: usize| {
                let (x, buf, n, ..) = &calls[i];
                p.set_bind_group(1, x.marks.as_ref().map_or(&self.none, |m| &m.0), &[]);
                p.set_vertex_buffer(0, buf.slice(..));
                p.set_vertex_buffer(1, list.slice(i as u64 * 64..(i as u64 + 1) * 64));
                p.draw(0..*n, 0..1);
            };
            let cut = self.clip.is_some();
            for (i, x) in calls.iter().enumerate().filter(|c| !c.1.0.ghost && c.1.0.clear <= 0.0) {
                p.set_pipeline(if cut {
                    &self.pipes.cut
                } else if x.3 {
                    &self.pipes.both
                } else {
                    &self.pipes.whole
                });
                body(&mut p, i);
            }
            // Glas von hinten nach vorn. Kanten dahinter scheinen hindurch, davor stehen sie voll im Bild.
            let mut glass: Vec<Vec<usize>> = vec![];
            for (i, x) in calls.iter().enumerate().filter(|c| !c.1.0.ghost && c.1.0.clear > 0.0) {
                match glass.last_mut().filter(|g| std::ptr::eq(calls[g[0]].0, x.0)) {
                    Some(g) => g.push(i),
                    None => glass.push(vec![i]),
                }
            }
            if !glass.is_empty() {
                strokes(&mut p);
                glass.sort_by(|a, b| calls[a[0]].4.total_cmp(&calls[b[0]].4));
            }
            for g in &glass {
                let open = calls[g[0]].3;
                let kind = if cut { 2 } else { usize::from(open) };
                let steps = [(!cut && !open).then_some(&self.pipes.inside), Some(&self.pipes.veil[kind]), Some(&self.pipes.glass[kind])];
                for pipe in steps.into_iter().flatten() {
                    p.set_pipeline(pipe);
                    g.iter().for_each(|i| body(&mut p, *i));
                }
            }
            p.set_pipeline(&self.pipes.ghost);
            (0..calls.len()).filter(|i| calls[*i].0.ghost).for_each(|i| body(&mut p, i));
            strokes(&mut p);
        }
        self.r.queue.submit([e.finish()]);
    }

    /// Das zuletzt gezeichnete Bild, für Tests.
    pub fn read(&self) -> Option<Vec<u8>> {
        let t = self.target[0].as_ref()?;
        let (w, h) = (t.size[0], t.size[1]);
        let row = (w * 4).next_multiple_of(256);
        let d = &self.r.device;
        let b = d.create_buffer(&BufferDescriptor { label: None, size: (row * h) as u64, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut e = d.create_command_encoder(&Default::default());
        e.copy_texture_to_buffer(t.flat.as_image_copy(), TexelCopyBufferInfo { buffer: &b, layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row as u32), rows_per_image: None } }, t.flat.size());
        self.r.queue.submit([e.finish()]);
        b.slice(..).map_async(MapMode::Read, |_| {});
        d.poll(PollType::wait_indefinitely()).ok()?;
        let m = b.slice(..).get_mapped_range().ok()?;
        Some(m.chunks(row).flat_map(|r| r[..w * 4].to_vec()).collect())
    }
}
