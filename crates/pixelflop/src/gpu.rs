//! Rechnet die Ebenen auf der Grafikkarte zusammen.
//!
//! Der Ebenenbaum wird in eine kurze Liste einfacher Schritte übersetzt, die ein Rechenprogramm (`gpu.wgsl`)
//! nacheinander auf Kacheln ausführt. Ebenenpixel bleiben auf der Grafikkarte liegen, bis sie sich ändern.
//! Gilt nur für die Anzeige: Gespeichert und exportiert wird immer, was der Prozessor rechnet.
//! Was hier nicht geht, meldet `None` und läuft wie bisher auf dem Prozessor.

use eframe::egui_wgpu::RenderState;
use eframe::wgpu::*;
use pixelflop_core::adjust::{Adjustment, Compiled, rgb_to_hsl};
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::{IRect, Mask, PixelBuf, Tint};
use pixelflop_core::color::wide_matrices;
use pixelflop_core::compose::{Accelerator, Scene, fill_color};
use pixelflop_core::document::{FillSpec, Layer, LayerId, LayerKind, LayerMask};
use pixelflop_core::kernel::{Dab, Engine, Kernel};
use pixelflop_core::style::{Piece, StyleRender};
use rayon::prelude::*;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

/// Kantenlänge einer Kachel. Ausschnitte werden an diesem Raster geteilt.
const CELL: i32 = 512;

/// Größter Puffer für fertige Pixel in einem Durchgang.
const BATCH: u64 = 64 << 20;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Params {
    block: [i32; 4],
    src: [i32; 4],
    veil: [i32; 4],
    rect: [i32; 4],
    color: [f32; 4],
    black: f32,
    k: f32,
    kind: u32,
    mode: u32,
    flags: u32,
    fmt: u32,
    koff: u32,
    adj: u32,
    wrap: u32,
    out: u32,
}
impl Params {
    const SIZE: u64 = 128;
    fn bytes(&self, o: &mut Vec<u8>) {
        for v in [self.block, self.src, self.veil, self.rect] {
            v.iter().for_each(|v| o.extend(v.to_ne_bytes()));
        }
        self.color.iter().chain([&self.black, &self.k]).for_each(|v| o.extend(v.to_ne_bytes()));
        for v in [self.kind, self.mode, self.flags, self.fmt, self.koff, self.adj, self.wrap, self.out, 0, 0] {
            o.extend(v.to_ne_bytes());
        }
    }
}

const CLEAR: u32 = 0;
const COPY: u32 = 1;
const OVER: u32 = 2;
const LERP: u32 = 3;
const VEIL: u32 = 4;
const BOARD: u32 = 5;
const FILL: u32 = 6;
const ADJUST: u32 = 7;
const CLIP: u32 = 8;

/// Wem ein vorgehaltener Puffer gehört. Schwache Verweise erlöschen, sobald jemand die Pixel ändert.
enum Hold {
    Pixels(Weak<PixelBuf>),
    Style(Weak<StyleRender>),
    Masks([Option<Weak<Mask>>; 2]),
    Fill(Box<(FillSpec, Option<FillSpec>, IRect)>),
}
impl Hold {
    fn alive(&self) -> bool {
        match self {
            Hold::Pixels(w) => w.strong_count() > 0,
            Hold::Style(w) => w.strong_count() > 0,
            Hold::Masks(m) => m.iter().flatten().all(|w| w.strong_count() > 0),
            Hold::Fill(_) => true,
        }
    }
}
type Key = [i64; 10];
struct Stored {
    buf: Buffer,
    rect: IRect,
    fmt: u32,
    koff: u32,
    hold: Hold,
    used: u64,
}

/// Woher ein Schritt seine Pixel nimmt.
enum Src<'a> {
    None,
    Band(usize),
    Solid([f32; 4], f32),
    Image(&'a Arc<PixelBuf>, i32, i32),
    Piece(&'a Arc<StyleRender>, usize, &'a Piece),
    Fill(LayerId, Box<(FillSpec, Option<FillSpec>, IRect)>),
}
struct Step<'a> {
    kind: u32,
    dst: usize,
    src: Src<'a>,
    k: f32,
    mode: BlendMode,
    veil: [Option<&'a LayerMask>; 2],
    rect: IRect,
    /// Platz in der Liste der Korrekturen
    adj: usize,
}
struct Program<'a> {
    s: &'a Scene<'a>,
    steps: Vec<Step<'a>>,
    adj: Vec<&'a Compiled>,
    depth: usize,
}

fn veil(l: &Layer) -> [Option<&LayerMask>; 2] {
    let v = l.veil();
    [v.0, v.1]
}

