//! Zeichnet Körper und Linien in ein Bild, ohne Grafikkarte: für die Ansicht, zum Treffen mit der Maus und für Vorschaubilder.

use crate::math::*;
use crate::skin::Tex;
use crate::solid::{Solid, Surf};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Blick auf das Modell. `span` ist die Höhe des Ausschnitts in Millimetern auf Höhe des Ziels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub target: V3,
    /// Drehung um die Hochachse und Neigung, in Bogenmaß.
    pub yaw: f64,
    pub pitch: f64,
    pub span: f64,
    pub persp: bool,
}
impl Default for Camera {
    fn default() -> Self {
        Self { target: [0.0, 0.0, 10.0], yaw: -PI / 4.0, pitch: 0.55, span: 120.0, persp: true }
    }
}
/// Abstand der Kamera als Vielfaches des Ausschnitts.
pub const FAR: f64 = 1.75;
impl Camera {
    /// Richtungen nach rechts, nach oben und zum Betrachter.
    pub fn axes(&self) -> [V3; 3] {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        // Bei yaw 0 schaut man von vorn, also aus Richtung −y.
        [[cy, sy, 0.0], [-sy * sp, cy * sp, cp], [sy * cp, -cy * cp, sp]]
    }
    pub fn look(&mut self, back: V3) {
        let b = unit(back);
        self.pitch = b[2].clamp(-1.0, 1.0).asin();
        if b[0].hypot(b[1]) > 1e-6 {
            self.yaw = b[0].atan2(-b[1]);
        }
    }
    /// Blickt senkrecht auf eine Ebene, deren x nach rechts zeigt, soweit das ohne Kippen geht.
    pub fn face(&mut self, f: &Frame) {
        let n = f.n();
        self.look(n);
        if n[0].hypot(n[1]) < 1e-6 {
            self.yaw = f.x[1].atan2(f.x[0]);
        }
        self.target = add(f.o, sub(sub(self.target, f.o), mul(n, dot(sub(self.target, f.o), n))));
    }
    /// Bildpunkt, Tiefe (größer ist näher) und Kehrwert der Entfernung; nichts hinter der Kamera.
    pub fn project(&self, p: V3, w: f64, h: f64) -> Option<([f64; 2], f64)> {
        self.project_from(p, w, h, FAR)
    }
    /// Wie `project`, aus einem anderen Abstand.
    pub fn project_from(&self, p: V3, w: f64, h: f64, far: f64) -> Option<([f64; 2], f64)> {
        let [r, u, b] = self.axes();
        let d = sub(p, self.target);
        let (x, y, z) = (dot(d, r), dot(d, u), dot(d, b));
        let k = h / self.span;
        if self.persp {
            let q = self.span * far;
            let f = q / (q - z);
            return (q - z > q * 0.001).then_some(([w / 2.0 + x * k * f, h / 2.0 - y * k * f], f));
        }
        Some(([w / 2.0 + x * k, h / 2.0 - y * k], z))
    }
    /// Strahl durch einen Bildpunkt.
    pub fn ray(&self, at: [f64; 2], w: f64, h: f64) -> (V3, V3) {
        self.ray_from(at, w, h, FAR)
    }
    /// Wie `ray`, aus einem anderen Abstand: Der Ausschnitt am Ziel bleibt gleich, die Perspektive ändert sich.
    pub fn ray_from(&self, at: [f64; 2], w: f64, h: f64, far: f64) -> (V3, V3) {
        let [r, u, b] = self.axes();
        let k = self.span / h;
        let p = add(self.target, add(mul(r, (at[0] - w / 2.0) * k), mul(u, (h / 2.0 - at[1]) * k)));
        if self.persp {
            let eye = mad(self.target, b, self.span * far);
            (eye, unit(sub(p, eye)))
        } else {
            (mad(p, b, self.span * 50.0), mul(b, -1.0))
        }
    }
    /// Punkt auf einer Ebene unter dem Bildpunkt.
    pub fn on_plane(&self, at: [f64; 2], w: f64, h: f64, f: &Frame) -> Option<V2> {
        let (o, d) = self.ray(at, w, h);
        let n = f.n();
        let k = dot(d, n);
        if k.abs() < 1e-4 {
            return None;
        }
        let t = -f.height(o) / k;
        (t > 0.0).then(|| f.to2(mad(o, d, t)))
    }
    /// Alles ins Bild holen.
    pub fn fit(&mut self, b: &Bounds, aspect: f64) {
        if b.is_empty() {
            return;
        }
        self.target = b.center();
        let [r, u, _] = self.axes();
        let s = b.size();
        let ext = |a: V3| (0..3).map(|i| a[i].abs() * s[i]).sum::<f64>();
        self.span = (ext(u).max(ext(r) / aspect.max(0.1)) * if self.persp { 1.55 } else { 1.25 }).max(1.0);
    }
}

