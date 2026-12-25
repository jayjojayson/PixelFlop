//! Zeitleiste mit Einzelbildern. Jedes merkt sich, welche Ebenen zu sehen sind, wo sie liegen und wie sie aussehen.

use crate::buffer::{IRect, PixelBuf};
use crate::compose::Compositor;
use crate::document::{Document, Layer, LayerKind};
use crate::io::flat::Format;
use crate::io::{Error, Result};
use crate::palette::{Dither, Source, Table};
use crate::tidy::LayerState;
use image::AnimationDecoder;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::sync::Arc;

/// Zustand einer Ebene in einem Einzelbild.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    #[serde(flatten)]
    pub look: LayerState,
    pub at: [f32; 2],
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Frame {
    pub poses: Vec<Pose>,
    /// Dauer in Millisekunden.
    pub ms: u32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub frames: Vec<Frame>,
    pub cur: usize,
    /// Wie oft die Animation läuft, 0 heißt endlos.
    pub loops: u32,
}

/// Bezugspunkt einer Ebene. Er bewegt sich nur, wenn die Ebene bewegt wird, nicht beim Tippen eines Texts.
fn anchor(l: &Layer) -> [f32; 2] {
    match &l.kind {
        LayerKind::Text(t) => [t.matrix[4], t.matrix[5]],
        LayerKind::Shape(s) => [s.matrix[4], s.matrix[5]],
        LayerKind::Smart(s) => s.quad[0],
        _ => [l.x as f32, l.y as f32],
    }
}

