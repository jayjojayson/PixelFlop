//! Möbel und Sanitär als Bausteine in wählbarer Größe.

use crate::error::Error;
use crate::make::{Loop, Region, Trace, prism};
use crate::math::*;
use crate::roof::merge;
use crate::solid::Solid;
use serde::{Deserialize, Serialize};
use std::f64::consts::FRAC_PI_2;

/// Woraus ein Teil besteht; je Werkstoff entsteht ein Körper.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stuff {
    Wood,
    White,
    Cloth,
    Metal,
    Dark,
    Glass,
}
impl Stuff {
    pub const ALL: [Stuff; 6] = [Stuff::Wood, Stuff::White, Stuff::Cloth, Stuff::Metal, Stuff::Dark, Stuff::Glass];
    pub fn name(self, de: bool) -> &'static str {
        let n = match self {
            Stuff::Wood => ("Holz", "Wood"),
            Stuff::White => ("Weiß", "White"),
            Stuff::Cloth => ("Stoff", "Fabric"),
            Stuff::Metal => ("Metall", "Metal"),
            Stuff::Dark => ("Dunkel", "Dark"),
            Stuff::Glass => ("Glas", "Glass"),
        };
        if de { n.0 } else { n.1 }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Room {
    Living,
    Sleeping,
    Kitchen,
    Bath,
}
impl Room {
    pub const ALL: [Room; 4] = [Room::Living, Room::Sleeping, Room::Kitchen, Room::Bath];
    pub fn name(self, de: bool) -> &'static str {
        let n = match self {
            Room::Living => ("Wohnen und Arbeiten", "Living and working"),
            Room::Sleeping => ("Schlafen", "Sleeping"),
            Room::Kitchen => ("Küche", "Kitchen"),
            Room::Bath => ("Bad und Haustechnik", "Bath and utilities"),
        };
        if de { n.0 } else { n.1 }
    }
}
macro_rules! pieces {
    ($($id:ident $room:ident $de:literal $en:literal $size:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Piece { #[default] $($id),* }
        impl Piece {
            pub const ALL: &'static [Piece] = &[$(Piece::$id),*];
            pub fn room(self) -> Room { match self { $(Piece::$id => Room::$room),* } }
            pub fn name(self, de: bool) -> &'static str { match self { $(Piece::$id => if de { $de } else { $en }),* } }
            /// Übliche Breite, Tiefe und Höhe.
            pub fn size(self) -> [f64; 3] { match self { $(Piece::$id => $size),* } }
        }
    };
}
pieces! {
    Table Living "Esstisch" "Dining table" [1800.0, 900.0, 750.0];
    RoundTable Living "Runder Tisch" "Round table" [1100.0, 1100.0, 750.0];
    Chair Living "Stuhl" "Chair" [450.0, 500.0, 880.0];
    Sofa Living "Sofa" "Sofa" [2100.0, 950.0, 820.0];
    Armchair Living "Sessel" "Armchair" [850.0, 880.0, 820.0];
    CoffeeTable Living "Couchtisch" "Coffee table" [1100.0, 600.0, 420.0];
    Shelf Living "Regal" "Bookcase" [900.0, 320.0, 2000.0];
    Sideboard Living "Sideboard" "Sideboard" [1800.0, 450.0, 600.0];
    Desk Living "Schreibtisch" "Desk" [1600.0, 800.0, 740.0];
    Bed Sleeping "Einzelbett" "Single bed" [1000.0, 2100.0, 900.0];
    DoubleBed Sleeping "Doppelbett" "Double bed" [1880.0, 2100.0, 950.0];
    Nightstand Sleeping "Nachttisch" "Nightstand" [450.0, 400.0, 500.0];
    Wardrobe Sleeping "Kleiderschrank" "Wardrobe" [2000.0, 600.0, 2150.0];
    Dresser Sleeping "Kommode" "Dresser" [1000.0, 480.0, 850.0];
    BaseUnit Kitchen "Unterschrank" "Base cabinet" [600.0, 600.0, 900.0];
    WallUnit Kitchen "Hängeschrank" "Wall cabinet" [600.0, 350.0, 700.0];
    Sink Kitchen "Spüle" "Kitchen sink" [800.0, 600.0, 900.0];
    Stove Kitchen "Herd" "Cooker" [600.0, 600.0, 900.0];
    Fridge Kitchen "Kühlschrank" "Fridge" [600.0, 650.0, 1850.0];
    Toilet Bath "WC" "Toilet" [380.0, 680.0, 800.0];
    Basin Bath "Waschbecken" "Washbasin" [600.0, 480.0, 850.0];
    Bathtub Bath "Badewanne" "Bathtub" [1700.0, 750.0, 570.0];
    Shower Bath "Dusche" "Shower" [900.0, 900.0, 2000.0];
    Washer Bath "Waschmaschine" "Washing machine" [600.0, 600.0, 850.0];
    Radiator Bath "Heizkörper" "Radiator" [1000.0, 100.0, 600.0];
}
struct Kit<'a> {
    f: &'a Frame,
    feat: u32,
    parts: [Vec<Solid>; 6],
}
/// Rechteck mit runden Ecken.
fn soft(a: V2, b: V2, r: f64) -> Loop {
    let r = r.min((b[0] - a[0]) / 2.0 - 0.01).min((b[1] - a[1]) / 2.0 - 0.01);
    if r < 0.5 {
        return Loop::polygon(vec![a, [b[0], a[1]], b, [a[0], b[1]]]);
    }
    let mut l = Loop::default();
    for (i, c) in [[b[0] - r, b[1] - r], [a[0] + r, b[1] - r], [a[0] + r, a[1] + r], [b[0] - r, a[1] + r]].into_iter().enumerate() {
        const N: usize = 8;
        for k in 0..=N {
            l.pts.push(polar(c, r, FRAC_PI_2 * (i as f64 + k as f64 / N as f64)));
            l.src.push(if k < N { (2 * i as u32, Trace::Arc { c, r }) } else { (2 * i as u32 + 1, Trace::Line) });
        }
    }
    l
}
type Span = [f64; 2];
impl Kit<'_> {
    fn put(&mut self, m: Stuff, r: Region, z: Span) -> Result<(), Error> {
        let s = prism(&r, self.f, z, 0.0, self.feat)?;
        self.parts[m as usize].push(s);
        Ok(())
    }
    /// Quader.
    fn bx(&mut self, m: Stuff, x: Span, y: Span, z: Span) -> Result<(), Error> {
        self.rd(m, x, y, z, 0.0)
    }
    /// Quader mit runden senkrechten Kanten.
    fn rd(&mut self, m: Stuff, x: Span, y: Span, z: Span, r: f64) -> Result<(), Error> {
        self.put(m, Region::new(soft([x[0], y[0]], [x[1], y[1]], r), vec![]), z)
    }
    /// Stehender Zylinder.
    fn cy(&mut self, m: Stuff, c: V2, r: f64, z: Span) -> Result<(), Error> {
        self.put(m, Region::new(Loop::circle(c, r, 0), vec![]), z)
    }
    /// Zylinder, der nach vorn zeigt.
    fn eye(&mut self, m: Stuff, c: V2, r: f64, y: Span) -> Result<(), Error> {
        let g = Frame { o: self.f.o, x: self.f.x, y: self.f.n() };
        let s = prism(&Region::new(Loop::circle(c, r, 0), vec![]), &g, [-y[1], -y[0]], 0.0, self.feat)?;
        self.parts[m as usize].push(s);
        Ok(())
    }
    /// Becken: Rand der Breite `w` und ein Boden.
    fn tub(&mut self, m: Stuff, x: Span, y: Span, z: Span, w: f64, r: f64, floor: f64) -> Result<(), Error> {
        let (a, b) = ([x[0], y[0]], [x[1], y[1]]);
        let hole = soft(add2(a, [w; 2]), sub2(b, [w; 2]), r);
        self.put(m, Region::new(soft(a, b, r * 0.6), vec![hole]), [z[0] + floor, z[1]])?;
        self.rd(m, x, y, [z[0], z[0] + floor], r * 0.6)
    }
    /// Vier Beine.
    fn legs(&mut self, m: Stuff, x: Span, y: Span, t: f64, h: f64) -> Result<(), Error> {
        for a in [x[0], x[1] - t] {
            for b in [y[0], y[1] - t] {
                self.bx(m, [a, a + t], [b, b + t], [0.0, h])?;
            }
        }
        Ok(())
    }
    /// Fronten mit Griffen vor einem Korpus: Spalten und Zeilen.
    fn doors(&mut self, m: Stuff, x: Span, front: f64, z: Span, n: [usize; 2], grip: bool) -> Result<(), Error> {
        let (w, h) = ((x[1] - x[0]) / n[0] as f64, (z[1] - z[0]) / n[1] as f64);
        for i in 0..n[0] {
            for j in 0..n[1] {
                let (a, b) = (x[0] + i as f64 * w, z[0] + j as f64 * h);
                self.bx(m, [a + 2.0, a + w - 2.0], [front - 19.0, front], [b + 2.0, b + h - 2.0])?;
                let y = [front - 40.0, front - 19.0];
                if grip {
                    self.bx(Stuff::Metal, [a + w / 2.0 - w * 0.15, a + w / 2.0 + w * 0.15], y, [b + h * 0.5 - 6.0, b + h * 0.5 + 6.0])?;
                } else {
                    let c = if i % 2 == 0 { a + w - 45.0 } else { a + 33.0 };
                    self.bx(Stuff::Metal, [c, c + 12.0], y, [b + h * 0.42, b + h * 0.58])?;
                }
            }
        }
        Ok(())
    }
    fn mattress(&mut self, w: f64, d: f64, h: f64, n: usize) -> Result<(), Error> {
        use Stuff::*;
        self.bx(Wood, [-w, w], [-30.0, 0.0], [0.0, h])?;
        self.bx(Wood, [-w, w], [-d, -30.0], [120.0, 300.0])?;
        self.legs(Wood, [-w, w], [-d, -30.0], 70.0, 120.0)?;
        self.rd(White, [30.0 - w, w - 30.0], [30.0 - d, -40.0], [300.0, 490.0], 60.0)?;
        let one = (2.0 * w - 60.0) / n as f64;
        for i in 0..n {
            let a = 30.0 - w + i as f64 * one;
            self.rd(White, [a + 60.0, a + one - 60.0], [-480.0, -70.0], [490.0, 590.0], 90.0)?;
        }
        self.rd(Cloth, [20.0 - w, w - 20.0], [25.0 - d, -560.0], [440.0, 530.0], 60.0)
    }
}
impl Piece {
    /// Baut den Gegenstand. `f` liegt am Boden hinten in der Mitte, vorn ist gegen y. Zu jedem Werkstoff höchstens ein Körper.
    pub fn build(self, size: [f64; 3], f: &Frame, feat: u32) -> Result<Vec<(Stuff, Solid)>, Error> {
        use Stuff::*;
        let usual = self.size();
        // Unter einem Viertel oder über dem Fünffachen passen die Teile nicht mehr zusammen.
        if (0..3).any(|i| !(usual[i] * 0.25..=usual[i] * 5.0).contains(&size[i])) {
            return Err(Error::Size);
        }
        let [full, d, h] = size;
        let w = full / 2.0;
        let all = [-w, w];
        let mut k = Kit { f, feat, parts: Default::default() };
        match self {
            Piece::Table | Piece::Desk => {
                k.rd(Wood, all, [-d, 0.0], [h - 30.0, h], 15.0)?;
                let m = if self == Piece::Desk { Metal } else { Wood };
                k.legs(m, [40.0 - w, w - 40.0], [40.0 - d, -40.0], if self == Piece::Desk { 45.0 } else { 70.0 }, h - 30.0)?;
                if self == Piece::Desk {
                    k.bx(White, [w - 470.0f64.min(w), w - 90.0], [60.0 - d, -60.0], [h - 330.0, h - 30.0])?;
                }
            }
            Piece::RoundTable => {
                k.put(Wood, Region::new(soft([-w, -d], [w, 0.0], w.min(d / 2.0)), vec![]), [h - 30.0, h])?;
                let c = [0.0, -d / 2.0];
                let r = w.min(d / 2.0);
                k.cy(Metal, c, r * 0.5, [0.0, 15.0])?;
                k.cy(Metal, c, 45.0, [15.0, h - 30.0])?;
            }
            Piece::Chair => {
                let seat = h * 0.51;
                k.legs(Wood, [15.0 - w, w - 15.0], [20.0 - d, -40.0], 35.0, seat - 25.0)?;
                k.bx(Wood, all, [-d, -30.0], [seat - 25.0, seat])?;
                k.rd(Cloth, [15.0 - w, w - 15.0], [15.0 - d, -45.0], [seat, seat + 30.0], 30.0)?;
                for x in [15.0 - w, w - 50.0] {
                    k.bx(Wood, [x, x + 35.0], [-35.0, 0.0], [seat - 60.0, h - 200.0])?;
                }
                k.rd(Wood, all, [-35.0, 0.0], [h - 200.0, h], 8.0)?;
            }
            Piece::Sofa | Piece::Armchair => {
                let arm = (full * 0.14).min(180.0);
                let n = if self == Piece::Sofa { ((full - 2.0 * arm) / 650.0).round().max(2.0) as usize } else { 1 };
                k.legs(Wood, [30.0 - w, w - 30.0], [30.0 - d, -30.0], 50.0, 90.0)?;
                k.rd(Cloth, all, [-d, 0.0], [90.0, h * 0.32], 30.0)?;
                k.rd(Cloth, all, [-170.0, 0.0], [h * 0.32, h * 0.88], 40.0)?;
                for x in [-w, w - arm] {
                    k.rd(Cloth, [x, x + arm], [-d, 0.0], [h * 0.32, h * 0.7], 40.0)?;
                }
                let one = (full - 2.0 * arm) / n as f64;
                for i in 0..n {
                    let a = arm - w + i as f64 * one;
                    k.rd(Cloth, [a + 4.0, a + one - 4.0], [-d - 15.0, -170.0], [h * 0.32, h * 0.53], 45.0)?;
                    k.rd(Cloth, [a + 8.0, a + one - 8.0], [-330.0, -165.0], [h * 0.53, h], 50.0)?;
                }
            }
            Piece::CoffeeTable => {
                k.rd(Wood, all, [-d, 0.0], [h - 30.0, h], 20.0)?;
                k.bx(Wood, [60.0 - w, w - 60.0], [60.0 - d, -60.0], [h * 0.35, h * 0.35 + 20.0])?;
                k.legs(Metal, [30.0 - w, w - 30.0], [30.0 - d, -30.0], 35.0, h - 30.0)?;
            }
            Piece::Shelf => {
                for x in [-w, w - 22.0] {
                    k.bx(Wood, [x, x + 22.0], [-d, 0.0], [0.0, h])?;
                }
                k.bx(Wood, all, [-8.0, 0.0], [0.0, h])?;
                let n = ((h - 80.0) / 360.0).round().max(1.0);
                for i in 0..=n as usize {
                    let z = 60.0 + i as f64 * (h - 82.0) / n;
                    k.bx(Wood, all, [-d, 0.0], [z, z + 22.0])?;
                }
            }
            Piece::Sideboard | Piece::Dresser | Piece::Nightstand | Piece::Wardrobe => {
                let foot = if self == Piece::Wardrobe { 60.0 } else { 100.0 };
                let m = if matches!(self, Piece::Wardrobe | Piece::Dresser) { White } else { Wood };
                if self == Piece::Wardrobe { k.bx(Dark, [20.0 - w, w - 20.0], [60.0 - d, 0.0], [0.0, foot])? } else { k.legs(Metal, [30.0 - w, w - 30.0], [50.0 - d, -20.0], 30.0, foot)? }
                k.bx(m, all, [19.0 - d, 0.0], [foot, h])?;
                let n = match self {
                    Piece::Wardrobe => [(full / 500.0).round().max(1.0) as usize, 1],
                    Piece::Sideboard => [(full / 600.0).round().max(1.0) as usize, 1],
                    Piece::Dresser => [if full > 900.0 { 2 } else { 1 }, 4],
                    _ => [1, 2],
                };
                k.doors(m, all, 19.0 - d, [foot, h], n, self != Piece::Wardrobe)?;
            }
            Piece::Bed => k.mattress(w, d, h, 1)?,
            Piece::DoubleBed => k.mattress(w, d, h, 2)?,
            Piece::BaseUnit | Piece::Sink | Piece::Stove => {
                let top = h - 38.0;
                k.bx(Dark, all, [70.0 - d, -40.0], [0.0, 110.0])?;
                k.bx(White, all, [40.0 - d, 0.0], [110.0, if self == Piece::Sink { top - 190.0 } else { top }])?;
                match self {
                    Piece::Sink => {
                        // Die Platte bleibt um das Becken herum offen.
                        let (x, y) = ([-w * 0.62, w * 0.62], [90.0 - d, -110.0]);
                        let hole = || soft([x[0] + 12.0, y[0] + 12.0], [x[1] - 12.0, y[1] - 12.0], 40.0);
                        k.put(Wood, Region::new(soft([-w, -d], [w, 0.0], 0.0), vec![hole()]), [top, h])?;
                        k.tub(Metal, x, y, [top - 180.0, h + 3.0], 12.0, 40.0, 12.0)?;
                        k.cy(Metal, [0.0, -60.0], 22.0, [h, h + 280.0])?;
                        k.bx(Metal, [-12.0, 12.0], [-250.0, -60.0], [h + 255.0, h + 280.0])?;
                        k.doors(White, all, 40.0 - d, [110.0, top], [if full > 650.0 { 2 } else { 1 }, 1], false)?;
                    }
                    Piece::Stove => {
                        k.rd(Dark, all, [-d, 0.0], [top, h], 6.0)?;
                        for c in [[-w * 0.48, -d * 0.28], [w * 0.48, -d * 0.28], [-w * 0.48, -d * 0.72], [w * 0.48, -d * 0.72]] {
                            k.cy(Metal, c, w * 0.3, [h, h + 2.0])?;
                        }
                        k.bx(Dark, [5.0 - w, w - 5.0], [20.0 - d, 40.0 - d], [230.0, top - 130.0])?;
                        k.bx(Metal, [40.0 - w, w - 40.0], [-d - 15.0, 20.0 - d], [top - 180.0, top - 165.0])?;
                        for i in 0..4 {
                            k.eye(Metal, [(i as f64 - 1.5) * w * 0.4, top - 65.0], 20.0, [10.0 - d, 40.0 - d])?;
                        }
                    }
                    _ => {
                        k.bx(Wood, all, [-d, 0.0], [top, h])?;
                        k.doors(White, all, 40.0 - d, [110.0, top], [if full > 650.0 { 2 } else { 1 }, 1], false)?;
                    }
                }
            }
            Piece::WallUnit => {
                // Hängt so hoch, dass darunter gearbeitet werden kann.
                let z = [1450.0, 1450.0 + h];
                k.bx(White, all, [19.0 - d, 0.0], z)?;
                k.doors(White, all, 19.0 - d, z, [if full > 650.0 { 2 } else { 1 }, 1], false)?;
            }
            Piece::Fridge => {
                k.bx(Dark, [20.0 - w, w - 20.0], [60.0 - d, 0.0], [0.0, 60.0])?;
                k.bx(White, all, [30.0 - d, 0.0], [60.0, h])?;
                for z in [[60.0, h * 0.36], [h * 0.36, h]] {
                    k.rd(White, [3.0 - w, w - 3.0], [-d, 28.0 - d], [z[0] + 4.0, z[1] - 4.0], 10.0)?;
                    k.bx(Metal, [40.0 - w, 58.0 - w], [-d - 30.0, -d], [z[0] + (z[1] - z[0]) * 0.3, z[0] + (z[1] - z[0]) * 0.7])?;
                }
            }
            Piece::Toilet => {
                let seat = h * 0.52;
                k.rd(White, all, [-170.0, 0.0], [seat, h], 25.0)?;
                k.rd(White, [-w * 0.55, w * 0.55], [90.0 - d, 0.0], [0.0, seat - 180.0], w * 0.5)?;
                k.tub(White, [-w * 0.95, w * 0.95], [-d, 0.0], [seat - 180.0, seat], 35.0, w * 0.9, 40.0)?;
                // Deckel, hochgeklappt
                k.rd(White, [-w * 0.95, w * 0.95], [-205.0, -180.0], [seat, seat + 330.0f64.min(h - seat)], 5.0)?;
                k.eye(Metal, [0.0, seat + (h - seat) * 0.8], 25.0, [-178.0, -165.0])?;
            }
            Piece::Basin => {
                k.tub(White, all, [-d, 0.0], [h - 150.0, h], 30.0, 90.0, 25.0)?;
                k.rd(White, [-90.0, 90.0], [-230.0, 0.0], [0.0, h - 150.0], 60.0)?;
                k.bx(White, [-120.0, 120.0], [-100.0, 0.0], [h - 30.0, h])?;
                k.cy(Metal, [0.0, -60.0], 20.0, [h, h + 130.0])?;
                k.bx(Metal, [-11.0, 11.0], [-180.0, -60.0], [h + 108.0, h + 130.0])?;
            }
            Piece::Bathtub => {
                k.tub(White, all, [-d, 0.0], [0.0, h], 60.0, 150.0, 130.0)?;
                k.cy(Metal, [0.0, -30.0], 18.0, [h, h + 120.0])?;
                k.bx(Metal, [-11.0, 11.0], [-160.0, -30.0], [h + 98.0, h + 120.0])?;
            }
            Piece::Shower => {
                k.tub(White, all, [-d, 0.0], [0.0, 60.0], 30.0, 20.0, 30.0)?;
                k.bx(Glass, all, [5.0 - d, 13.0 - d], [60.0, h])?;
                k.bx(Glass, [w - 13.0, w - 5.0], [13.0 - d, 0.0], [60.0, h])?;
                k.cy(Metal, [0.0, -50.0], 12.0, [1000.0f64.min(h * 0.5), h + 50.0])?;
                k.bx(Metal, [-10.0, 10.0], [-d * 0.45, -50.0], [h + 30.0, h + 50.0])?;
                k.cy(Metal, [0.0, -d * 0.45], 110.0, [h + 15.0, h + 30.0])?;
            }
            Piece::Washer => {
                k.rd(White, all, [10.0 - d, 0.0], [20.0, h], 15.0)?;
                k.legs(Dark, [40.0 - w, w - 40.0], [50.0 - d, -40.0], 40.0, 20.0)?;
                let (c, r) = ([0.0, h * 0.47], w * 0.58);
                k.eye(Metal, c, r, [-d - 15.0, 10.0 - d])?;
                k.eye(Dark, c, r * 0.76, [-d - 22.0, -d - 15.0])?;
                k.bx(Dark, [0.0, w * 0.75], [4.0 - d, 10.0 - d], [h - 105.0, h - 45.0])?;
            }
            Piece::Radiator => {
                let n = (full / 50.0).round().max(2.0) as usize;
                let one = full / n as f64;
                for i in 0..n {
                    let a = -w + i as f64 * one;
                    k.rd(White, [a + 4.0, a + one - 4.0], [-d, -d * 0.35], [100.0, 100.0 + h], 12.0)?;
                }
                for z in [150.0, 50.0 + h] {
                    k.bx(White, all, [-d * 0.8, -d * 0.5], [z - 18.0, z + 18.0])?;
                }
                for x in [-w * 0.7, w * 0.7] {
                    k.bx(White, [x - 15.0, x + 15.0], [-d * 0.5, 0.0], [h * 0.8, h * 0.8 + 40.0])?;
                }
            }
        }
        let mut out = vec![];
        for (m, l) in Stuff::ALL.into_iter().zip(k.parts) {
            if !l.is_empty() {
                out.push((m, merge(l)?));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_whole_and_keeps_its_size() {
        for p in Piece::ALL {
            for k in [1.0, 1.4] {
                let size = p.size().map(|v| v * k);
                let l = p.build(size, &Frame::XY, 1).unwrap_or_else(|e| panic!("{p:?}: {e:?}"));
                let mut b = Bounds::default();
                for (m, s) in &l {
                    assert!(s.check().is_ok(), "{p:?} {m:?}");
                    b.join(&s.bounds());
                }
                assert!((b.size()[0] - size[0]).abs() < 1.0, "{p:?} {:?}", b.size());
                assert!(b.max[1] <= 0.01 && b.min[1] >= -size[1] - 41.0 && b.min[1] <= -size[1] + 5.0, "{p:?} {b:?}");
                assert!(b.min[2] >= -0.01 && l.len() <= 5, "{p:?}");
            }
        }
        assert!(Piece::Sofa.build([100.0, 900.0, 800.0], &Frame::XY, 1).is_err());
    }
}