#[derive(Clone)]
pub struct Item {
    pub solid: Arc<Solid>,
    pub color: [f32; 3],
    /// Einzelne Flächen eingefärbt: Nummer, Farbe, Stärke.
    pub tint: Vec<(u32, [f32; 3], f32)>,
    /// Farbe je Dreieck, etwa für eine Prüfung; Deckkraft 0 lässt die Grundfarbe.
    pub paint: Option<Arc<Vec<[u8; 4]>>>,
    /// Durchscheinend.
    pub ghost: bool,
    /// Textur und die Lage des Körpers zurück zu der, in der sie auf ihm liegt.
    pub tex: Option<(Arc<Tex>, Map)>,
    /// Glanz, 0 bis 1.
    pub gloss: f32,
    pub metal: bool,
    /// Durchsicht, 0 bis 1.
    pub clear: f32,
}
impl Item {
    pub fn new(solid: Arc<Solid>, color: [f32; 3]) -> Item {
        Item { solid, color, tint: vec![], paint: None, ghost: false, tex: None, gloss: 0.42, metal: false, clear: 0.0 }
    }
}
/// Glanzlicht der Ansicht: Schärfe und Stärke.
pub fn glint(gloss: f32) -> (f32, f32) {
    let g = gloss.clamp(0.0, 1.0);
    (4.0 + 250.0 * g * g, 0.38 * g)
}
fn soft(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Helligkeit eines gedachten Raums, der sich in glatten Flächen spiegelt: Himmel, heller Horizont und zwei schmale
/// Lampen, die mit der Kamera wandern. `side` zeigt im Bild nach rechts.
pub fn room(r: V3, side: V3, gloss: f32) -> f32 {
    let rough = 1.0 - gloss.clamp(0.0, 1.0);
    let w = 0.15 + 0.85 * rough;
    let (z, x) = (r[2] as f32, dot(r, side) as f32);
    let mut e = 0.34 + 0.42 * soft(-w, w, z) + 0.14 * (1.0 - soft(0.0, 0.3 + rough, (z - 0.1).abs()));
    for (at, k) in [(-0.62, 0.62), (0.8, 0.4)] {
        let s = 0.13 + 0.55 * rough;
        e += k * (0.21 / s).min(1.0) * (1.0 - soft(0.05, s + 0.08, (x - at).abs()));
    }
    e
}
/// Farbe eines beleuchteten Punkts mit vormultiplizierter Deckkraft. `far`: Innenseite eines durchsichtigen Körpers.
fn lit(c: [f32; 3], n: V3, look: V3, [side, b, light, half]: [V3; 4], item: &Item, far: bool) -> [f32; 4] {
    let key = dot(n, light).max(0.0) as f32;
    let cos = dot(n, b).max(0.0) as f32;
    let k = 0.26 + 0.14 * (0.5 + 0.5 * n[2]) as f32 + 0.16 * cos + 0.52 * key;
    let (sharp, strong) = glint(item.gloss);
    let shine = (dot(n, half).max(0.0) as f32).powf(sharp) * strong;
    let edge = (1.0 - cos).powi(5);
    let env = room(sub(look, mul(n, 2.0 * dot(n, look))), side, item.gloss);
    let g = item.gloss * item.gloss;
    let mirror = env * (0.15 + 0.55 * edge) * g;
    let a = if item.clear <= 0.0 { 1.0 } else { 1.0 - item.clear * (1.0 - 0.35 * edge * g) };
    if item.metal {
        // Durchsichtiges Metall behält einen Hauch der Spiegelung, wie dünn bedampftes Glas.
        let f = c.map(|c| c + (1.0 - c) * edge * 0.7);
        let (a, s) = if far { (a * 0.35, 0.3) } else { (a, 1.0) };
        let s = s * if item.clear > 0.0 { 0.25 + 0.75 * a } else { 1.0 };
        let o = [0, 1, 2].map(|i| c[i] * k * 0.3 * a + f[i] * (env * 0.95 + shine * 1.4) * s);
        return [o[0], o[1], o[2], a];
    }
    let (a, s) = if far { (a * 0.35, 0.3) } else { (a, 1.0) };
    [c[0] * k * a + (shine + mirror) * s, c[1] * k * a + (shine + mirror) * s, c[2] * k * a + (shine + mirror) * s, a]
}
/// Streifen für die Prüfung mit Zebramuster: hell oder dunkel je nach gespiegelter Richtung.
pub fn zebra(n: V3, back: V3) -> f32 {
    let r = sub(mul(n, 2.0 * dot(n, back)), back);
    let a = (r[2] + 0.25 * r[0]).clamp(-1.0, 1.0).asin() * 14.0;
    ((a.sin() * 6.0 + 0.5).clamp(0.0, 1.0) * 0.92 + 0.04) as f32
}
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub a: V3,
    pub b: V3,
    pub color: [f32; 4],
    pub width: f32,
    /// Auch durch Körper hindurch sichtbar.
    pub over: bool,
}
#[derive(Default)]
pub struct Scene {
    pub items: Vec<Item>,
    pub lines: Vec<Line>,
    /// Schnitt: Nur was hinter der Ebene liegt, bleibt.
    pub clip: Option<(V3, f64)>,
    pub cap: [f32; 3],
    /// Körper weglassen und nur Linien zeigen.
    pub wire: bool,
    /// Spiegelnde Streifen statt Farben, um Übergänge zu beurteilen.
    pub zebra: bool,
}