impl<'a> Program<'a> {
    fn push(&mut self, kind: u32, dst: usize) -> &mut Step<'a> {
        self.depth = self.depth.max(dst + 1);
        self.steps.push(Step { kind, dst, src: Src::None, k: 1.0, mode: BlendMode::Normal, veil: [None; 2], rect: IRect::EMPTY, adj: 0 });
        self.steps.last_mut().expect("gerade angefügt")
    }
    fn over(&mut self, dst: usize, src: Src<'a>, k: f32, mode: BlendMode, veil: [Option<&'a LayerMask>; 2]) {
        let s = self.push(OVER, dst);
        (s.src, s.k, s.mode, s.veil) = (src, k, mode, veil);
    }
    fn list(&mut self, layers: &'a [Layer], at: usize) -> Option<()> {
        let mut i = 0;
        while i < layers.len() {
            let mut j = i + 1;
            while j < layers.len() && layers[j].clip {
                j += 1;
            }
            if layers[i].visible {
                self.unit(&layers[i], &layers[i + 1..j], at)?;
            }
            i = j;
        }
        Some(())
    }
    fn unit(&mut self, l: &'a Layer, clipped: &'a [Layer], at: usize) -> Option<()> {
        if l.opacity <= 0.0 {
            return Some(());
        }
        match &l.kind {
            LayerKind::Adjustment(_) => self.adjust(l, at),
            LayerKind::Group { children, .. } if l.blend == BlendMode::PassThrough && clipped.is_empty() && l.board.is_none() => {
                if l.opacity >= 1.0 && l.veil().is_none() {
                    return self.list(children, at);
                }
                self.push(COPY, at + 1).src = Src::Band(at);
                self.list(children, at + 1)?;
                let s = self.push(LERP, at);
                (s.src, s.k, s.veil) = (Src::Band(at + 1), l.opacity, veil(l));
                Some(())
            }
            _ => {
                let st = self.s.styles.get(&l.id);
                self.pieces(st, false, l.opacity, at);
                let k = l.opacity * l.fill;
                if clipped.is_empty() && !l.is_group() {
                    let src = self.own(l);
                    self.over(at, src, k, l.blend, veil(l));
                } else {
                    self.push(CLEAR, at + 1);
                    self.source(l, at + 1)?;
                    for c in clipped.iter().filter(|c| c.visible) {
                        self.clip(c, at + 1)?;
                    }
                    self.over(at, Src::Band(at + 1), k, l.blend, [None; 2]);
                }
                self.pieces(st, true, l.opacity, at);
                Some(())
            }
        }
    }
    fn pieces(&mut self, st: Option<&'a Arc<StyleRender>>, above: bool, k: f32, at: usize) {
        let Some(st) = st else { return };
        let (list, first) = if above { (&st.above, st.below.len()) } else { (&st.below, 0) };
        for (i, p) in list.iter().enumerate() {
            self.over(at, Src::Piece(st, first + i, p), k * p.opacity, p.blend, [None; 2]);
        }
    }
    /// Pixel einer Ebene, die keine Gruppe ist.
    fn own(&self, l: &'a Layer) -> Src<'a> {
        match &l.kind {
            LayerKind::Fill(f) => {
                let (f, black) = self.s.doc.color.split_fill(f);
                if let FillSpec::Solid(c) = f {
                    let v = |c: [u8; 4]| c.map(|v| v as f32 / 255.0);
                    let (c, a) = (v(c), c[3] as f32 / 255.0);
                    let b = match &black {
                        Some(FillSpec::Solid(b)) => b[0] as f32 / 255.0,
                        _ => 1.0,
                    };
                    return Src::Solid([c[0] * a, c[1] * a, c[2] * a, a], b * a);
                }
                Src::Fill(l.id, Box::new((f, black, self.s.doc.rect())))
            }
            _ => Src::Image(self.s.inks.get(&l.id).unwrap_or(&l.pixels), l.x, l.y),
        }
    }
    /// Inhalt mit Maske, ohne Deckkraft und Mischmodus, in ein leeres Zwischenbild.
    fn source(&mut self, l: &'a Layer, at: usize) -> Option<()> {
        match &l.kind {
            LayerKind::Group { children, .. } => {
                if let Some((b, c)) = l.board.as_ref().and_then(|b| Some((b, b.color?))) {
                    let Tint { px, k } = self.s.doc.color.tint(c);
                    let a = px[3] / 255.0;
                    let s = self.push(FILL, at);
                    let q = a / 255.0;
                    (s.rect, s.src) = (b.rect, Src::Solid([px[0] * q, px[1] * q, px[2] * q, a], k * q));
                }
                self.list(children, at)?;
                if let Some(b) = &l.board {
                    self.push(BOARD, at).rect = b.rect;
                }
                if !l.veil().is_none() {
                    self.push(VEIL, at).veil = veil(l);
                }
            }
            LayerKind::Adjustment(_) => {}
            _ => {
                let src = self.own(l);
                self.over(at, src, 1.0, BlendMode::Normal, veil(l));
            }
        }
        Some(())
    }
    fn clip(&mut self, l: &'a Layer, at: usize) -> Option<()> {
        if matches!(l.kind, LayerKind::Adjustment(_)) {
            return self.adjust(l, at);
        }
        self.push(CLEAR, at + 1);
        let st = self.s.styles.get(&l.id);
        self.pieces(st, false, 1.0, at + 1);
        self.source(l, at + 1)?;
        self.pieces(st, true, 1.0, at + 1);
        let s = self.push(CLIP, at);
        (s.src, s.k, s.mode) = (Src::Band(at + 1), l.opacity * l.fill, l.blend);
        Some(())
    }
    fn adjust(&mut self, l: &'a Layer, at: usize) -> Option<()> {
        let c = self.s.adj.get(&l.id)?;
        self.adj.push(c);
        let n = self.adj.len() - 1;
        let s = self.push(ADJUST, at);
        (s.k, s.mode, s.veil, s.adj) = (l.opacity * l.fill, l.blend, veil(l), n);
        Some(())
    }
}