impl Document {
    fn poses(&self) -> Vec<Pose> {
        let at: Vec<_> = self.all_layers().iter().map(|l| anchor(l)).collect();
        self.comp_states().into_iter().zip(at).map(|(look, at)| Pose { look, at }).collect()
    }
    fn pose(&mut self, f: &Frame) {
        for p in &f.poses {
            let Some(l) = self.layer_mut(p.look.id) else { continue };
            let s = p.look.clone();
            (l.visible, l.opacity, l.fill, l.blend, l.style) = (s.visible, s.opacity, s.fill, s.blend, s.style);
            if !l.is_group() {
                let a = anchor(l);
                let d = [0, 1].map(|i| (p.at[i] - a[i]).round() as i32);
                if d != [0, 0] {
                    l.translate(d[0], d[1]);
                }
            }
        }
    }
    /// Legt die Zeitleiste mit dem jetzigen Zustand als erstem Bild an.
    pub fn start_timeline(&mut self) {
        if self.timeline.is_none() {
            self.timeline = Some(Timeline { frames: vec![Frame { poses: self.poses(), ms: 100 }], cur: 0, loops: 0 });
        }
    }
    pub fn animated(&self) -> bool {
        self.timeline.as_ref().is_some_and(|t| t.frames.len() > 1)
    }
    pub fn show_frame(&mut self, i: usize) -> bool {
        let Some(f) = self.timeline.as_ref().and_then(|t| t.frames.get(i)).cloned() else { return false };
        self.pose(&f);
        if let Some(t) = &mut self.timeline {
            t.cur = i;
        }
        true
    }
    /// Fügt eine Kopie des aktuellen Bildes dahinter ein.
    pub fn new_frame(&mut self) {
        self.start_timeline();
        if let Some(t) = &mut self.timeline {
            let f = t.frames[t.cur].clone();
            t.cur += 1;
            t.frames.insert(t.cur, f);
        }
    }
    pub fn drop_frames(&mut self, which: &[usize]) -> bool {
        let Some(t) = &mut self.timeline else { return false };
        if which.is_empty() || which.len() >= t.frames.len() {
            return false;
        }
        let mut i = 0;
        t.frames.retain(|_| {
            i += 1;
            !which.contains(&(i - 1))
        });
        let c = t.cur.min(t.frames.len() - 1);
        self.show_frame(c)
    }
    pub fn move_frame(&mut self, from: usize, to: usize) -> bool {
        let Some(t) = self.timeline.as_mut().filter(|t| from < t.frames.len() && to < t.frames.len() && from != to) else { return false };
        let f = t.frames.remove(from);
        t.frames.insert(to, f);
        t.cur = to;
        true
    }
    /// Macht aus jeder obersten Ebene ein Bild, die unterste zuerst.
    pub fn frames_from_layers(&mut self) -> bool {
        if self.layers.len() < 2 {
            return false;
        }
        let ms = self.timeline.as_ref().and_then(|t| t.frames.first()).map_or(100, |f| f.ms);
        let (loops, base) = (self.timeline.as_ref().map_or(0, |t| t.loops), self.poses());
        let ids: Vec<_> = self.layers.iter().map(|l| l.id).collect();
        let frames = ids
            .iter()
            .map(|id| {
                let mut poses = base.clone();
                poses.iter_mut().filter(|p| ids.contains(&p.look.id)).for_each(|p| p.look.visible = p.look.id == *id);
                Frame { poses, ms }
            })
            .collect();
        self.timeline = Some(Timeline { frames, cur: 0, loops });
        self.show_frame(0)
    }
    pub fn reverse_frames(&mut self) -> bool {
        let Some(t) = self.timeline.as_mut().filter(|t| t.frames.len() > 1) else { return false };
        t.frames.reverse();
        t.cur = t.frames.len() - 1 - t.cur;
        true
    }
    /// Fügt zwischen Bild `i` und dem folgenden `n` Übergänge ein. Nach dem letzten geht es zum ersten.
    pub fn tween(&mut self, i: usize, n: usize) -> bool {
        let Some(t) = self.timeline.as_mut().filter(|t| t.frames.len() > 1 && i < t.frames.len() && (1..=200).contains(&n)) else { return false };
        let (a, b) = (t.frames[i].clone(), t.frames[(i + 1) % t.frames.len()].clone());
        let mid = |k: f32| {
            let poses = a
                .poses
                .iter()
                .map(|p| {
                    let Some(q) = b.poses.iter().find(|q| q.look.id == p.look.id) else { return p.clone() };
                    let mut o = p.clone();
                    let mix = |x: f32, y: f32| x + (y - x) * k;
                    // Ausgeblendetes blendet weich ein und aus.
                    let seen = |s: &LayerState| if s.visible { s.opacity } else { 0.0 };
                    o.look.visible = p.look.visible || q.look.visible;
                    o.look.opacity = mix(seen(&p.look), seen(&q.look));
                    o.look.fill = mix(p.look.fill, q.look.fill);
                    o.at = [0, 1].map(|i| mix(p.at[i], q.at[i]));
                    o
                })
                .collect();
            Frame { poses, ms: a.ms }
        };
        let new: Vec<Frame> = (1..=n).map(|k| mid(k as f32 / (n + 1) as f32)).collect();
        t.frames.splice(i + 1..i + 1, new);
        true
    }
    /// Nach jeder Änderung: Das aktuelle Bild übernimmt den neuen Zustand, die übrigen nur, was alle betrifft.
    pub fn sync_timeline(&mut self, old: &Document) {
        let Some(mut t) = self.timeline.take() else { return };
        let same = old.timeline.as_ref().is_some_and(|o| o.cur == t.cur && o.frames.len() == t.frames.len());
        let now = self.poses();
        if same {
            for l in self.all_layers() {
                // Wächst der Puffer beim Malen, verschiebt sich die Ecke; das gilt für alle Bilder.
                let Some(o) = old.layer(l.id).filter(|o| l.is_raster() && o.is_raster() && !Arc::ptr_eq(&o.pixels, &l.pixels)) else { continue };
                let d = [l.x - o.x, l.y - o.y].map(|v| v as f32);
                if d != [0.0; 2] {
                    t.frames.iter_mut().flat_map(|f| &mut f.poses).filter(|p| p.look.id == l.id).for_each(|p| p.at = [p.at[0] + d[0], p.at[1] + d[1]]);
                }
            }
        }
        // Neue Ebenen erscheinen in allen Bildern, gelöschte verschwinden überall.
        for f in &mut t.frames {
            f.poses.retain(|p| now.iter().any(|n| n.look.id == p.look.id));
            for n in &now {
                if !f.poses.iter().any(|p| p.look.id == n.look.id) {
                    f.poses.push(n.clone());
                }
            }
        }
        if let Some(f) = t.frames.get_mut(t.cur) {
            f.poses = now;
        }
        self.timeline = Some(t);
    }
    /// Alle Bilder fertig berechnet, in sRGB mit 8 Bit.
    pub fn render_frames(&self, comp: &Compositor) -> Vec<(PixelBuf, u32)> {
        let Some(t) = &self.timeline else { return vec![(self.plain(comp), 100)] };
        let mut d = self.clone();
        (0..t.frames.len())
            .map(|i| {
                d.show_frame(i);
                (d.plain(comp), t.frames[i].ms)
            })
            .collect()
    }
}