/// Fertiges Bild mit vormultiplizierter Deckkraft, dazu Tiefe und getroffenes Dreieck je Bildpunkt.
#[derive(Default, Clone)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    /// Um diesen Faktor feiner als das Bild.
    pub fine: usize,
    depth: Vec<f32>,
    ids: Vec<u32>,
    first: Vec<u32>,
}
impl Picture {
    /// Körper und Dreieck unter einem Bildpunkt.
    pub fn hit(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let (w, h) = (self.w * self.fine, self.h * self.fine);
        let (x, y) = ((x * self.fine as f64) as isize, (y * self.fine as f64) as isize);
        if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
            return None;
        }
        let id = self.ids[y as usize * w + x as usize];
        if id == NONE {
            return None;
        }
        let i = self.first.partition_point(|f| *f <= id) - 1;
        Some((i, (id - self.first[i]) as usize))
    }
    /// Liegt an der Stelle etwas deutlich vor der angegebenen Tiefe?
    pub fn hides(&self, cam: &Camera, p: V3) -> bool {
        let Some(([x, y], z)) = cam.project(p, self.w as f64, self.h as f64) else { return true };
        let (w, h) = (self.w * self.fine, self.h * self.fine);
        let (x, y) = ((x * self.fine as f64) as isize, (y * self.fine as f64) as isize);
        let bias = bias(cam, z, self.h as f64) as f32 * 3.0;
        let mut open = false;
        // Ein sichtbarer Nachbar genügt, damit Kanten am Umriss treffbar bleiben.
        for dy in -2..=2isize {
            for dx in -2..=2isize {
                let (i, j) = (x + dx, y + dy);
                if i >= 0 && j >= 0 && (i as usize) < w && (j as usize) < h {
                    open |= self.depth[j as usize * w + i as usize] <= z as f32 + bias;
                }
            }
        }
        !open
    }
}
const NONE: u32 = u32::MAX;
/// Tiefenunterschied, der zwei Bildpunkten entspricht.
fn bias(c: &Camera, z: f64, h: f64) -> f64 {
    let px = c.span / h * 2.0;
    if c.persp { z * z * px / (c.span * FAR) } else { px }
}

struct Tri {
    p: [[f32; 2]; 3],
    z: [f32; 3],
    /// Höhe über der Schnittebene mal Kehrwert der Entfernung.
    cut: [f32; 3],
    id: u32,
    back: bool,
    /// Innenseite eines durchsichtigen Körpers.
    far: bool,
}
/// Vorderste Fläche je Bildpunkt.
struct Layer {
    depth: Vec<f32>,
    ids: Vec<u32>,
    back: Vec<u8>,
}
const CAP: u8 = 1;
const FAR_SIDE: u8 = 2;
const BAND: usize = 32;