/// Kennzahl, Umweg und Tabelle einer Korrektur für das Rechenprogramm.
fn table(c: &Compiled) -> Option<(u32, u32, Vec<f32>)> {
    let flag = |b: bool| f32::from(u8::from(b));
    Some(match c {
        // Schaut auf die Umgebung, das rechnet der Prozessor.
        Compiled::Local(_) => return None,
        Compiled::Lab(c) => {
            let (id, _, t) = table(c)?;
            (id, 1, t)
        }
        Compiled::Gray(c) => {
            let (id, _, t) = table(c)?;
            (id, 2, t)
        }
        Compiled::Lut(t) => (1, 0, t.iter().flatten().copied().collect()),
        Compiled::LumaMap(a, b) => (2, 0, a.iter().chain(b).flatten().copied().collect()),
        Compiled::Direct(a) => {
            use Adjustment::*;
            let (id, t) = match a {
                Exposure { exposure, offset, gamma } => (3, vec![2f32.powf(*exposure), *offset, 1.0 / gamma.max(0.01)]),
                Vibrance { vibrance, saturation } => (4, vec![*vibrance, *saturation]),
                HueSaturation { ranges, colorize } => (5, [flag(*colorize)].into_iter().chain(ranges.iter().flatten().copied()).collect()),
                ColorBalance { tones, preserve_luminosity } => (6, tones.iter().flatten().copied().chain([flag(*preserve_luminosity)]).collect()),
                BlackWhite { weights, tint } => {
                    let h = tint.map_or([0.0; 3], |t| rgb_to_hsl(t.map(|v| v as f32 / 255.0)));
                    (7, weights.iter().copied().chain([flag(tint.is_some()), h[0], h[1]]).collect())
                }
                PhotoFilter { color, density, preserve_luminosity } => (8, color.iter().map(|v| *v as f32 / 255.0).chain([density / 100.0, flag(*preserve_luminosity)]).collect()),
                ChannelMixer { rows, monochrome } => (9, rows.iter().flatten().copied().chain([flag(*monochrome)]).collect()),
                SelectiveColor { ranges, absolute } => (10, ranges.iter().flatten().copied().chain([flag(*absolute)]).collect()),
                ColorLookup(Some(l)) => (11, [l.size as f32].into_iter().chain(l.data.iter().flatten().copied()).collect()),
                ColorLookup(None) => (0, vec![]),
                Threshold { level } => (12, vec![*level]),
                _ => return None,
            };
            (id, 0, t)
        }
    })
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_ne_bytes()).collect()
}
/// Futures von wgpu sind hier nach einmaligem Nachfragen fertig.
pub(crate) fn now<T>(f: impl Future<Output = T>) -> Option<T> {
    match std::pin::pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => Some(v),
        Poll::Pending => None,
    }
}

#[derive(Default)]
struct State {
    stored: HashMap<Key, Stored>,
    bytes: u64,
    /// Zwischenbilder, je zwei Puffer für Farbe und Schwarz
    bands: Vec<[Buffer; 2]>,
    tick: u64,
}
pub struct Gpu {
    device: Device,
    queue: Queue,
    layout: BindGroupLayout,
    pack_layout: BindGroupLayout,
    main: ComputePipeline,
    pack: ComputePipeline,
    dummy: Buffer,
    align: u64,
    /// So viel dürfen vorgehaltene Ebenenpixel auf der Grafikkarte belegen.
    budget: u64,
    state: Mutex<State>,
    dead: AtomicBool,
    runs: AtomicU64,
    work: Option<crate::work::Work>,
    pub name: String,
}

