//! Laser und Schneidplotter: flache Teile oder Skizzen schneiden, ritzen und Bilder gravieren.

use super::shop::{NestAsk, Shop, canvas, drag};
use super::{CadDoc, Pick, cad_stem, num};
use crate::app::App;
use crate::dialogs::{End, field, footer};
use crate::extras::clean_name;
use crate::files::{file_name, with_ext};
use crate::lang::{de, msg, t};
use crate::theme::tk;
use crate::widgets::{choice, hint, section};
use eframe::egui::*;
use pixelflop_cad::area::Area;
use pixelflop_cad::laser::{self, Beam, Out, Picture, Route};
use pixelflop_cad::make::Region;
use pixelflop_cad::math::V2;
use pixelflop_cad::nest::Drawing;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::{self, write_atomic};

pub struct LaserAsk {
    /// Teile aus dem Modell, auf Platten verteilt, oder die Linien einer Skizze.
    nest: Option<NestAsk>,
    lines: (Area, Vec<Vec<V2>>),
    /// Biegelinien anritzen.
    bends: bool,
    image: Option<Engrave>,
    /// Wofür der Weg gerechnet ist.
    done: Option<(Beam, Shop, bool, (usize, usize), Option<([f64; 3], usize)>)>,
    route: Route,
    tex: Option<TextureHandle>,
}
struct Engrave {
    name: String,
    w: usize,
    h: usize,
    /// Helligkeit, 0 schwarz.
    gray: Vec<f32>,
    /// Lage der unteren linken Ecke und Breite.
    at: V2,
    width: f64,
    invert: bool,
}
impl Engrave {
    /// Graustufen im Zeilenabstand des Lasers.
    fn picture(&self, pitch: f64) -> Picture {
        let size = [self.width, self.width * self.h as f64 / self.w as f64];
        let n = size.map(|s| ((s / pitch.max(0.02)).round() as usize).clamp(1, 6000));
        let mut ink = Vec::with_capacity(n[0] * n[1]);
        for y in 0..n[1] {
            for x in 0..n[0] {
                // Mittelwert über alle Bildpunkte, die in diesen Punkt fallen
                let r = |i: usize, n: usize, m: usize| (i * m / n, ((i + 1) * m).div_ceil(n).min(m));
                let ((x0, x1), (y0, y1)) = (r(x, n[0], self.w), r(y, n[1], self.h));
                let s: f32 = (y0..y1).flat_map(|y| (x0..x1).map(move |x| self.gray[y * self.w + x])).sum();
                let v = s / ((x1 - x0) * (y1 - y0)).max(1) as f32;
                ink.push(((if self.invert { v } else { 1.0 - v }) * 255.0).round() as u8);
            }
        }
        Picture { at: self.at, size, w: n[0], h: n[1], ink }
    }
}
/// Ränder zum Schneiden: Liegt ein Feld in einem anderen, ist es dessen Loch.
pub fn cut_of(r: &[Region]) -> Area {
    let whole: Vec<Area> = r.iter().map(|r| Area::new([&r.outer.pts[..]])).collect();
    let deep = |i: usize| (0..r.len()).filter(|j| *j != i && whole[*j].contains(r[i].point()) && r[*j].outer.area().abs() > r[i].outer.area().abs()).count();
    (0..r.len()).filter(|i| deep(*i).is_multiple_of(2)).fold(Area::default(), |a, i| a.or(&Area::of(&r[i])))
}
/// Schnitt und offene Linien einer Skizze.
pub fn sketch_lines(d: &CadDoc, ids: &[u32]) -> (Area, Vec<Vec<V2>>) {
    let st = d.design.state();
    let (mut cut, mut marks) = (Area::default(), vec![]);
    for p in ids.iter().filter_map(|i| st.sketches.get(i)) {
        cut = cut.or(&cut_of(&p.regions));
        let used: Vec<u32> = p.regions.iter().flat_map(Region::curves).collect();
        marks.extend(p.sketch.curves.iter().filter(|(i, c)| !c.aux && !used.contains(i)).map(|(i, _)| p.sketch.trace(*i)).filter(|l| l.len() > 1));
    }
    (cut, marks)
}
/// Weg für eine Platte oder Skizze.
pub fn route(d: &Drawing, bends: bool, image: Option<Picture>, b: &Beam) -> Route {
    let cut = Area::new(d.cut.iter().map(|l| &l.pts[..]));
    let marks: Vec<Vec<V2>> = d.bends.iter().filter(|_| bends).map(|b| vec![b.a, b.b]).collect();
    laser::plan(&cut, &marks, image, b)
}
impl LaserAsk {
    pub fn new(d: &CadDoc) -> Option<Self> {
        let mut ids: Vec<u32> = d.sel.iter().filter_map(|p| if let Pick::Sketch(s) | Pick::Region(s, _) | Pick::Curve(s, _) = p.0 { Some(s) } else { None }).collect();
        let src = super::shop::sources(d, &d.picked_bodies());
        if ids.is_empty() && src.is_empty() {
            ids = d.design.state().sketches.keys().copied().filter(|s| d.seen(*s)).collect();
        }
        ids.sort_unstable();
        ids.dedup();
        let (nest, lines) = if ids.is_empty() { (Some(NestAsk::new(src)), Default::default()) } else { (None, sketch_lines(d, &ids)) };
        if nest.as_ref().is_none_or(|_| d.design.state().bodies.is_empty()) && lines.0.is_empty() && lines.1.is_empty() {
            return None;
        }
        Some(Self { nest, lines, bends: true, image: None, done: None, route: Route::default(), tex: None })
    }
}