pub fn render(scene: &Scene, cam: &Camera, w: usize, h: usize, fine: usize) -> Picture {
    let (fw, fh) = (w * fine, h * fine);
    if w == 0 || h == 0 {
        return Picture::default();
    }
    let mut first = vec![];
    let mut total = 0u32;
    for i in &scene.items {
        first.push(total);
        total += i.solid.tris.len() as u32;
    }
    let clip = scene.clip;
    let height = |p: V3| clip.map_or(-1.0, |(n, d)| dot(n, p) - d);
    let bands = fh.div_ceil(BAND);
    // Alle Dreiecke im Bild, von durchsichtigen Körpern auch die Innenseiten.
    let mut tris: Vec<Tri> = vec![];
    let mut bins: Vec<Vec<u32>> = vec![vec![]; bands];
    if !scene.wire {
        tris = scene
            .items
            .iter()
            .zip(&first)
            .filter(|x| !x.0.ghost)
            .flat_map(|(item, first)| {
                let s = &item.solid;
                // Offene Flächen haben zwei Seiten und kein Inneres.
                let open = s.is_open();
                let glass = item.clear > 0.0;
                let pts: Vec<Option<([f64; 2], f64)>> = s.verts.par_iter().map(|p| cam.project(*p, fw as f64, fh as f64)).collect();
                (0..s.tris.len())
                    .into_par_iter()
                    .flat_map_iter(|i| {
                        let t = s.tris[i].map(|v| v as usize);
                        let mut out: [Option<Tri>; 2] = [None, None];
                        let make = |c: [([f64; 2], f64, V3); 3]| {
                            let p = c.map(|c| [c.0[0] as f32, c.0[1] as f32]);
                            let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
                            let (x0, x1) = (p[0][0].min(p[1][0]).min(p[2][0]), p[0][0].max(p[1][0]).max(p[2][0]));
                            let (y0, y1) = (p[0][1].min(p[1][1]).min(p[2][1]), p[0][1].max(p[1][1]).max(p[2][1]));
                            // Im Bild zeigt y nach unten, deshalb sind Vorderseiten negativ.
                            let back = area > 0.0;
                            if area == 0.0 || (back && clip.is_none() && !open && !glass) || x1 < 0.0 || y1 < 0.0 || x0 > fw as f32 || y0 > fh as f32 {
                                return None;
                            }
                            let f = |z: f64| if cam.persp { z } else { 1.0 };
                            Some(Tri { p, z: c.map(|c| c.1 as f32), cut: c.map(|c| (height(c.2) * f(c.1)) as f32), id: first + i as u32, back: back && !open && clip.is_some(), far: back && glass && !open })
                        };
                        if let [Some(a), Some(b), Some(c)] = t.map(|v| pts[v]) {
                            let q = t.map(|v| s.verts[v]);
                            out[0] = make([(a.0, a.1, q[0]), (b.0, b.1, q[1]), (c.0, c.1, q[2])]);
                        } else if t.iter().any(|v| pts[*v].is_some()) {
                            // Hinter der Kamera abschneiden.
                            let (eye, b) = (mad(cam.target, cam.axes()[2], cam.span * FAR), cam.axes()[2]);
                            let near = |p: V3| -dot(sub(p, eye), b) - cam.span * FAR * 0.002;
                            let q = t.map(|v| s.verts[v]);
                            let mut poly: Vec<V3> = vec![];
                            for k in 0..3 {
                                let (a, b) = (q[k], q[(k + 1) % 3]);
                                let (x, y) = (near(a), near(b));
                                if x >= 0.0 {
                                    poly.push(a);
                                }
                                if (x >= 0.0) != (y >= 0.0) {
                                    poly.push(lerp(a, b, x / (x - y)));
                                }
                            }
                            let at = |p: V3| cam.project(p, fw as f64, fh as f64).map(|c| (c.0, c.1, p));
                            for k in 1..poly.len().max(2) - 1 {
                                if let (Some(a), Some(b), Some(c)) = (at(poly[0]), at(poly[k]), at(poly[k + 1])) {
                                    out[k - 1] = make([a, b, c]);
                                }
                            }
                        }
                        out.into_iter().flatten()
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for (i, t) in tris.iter().enumerate() {
            let lo = t.p.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min).max(0.0) as usize / BAND;
            let hi = (t.p.iter().map(|p| p[1]).fold(0.0, f32::max) as usize / BAND).min(bands - 1);
            (lo..=hi).for_each(|b| bins[b].push(i as u32));
        }
    }
    // Zeichnet alles, was hinter der vorigen Lage liegt.
    let raster = |before: Option<&Layer>| {
        let mut l = Layer { depth: vec![f32::NEG_INFINITY; fw * fh], ids: vec![NONE; fw * fh], back: vec![0; fw * fh] };
        l.depth.par_chunks_mut(fw * BAND).zip(l.ids.par_chunks_mut(fw * BAND)).zip(l.back.par_chunks_mut(fw * BAND)).zip(&bins).enumerate().for_each(|(b, (((depth, ids), back), bin))| {
            let (top, rows) = (b * BAND, depth.len() / fw);
            let most = before.map(|p| &p.depth[top * fw..top * fw + depth.len()]);
            for i in bin {
                fill(&tris[*i as usize], top, rows, fw, clip.is_some(), cam.persp, depth, ids, back, most);
            }
        });
        l
    };
    // Durch Glas hindurch zählen auch die Lagen dahinter.
    let mut layers = vec![raster(None)];
    let glass = |l: &Layer| l.ids.par_iter().zip(&l.back).any(|(id, back)| *id != NONE && *back != CAP && scene.items[first.partition_point(|f| *f <= *id) - 1].clear > 0.0);
    while layers.len() < 8 && layers.last().is_some_and(glass) {
        layers.push(raster(layers.last()));
    }
    // Beleuchten: nur einmal je sichtbarem Punkt.
    let [r, u, b] = cam.axes();
    let light = unit(add(add(mul(b, 0.75), mul(u, 0.65)), mul(r, -0.35)));
    let half = unit(add(light, b));
    let tints: Vec<Vec<Option<([f32; 3], f32)>>> = scene
        .items
        .iter()
        .map(|i| {
            let mut v = vec![None; i.solid.faces.len()];
            i.tint.iter().for_each(|(f, c, k)| v[*f as usize] = Some((*c, *k)));
            v
        })
        .collect();
    scene.items.iter().filter(|i| !i.ghost && !scene.wire).for_each(|i| _ = i.solid.normals());
    let mut col: Vec<[f32; 4]> = vec![[0.0; 4]; fw * fh];
    for (nr, Layer { depth, ids, back }) in layers.iter().enumerate().rev() {
    col.par_chunks_mut(fw).enumerate().for_each(|(y, row)| {
        for (x, px) in row.iter_mut().enumerate() {
            let k = y * fw + x;
            let id = ids[k];
            if id == NONE {
                continue;
            }
            if back[k] == CAP {
                // Schnittfläche mit Schraffur.
                let line = ((x + y) / fine.max(1)).is_multiple_of(9);
                let k = if line { 0.72 } else { 1.0 };
                *px = [scene.cap[0] * k, scene.cap[1] * k, scene.cap[2] * k, 1.0];
                continue;
            }
            let i = first.partition_point(|f| *f <= id) - 1;
            let (item, t) = (&scene.items[i], (id - first[i]) as usize);
            let s = &item.solid;
            let ns = &s.normals()[t];
            let n = if ns[0] == ns[1] && ns[1] == ns[2] {
                ns[0]
            } else {
                let (o, d) = cam.ray([x as f64 + 0.5, y as f64 + 0.5], fw as f64, fh as f64);
                let [a, b, c] = s.tri(t);
                let (e, f) = (sub(b, a), sub(c, a));
                let h = cross(d, f);
                let det = dot(e, h);
                let q = sub(o, a);
                let (v, w) = if det.abs() < 1e-14 { (0.3, 0.3) } else { ((dot(q, h) / det).clamp(0.0, 1.0), (dot(d, cross(q, e)) / det).clamp(0.0, 1.0)) };
                unit(add(add(mul(ns[0], 1.0 - v - w), mul(ns[1], v)), mul(ns[2], w)))
            };
            // Die Rückseite einer offenen Fläche leuchtet zum Betrachter hin, ebenso die Innenseite von Glas.
            let far = back[k] == FAR_SIDE;
            let n = if far {
                mul(n, -1.0)
            } else if s.is_open() {
                let (_, d) = cam.ray([x as f64 + 0.5, y as f64 + 0.5], fw as f64, fh as f64);
                if dot(s.tri_normal(t), d) > 0.0 { mul(n, -1.0) } else { n }
            } else {
                n
            };
            let mut c = item.color;
            if let Some((tex, back)) = &item.tex {
                let q = s.tri(t);
                let m = s.tri_normal(t);
                let spot = |x: f64, y: f64| {
                    let (o, d) = cam.ray([x, y], fw as f64, fh as f64);
                    let k = dot(sub(q[0], o), m) / dot(d, m);
                    if k.is_finite() { mad(o, d, k) } else { q[0] }
                };
                let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
                let p = spot(px, py);
                let step = if tex.wood.is_some() { dist(p, spot(px + 1.0, py)).max(dist(p, spot(px, py + 1.0))) as f32 } else { 0.0 };
                c = tex.color(back.at(p), back.dir(n), step);
            }
            if let Some(p) = item.paint.as_ref().and_then(|p| p.get(t)).filter(|p| p[3] > 0) {
                c = [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
            }
            if let Some((t, k)) = tints[i][s.of[t] as usize] {
                c = std::array::from_fn(|j| c[j] + (t[j] - c[j]) * k);
            }
            if scene.zebra {
                c = [zebra(n, b); 3];
                let k = 0.26 + 0.14 * (0.5 + 0.5 * n[2]) as f32 + 0.16 * dot(n, b).max(0.0) as f32 + 0.52 * dot(n, light).max(0.0) as f32;
                *px = [c[0] * k, c[1] * k, c[2] * k, 1.0];
                continue;
            }
            let (_, d) = cam.ray([x as f64 + 0.5, y as f64 + 0.5], fw as f64, fh as f64);
            let c = lit(c, n, unit(d), [r, b, light, half], item, far);
            *px = std::array::from_fn(|i| c[i] + px[i] * (1.0 - c[3]));
        }
    });
    if nr == 0 {
        draw_ghosts(scene, cam, fw, fh, depth, &mut col);
    }
    draw_lines(scene, cam, fw, fh, fine, depth, &mut col);
    }
    let Layer { depth, ids, .. } = layers.swap_remove(0);
    // Verkleinern und in 8 Bit ablegen.
    let mut rgba = vec![0u8; w * h * 4];
    let k = 1.0 / (fine * fine) as f32;
    rgba.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let mut s = [0.0f32; 4];
            for j in 0..fine {
                for i in 0..fine {
                    let c = col[(y * fine + j) * fw + x * fine + i];
                    (0..4).for_each(|q| s[q] += c[q].min(1.0));
                }
            }
            (0..4).for_each(|q| row[x * 4 + q] = (s[q] * k * 255.0 + 0.5) as u8);
        }
    });
    Picture { w, h, rgba, fine, depth, ids, first }
}
#[allow(clippy::too_many_arguments)]
fn fill(t: &Tri, top: usize, rows: usize, w: usize, clip: bool, persp: bool, depth: &mut [f32], ids: &mut [u32], back: &mut [u8], most: Option<&[f32]>) {
    let [a, b, c] = t.p;
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    let inv = 1.0 / area;
    let lo = a[1].min(b[1]).min(c[1]).max(top as f32) as usize;
    let hi = (a[1].max(b[1]).max(c[1]).max(0.0) as usize).min(top + rows - 1);
    let (x0, x1) = (a[0].min(b[0]).min(c[0]).max(0.0) as usize, (a[0].max(b[0]).max(c[0]).max(0.0) as usize).min(w - 1));
    // Kantenfunktionen, linear in x und y.
    let e = |p: [f32; 2], q: [f32; 2]| {
        let (dx, dy) = ((q[0] - p[0]) * inv, (q[1] - p[1]) * inv);
        (-dy, dx, dy * p[0] - dx * p[1])
    };
    let (ea, eb, ec) = (e(b, c), e(c, a), e(a, b));
    for y in lo..=hi {
        let fy = y as f32 + 0.5;
        // Spanne in x, in der alle drei Funktionen nicht negativ sind.
        let (mut l, mut r) = (x0 as f32, x1 as f32 + 1.0);
        for (kx, ky, k) in [ea, eb, ec] {
            let at = ky * fy + k;
            if kx > 0.0 {
                l = l.max(-at / kx - 0.5);
            } else if kx < 0.0 {
                r = r.min(-at / kx - 0.5);
            } else if at < 0.0 {
                r = -1.0;
            }
        }
        let (l, r) = (l.ceil().max(0.0) as usize, r.floor());
        if r < l as f32 {
            continue;
        }
        for x in l..=(r as usize).min(x1) {
            let fx = x as f32 + 0.5;
            let u = [ea.0 * fx + ea.1 * fy + ea.2, eb.0 * fx + eb.1 * fy + eb.2, ec.0 * fx + ec.1 * fy + ec.2];
            let z = u[0] * t.z[0] + u[1] * t.z[1] + u[2] * t.z[2];
            let k = (y - top) * w + x;
            if z <= depth[k] || most.is_some_and(|m| z >= m[k] - z.abs() * 1e-6) {
                continue;
            }
            if clip {
                let h = u[0] * t.cut[0] + u[1] * t.cut[1] + u[2] * t.cut[2];
                if h / if persp { z } else { 1.0 } > 1e-5 {
                    continue;
                }
            }
            depth[k] = z;
            ids[k] = t.id;
            back[k] = if t.back { CAP } else if t.far { FAR_SIDE } else { 0 };
        }
    }
}
fn over(px: &mut [f32; 4], c: [f32; 3], a: f32) {
    (0..3).for_each(|i| px[i] = px[i] * (1.0 - a) + c[i] * a);
    px[3] = px[3] * (1.0 - a) + a;
}
/// Durchscheinende Körper: jede Fläche legt sich dünn über das Bild.
fn draw_ghosts(scene: &Scene, cam: &Camera, w: usize, h: usize, depth: &[f32], col: &mut [[f32; 4]]) {
    let b = cam.axes()[2];
    for item in scene.items.iter().filter(|i| i.ghost) {
        let s = &item.solid;
        let pts: Vec<Option<([f64; 2], f64)>> = s.verts.iter().map(|p| cam.project(*p, w as f64, h as f64)).collect();
        let list: Vec<([[f32; 2]; 3], [f32; 3], f32)> = (0..s.tris.len())
            .filter_map(|i| {
                let t = s.tris[i].map(|v| pts[v as usize]);
                let [Some(x), Some(y), Some(z)] = t else { return None };
                let facing = dot(s.tri_normal(i), b).abs() as f32;
                Some(([x, y, z].map(|p| [p.0[0] as f32, p.0[1] as f32]), [x.1 as f32, y.1 as f32, z.1 as f32], 0.13 + 0.16 * (1.0 - facing)))
            })
            .collect();
        col.par_chunks_mut(w * BAND).enumerate().for_each(|(band, col)| {
            let (top, rows) = (band * BAND, col.len() / w);
            for (p, z, a) in &list {
                let (y0, y1) = (p[0][1].min(p[1][1]).min(p[2][1]), p[0][1].max(p[1][1]).max(p[2][1]));
                if y1 < top as f32 || y0 > (top + rows) as f32 {
                    continue;
                }
                let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[2][0] - p[0][0]) * (p[1][1] - p[0][1]);
                if area.abs() < 1e-6 {
                    continue;
                }
                let (x0, x1) = (p[0][0].min(p[1][0]).min(p[2][0]).max(0.0) as usize, (p[0][0].max(p[1][0]).max(p[2][0]).max(0.0) as usize).min(w - 1));
                for y in (y0.max(top as f32) as usize)..=(y1.max(0.0) as usize).min(top + rows - 1) {
                    for x in x0..=x1 {
                        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                        let e = |a: [f32; 2], b: [f32; 2]| ((b[0] - a[0]) * (fy - a[1]) - (b[1] - a[1]) * (fx - a[0])) / area;
                        let u = [e(p[1], p[2]), e(p[2], p[0]), e(p[0], p[1])];
                        if u.iter().all(|v| *v >= 0.0) && u[0] * z[0] + u[1] * z[1] + u[2] * z[2] >= depth[y * w + x] {
                            over(&mut col[(y - top) * w + x], item.color, *a);
                        }
                    }
                }
            }
        });
    }
}
fn draw_lines(scene: &Scene, cam: &Camera, w: usize, h: usize, fine: usize, depth: &[f32], col: &mut [[f32; 4]]) {
    struct Flat {
        a: [f32; 2],
        b: [f32; 2],
        z: [f32; 2],
        color: [f32; 4],
        half: f32,
        over: bool,
    }
    let (eye, back) = (mad(cam.target, cam.axes()[2], cam.span * FAR), cam.axes()[2]);
    let near = |p: V3| if cam.persp { -dot(sub(p, eye), back) - cam.span * FAR * 0.002 } else { 1.0 };
    let list: Vec<Flat> = scene
        .lines
        .par_iter()
        .filter_map(|l| {
            let (mut a, mut b) = (l.a, l.b);
            let cut = |a: &mut V3, b: &mut V3, x: f64, y: f64| -> bool {
                if x < 0.0 && y < 0.0 {
                    return false;
                }
                let m = lerp(*a, *b, x / (x - y));
                if x < 0.0 {
                    *a = m;
                } else if y < 0.0 {
                    *b = m;
                }
                true
            };
            let (x, y) = (near(a), near(b));
            if !cut(&mut a, &mut b, x, y) {
                return None;
            }
            if let Some((n, d)) = scene.clip.filter(|_| !l.over) {
                let (x, y) = (d + 1e-4 - dot(n, a), d + 1e-4 - dot(n, b));
                if !cut(&mut a, &mut b, x, y) {
                    return None;
                }
            }
            let (p, q) = (cam.project(a, w as f64, h as f64)?, cam.project(b, w as f64, h as f64)?);
            let lift = |z: f64| (z + bias(cam, z, h as f64 / fine as f64)) as f32;
            Some(Flat { a: [p.0[0] as f32, p.0[1] as f32], b: [q.0[0] as f32, q.0[1] as f32], z: [lift(p.1), lift(q.1)], color: l.color, half: l.width * fine as f32 / 2.0, over: l.over })
        })
        .collect();
    let bands = h.div_ceil(BAND);
    let mut bins: Vec<Vec<u32>> = vec![vec![]; bands];
    for (i, l) in list.iter().enumerate() {
        let (lo, hi) = (l.a[1].min(l.b[1]) - l.half - 1.0, l.a[1].max(l.b[1]) + l.half + 1.0);
        if hi >= 0.0 && lo < h as f32 {
            (lo.max(0.0) as usize / BAND..=(hi as usize / BAND).min(bands - 1)).for_each(|b| bins[b].push(i as u32));
        }
    }
    col.par_chunks_mut(w * BAND).zip(&bins).enumerate().for_each(|(band, (col, bin))| {
        let (top, rows) = (band * BAND, col.len() / w);
        for i in bin {
            let l = &list[*i as usize];
            let d = [l.b[0] - l.a[0], l.b[1] - l.a[1]];
            let len = (d[0] * d[0] + d[1] * d[1]).max(1e-9);
            let r = l.half + 1.0;
            for y in 0..rows {
                let fy = (top + y) as f32 + 0.5;
                if fy < l.a[1].min(l.b[1]) - r || fy > l.a[1].max(l.b[1]) + r {
                    continue;
                }
                // Bereich in x um die Stelle, an der die Linie diese Zeile kreuzt.
                let (mut x0, mut x1) = (l.a[0].min(l.b[0]) - r, l.a[0].max(l.b[0]) + r);
                if d[1].abs() > 1e-3 {
                    let (m, s) = (l.a[0] + d[0] * (fy - l.a[1]) / d[1], r * len.sqrt() / d[1].abs());
                    (x0, x1) = (x0.max(m - s), x1.min(m + s));
                }
                if x1 < 0.0 || x0 >= w as f32 {
                    continue;
                }
                for x in x0.max(0.0) as usize..=(x1 as usize).min(w - 1) {
                    let fx = x as f32 + 0.5;
                    let t = (((fx - l.a[0]) * d[0] + (fy - l.a[1]) * d[1]) / len).clamp(0.0, 1.0);
                    let (qx, qy) = (l.a[0] + d[0] * t - fx, l.a[1] + d[1] * t - fy);
                    let a = (l.half + 0.5 - (qx * qx + qy * qy).sqrt()).clamp(0.0, 1.0).min(l.half * 2.0) * l.color[3];
                    if a > 0.0 && (l.over || l.z[0] + (l.z[1] - l.z[0]) * t >= depth[(top + y) * w + x]) {
                        over(&mut col[y * w + x], [l.color[0], l.color[1], l.color[2]], a);
                    }
                }
            }
        }
    });
}