// ---- Dateien ----

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// GIF: Farben je Bild.
    pub colors: usize,
    pub dither: Dither,
    pub transparency: bool,
    pub matte: [u8; 4],
    pub loops: u32,
}
impl Default for Options {
    fn default() -> Self {
        Self { colors: 256, dither: Dither::Diffusion, transparency: true, matte: [255; 4], loops: 0 }
    }
}
pub fn animates(f: Format) -> bool {
    matches!(f, Format::Gif | Format::Png | Format::WebP)
}

/// Kleinstes Rechteck, in dem sich zwei Bilder unterscheiden.
fn changed(a: &PixelBuf, b: &PixelBuf) -> IRect {
    let w = a.w as usize * 4;
    let diff: Vec<Option<(i32, i32)>> = a
        .data
        .par_chunks(w)
        .zip(b.data.par_chunks(w))
        .map(|(p, q)| {
            let x0 = p.chunks_exact(4).zip(q.chunks_exact(4)).position(|(a, b)| a != b)?;
            let x1 = p.chunks_exact(4).zip(q.chunks_exact(4)).rposition(|(a, b)| a != b)?;
            Some((x0 as i32, x1 as i32 + 1))
        })
        .collect();
    let ys = (diff.iter().position(Option::is_some), diff.iter().rposition(Option::is_some));
    let (Some(y0), Some(y1)) = ys else { return IRect::new(0, 0, 1, 1) };
    let x = diff.iter().flatten().fold((i32::MAX, 0), |a, b| (a.0.min(b.0), a.1.max(b.1)));
    IRect::new(x.0, y0 as i32, x.1, y1 as i32 + 1)
}

pub fn encode(frames: &[(PixelBuf, u32)], f: Format, o: &Options) -> Result<Vec<u8>> {
    let first = &frames.first().ok_or(Error::Damaged("Bilddaten"))?.0;
    let (w, h) = (first.w, first.h);
    let frames: Vec<(PixelBuf, u32)> = frames
        .par_iter()
        .map(|(p, ms)| {
            let mut p = p.clone();
            p.set_depth(8);
            if !o.transparency {
                crate::ops::on_matte(&mut p, [o.matte[0], o.matte[1], o.matte[2], 255].into());
            }
            // Unsichtbare Farben sollen keine Unterschiede vortäuschen.
            p.data.par_chunks_mut(4).for_each(|c| if c[3] == 0 { c.fill(0) });
            (p, *ms)
        })
        .collect();
    let areas: Vec<IRect> = (0..frames.len()).map(|i| if i == 0 { first.rect() } else { changed(&frames[i - 1].0, &frames[i].0) }).collect();
    match f {
        Format::Gif => gif_file(&frames, &areas, w, h, o),
        Format::Png => png_file(&frames, &areas, w, h, o),
        Format::WebP => webp_file(&frames, &areas, w, h, o),
        f => Err(Error::Unsupported(f.name().into())),
    }
}

