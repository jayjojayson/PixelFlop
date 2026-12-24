//! Bild- und Kanalberechnungen: verrechnet Ebenen und Kanäle miteinander.

use crate::adjust::lerp_px;
use crate::blend::{BlendMode, blend};
use crate::buffer::{Mask, PixelBuf, lumaf};
use crate::compose::Compositor;
use crate::document::{Document, LayerId};
use serde::{Deserialize, Serialize};

/// Woher ein Bild oder Kanal kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum From {
    /// Alles Sichtbare.
    Merged,
    Layer(LayerId),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Plane {
    /// Alle Farben zusammen; als einzelner Kanal die Helligkeit.
    Color,
    Red,
    Green,
    Blue,
    Alpha,
    Selection,
    /// Gespeicherter Kanal.
    Extra(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub from: From,
    pub plane: Plane,
    pub invert: bool,
}
impl Default for Source {
    fn default() -> Self {
        Self { from: From::Merged, plane: Plane::Color, invert: false }
    }
}

impl Source {
    fn pixels(&self, d: &Document, c: &Compositor) -> Option<PixelBuf> {
        Some(match self.from {
            From::Merged => c.flatten(d),
            From::Layer(id) => c.render_layers(d, std::slice::from_ref(d.layer(id)?), d.rect()),
        })
    }
    /// Ein Wert je Pixel, von 0 bis 255.
    pub fn gray(&self, d: &Document, c: &Compositor) -> Option<Mask> {
        let mut m = match self.plane {
            Plane::Selection => (**d.selection.as_ref()?).clone(),
            Plane::Extra(i) => (*d.channels.get(i)?.data).clone(),
            _ => {
                let p = self.pixels(d, c)?;
                let f = |i: usize| {
                    let v = p.at(i * 4);
                    let g = match self.plane {
                        Plane::Red => v[0],
                        Plane::Green => v[1],
                        Plane::Blue => v[2],
                        Plane::Alpha => return v[3],
                        _ => lumaf(v),
                    };
                    g * v[3] / 255.0
                };
                Mask { w: p.w, h: p.h, data: (0..(p.w * p.h) as usize).map(|i| (f(i) + 0.5) as u8).collect() }
            }
        };
        if self.invert {
            m.invert();
        }
        (m.w == d.width && m.h == d.height).then_some(m)
    }
}

/// Rechnet eine Quelle mit einem Mischmodus auf die aktive Ebene. `other` ersetzt das eigene Bild als Quelle.
pub fn apply_image(d: &mut Document, c: &Compositor, s: &Source, other: Option<&PixelBuf>, mode: BlendMode, opacity: f32) -> bool {
    let src = match (other, s.plane) {
        (Some(p), Plane::Color) => p.clone(),
        (Some(p), plane) => {
            let mut o = p.clone();
            let i = [Plane::Red, Plane::Green, Plane::Blue, Plane::Alpha].iter().position(|q| *q == plane);
            o.rows(|y, r| (0..r.len()).for_each(|x| {
                let v = p.px(x as i32, y as i32);
                let g = i.map_or(lumaf(v), |i| v[i]);
                r.put(x, [g, g, g, 255.0]);
            }));
            o
        }
        (None, Plane::Color) => match s.pixels(d, c) {
            Some(p) => p,
            None => return false,
        },
        _ => match (Source { invert: false, ..*s }).gray(d, c) {
            Some(m) => m.to_pixels(),
            None => return false,
        },
    };
    let (ox, oy) = d.active_layer().map_or((0, 0), |l| (l.x, l.y));
    d.map_active(|p| {
        crate::filters::per_px(p, |x, y| {
            let (b, mut v) = (p.px(x, y), src.px(x + ox, y + oy));
            if b[3] <= 0.0 {
                return b;
            }
            if s.invert {
                (0..3).for_each(|i| v[i] = (255.0 - v[i]).max(0.0));
            }
            let n = blend(mode, [b[0] / 255.0, b[1] / 255.0, b[2] / 255.0], [v[0] / 255.0, v[1] / 255.0, v[2] / 255.0]);
            lerp_px(b, [n[0] * 255.0, n[1] * 255.0, n[2] * 255.0, b[3]], opacity * v[3] / 255.0)
        })
    })
}

/// Verrechnet zwei Kanäle zu einem neuen.
pub fn calculate(d: &Document, c: &Compositor, a: &Source, b: &Source, mode: BlendMode, opacity: f32) -> Option<Mask> {
    let (a, b) = (a.gray(d, c)?, b.gray(d, c)?);
    let data = a.data.iter().zip(&b.data).map(|(a, b)| {
        let (s, u) = (*a as f32 / 255.0, *b as f32 / 255.0);
        ((u + (blend(mode, [u; 3], [s; 3])[0] - u) * opacity).clamp(0.0, 1.0) * 255.0 + 0.5) as u8
    });
    Some(Mask { w: b.w, h: b.h, data: data.collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_and_channels_combine() {
        let mut d = Document::new(8, 8, 72.0, Some([100, 200, 50, 255]), "a");
        let c = Compositor::default();
        let s = |plane, invert| Source { from: From::Merged, plane, invert };
        let m = calculate(&d, &c, &s(Plane::Red, false), &s(Plane::Green, false), BlendMode::Multiply, 1.0).unwrap();
        assert_eq!(m.get(3, 3), 78);
        assert_eq!(s(Plane::Blue, true).gray(&d, &c).unwrap().get(0, 0), 205);
        assert!(s(Plane::Selection, false).gray(&d, &c).is_none());
        assert!(apply_image(&mut d, &c, &s(Plane::Green, false), None, BlendMode::Normal, 1.0));
        assert_eq!(c.flatten(&d).get(4, 4), [200, 200, 200, 255]);
    }
}