/// Alle sichtbaren Kanten eines Körpers als Linien.
pub fn edge_lines(s: &Solid, color: [f32; 4], width: f32, smooth: bool) -> Vec<Line> {
    s.edges()
        .iter()
        // Der Rand einer geformten Stelle ist keine Kante, die jemand sehen will.
        .filter(|e| !e.smooth || smooth && !e.faces.iter().any(|f| s.faces[*f as usize].surf == Surf::Free && s.faces[*f as usize].patch.is_none()))
        .flat_map(|e| s.edge_pts(e).windows(2).map(|w| Line { a: w[0], b: w[1], color: if e.smooth { [color[0], color[1], color[2], color[3] * 0.35] } else { color }, width, over: false }).collect::<Vec<_>>())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make::{Prim, primitive};

    #[test]
    fn camera_round_trip() {
        for persp in [false, true] {
            let mut c = Camera { persp, ..Default::default() };
            c.fit(&Bounds { min: [-10.0; 3], max: [10.0, 20.0, 30.0] }, 1.5);
            for p in [[0.0, 0.0, 0.0], [5.0, 7.0, 12.0]] {
                let (q, _) = c.project(p, 900.0, 600.0).unwrap();
                let (o, d) = c.ray(q, 900.0, 600.0);
                assert!(len(cross(sub(p, o), d)) < 1e-6);
                let f = Frame::XY.shifted(p[2]);
                assert!(dist2(c.on_plane(q, 900.0, 600.0, &f).unwrap(), [p[0], p[1]]) < 1e-6);
            }
            for f in [Frame::XY, Frame::XZ, Frame::YZ] {
                c.face(&f);
                let [r, _, b] = c.axes();
                assert!(dist(b, f.n()) < 1e-9 && dist(r, f.x) < 1e-9, "{f:?} {r:?} {b:?}");
            }
        }
    }
    #[test]
    fn picks_and_section() {
        let s = Arc::new(primitive(Prim::Box, [20.0, 20.0, 20.0], &Frame::XY, 1).unwrap());
        let item = || Item::new(s.clone(), [0.5; 3]);
        for persp in [false, true] {
            let mut c = Camera { persp, ..Default::default() };
            c.face(&Frame::XY.shifted(20.0));
            c.fit(&s.bounds(), 1.0);
            let mut scene = Scene { items: vec![item()], lines: edge_lines(&s, [0.0, 0.0, 0.0, 1.0], 1.5, false), cap: [1.0, 0.0, 0.0], ..Default::default() };
            let p = render(&scene, &c, 200, 200, 2);
            let (i, t) = p.hit(100.0, 100.0).unwrap();
            assert!(i == 0 && matches!(s.faces[s.of[t] as usize].surf, Surf::Plane { n, .. } if n[2] > 0.9));
            assert!(p.hit(2.0, 2.0).is_none() && p.rgba[3] == 0);
            assert!(!p.hides(&c, [0.0, 0.0, 20.0]) && p.hides(&c, [0.0, 0.0, 0.0]));
            // Halb weggeschnitten sieht man die rote Schnittfläche.
            scene.clip = Some(([0.0, 0.0, 1.0], 10.0));
            let p = render(&scene, &c, 200, 200, 1);
            let k = (100 * 200 + 101) * 4;
            assert!(p.rgba[k] > 150 && p.rgba[k + 1] < 30, "{:?}", &p.rgba[k..k + 4]);
        }
    }
}