fn gif_file(frames: &[(PixelBuf, u32)], areas: &[IRect], w: u32, h: u32, o: &Options) -> Result<Vec<u8>> {
    let side = |v: u32| u16::try_from(v).map_err(|_| Error::TooLarge);
    let bad = |_| Error::Damaged("GIF");
    // Verschwindet irgendwo etwas ins Durchsichtige, muss jedes Bild ganz neu gezeichnet werden.
    let hard = |p: &PixelBuf| -> Vec<bool> { p.data.chunks_exact(4).map(|c| c[3] >= 128).collect() };
    let clears = frames.windows(2).any(|f| hard(&f[0].0).iter().zip(hard(&f[1].0)).any(|(a, b)| *a && !b));
    let colors = o.colors.clamp(2, 255);
    let made: Vec<gif::Frame> = (0..frames.len())
        .into_par_iter()
        .map(|i| {
            let (p, ms) = &frames[i];
            let r = if clears { p.rect() } else { areas[i] };
            let mut q = p.crop(r);
            let table = Table::make(Source::Adaptive, colors, &q, &[]);
            q = table.dither(&q, o.dither, 1.0);
            let clear = table.colors.len() as u8;
            let idx = table.index(&q, clear);
            let mut pal: Vec<u8> = table.colors.iter().flatten().copied().collect();
            pal.extend([0; 3]);
            let mut f = gif::Frame {
                delay: ((*ms + 5) / 10).clamp(1, 65535) as u16,
                dispose: if clears { gif::DisposalMethod::Background } else { gif::DisposalMethod::Keep },
                transparent: Some(clear),
                left: r.x0 as u16,
                top: r.y0 as u16,
                width: r.w() as u16,
                height: r.h() as u16,
                palette: Some(pal),
                buffer: idx.into(),
                ..Default::default()
            };
            f.make_lzw_pre_encoded();
            f
        })
        .collect();
    let mut e = gif::Encoder::new(Vec::new(), side(w)?, side(h)?, &[]).map_err(bad)?;
    if frames.len() > 1 && o.loops != 1 {
        // Das Feld zählt Wiederholungen nach dem ersten Durchlauf.
        e.set_repeat(if o.loops == 0 { gif::Repeat::Infinite } else { gif::Repeat::Finite((o.loops - 1).min(65535) as u16) }).map_err(bad)?;
    }
    for f in &made {
        e.write_lzw_pre_encoded_frame(f).map_err(bad)?;
    }
    e.into_inner().map_err(bad)
}

fn png_file(frames: &[(PixelBuf, u32)], areas: &[IRect], w: u32, h: u32, o: &Options) -> Result<Vec<u8>> {
    let bad = |_| Error::Damaged("PNG");
    let mut out = Vec::new();
    let mut e = png::Encoder::new(&mut out, w, h);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.set_animated(frames.len() as u32, o.loops).map_err(bad)?;
    e.set_blend_op(png::BlendOp::Source).map_err(bad)?;
    let mut wr = e.write_header().map_err(bad)?;
    for ((p, ms), r) in frames.iter().zip(areas) {
        wr.reset_frame_position().map_err(bad)?;
        wr.set_frame_dimension(r.w() as u32, r.h() as u32).map_err(bad)?;
        wr.set_frame_position(r.x0 as u32, r.y0 as u32).map_err(bad)?;
        wr.set_frame_delay((*ms).min(65535) as u16, 1000).map_err(bad)?;
        wr.write_image_data(&p.crop(*r).data).map_err(bad)?;
    }
    wr.finish().map_err(bad)?;
    Ok(out)
}

