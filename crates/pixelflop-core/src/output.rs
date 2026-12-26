//! Ausgabevorgaben: Größe, Schärfe, Wasserzeichen und Angaben für Web und Druck.

use crate::buffer::{PixelBuf, Rgba};
use crate::color::ColorSetup;
use crate::document::{Layer, LayerKind};
use crate::io::{Result, flat};
use crate::meta::FileInfo;
use crate::text::TextSpec;
use crate::transform::{Resample, resample, warp_quad};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Size {
    #[default]
    Keep,
    /// Längere Seite in Pixeln
    Long(u32),
    /// Passt in diesen Kasten, in Pixeln
    Box([u32; 2]),
    /// Passt auf dieses Papier: Millimeter und Pixel je Zoll. Das Blatt darf auch quer liegen.
    Paper { mm: [f32; 2], dpi: f32 },
}
/// Welche Angaben mitgehen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
    All,
    /// Alles außer dem Aufnahmeort
    #[default]
    NoPlace,
    /// Nur Urheber und Rechte
    Rights,
    Nothing,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watermark {
    pub text: String,
    pub family: String,
    pub bold: bool,
    pub color: Rgba,
    /// Bild statt Text
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<PathBuf>,
    /// Breite in Prozent der Bildbreite
    pub size: f32,
    /// Deckkraft in Prozent
    pub opacity: f32,
    /// Lage: 0 links oder oben, 1 Mitte, 2 rechts oder unten
    pub at: [u8; 2],
    /// Abstand zum Rand in Prozent der kürzeren Seite
    pub margin: f32,
    pub angle: f32,
    /// Über das ganze Bild wiederholen
    pub tile: bool,
    /// Weicher Schatten, damit es auf jedem Grund lesbar ist
    pub shadow: bool,
}
impl Default for Watermark {
    fn default() -> Self {
        Self { text: "© ".into(), family: String::new(), bold: false, color: [255; 4], image: None, size: 22.0, opacity: 70.0, at: [2, 2], margin: 3.0, angle: 0.0, tile: false, shadow: true }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    pub name: String,
    pub format: flat::Format,
    pub quality: u8,
    /// Höchste Dateigröße in KB, nur für JPEG
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    pub size: Size,
    pub grow: bool,
    /// Nachschärfen für die Ausgabe: 0 aus, 1 leicht, 2 mittel, 3 stark
    pub sharpen: u8,
    pub srgb: bool,
    pub keep: Keep,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Watermark>,
}
impl Default for Preset {
    fn default() -> Self {
        Self { name: String::new(), format: flat::Format::Jpeg, quality: 85, limit: None, size: Size::Long(2048), grow: false, sharpen: 1, srgb: true, keep: Keep::NoPlace, mark: None }
    }
}
impl Preset {
    /// Mitgelieferte Vorgaben. Die Namen gibt es deutsch und englisch.
    pub fn builtin(de: bool) -> Vec<Preset> {
        let n = |a: &str, b: &str| if de { a.to_string() } else { b.to_string() };
        let p = Preset::default();
        let paper = |mm, name| Preset { name, quality: 96, size: Size::Paper { mm, dpi: 300.0 }, sharpen: 2, ..Preset::default() };
        vec![
            Preset { name: n("Web, 2048 Pixel", "Web, 2048 pixels"), ..p.clone() },
            Preset { name: n("Web klein, höchstens 500 KB", "Web small, up to 500 KB"), limit: Some(500), size: Size::Long(1600), ..p.clone() },
            Preset { name: n("E-Mail, 1200 Pixel", "Email, 1200 pixels"), quality: 80, size: Size::Long(1200), ..p.clone() },
            paper([100.0, 150.0], n("Fotodruck 10 × 15 cm", "Photo print 10 × 15 cm")),
            paper([130.0, 180.0], n("Fotodruck 13 × 18 cm", "Photo print 13 × 18 cm")),
            paper([210.0, 297.0], n("Druck A4", "Print A4")),
            Preset { name: n("Volle Größe, TIFF 16 Bit", "Full size, 16-bit TIFF"), format: flat::Format::Tiff, size: Size::Keep, sharpen: 0, srgb: false, keep: Keep::All, ..p },
        ]
    }
    /// Größe des Ergebnisses und seine Auflösung.
    pub fn target(&self, w: u32, h: u32, dpi: f32) -> (u32, u32, f32) {
        let ([bw, bh], dpi) = match self.size {
            Size::Keep => return (w, h, dpi),
            Size::Long(n) => ([n as f32; 2], dpi),
            Size::Box(b) => (b.map(|v| v as f32), dpi),
            Size::Paper { mm, dpi } => {
                let b = mm.map(|v| v * dpi / 25.4);
                (if (w > h) == (b[0] > b[1]) { b } else { [b[1], b[0]] }, dpi)
            }
        };
        let k = (bw / w.max(1) as f32).min(bh / h.max(1) as f32);
        let k = if self.grow { k } else { k.min(1.0) };
        (((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1), dpi)
    }
    pub fn info(&self, i: &FileInfo) -> FileInfo {
        match self.keep {
            Keep::All => i.clone(),
            Keep::NoPlace => {
                let mut i = i.clone();
                if let Some(s) = &mut i.shot {
                    s.place = None;
                }
                i
            }
            Keep::Rights => FileInfo { author: i.author.clone(), copyright: i.copyright.clone(), url: i.url.clone(), ..Default::default() },
            Keep::Nothing => FileInfo::default(),
        }
    }
    /// Fertige Pixel. `logo` ist das Bild des Wasserzeichens, falls es eines hat.
    pub fn render(&self, p: &PixelBuf, setup: &ColorSetup, logo: Option<&PixelBuf>) -> PixelBuf {
        let (w, h, _) = self.target(p.w, p.h, 72.0);
        let mut o = if (w, h) == (p.w, p.h) { p.clone() } else { resample(p, w, h, Resample::Lanczos) };
        if self.sharpen > 0 && o.k.is_none() {
            // Druck verträgt einen breiteren Radius als der Bildschirm.
            let r = if matches!(self.size, Size::Paper { .. }) { 1.2 } else { 0.7 };
            crisp(&mut o, self.sharpen as f32 * 0.3, r);
        }
        if let Some(m) = &self.mark {
            m.stamp(&mut o, setup, logo);
        }
        o
    }
    /// Rechnet und verpackt ein Bild.
    pub fn encode(&self, p: &PixelBuf, setup: &ColorSetup, dpi: f32, info: &FileInfo, logo: Option<&PixelBuf>) -> Result<Vec<u8>> {
        let q = self.render(p, setup, logo);
        let o = flat::ExportOptions { format: self.format, quality: self.quality.clamp(1, 100), dpi: self.target(p.w, p.h, dpi).2, depth: 16, srgb: self.srgb, info: self.info(info), ..Default::default() };
        let mut b = flat::encode(&q, setup, &o)?;
        let Some(most) = self.limit.filter(|_| self.format == flat::Format::Jpeg).map(|k| k as usize * 1000) else { return Ok(b) };
        if b.len() <= most {
            return Ok(b);
        }
        // Größte Güte suchen, die noch passt.
        let (mut lo, mut hi) = (1u8, o.quality);
        let mut fits = None;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let c = flat::encode(&q, setup, &flat::ExportOptions { quality: mid, ..o.clone() })?;
            if c.len() <= most {
                (fits, lo) = (Some(c), mid + 1);
            } else {
                (b, hi) = (c, mid);
            }
        }
        Ok(fits.unwrap_or(b))
    }
}

/// Unscharf maskieren nur in der Helligkeit, ohne Säume an harten Kanten.
fn crisp(p: &mut PixelBuf, amount: f32, radius: f32) {
    let (w, h) = (p.w as usize, p.h as usize);
    let l: Vec<f32> = (0..w * h).into_par_iter().map(|i| crate::buffer::lumaf(p.at(i * 4))).collect();
    let mut b = l.clone();
    crate::filters::box_blur_planes(&mut b, w, h, 1, radius);
    let peak = p.peak();
    let src = p.clone();
    p.rows(|y, r| {
        for x in 0..r.len() {
            let i = y * w + x;
            let c = src.at(i * 4);
            let d = ((l[i] - b[i]) * amount * 2.0).clamp(-24.0, 24.0);
            r.put(x, [(c[0] + d).clamp(0.0, peak), (c[1] + d).clamp(0.0, peak), (c[2] + d).clamp(0.0, peak), c[3]]);
        }
    });
}

impl Watermark {
    /// Das Zeichen allein, so breit wie verlangt und schon gedreht.
    fn draw(&self, w: u32, h: u32, logo: Option<&PixelBuf>) -> Option<PixelBuf> {
        let want = (w as f32 * self.size.clamp(1.0, 100.0) / 100.0).max(4.0);
        let b = match (&self.image, logo) {
            (Some(_), Some(l)) => {
                let k = (want / l.w.max(1) as f32).min(h as f32 / l.h.max(1) as f32);
                resample(l, ((l.w as f32 * k).round() as u32).max(1), ((l.h as f32 * k).round() as u32).max(1), Resample::Lanczos)
            }
            (Some(_), None) => return None,
            _ => {
                if self.text.trim().is_empty() {
                    return None;
                }
                let mut size = 100.0;
                // Erst messen, dann in der passenden Größe setzen.
                for _ in 0..2 {
                    let b = self.set(size);
                    let r = b.content_bounds();
                    if r.is_empty() {
                        return None;
                    }
                    size *= (want / r.w() as f32).min(h as f32 / r.h() as f32);
                }
                let b = self.set(size.clamp(2.0, 4000.0));
                let r = b.content_bounds();
                if r.is_empty() {
                    return None;
                }
                b.crop(r)
            }
        };
        if self.angle == 0.0 {
            return Some(b);
        }
        let (s, c) = self.angle.to_radians().sin_cos();
        let (bw, bh) = (b.w as f32, b.h as f32);
        let q = [[0.0, 0.0], [bw, 0.0], [bw, bh], [0.0, bh]].map(|[x, y]| [x * c - y * s, x * s + y * c]);
        Some(warp_quad(&b, &q).0)
    }
    fn set(&self, size: f32) -> PixelBuf {
        let s = TextSpec { text: self.text.clone(), family: self.family.clone(), size, bold: self.bold, color: self.color, ..Default::default() };
        let mut l = Layer::new("", LayerKind::Text(s));
        l.rerender();
        std::sync::Arc::unwrap_or_clone(l.pixels)
    }
    pub fn stamp(&self, p: &mut PixelBuf, setup: &ColorSetup, logo: Option<&PixelBuf>) {
        let Some(m) = self.draw(p.w, p.h, logo) else { return };
        let (w, h, mw, mh) = (p.w as i32, p.h as i32, m.w as i32, m.h as i32);
        let edge = (w.min(h) as f32 * self.margin.clamp(0.0, 45.0) / 100.0).round() as i32;
        let mut spots = vec![];
        if self.tile {
            let (dx, dy) = (mw + mw / 2 + edge, mh * 2 + edge);
            for (row, y) in (-(mh / 2)..h).step_by(dy.max(1) as usize).enumerate() {
                let off = if row % 2 == 1 { dx / 2 } else { 0 };
                spots.extend((off - dx..w).step_by(dx.max(1) as usize).map(|x| [x, y]));
            }
        } else {
            let put = |a: u8, full: i32, own: i32| match a {
                0 => edge,
                1 => (full - own) / 2,
                _ => full - own - edge,
            };
            spots.push([put(self.at[0], w, mw), put(self.at[1], h, mh)]);
        }
        let o = self.opacity.clamp(0.0, 100.0) / 100.0;
        let ink = setup.import(&m);
        if self.shadow {
            let r = (mh as f32 * 0.06).clamp(1.0, 40.0);
            let pad = (r * 3.0).ceil() as i32;
            let a = crate::buffer::Mask::from_alpha(&m);
            let a = a.crop(crate::buffer::IRect::new(-pad, -pad, mw + pad, mh + pad), 0).blur(r);
            let mut s = a.to_pixels();
            for c in s.data.chunks_exact_mut(4) {
                c.copy_from_slice(&[0, 0, 0, c[0]]);
            }
            let s = setup.import(&s);
            spots.iter().for_each(|q| over(p, &s, [q[0] - pad, q[1] - pad + (r * 0.6) as i32], o * 0.6));
        }
        spots.iter().for_each(|q| over(p, &ink, *q, o));
    }
}
/// Legt `m` auf `p`, ohne dessen Deckkraft zu verringern.
fn over(p: &mut PixelBuf, m: &PixelBuf, at: [i32; 2], opacity: f32) {
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let (tx, ty) = (x + at[0], y + at[1]);
            let c = m.px(x, y);
            let a = c[3] / 255.0 * opacity;
            if a <= 0.0 || tx < 0 || ty < 0 || tx >= p.w as i32 || ty >= p.h as i32 {
                continue;
            }
            let u = p.px(tx, ty);
            let ua = u[3] / 255.0;
            let oa = a + ua * (1.0 - a);
            let mix = |i: usize| (c[i] * a + u[i] * ua * (1.0 - a)) / oa;
            p.put(tx, ty, [mix(0), mix(1), mix(2), oa * 255.0]);
            if let Some(k) = p.k.as_mut().filter(|_| m.k.is_some()) {
                let v = (m.black(x, y) * a + k.px(tx, ty)[0] * ua * (1.0 - a)) / oa;
                k.put(tx, ty, [v, v, v, oa * 255.0]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::Shot;

    fn gray(w: u32, h: u32) -> PixelBuf {
        PixelBuf::filled(w, h, [120, 120, 120, 255])
    }
    #[test]
    fn sizes_follow_the_target() {
        let p = |size, grow| Preset { size, grow, ..Default::default() };
        assert_eq!(p(Size::Long(1000), false).target(4000, 3000, 72.0), (1000, 750, 72.0));
        assert_eq!(p(Size::Long(1000), false).target(400, 300, 72.0).0, 400);
        assert_eq!(p(Size::Long(1000), true).target(400, 300, 72.0).0, 1000);
        // Hochformat dreht das Papier mit.
        let q = p(Size::Paper { mm: [150.0, 100.0], dpi: 254.0 }, false);
        assert_eq!((q.target(6000, 4000, 72.0), q.target(4000, 6000, 72.0)), ((1500, 1000, 254.0), (1000, 1500, 254.0)));
    }
    #[test]
    fn a_text_mark_lands_in_its_corner() {
        let m = Watermark { text: "PIXEL".into(), size: 25.0, margin: 5.0, opacity: 100.0, shadow: false, ..Default::default() };
        let o = Preset { size: Size::Keep, sharpen: 0, mark: Some(m.clone()), ..Default::default() }.render(&gray(400, 200), &Default::default(), None);
        let hit = |b: &PixelBuf| {
            let v: Vec<(i32, i32)> = (0..b.h as i32).flat_map(|y| (0..b.w as i32).map(move |x| (x, y))).filter(|(x, y)| b.get(*x, *y)[0] > 200).collect();
            [v.iter().map(|p| p.0).min(), v.iter().map(|p| p.0).max(), v.iter().map(|p| p.1).min(), v.iter().map(|p| p.1).max()].map(Option::unwrap)
        };
        let [x0, x1, _, y1] = hit(&o);
        assert!((x1 - x0 - 100).abs() <= 4 && (x1 - 390).abs() <= 3 && (y1 - 190).abs() <= 3, "{x0} {x1} {y1}");
        let t = Preset { size: Size::Keep, sharpen: 0, mark: Some(Watermark { tile: true, angle: -30.0, ..m }), ..Default::default() }.render(&gray(400, 200), &Default::default(), None);
        let [x0, x1, y0, y1] = hit(&t);
        assert!(x0 < 60 && x1 > 340 && y0 < 40 && y1 > 160);
    }
    #[test]
    fn a_picture_mark_keeps_its_shape_and_opacity() {
        let logo = PixelBuf::filled(50, 25, [255, 0, 0, 255]);
        let m = Watermark { image: Some("x".into()), size: 50.0, opacity: 50.0, at: [0, 0], margin: 0.0, shadow: false, ..Default::default() };
        let mut p = gray(200, 200);
        m.stamp(&mut p, &Default::default(), Some(&logo));
        assert_eq!((p.get(99, 49)[0], p.get(99, 49)[1], p.get(101, 20)[0], p.get(20, 51)[0]), (188, 60, 120, 120));
    }
    #[test]
    fn a_size_limit_is_kept_and_the_place_is_left_out() {
        let mut p = PixelBuf::new(600, 600);
        for (i, c) in p.data.chunks_exact_mut(4).enumerate() {
            let v = ((i * 2654435761) >> 7) as u8;
            c.copy_from_slice(&[v, v ^ 90, v / 2, 255]);
        }
        let i = FileInfo { author: "A".into(), shot: Some(Box::new(Shot { place: Some([1.0, 2.0]), iso: 200, ..Default::default() })), ..Default::default() };
        let b = Preset { limit: Some(90), size: Size::Keep, ..Default::default() }.encode(&p, &Default::default(), 72.0, &i, None).unwrap();
        assert!(b.len() <= 90_000 && b.len() > 40_000, "{}", b.len());
        let r = crate::meta::read(&b);
        assert!(r.author == "A" && r.shot.as_ref().unwrap().iso == 200 && r.shot.unwrap().place.is_none());
    }
    #[test]
    fn presets_survive_a_file() {
        for p in Preset::builtin(true) {
            assert_eq!(serde_json::from_str::<Preset>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
        }
    }
}