fn beam_ui(ui: &mut Ui, b: &mut Beam, image: bool) {
    let opts = Out::ALL.map(|o| (o.0, o.1));
    field(ui, t("Ausgabe", "Output"), |ui| _ = choice(ui, "beam-out", &mut b.out, &opts, 120.0));
    let code = matches!(b.out, Out::Grbl | Out::Marlin);
    field(ui, t("Schnittbreite", "Cut width"), |ui| drag(ui, &mut b.kerf, 0.0..=10.0, 2, "mm"));
    if b.out == Out::Hpgl {
        field(ui, t("Schleppmesser", "Drag knife"), |ui| drag(ui, &mut b.knife, 0.0..=3.0, 2, "mm"));
    }
    field(ui, t("Anfahren", "Lead-in"), |ui| drag(ui, &mut b.lead, 0.0..=20.0, 1, "mm"));
    field(ui, t("Überschneiden", "Overcut"), |ui| drag(ui, &mut b.over, 0.0..=20.0, 1, "mm"));
    if !code {
        return;
    }
    let row = |ui: &mut Ui, n: &str, p: &mut f64, s: &mut f64| {
        field(ui, n, |ui| {
            drag(ui, p, 0.0..=100.0, 0, "%");
            drag(ui, s, 1.0..=100_000.0, 0, "mm/min");
        });
    };
    row(ui, t("Schneiden", "Cut"), &mut b.power, &mut b.speed);
    field(ui, t("Durchgänge", "Passes"), |ui| _ = ui.add(DragValue::new(&mut b.passes).range(1..=50).speed(0.1)));
    row(ui, t("Ritzen", "Score"), &mut b.mark_power, &mut b.mark_speed);
    if image {
        row(ui, t("Gravieren", "Engrave"), &mut b.image_power, &mut b.image_speed);
        field(ui, t("Zeilenabstand", "Row spacing"), |ui| drag(ui, &mut b.pitch, 0.02..=2.0, 2, "mm"));
    }
    field(ui, t("Volle Leistung S", "Full power S"), |ui| drag(ui, &mut b.full, 1.0..=100_000.0, 0, ""));
    crate::widgets::tick(ui, &mut b.air, t("Druckluft einschalten", "Turn on air assist"));
}
/// Zeigt Platte, Bild und Wege in ihrer Reihenfolge.
fn show(ui: &Ui, r: Rect, a: &LaserAsk, frame: Option<V2>) {
    let k = tk();
    let route = &a.route;
    let pts = route.strokes.iter().flat_map(|s| s.pts.iter().copied()).chain(frame.into_iter().flat_map(|s| [[0.0; 2], s])).chain(route.image.iter().flat_map(|p| [p.at, [p.at[0] + p.size[0], p.at[1] + p.size[1]]]));
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    pts.for_each(|p| (0..2).for_each(|i| (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]))));
    if !lo[0].is_finite() {
        return;
    }
    let s = r.shrink(10.0);
    let f = (s.width() as f64 / (hi[0] - lo[0]).max(1e-6)).min(s.height() as f64 / (hi[1] - lo[1]).max(1e-6));
    let to = |p: V2| pos2(s.center().x + ((p[0] - (lo[0] + hi[0]) / 2.0) * f) as f32, s.center().y - ((p[1] - (lo[1] + hi[1]) / 2.0) * f) as f32);
    let p = ui.painter().with_clip_rect(r);
    if let Some(z) = frame {
        p.rect(Rect::from_two_pos(to([0.0; 2]), to(z)), 0.0, k.panel3, Stroke::new(1.0, k.muted), StrokeKind::Middle);
    }
    if let (Some(i), Some(x)) = (&route.image, &a.tex) {
        p.image(x.id(), Rect::from_two_pos(to(i.at), to([i.at[0] + i.size[0], i.at[1] + i.size[1]])), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let mut at = to([0.0; 2]);
    let few = route.strokes.len() <= 60;
    for (i, s) in route.strokes.iter().enumerate() {
        let q: Vec<Pos2> = s.pts.iter().map(|q| to(*q)).collect();
        let (Some(a), Some(b)) = (q.first().copied(), q.last().copied()) else { continue };
        p.extend(Shape::dashed_line(&[at, a], Stroke::new(0.8, k.muted.gamma_multiply(0.7)), 3.0, 3.0));
        p.add(Shape::line(q, Stroke::new(1.4, if s.mark { crate::icons::BLUE } else { crate::icons::ORANGE })));
        if few {
            p.circle_filled(a, 7.0, k.panel);
            p.text(a, Align2::CENTER_CENTER, i + 1, FontId::proportional(10.0), k.text);
        } else {
            p.circle_filled(a, 1.6, k.text);
        }
        at = b;
    }
}

impl App {
    pub fn laser_ui(&mut self, ui: &mut Ui, a: &mut LaserAsk) -> End {
        let (mut shop, mut beam) = (self.set.shop, self.set.beam.clone());
        if let Some(n) = &mut a.nest {
            n.fresh(ui.ctx(), &shop);
        }
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(290.0);
                ScrollArea::vertical().id_salt("laser-side").max_height(470.0).auto_shrink([false, true]).show(ui, |ui| {
                    if let Some(n) = &mut a.nest {
                        n.side(ui, &mut shop);
                        crate::widgets::tick(ui, &mut a.bends, t("Biegelinien anritzen", "Score bend lines"));
                    }
                    section(ui, t("Maschine", "Machine"));
                    beam_ui(ui, &mut beam, a.image.is_some());
                    section(ui, t("Bild gravieren", "Engrave Image"));
                    self.engrave_ui(ui, a);
                });
            });
            ui.vertical(|ui| {
                if let Some(n) = &mut a.nest {
                    n.work(ui.ctx(), &shop);
                }
                let r = canvas(ui, 400.0);
                let page = a.nest.as_ref().map_or((0, 1), NestAsk::page);
                let sheet = match &mut a.nest {
                    Some(n) => n.sheet_now(&shop.stock).map(|s| s.0),
                    None => Some(Drawing::default()),
                };
                let Some(sheet) = sheet else {
                    if let Some(n) = &a.nest {
                        n.waiting(ui, r);
                    }
                    (a.route, a.done) = (Route::default(), None);
                    return;
                };
                let want = (beam.clone(), shop, a.bends, page, a.image.as_ref().map(|i| ([i.at[0], i.at[1], i.width], usize::from(i.invert) + 2 * i.gray.as_ptr() as usize)));
                if a.done.as_ref() != Some(&want) && !ui.ctx().egui_is_using_pointer() {
                    a.done = Some(want);
                    let pic = a.image.as_ref().map(|i| i.picture(beam.pitch));
                    a.tex = a.image.as_ref().map(|i| {
                        let p = i.picture(beam.pitch.max(i.width / 1000.0).max(i.width * i.h as f64 / i.w as f64 / 1000.0));
                        // Vorschau: Papier in Hell, gebrannt wird dunkel.
                        let px: Vec<Color32> = p.ink.iter().map(|v| Color32::from_black_alpha(*v)).collect();
                        let img = ColorImage::new([p.w, p.h], px);
                        ui.ctx().load_texture("engrave", img, TextureOptions::LINEAR)
                    });
                    a.route = if a.nest.is_some() { route(&sheet, a.bends, pic, &beam) } else { laser::plan(&a.lines.0, &a.lines.1, pic, &beam) };
                }
                show(ui, r, a, sheet.frame);
                if let Some(n) = &mut a.nest {
                    n.pages(ui);
                }
                let far: f64 = a.route.strokes.iter().map(laser::Stroke::length).sum();
                let (cuts, marks) = (a.route.strokes.iter().filter(|s| !s.mark).count(), a.route.strokes.iter().filter(|s| s.mark).count());
                hint(ui, &format!("{} {cuts} · {} {marks} · {} m · {} {}", t("Schnitte:", "Cuts:"), t("Ritzlinien:", "Score lines:"), num((far / 10.0).round() / 100.0), t("etwa", "about"), super::bench::span(a.route.minutes(&beam) * 60.0)));
                hint(ui, t("Die Zahlen zeigen die Reihenfolge: innen vor außen, dann der kürzeste Weg.", "The numbers show the order: inside before outside, then the shortest way."));
            });
        });
        self.shop_keep(shop);
        if beam != self.set.beam {
            self.set.beam = beam;
            self.set.save();
        }
        footer(ui, t("Sichern …", "Save…"), !a.route.strokes.is_empty() || a.route.image.is_some())
    }
    fn engrave_ui(&mut self, ui: &mut Ui, a: &mut LaserAsk) {
        if let Some(i) = &mut a.image {
            ui.add(Label::new(RichText::new(&i.name).size(12.0)).truncate());
            field(ui, t("Lage", "Position"), |ui| i.at.iter_mut().zip(["", "mm"]).for_each(|(v, u)| drag(ui, v, -20_000.0..=20_000.0, 1, u)));
            field(ui, t("Breite", "Width"), |ui| drag(ui, &mut i.width, 1.0..=20_000.0, 1, "mm"));
            crate::widgets::tick(ui, &mut i.invert, t("Umkehren", "Invert"));
        }
        ui.horizontal(|ui| {
            if ui.button(t("Bild wählen …", "Choose Image…")).clicked() {
                if let Some(p) = self.picker().add_filter(t("Bilder", "Images"), io::OPEN_EXT).pick_file() {
                    match io::open(&p) {
                        Ok(o) => {
                            let (b, _) = pixelflop_core::compose::Compositor::default().output(&o.doc);
                            a.engrave(&b, file_name(&p));
                        }
                        Err(e) => self.error(msg(e.message(de()))),
                    }
                }
            }
            if a.image.is_some() && ui.button(t("Entfernen", "Remove")).clicked() {
                a.image = None;
            }
        });
    }
    pub fn laser_done(&mut self, a: &LaserAsk) {
        let Some(d) = self.m() else { return };
        let ext = self.set.beam.out.ext();
        let (title, (n, all)) = (cad_stem(&d.title), a.nest.as_ref().map_or((0, 1), NestAsk::page));
        let name = if all > 1 { format!("{title} {} {}", t("Platte", "Sheet"), n + 1) } else { title.clone() };
        let Some(p) = self.picker().set_title(t("Exportieren", "Export")).add_filter(ext.to_uppercase(), &[ext]).set_file_name(format!("{}.{ext}", clean_name(&name))).save_file() else { return };
        let p = with_ext(p, ext);
        match write_atomic(&p, a.route.write(&self.set.beam, &title).as_bytes()) {
            Ok(()) => self.toast(format!("{} {}", t("Exportiert:", "Exported:"), file_name(&p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }
}
impl LaserAsk {
    pub fn engrave(&mut self, b: &PixelBuf, name: String) {
        let k = (1500.0f32 / b.w.max(b.h) as f32).min(1.0);
        let (w, h) = (((b.w as f32 * k) as u32).max(1), ((b.h as f32 * k) as u32).max(1));
        let s = pixelflop_core::transform::resample(b, w, h, pixelflop_core::transform::Resample::Bilinear);
        // Durchsichtiges zählt als weißes Papier.
        let gray = (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))).map(|(x, y)| {
            let p = s.get(x, y).map(|v| f32::from(v) / 255.0);
            1.0 + (0.299 * p[0] + 0.587 * p[1] + 0.114 * p[2] - 1.0) * p[3]
        });
        self.image = Some(Engrave { name, w: w as usize, h: h as usize, gray: gray.collect(), at: [10.0, 10.0], width: 60.0, invert: false });
    }
    pub fn route(&self) -> &Route {
        &self.route
    }
}