fn webp_file(frames: &[(PixelBuf, u32)], areas: &[IRect], w: u32, h: u32, o: &Options) -> Result<Vec<u8>> {
    let u24 = |v: u32| [v as u8, (v >> 8) as u8, (v >> 16) as u8];
    let parts: Vec<Vec<u8>> = frames
        .par_iter()
        .zip(areas)
        .map(|((p, ms), r)| {
            // Die Lage zählt in Zweierschritten.
            let r = IRect::new(r.x0 & !1, r.y0 & !1, r.x1, r.y1);
            let q = p.crop(r);
            let mut one = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut one).encode(&q.data, q.w, q.h, image::ExtendedColorType::Rgba8).map_err(|_| Error::Damaged("WebP"))?;
            let mut b = Vec::with_capacity(one.len() + 16);
            for v in [r.x0 as u32 / 2, r.y0 as u32 / 2, q.w - 1, q.h - 1, (*ms).min(0xff_ffff)] {
                b.extend(u24(v));
            }
            // Ersetzt den Bereich, statt darüberzublenden.
            b.push(2);
            for (id, d) in riff(&one).filter(|c| matches!(&c.0, b"VP8L" | b"VP8 " | b"ALPH")) {
                chunk(&mut b, id, d);
            }
            Ok(b)
        })
        .collect::<Result<_>>()?;
    let mut body = b"WEBP".to_vec();
    let mut head = vec![0x12, 0, 0, 0];
    head.extend(u24(w - 1));
    head.extend(u24(h - 1));
    chunk(&mut body, *b"VP8X", &head);
    let mut anim = vec![0; 4];
    anim.extend((o.loops.min(65535) as u16).to_le_bytes());
    chunk(&mut body, *b"ANIM", &anim);
    parts.iter().for_each(|p| chunk(&mut body, *b"ANMF", p));
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    Ok(out)
}
pub(crate) fn chunk(out: &mut Vec<u8>, id: [u8; 4], d: &[u8]) {
    out.extend(id);
    out.extend((d.len() as u32).to_le_bytes());
    out.extend(d);
    if d.len() % 2 == 1 {
        out.push(0);
    }
}
/// Blöcke einer WebP-Datei.
pub(crate) fn riff(d: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 12;
    std::iter::from_fn(move || {
        let id: [u8; 4] = d.get(at..at + 4)?.try_into().ok()?;
        let n = u32::from_le_bytes(d.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let b = d.get(at + 8..(at + 8).checked_add(n)?)?;
        at += 8 + n + n % 2;
        Some((id, b))
    })
}

/// So viel Speicher dürfen die Bilder einer Animation belegen.
const ROOM: usize = 3 << 30;

/// Liest eine Animation als Ebenen mit Zeitleiste. `None`, wenn die Datei nur ein Bild enthält.
pub fn decode(data: &[u8]) -> Option<Document> {
    let c = || std::io::BufReader::new(Cursor::new(data));
    let loops = |l: image::metadata::LoopCount| match l {
        image::metadata::LoopCount::Infinite => 0,
        image::metadata::LoopCount::Finite(n) => n.get(),
    };
    let (frames, loops) = match image::guess_format(data).ok()? {
        image::ImageFormat::Gif => {
            let d = image::codecs::gif::GifDecoder::new(c()).ok()?;
            let l = gif_loops(data);
            (d.into_frames(), l)
        }
        image::ImageFormat::Png => {
            let d = image::codecs::png::PngDecoder::new(c()).ok()?;
            if !d.is_apng().ok()? {
                return None;
            }
            let d = d.apng().ok()?;
            let l = loops(d.loop_count());
            (d.into_frames(), l)
        }
        image::ImageFormat::WebP => {
            let d = image::codecs::webp::WebPDecoder::new(c()).ok()?;
            if !d.has_animation() {
                return None;
            }
            let l = loops(d.loop_count());
            (d.into_frames(), l)
        }
        _ => return None,
    };
    let (mut layers, mut ms, mut size, mut used) = (vec![], vec![], None, 0usize);
    let mut last: Option<(Arc<PixelBuf>, i32, i32)> = None;
    for f in frames {
        // Bei einem beschädigten Ende bleibt, was bis dahin lesbar war.
        let Ok(f) = f else { break };
        let (n, d) = f.delay().numer_denom_ms();
        let b = f.into_buffer();
        let (w, h) = b.dimensions();
        if !crate::document::size_ok(w, h) {
            return None;
        }
        size.get_or_insert((w, h));
        let p = PixelBuf::from_raw(w, h, b.into_raw())?;
        let r = p.content_bounds();
        let q = if r.is_empty() { PixelBuf::new(0, 0) } else { p.crop(r) };
        let (q, x, y) = match &last {
            // Gleiche Bilder teilen sich den Speicher.
            Some((o, x, y)) if (*x, *y) == (r.x0, r.y0) && o.w == q.w && o.data == q.data => (o.clone(), *x, *y),
            _ => {
                used += q.data.len();
                (Arc::new(q), r.x0, r.y0)
            }
        };
        if used > ROOM {
            break;
        }
        last = Some((q.clone(), x, y));
        let mut l = Layer::raster(format!("Bild {}", layers.len() + 1), PixelBuf::new(0, 0), x, y);
        l.pixels = q;
        layers.push(l);
        // Wie in Browsern: Kaum eine Datei meint wirklich 0 oder 10 Millisekunden.
        let v = n / d.max(1);
        ms.push(if v <= 10 { 100 } else { v });
    }
    let (w, h) = size?;
    if layers.len() < 2 {
        return None;
    }
    let mut doc = Document::from_layers(w, h, 72.0, layers);
    doc.frames_from_layers();
    if let Some(t) = &mut doc.timeline {
        t.loops = loops;
        t.frames.iter_mut().zip(ms).for_each(|(f, m)| f.ms = m);
    }
    let id = doc.layers[0].id;
    doc.select_layer(id);
    Some(doc)
}
/// Durchläufe einer GIF-Datei: Ohne Angabe läuft sie einmal.
fn gif_loops(d: &[u8]) -> u32 {
    let key = b"NETSCAPE2.0\x03\x01";
    d.windows(key.len()).position(|w| w == key).and_then(|i| d.get(i + key.len()..i + key.len() + 2)).map_or(1, |b| match u16::from_le_bytes([b[0], b[1]]) {
        0 => 0,
        n => n as u32 + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> Document {
        let dot = |c| PixelBuf::filled(10, 10, c);
        let mut d = Document::from_layers(60, 40, 72.0, vec![Layer::raster("Grund", PixelBuf::filled(60, 40, [250, 250, 250, 255]), 0, 0), Layer::raster("Ball", dot([200, 0, 0, 255]), 0, 5)]);
        d.start_timeline();
        d.new_frame();
        let old = d.clone();
        d.active_mut().unwrap().translate(40, 20);
        d.sync_timeline(&old);
        d
    }
    #[test]
    fn frames_keep_their_own_positions() {
        let mut d = doc();
        assert!(d.tween(0, 3));
        assert_eq!(d.timeline.as_ref().unwrap().frames.len(), 5);
        d.show_frame(0);
        assert_eq!(d.layers[1].x, 0);
        d.show_frame(2);
        assert_eq!((d.layers[1].x, d.layers[1].y), (20, 15));
        // Malen vergrößert den Puffer nach links: In allen Bildern bleibt der Ball an seinem Platz.
        let old = d.clone();
        d.layers[1].ensure_covers(IRect::new(15, 15, 30, 25));
        d.sync_timeline(&old);
        d.show_frame(4);
        assert_eq!(d.layers[1].x, 35);
        assert_eq!(d.layers[1].pixels.get(5, 0), [200, 0, 0, 255]);
        // Eine neue Ebene ist überall zu sehen.
        let old = d.clone();
        d.insert_above_active(Layer::raster("Neu", PixelBuf::filled(2, 2, [0, 0, 0, 255]), 0, 0));
        d.sync_timeline(&old);
        assert!(d.timeline.as_ref().unwrap().frames.iter().all(|f| f.poses.len() == 3));
        assert!(d.drop_frames(&[0, 1]) && d.reverse_frames());
    }
    #[test]
    fn animations_survive_a_round_trip() {
        let mut d = doc();
        d.tween(0, 2);
        d.timeline.as_mut().unwrap().frames[1].ms = 250;
        let c = Compositor::default();
        let f = d.render_frames(&c);
        for kind in [Format::Gif, Format::Png, Format::WebP] {
            for loops in [0, 1, 3] {
                let v = encode(&f, kind, &Options { loops, ..Default::default() }).unwrap();
                let o = decode(&v).unwrap_or_else(|| panic!("{kind:?}"));
                let t = o.timeline.clone().unwrap();
                assert_eq!((t.frames.len(), t.frames[1].ms, t.loops), (4, 250, loops), "{kind:?}");
                let g = o.render_frames(&c);
                for (a, b) in f.iter().zip(&g) {
                    assert_eq!(a.0.data, b.0.data, "{kind:?}");
                }
            }
        }
    }
    #[test]
    fn transparent_animations_stay_transparent() {
        let mut d = doc();
        d.layers.remove(0);
        let c = Compositor::default();
        let f = d.render_frames(&c);
        for kind in [Format::Gif, Format::Png, Format::WebP] {
            let g = decode(&encode(&f, kind, &Options::default()).unwrap()).unwrap().render_frames(&c);
            assert_eq!(g[1].0.get(2, 7)[3], 0, "{kind:?}");
            assert_eq!(g[1].0.get(42, 27), [200, 0, 0, 255], "{kind:?}");
        }
    }
}