impl Gpu {
    /// `None`, wenn die Grafikkarte nicht rechnen kann oder nur nachgebildet ist.
    pub fn new(r: &RenderState) -> Option<Arc<Gpu>> {
        let info = r.adapter.get_info();
        if info.device_type == DeviceType::Cpu || !r.adapter.get_downlevel_capabilities().flags.contains(DownlevelFlags::COMPUTE_SHADERS) {
            return None;
        }
        let (d, l) = (&r.device, r.device.limits());
        if l.max_storage_buffers_per_shader_stage < 8 || l.max_compute_workgroups_per_dimension < 64 || l.max_storage_buffer_binding_size < 32 << 20 {
            return None;
        }
        let scopes = [ErrorFilter::Validation, ErrorFilter::Internal].map(|f| d.push_error_scope(f));
        let module = d.create_shader_module(ShaderModuleDescriptor { label: Some("Ebenen"), source: ShaderSource::Wgsl(include_str!("gpu.wgsl").into()) });
        let storage = |binding: u32, read_only: bool| BindGroupLayoutEntry { binding, visibility: ShaderStages::COMPUTE, ty: BindingType::Buffer { ty: BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None }, count: None };
        let uniform = BindGroupLayoutEntry { binding: 0, visibility: ShaderStages::COMPUTE, ty: BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: None }, count: None };
        let make = |entries: &[BindGroupLayoutEntry], entry: &str| {
            let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor { label: None, entries });
            let pl = d.create_pipeline_layout(&PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
            let p = d.create_compute_pipeline(&ComputePipelineDescriptor { label: Some(entry), layout: Some(&pl), module: &module, entry_point: Some(entry), compilation_options: Default::default(), cache: None });
            (layout, p)
        };
        let (layout, main) = make(&[uniform, storage(1, false), storage(2, false), storage(3, true), storage(4, true), storage(5, true), storage(6, true), storage(7, true)], "main");
        let (pack_layout, pack) = make(&[uniform, storage(3, true), storage(4, true), storage(8, false)], "pack");
        let mut bad = false;
        for s in scopes.into_iter().rev() {
            bad |= now(s.pop()).flatten().is_some();
        }
        if bad {
            return None;
        }
        // Eingebaute Grafik in PCs teilt sich oft wenig Speicher mit dem Prozessor.
        let budget = if info.backend == Backend::Metal || info.device_type == DeviceType::DiscreteGpu { 1 << 30 } else { 384 << 20 };
        let dummy = d.create_buffer(&BufferDescriptor { label: None, size: 256, usage: BufferUsages::STORAGE, mapped_at_creation: false });
        let align = l.min_uniform_buffer_offset_alignment.max(l.min_storage_buffer_offset_alignment).max(256) as u64;
        Some(Arc::new(Gpu { device: d.clone(), queue: r.queue.clone(), layout, pack_layout, main, pack, dummy, align, budget, state: Mutex::default(), dead: AtomicBool::new(false), runs: AtomicU64::new(0), work: crate::work::Work::new(d), name: info.name }))
    }

    /// Wie viele Ausschnitte hier gerechnet wurden.
    pub fn runs(&self) -> u64 {
        self.runs.load(Ordering::Relaxed)
    }
    fn upload(&self, bytes: &[u8], usage: BufferUsages) -> Buffer {
        let size = (bytes.len() as u64).next_multiple_of(4).max(16);
        let b = self.device.create_buffer(&BufferDescriptor { label: None, size, usage: usage | BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&b, 0, bytes);
        b
    }
    fn store(&self, st: &mut State, key: Key, rect: IRect, hold: Hold, make: impl FnOnce() -> (Vec<u8>, u32, u32)) {
        if let Some(s) = st.stored.get_mut(&key) {
            let same = match (&s.hold, &hold) {
                (Hold::Fill(a), Hold::Fill(b)) => a == b,
                (h, _) => h.alive(),
            };
            if same {
                s.used = st.tick;
                return;
            }
            st.bytes -= s.buf.size();
            st.stored.remove(&key);
        }
        let (b, fmt, koff) = make();
        let buf = self.upload(&b, BufferUsages::STORAGE);
        st.bytes += buf.size();
        st.stored.insert(key, Stored { buf, rect, fmt, koff, hold, used: st.tick });
    }
    /// Gibt Puffer frei, deren Pixel es nicht mehr gibt, und bei Platzmangel die am längsten unbenutzten.
    fn tidy(&self, st: &mut State) {
        let tick = st.tick;
        st.stored.retain(|_, s| s.hold.alive() && tick - s.used < 2000);
        st.bytes = st.stored.values().map(|s| s.buf.size()).sum();
        if st.bytes > self.budget {
            let mut v: Vec<(u64, u64, Key)> = st.stored.iter().map(|(k, s)| (s.used, s.buf.size(), *k)).collect();
            v.sort_unstable();
            for (_, size, k) in v {
                if st.bytes <= self.budget / 2 {
                    break;
                }
                st.stored.remove(&k);
                st.bytes -= size;
            }
        }
    }

    fn run(&self, s: &Scene, prog: &Program, tables: &[(u32, u32, Buffer)]) -> Option<PixelBuf> {
        let mut st = self.state.lock().ok()?;
        let st = &mut *st;
        st.tick += 1;
        let cmyk = s.doc.color.is_cmyk();
        let area = (CELL * CELL) as u64;
        while st.bands.len() < prog.depth {
            let b = |n: u64| self.device.create_buffer(&BufferDescriptor { label: None, size: area * n, usage: BufferUsages::STORAGE, mapped_at_creation: false });
            st.bands.push([b(16), b(4)]);
        }
        let r = s.region;
        let mut blocks = vec![];
        for y in r.y0.div_euclid(CELL)..=(r.y1 - 1).div_euclid(CELL) {
            for x in r.x0.div_euclid(CELL)..=(r.x1 - 1).div_euclid(CELL) {
                blocks.push(IRect::from_size(x * CELL, y * CELL, CELL as u32, CELL as u32).intersect(&r));
            }
        }
        let float = s.doc.depth > 8;
        let words = if float { 4 } else { 1 } + usize::from(cmyk);
        let size = |b: &IRect| (b.w() as usize * b.h() as usize * words * 4) as u64;
        let mut out = s.doc.blank(r.w() as u32, r.h() as u32);
        let mut todo = &blocks[..];
        while !todo.is_empty() {
            let (mut n, mut total) = (0, 0u64);
            while n < todo.len() && (n == 0 || total + size(&todo[n]) <= BATCH) {
                total += size(&todo[n]).next_multiple_of(self.align);
                n += 1;
            }
            let (part, rest) = todo.split_at(n);
            todo = rest;
            self.batch(s, prog, tables, st, part, total, &mut out, words)?;
            self.tidy(st);
        }
        Some(out)
    }

    #[allow(clippy::too_many_lines)]
    fn batch(&self, s: &Scene, prog: &Program, tables: &[(u32, u32, Buffer)], st: &mut State, blocks: &[IRect], total: u64, out: &mut PixelBuf, words: usize) -> Option<()> {
        struct Call {
            group: BindGroup,
            at: u32,
            size: [u32; 2],
            pack: bool,
        }
        let color = &s.doc.color;
        let base = u32::from(color.is_lab()) | u32::from(color.is_cmyk()) << 1;
        let plain = &tables[0].2;
        // Erst alle Pixel bereitlegen, dann die Schritte aufreihen.
        let mut params: Vec<Params> = vec![];
        let mut wants: Vec<(Option<Key>, Option<Key>, usize, usize, IRect)> = vec![];
        for b in blocks {
            let cell = IRect::from_size(b.x0.div_euclid(CELL) * CELL, b.y0.div_euclid(CELL) * CELL, CELL as u32, CELL as u32);
            for (i, q) in prog.steps.iter().enumerate() {
                let mut p = Params { block: [b.x0, b.y0, b.w(), b.h()], k: q.k, kind: q.kind, flags: base, ..Default::default() };
                p.mode = if q.mode == BlendMode::PassThrough { 0 } else { BlendMode::ALL.iter().position(|m| *m == q.mode)? as u32 };
                p.rect = [q.rect.x0, q.rect.y0, q.rect.x1, q.rect.y1];
                let mut from = None;
                match &q.src {
                    Src::None => {}
                    Src::Band(_) => p.fmt = 0,
                    Src::Solid(c, k) => (p.fmt, p.color, p.black) = (1, *c, *k),
                    Src::Image(px, x, y) => {
                        let area = IRect::from_size(*x, *y, px.w, px.h).intersect(&cell);
                        if area.intersect(b).is_empty() {
                            continue;
                        }
                        let key = [1, Arc::as_ptr(px) as i64, 0, *x as i64, *y as i64, 0, 0, 0, cell.x0 as i64, cell.y0 as i64];
                        self.store(st, key, area, Hold::Pixels(Arc::downgrade(px)), || raw(px, area.translate(-x, -y)));
                        from = Some(key);
                    }
                    Src::Piece(style, n, w) => {
                        let area = IRect::from_size(w.x, w.y, w.buf.w, w.buf.h).intersect(&cell);
                        if area.intersect(b).is_empty() {
                            continue;
                        }
                        let key = [2, Arc::as_ptr(style) as i64, *n as i64, 0, 0, 0, 0, 0, cell.x0 as i64, cell.y0 as i64];
                        self.store(st, key, area, Hold::Style(Arc::downgrade(style)), || raw(&w.buf, area.translate(-w.x, -w.y)));
                        from = Some(key);
                    }
                    Src::Fill(id, f) => {
                        let area = cell.intersect(&s.doc.rect());
                        if area.intersect(b).is_empty() {
                            continue;
                        }
                        let key = [3, *id as i64, 0, 0, 0, 0, 0, 0, cell.x0 as i64, cell.y0 as i64];
                        self.store(st, key, area, Hold::Fill(f.clone()), || fill(f, area));
                        from = Some(key);
                    }
                }
                if let Some(x) = from.and_then(|k| st.stored.get(&k)) {
                    (p.fmt, p.koff) = (x.fmt, x.koff);
                    p.src = [x.rect.x0, x.rect.y0, x.rect.w(), x.rect.h()];
                }
                let mut mask = None;
                if q.veil.iter().any(Option::is_some) {
                    let id = |m: Option<&LayerMask>| m.map_or([0; 3], |m| [Arc::as_ptr(&m.data) as i64, (m.x as i64) << 32 | m.y as u32 as i64, m.outside as i64 + 1]);
                    let (m, v) = (id(q.veil[0]), id(q.veil[1]));
                    let key = [4, m[0], m[1], m[2], v[0], v[1], v[2], 0, cell.x0 as i64, cell.y0 as i64];
                    let hold = Hold::Masks(q.veil.map(|m| m.map(|m| Arc::downgrade(&m.data))));
                    self.store(st, key, cell, hold, || (cover(q.veil, cell), 0, 0));
                    p.veil = [cell.x0, cell.y0, cell.w(), cell.h()];
                    p.flags |= 4;
                    mask = Some(key);
                }
                let mut t = 0;
                if q.kind == ADJUST {
                    t = q.adj + 1;
                    (p.adj, p.wrap) = (tables[t].0, tables[t].1);
                }
                params.push(p);
                wants.push((from, mask, t, i, *b));
            }
            params.push(Params { block: [b.x0, b.y0, b.w(), b.h()], flags: base, out: u32::from(words >= 4), ..Default::default() });
            wants.push((None, None, 0, usize::MAX, *b));
        }
        let step = Params::SIZE.next_multiple_of(self.align);
        let mut bytes = Vec::with_capacity(params.len() * step as usize);
        for p in &params {
            p.bytes(&mut bytes);
            bytes.resize(bytes.len().next_multiple_of(step as usize), 0);
        }
        let uniform = self.upload(&bytes, BufferUsages::UNIFORM);
        let done = self.device.create_buffer(&BufferDescriptor { label: None, size: total, usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC, mapped_at_creation: false });
        let read = self.device.create_buffer(&BufferDescriptor { label: None, size: total, usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut calls = vec![];
        let mut offset = 0;
        let size = |b: &IRect| (b.w() as usize * b.h() as usize * words * 4) as u64;
        for (n, (from, mask, t, i, b)) in wants.iter().enumerate() {
            let whole = |b: &'_ Buffer| b.clone();
            let entry = |binding: u32, b: &Buffer| (binding, whole(b));
            let head = BindingResource::Buffer(BufferBinding { buffer: &uniform, offset: 0, size: BufferSize::new(Params::SIZE) });
            let group = if *i == usize::MAX {
                let part = BindingResource::Buffer(BufferBinding { buffer: &done, offset, size: BufferSize::new(size(b)) });
                offset += size(b).next_multiple_of(self.align);
                let [c, k] = &st.bands[0];
                self.device.create_bind_group(&BindGroupDescriptor {
                    label: None,
                    layout: &self.pack_layout,
                    entries: &[BindGroupEntry { binding: 0, resource: head }, BindGroupEntry { binding: 3, resource: c.as_entire_binding() }, BindGroupEntry { binding: 4, resource: k.as_entire_binding() }, BindGroupEntry { binding: 8, resource: part }],
                })
            } else {
                let q = &prog.steps[*i];
                let [dc, dk] = &st.bands[q.dst];
                let (sc, sk) = match q.src {
                    Src::Band(b) => (&st.bands[b][0], &st.bands[b][1]),
                    _ => (&self.dummy, &self.dummy),
                };
                let get = |k: &Option<Key>| k.as_ref().and_then(|k| st.stored.get(k)).map_or(&self.dummy, |s| &s.buf);
                let table = if *t == 0 { plain } else { &tables[*t].2 };
                let list = [entry(1, dc), entry(2, dk), entry(3, sc), entry(4, sk), entry(5, get(from)), entry(6, get(mask)), entry(7, table)];
                let mut entries = vec![BindGroupEntry { binding: 0, resource: head }];
                entries.extend(list.iter().map(|(n, b)| BindGroupEntry { binding: *n, resource: b.as_entire_binding() }));
                self.device.create_bind_group(&BindGroupDescriptor { label: None, layout: &self.layout, entries: &entries })
            };
            calls.push(Call { group, at: (n as u64 * step) as u32, size: [b.w() as u32, b.h() as u32], pack: *i == usize::MAX });
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for c in &calls {
                pass.set_pipeline(if c.pack { &self.pack } else { &self.main });
                pass.set_bind_group(0, &c.group, &[c.at]);
                pass.dispatch_workgroups(c.size[0].div_ceil(8), c.size[1].div_ceil(8), 1);
            }
        }
        enc.copy_buffer_to_buffer(&done, 0, &read, 0, total);
        let id = self.queue.submit([enc.finish()]);
        let ok = Arc::new(AtomicBool::new(false));
        let flag = ok.clone();
        read.map_async(MapMode::Read, .., move |r| flag.store(r.is_ok(), Ordering::Release));
        self.device.poll(PollType::Wait { submission_index: Some(id), timeout: Some(Duration::from_secs(10)) }).ok()?;
        if !ok.load(Ordering::Acquire) {
            return None;
        }
        let data = read.get_mapped_range(..).ok()?;
        let data: &[u8] = &data;
        let mut at = 0;
        for b in blocks {
            take(out, &data[at..at + size(b) as usize], b.translate(-s.region.x0, -s.region.y0), words);
            at += size(b).next_multiple_of(self.align) as usize;
        }
        Some(())
    }
}

impl Engine for Gpu {
    fn filter(&self, b: &PixelBuf, k: &Kernel) -> Option<PixelBuf> {
        let w = self.work.as_ref().filter(|_| !self.dead.load(Ordering::Relaxed))?;
        let o = w.filter(&self.device, &self.queue, b, k)?;
        self.runs.fetch_add(1, Ordering::Relaxed);
        Some(o)
    }
    fn dabs(&self, cover: &mut [f32], area: IRect, dabs: &[Dab]) -> Option<()> {
        let w = self.work.as_ref().filter(|_| !self.dead.load(Ordering::Relaxed))?;
        w.dabs(&self.device, &self.queue, cover, area, dabs)?;
        self.runs.fetch_add(1, Ordering::Relaxed);
        Some(())
    }
}

/// Überträgt fertige Pixel eines Blocks in das Zielbild.
fn take(out: &mut PixelBuf, d: &[u8], r: IRect, words: usize) {
    let (w, line) = (out.w as usize, r.w() as usize * words * 4);
    if words == 1 {
        for (row, s) in out.data.chunks_exact_mut(w * 4).skip(r.y0 as usize).zip(d.chunks_exact(line)) {
            row[r.x0 as usize * 4..r.x1 as usize * 4].copy_from_slice(s);
        }
        return;
    }
    out.planes().into_par_iter().skip(r.y0 as usize).zip(d.par_chunks_exact(line)).for_each(|((mut row, mut black), s)| {
        for (x, p) in s.chunks_exact(words * 4).enumerate() {
            let x = x + r.x0 as usize;
            let f = |i: usize| f32::from_ne_bytes([p[i * 4], p[i * 4 + 1], p[i * 4 + 2], p[i * 4 + 3]]);
            let (c, k) = if words >= 4 { ([f(0), f(1), f(2), f(3)], if words == 5 { f(4) } else { 0.0 }) } else { ([0, 1, 2, 3].map(|i| p[i] as f32), p[4] as f32) };
            if c[3] > 0.0 {
                row.put(x, c);
                if let Some(b) = &mut black {
                    b.put(x, [k, k, k, c[3]]);
                }
            }
        }
    });
}

/// Pixel eines Ausschnitts so, wie das Rechenprogramm sie liest: Bytes, Format und Beginn des Schwarzkanals.
fn raw(p: &PixelBuf, r: IRect) -> (Vec<u8>, u32, u32) {
    let line = |y: i32| p.idx(r.x0 as u32, y as u32)..p.idx(r.x0 as u32, y as u32) + r.w() as usize * 4;
    let n = r.w() as usize * r.h() as usize;
    let mut o = Vec::with_capacity(n * if p.fl.is_some() { 20 } else { 12 });
    let fmt = match (&p.fl, &p.lo) {
        (Some(f), _) => {
            (r.y0..r.y1).for_each(|y| f[line(y)].iter().for_each(|v| o.extend(v.to_ne_bytes())));
            4
        }
        (None, Some(l)) => {
            for y in r.y0..r.y1 {
                p.data[line(y)].iter().zip(&l[line(y)]).for_each(|(h, l)| o.extend(((*h as u16) << 8 | *l as u16).to_ne_bytes()));
            }
            3
        }
        _ => {
            (r.y0..r.y1).for_each(|y| o.extend(&p.data[line(y)]));
            2
        }
    };
    let mut koff = 0;
    if let Some(k) = &p.k {
        koff = (o.len() / 4) as u32;
        for y in r.y0..r.y1 {
            line(y).step_by(4).for_each(|i| o.extend(k.at(i)[0].to_ne_bytes()));
        }
    }
    (o, fmt, koff)
}
/// Verläufe und Muster, vormultipliziert, mit Schwarz dahinter.
fn fill(f: &(FillSpec, Option<FillSpec>, IRect), r: IRect) -> (Vec<u8>, u32, u32) {
    let (f, black, page) = f;
    let at = |i: usize| (r.x0 + i as i32 % r.w(), r.y0 + i as i32 / r.w());
    let n = r.w() as usize * r.h() as usize;
    let px: Vec<[f32; 5]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (x, y) = at(i);
            let c = fill_color(f, x, y, *page);
            let b = black.as_ref().map_or(1.0, |b| fill_color(b, x, y, *page)[0]);
            [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3], b * c[3]]
        })
        .collect();
    let mut o: Vec<u8> = px.iter().flat_map(|p| p[..4].iter().flat_map(|v| v.to_ne_bytes())).collect();
    let koff = (o.len() / 4) as u32;
    px.iter().for_each(|p| o.extend(p[4].to_ne_bytes()));
    (o, 5, koff)
}
/// Pixel- und Vektormaske als zwei Bytes je Bildpunkt.
fn cover(m: [Option<&LayerMask>; 2], r: IRect) -> Vec<u8> {
    let at = |m: Option<&LayerMask>, x, y| m.map_or(255, |m| m.at(x, y)) as u32;
    (r.y0..r.y1).flat_map(|y| (r.x0..r.x1).map(move |x| (x, y))).flat_map(|(x, y)| (at(m[0], x, y) | at(m[1], x, y) << 8).to_ne_bytes()).collect()
}

impl Accelerator for Gpu {
    fn render(&self, s: &Scene) -> Option<PixelBuf> {
        if self.dead.load(Ordering::Relaxed) || s.region.is_empty() {
            return None;
        }
        let mut p = Program { s, steps: vec![], adj: vec![], depth: 1 };
        p.push(CLEAR, 0);
        p.list(s.layers, 0)?;
        // Kleine Ausschnitte sind auf dem Prozessor schneller fertig, als die Grafikkarte antwortet.
        let work = s.region.w() as u64 * s.region.h() as u64 * p.steps.len() as u64;
        if work < 1_500_000 || p.depth > 12 {
            return None;
        }
        // Passt alles zusammen nicht auf die Karte, kostet das ständige Hochladen mehr, als es bringt.
        let need: u64 = p.steps.iter().map(|q| if let Src::Image(b, x, y) = &q.src { let r = IRect::from_size(*x, *y, b.w, b.h).intersect(&s.region); r.w() as u64 * r.h() as u64 * if b.fl.is_some() { 16 } else if b.lo.is_some() { 8 } else { 4 } } else { 0 }).sum();
        if need > self.budget {
            return None;
        }
        let scopes = [ErrorFilter::OutOfMemory, ErrorFilter::Validation, ErrorFilter::Internal].map(|f| self.device.push_error_scope(f));
        let matrices = wide_matrices();
        let mut tables = vec![];
        let mut known = true;
        for t in [Some((0, 0, vec![]))].into_iter().chain(p.adj.iter().map(|c| table(c))) {
            let Some((id, wrap, mut v)) = t else {
                known = false;
                break;
            };
            v.extend(&matrices);
            tables.push((id, wrap, self.upload(&floats(&v), BufferUsages::STORAGE)));
        }
        let r = if known { self.run(s, &p, &tables) } else { None };
        let mut bad = false;
        for g in scopes.into_iter().rev() {
            bad |= now(g.pop()).flatten().is_some();
        }
        if bad || known && r.is_none() {
            // Nach einem Fehler rechnet für den Rest der Sitzung der Prozessor.
            self.dead.store(true, Ordering::Relaxed);
            if let Ok(mut s) = self.state.lock() {
                *s = State::default();
            }
            return None;
        }
        self.runs.fetch_add(u64::from(r.is_some()), Ordering::Relaxed);
        r
    }
}
