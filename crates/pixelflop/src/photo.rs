//! Fotobefehle: entwickeln, Filtergalerie, Panorama, HDR, Berechnungen, Korrekturpinsel und die Suche nach Himmel und Schärfe.

use crate::app::{App, Done};
use crate::canvas::P;
use crate::commands::Cmd;
use crate::dialogs::{Dialog, End, Op, field, footer};
use crate::doc::Target;
use crate::files::{file_name, stem};
use crate::lang::{de, loc, msg, t};
use crate::mesh::{How, plane_map};
use crate::more::{Ask, Extra};
use crate::panels::layers::blend_combo;
use crate::panels::props::filter_params;
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::area::{Area, Recipe};
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::{Mask, PixelBuf};
use pixelflop_core::calc::{self, From, Plane, Source};
use pixelflop_core::color::{Mode, default_for};
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Channel, Document, Layer, LayerId, LayerKind, LayerMask, size_ok};
use pixelflop_core::filters::{self, Group};
use pixelflop_core::io;
use pixelflop_core::paint::PaintKind;
use pixelflop_core::stitch::{self, Freedom, Placed, Prefer};
use pixelflop_core::transform::{invert, map, mul, rect_quad, warp_quad};
use pixelflop_core::{carve, photo, scans, segment};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Pixel, die nicht mit in Aktionen gespeichert werden.
#[derive(Clone, Default)]
pub struct Shared(pub Option<Arc<PixelBuf>>);
impl PartialEq for Shared {
    fn eq(&self, o: &Self) -> bool {
        self.0.as_ref().map(Arc::as_ptr) == o.0.as_ref().map(Arc::as_ptr)
    }
}
impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shared({})", self.0.is_some())
    }
}

/// Rohdaten einer geöffneten Kameradatei und die zuletzt benutzten Werte.
pub struct Raw {
    pub layer: LayerId,
    pub pixels: Arc<PixelBuf>,
    pub values: Vec<f32>,
    /// Bereiche aus „Fotos“, die bei jeder Entwicklung mitwirken
    pub areas: Vec<Area>,
}

/// Ein Filter in der Galerie.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub id: String,
    pub v: Vec<f32>,
    pub on: bool,
}
impl Stage {
    fn new(id: &str) -> Self {
        Self { id: id.into(), v: filters::find(id).map_or(vec![], filters::defaults), on: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Carve {
    /// Neue Größe in Prozent.
    pub w: f32,
    pub h: f32,
    pub keep: bool,
    /// Arbeitsfläche mit anpassen.
    pub canvas: bool,
}
impl Carve {
    pub fn run(&self, d: &mut Document) -> bool {
        let (full, sel) = (d.rect(), d.selection.clone().filter(|_| self.keep));
        let Some(l) = d.active_mut().filter(|l| l.is_raster() && !l.lock_pixels) else { return false };
        l.trim();
        let r = l.rect();
        let to = |n: i32, p: f32| ((n as f32 * p / 100.0).round() as u32).max(2);
        let (w, h) = (to(r.w(), self.w), to(r.h(), self.h));
        if r.is_empty() || !size_ok(w, h) {
            return false;
        }
        let covers = r == full;
        l.pixels = Arc::new(carve::carve(&l.pixels, w, h, sel.map(|s| s.crop(r, 0)).as_ref()));
        if covers && self.canvas {
            d.selection = None;
            let r = d.active_layer().map_or(full, |l| l.rect());
            d.set_canvas(r, false);
        } else if let Some(l) = d.active_mut() {
            (l.x, l.y) = (r.x0 + (r.w() - w as i32) / 2, r.y0 + (r.h() - h as i32) / 2);
        }
        true
    }
    pub fn ui(&mut self, ui: &mut Ui) -> bool {
        let mut ch = slider(ui, t("Breite", "Width"), &mut self.w, 20.0..=200.0, "%").changed();
        ch |= slider(ui, t("Höhe", "Height"), &mut self.h, 20.0..=200.0, "%").changed();
        ch |= ui.checkbox(&mut self.keep, t("Auswahl schützen", "Protect Selection")).changed();
        ch |= ui.checkbox(&mut self.canvas, t("Arbeitsfläche anpassen", "Resize Canvas")).changed();
        hint(ui, t("Ruhige Flächen geben nach, auffällige Gegenstände behalten ihre Form.", "Calm areas give way, prominent objects keep their shape."));
        ch
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CalcSet {
    pub src: Source,
    pub mode: BlendMode,
    pub opacity: f32,
    #[serde(skip)]
    pub doc: Option<u64>,
    #[serde(skip)]
    pub other: Shared,
}
impl CalcSet {
    pub fn run(&self, d: &mut Document) -> bool {
        calc::apply_image(d, &Compositor::default(), &self.src, self.other.0.as_deref(), self.mode, self.opacity / 100.0)
    }
}

pub fn develop(d: &mut Document, v: &[f32], areas: &[Area], raw: &Shared, fg: [u8; 4], bg: [u8; 4]) -> bool {
    let Some(p) = &raw.0 else { return d.filter_active("develop", v, fg, bg) };
    let mut o = photo::develop_areas(p, v, areas);
    o.set_depth(d.depth.max(8));
    let Some(l) = d.active_mut().filter(|l| l.is_raster() && !l.lock_pixels) else { return false };
    l.pixels = Arc::new(o);
    d.settle();
    true
}

/// Öffnet Kameradateien und zeigt gleich die Entwicklung. `None`, wenn es keine ist.
pub fn open_raw(p: &Path) -> Option<Done> {
    let ext = io::extension(p);
    if !io::raw::EXT.contains(&ext.as_str()) {
        return None;
    }
    let p = p.to_path_buf();
    // Eine frühere Entwicklung aus der Begleitdatei gilt weiter.
    let kept = pixelflop_core::shelf::side(&p).and_then(|s| s.develop);
    let r = std::fs::read(&p).map_err(io::Error::from).and_then(|b| io::raw::decode(&b)).and_then(|raw| {
        let v = kept.unwrap_or_else(|| io::raw::start_values(&raw).into());
        let d = io::raw::document(&raw, &v, &stem(&file_name(&p)))?;
        Ok((raw, v, d))
    });
    Some(Box::new(move |a: &mut App| match r {
        Ok((raw, Recipe { v: values, areas }, doc)) => {
            let layer = doc.active;
            a.add_doc(doc, file_name(&p), Some(p.clone()), t("Öffnen", "Open"));
            a.set.add_recent(&p);
            a.set.save();
            if let Some(d) = a.dm() {
                d.raw = Some(Raw { layer, pixels: Arc::new(raw), values, areas });
            }
            if a.dialog.is_none() {
                a.extra(Extra::Develop);
            }
        }
        Err(e) => {
            a.set.recent.retain(|r| *r != p || p.exists());
            a.error(format!("{}: {}", file_name(&p), msg(e.message(de()))));
        }
    }))
}

/// Öffnet ein Foto mit seiner Entwicklung aus dem Fotobereich. Ohne Pfad, damit Speichern nie das Original trifft.
pub fn open_developed(p: &Path, r: Recipe, from: crate::photos::Origin) -> Done {
    let side = pixelflop_core::meta::Side { develop: Some(r), ..Default::default() };
    let r = pixelflop_core::shelf::finished(p, Some(&side));
    let name = file_name(p);
    Box::new(move |a: &mut App| match r {
        Ok((px, color, dpi)) => {
            let depth = px.depth();
            let mut d = Document::from_layers(px.w, px.h, dpi, vec![Layer::raster(stem(&name), px, 0, 0)]);
            (d.depth, d.color) = (depth, color);
            a.add_doc(d, name, None, t("Öffnen", "Open"));
            if let Some(d) = a.dm() {
                (d.photo, d.saved) = (Some(from), Some(d.hist.current().id));
            }
        }
        Err(e) => a.error(format!("{name}: {}", msg(e.message(de())))),
    })
}

/// Liest eine Bilddatei als fertiges Bild. Kameradateien bleiben unentwickelt.
fn load(p: &Path) -> Result<PixelBuf, String> {
    let fail = |e: io::Error| format!("{}: {}", file_name(p), msg(e.message(de())));
    if io::raw::EXT.contains(&io::extension(p).as_str()) {
        return std::fs::read(p).map_err(io::Error::from).and_then(|b| io::raw::decode(&b)).map_err(fail);
    }
    let mut d = io::open(p).map_err(fail)?.doc;
    if d.color.mode != Mode::Rgb {
        d.convert_profile(default_for(Mode::Rgb), pixelflop_core::color::Intent::Perceptual);
    }
    Ok(Compositor::default().flatten(&d))
}

pub enum PhotoAsk {
    Align { how: Freedom },
    Blend { how: Prefer, even: bool },
    Panorama { crop: bool },
    Hdr { align: bool, ghosts: bool },
    Calc { a: Source, b: Source, mode: BlendMode, opacity: f32, out: usize },
}
impl PhotoAsk {
    pub fn title(&self) -> &'static str {
        match self {
            PhotoAsk::Align { .. } => t("Ebenen automatisch ausrichten", "Auto-Align Layers"),
            PhotoAsk::Blend { .. } => t("Ebenen automatisch überblenden", "Auto-Blend Layers"),
            PhotoAsk::Panorama { .. } => t("Panorama aus Bildern", "Panorama from Images"),
            PhotoAsk::Hdr { .. } => t("HDR aus Belichtungsreihe", "HDR from Exposures"),
            PhotoAsk::Calc { .. } => t("Kanalberechnungen", "Calculations"),
        }
    }
}

/// Was der Korrekturpinsel aufträgt.
pub fn corrections() -> Vec<(&'static str, Adjustment)> {
    use Adjustment::*;
    let light = |e: f32| Exposure { exposure: e, offset: 0.0, gamma: 1.0 };
    let tint = |c: [u8; 3]| PhotoFilter { color: c, density: 40.0, preserve_luminosity: true };
    vec![
        (t("Aufhellen", "Lighten"), light(0.8)),
        (t("Abdunkeln", "Darken"), light(-0.8)),
        (t("Mehr Kontrast", "More Contrast"), BrightnessContrast { brightness: 0.0, contrast: 45.0 }),
        (t("Weniger Kontrast", "Less Contrast"), BrightnessContrast { brightness: 0.0, contrast: -45.0 }),
        (t("Farben kräftigen", "Boost Colors"), Vibrance { vibrance: 60.0, saturation: 15.0 }),
        (t("Farben dämpfen", "Mute Colors"), Vibrance { vibrance: -40.0, saturation: -35.0 }),
        (t("Wärmer", "Warmer"), tint([236, 138, 0])),
        (t("Kühler", "Cooler"), tint([0, 109, 255])),
        (t("Schwarzweiß", "Black & White"), BlackWhite { weights: [40.0, 60.0, 40.0, 60.0, 20.0, 80.0], tint: None }),
    ]
}

impl App {
    pub fn photo_cmd(&mut self, x: Extra) {
        let ask = |a: PhotoAsk| Some(Dialog::Ask(Ask::Photo(a)));
        let two = self.d().is_some_and(|d| rasters(&d.doc).len() > 1);
        match x {
            Extra::Develop => {
                self.finish_modes();
                let raw = self.d().and_then(|d| {
                    let r = d.raw.as_ref().filter(|r| r.layer == d.doc.active)?;
                    let l = d.doc.active_layer()?;
                    // Nach Beschnitt oder Größenänderung passen die Rohdaten nicht mehr auf die Ebene.
                    (l.is_raster() && l.rect() == r.pixels.rect() && !l.lock_pixels).then(|| (r.pixels.clone(), r.values.clone(), r.areas.clone()))
                });
                let op = match raw {
                    Some((p, v, areas)) => Op::Develop { v, areas, raw: Shared(Some(p)) },
                    None => Op::Develop { v: vec![0.0; photo::COUNT], areas: vec![], raw: Shared(None) },
                };
                self.open_live(op);
            }
            Extra::Gallery => self.open_live(Op::Gallery(vec![Stage::new("drybrush")])),
            Extra::Carve => self.open_live(Op::Carve(Carve { w: 100.0, h: 100.0, keep: true, canvas: true })),
            Extra::ApplyImage => self.open_live(Op::Calc(CalcSet { src: Source::default(), mode: BlendMode::Multiply, opacity: 100.0, doc: None, other: Shared(None) })),
            Extra::Calculations => {
                let s = Source { from: From::Merged, plane: Plane::Red, invert: false };
                self.dialog = ask(PhotoAsk::Calc { a: s, b: Source { plane: Plane::Blue, ..s }, mode: BlendMode::Multiply, opacity: 100.0, out: 0 });
            }
            Extra::Puppet => self.start_mesh(How::Puppet),
            Extra::PerspWarp => self.start_mesh(How::Planes),
            Extra::Vanish => self.start_mesh(How::Vanish),
            Extra::AutoAlign | Extra::AutoBlend if !two => self.toast(t("Dafür mindestens zwei Pixelebenen markieren.", "Select at least two pixel layers.")),
            Extra::AutoAlign => self.dialog = ask(PhotoAsk::Align { how: Freedom::Perspective }),
            Extra::AutoBlend => self.dialog = ask(PhotoAsk::Blend { how: Prefer::Center, even: true }),
            Extra::Panorama => self.dialog = ask(PhotoAsk::Panorama { crop: true }),
            Extra::Hdr => self.dialog = ask(PhotoAsk::Hdr { align: true, ghosts: true }),
            Extra::SplitScans => {
                let Some((img, dpi, title)) = self.d().map(|d| (d.comp.flatten(&d.doc), d.doc.dpi, stem(&d.title))) else { return };
                let Some(color) = self.d().map(|d| d.doc.color.clone()) else { return };
                let name = x.name();
                self.spawn(name, move || {
                    let v: Vec<PixelBuf> = scans::find(&img).iter().map(|q| scans::cut(&img, q)).collect();
                    Box::new(move |a: &mut App| {
                        if v.is_empty() {
                            a.toast(t("Auf dem Scan waren keine einzelnen Bilder zu erkennen.", "No separate images were found on the scan."));
                        }
                        for (i, p) in v.into_iter().enumerate() {
                            let depth = p.depth();
                            let n = format!("{title} {}", i + 1);
                            let mut d = Document::from_layers(p.w, p.h, dpi, vec![Layer::raster(&n, p, 0, 0)]);
                            (d.depth, d.color) = (depth, color.clone());
                            a.add_doc(d, n, None, t("Aus Scan freistellen", "Crop from Scan"));
                        }
                    })
                });
            }
            Extra::Sky | Extra::Focus => {
                let Some(img) = self.sample_image(true) else { return };
                let m = if x == Extra::Sky { segment::sky(&img) } else { segment::focus(&img) };
                if m.is_blank() {
                    self.toast(if x == Extra::Sky { t("Hier war kein Himmel zu erkennen.", "No sky was found.") } else { t("Hier war kein scharfer Bereich zu erkennen.", "No sharp area was found.") });
                    return;
                }
                self.edit(x.name(), |d, _| {
                    d.selection = Some(Arc::new(m));
                    true
                });
            }
            Extra::Hair => {
                if !self.need_selection() {
                    return;
                }
                let Some(img) = self.sample_image(true) else { return };
                let r = (img.w.min(img.h) as f32 / 40.0).clamp(4.0, 80.0);
                self.edit(x.name(), |d, _| {
                    let Some(s) = &d.selection else { return false };
                    d.selection = Some(Arc::new(segment::matte(s, &img, r)));
                    true
                });
            }
            _ => {}
        }
    }

    // ---- Vorschaudialoge ----

    pub fn develop_ui(&mut self, ui: &mut Ui, v: &mut [f32], areas: usize, raw: &Shared) -> bool {
        let Some(f) = filters::find("develop") else { return false };
        let mut ch = false;
        let mut part = |ui: &mut Ui, title: &str, r: std::ops::Range<usize>, v: &mut [f32]| {
            section(ui, title);
            for i in r {
                let (p, v) = (&f.params[i], &mut v[i]);
                ch |= slider(ui, t(p.de, p.en), v, p.min..=p.max, p.unit).changed();
            }
        };
        ui.spacing_mut().item_spacing.x = 18.0;
        ui.columns(2, |c| {
            c.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = 7.0);
            part(&mut c[0], t("Weißabgleich", "White Balance"), 0..2, v);
            part(&mut c[0], t("Licht", "Light"), 2..8, v);
            part(&mut c[1], t("Farbe und Zeichnung", "Color and Definition"), 8..11, v);
            part(&mut c[1], t("Schärfe und Rauschen", "Sharpness and Noise"), 11..14, v);
            part(&mut c[1], t("Objektiv", "Lens"), 14..17, v);
        });
        ui.spacing_mut().item_spacing.x = 7.0;
        ui.horizontal(|ui| {
            if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                let d = match &raw.0 {
                    Some(p) => io::raw::start_values(p),
                    None => vec![0.0; photo::COUNT],
                };
                v.copy_from_slice(&d);
                ch = true;
            }
            hint(ui, if raw.0.is_some() { t("Rechnet aus den Rohdaten der Kamera, solange das Bild geöffnet ist.", "Works from the camera's raw data while the image is open.") } else { t("Wirkt auf die aktive Ebene.", "Applies to the active layer.") });
        });
        if areas > 0 {
            hint(ui, &t("{} Bereiche aus „Fotos“ wirken mit.", "{} areas from Photos are applied as well.").replace("{}", &areas.to_string()));
        }
        ch
    }

    pub fn gallery_ui(&mut self, ui: &mut Ui, s: &mut Vec<Stage>) -> bool {
        let k = tk();
        let mut ch = false;
        let id = Id::unique("gallery-sel");
        let mut sel = ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(s.len().saturating_sub(1));
        ui.spacing_mut().item_spacing.x = 18.0;
        ui.columns(2, |c| {
            c.iter_mut().for_each(|c| c.spacing_mut().item_spacing.x = 7.0);
            let ui = &mut c[0];
            section(ui, t("Filter, von oben nach unten", "Filters, Top to Bottom"));
            let (mut up, mut del) = (None, None);
            for (i, e) in s.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let n = filters::find(&e.id).map_or(e.id.as_str(), |f| t(f.de, f.en)).to_string();
                    ch |= ui.checkbox(&mut e.on, "").on_hover_text(t("Filter ein- oder ausschalten", "Turn filter on or off")).changed();
                    if ui.add_sized(vec2(158.0, 22.0), Button::selectable(sel == i, &n).truncate()).clicked() {
                        sel = i;
                    }
                    if icon_button(ui, crate::icons::Icon::Up, 20.0, false, t("Nach oben", "Move Up")).clicked() && i > 0 {
                        up = Some(i);
                    }
                    if icon_button(ui, crate::icons::Icon::Trash, 20.0, false, t("Filter entfernen", "Remove Filter")).clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some(i) = up {
                s.swap(i, i - 1);
                (sel, ch) = (i - 1, true);
            }
            if let Some(i) = del {
                s.remove(i);
                (sel, ch) = (sel.min(s.len().saturating_sub(1)), true);
            }
            ui.menu_button(t("Filter hinzufügen", "Add Filter"), |ui| {
                for g in Group::ALL {
                    ui.menu_button(loc(g.name(de())), |ui| {
                        for f in filters::FILTERS.iter().filter(|f| f.group == g) {
                            if ui.button(t(f.de, f.en)).clicked() {
                                s.push(Stage::new(f.id));
                                (sel, ch) = (s.len() - 1, true);
                                ui.close();
                            }
                        }
                    });
                }
            });
            let ui = &mut c[1];
            match s.get_mut(sel) {
                Some(e) => {
                    section(ui, filters::find(&e.id).map_or("", |f| t(f.de, f.en)));
                    ch |= filter_params(ui, &e.id, &mut e.v);
                    if e.v.is_empty() {
                        hint(ui, t("Dieser Filter hat keine Einstellungen.", "This filter has no settings."));
                    }
                }
                None => {
                    ui.label(RichText::new(t("Füge links einen Filter hinzu.", "Add a filter on the left.")).color(k.muted));
                }
            }
        });
        ui.spacing_mut().item_spacing.x = 7.0;
        ui.data_mut(|d| d.insert_temp(id, sel));
        ch
    }

    pub fn calc_ui(&mut self, ui: &mut Ui, c: &mut CalcSet) -> bool {
        let own = self.d().map(|d| d.uid);
        let mut list: Vec<(Option<u64>, &str)> = vec![(None, t("Dieses Bild", "This image"))];
        list.extend(self.docs.iter().filter(|d| Some(d.uid) != own).map(|d| (Some(d.uid), d.title.as_str())));
        let mut ch = false;
        field(ui, t("Quelle", "Source"), |ui| ch |= choice(ui, "calc-doc", &mut c.doc, &list, 160.0));
        if ch {
            c.src = Source { from: From::Merged, plane: Plane::Color, ..c.src };
            let src = c.doc.and_then(|u| self.docs.iter().find(|d| d.uid == u)).map(|s| (s.comp.flatten(&s.doc), s.doc.color.profile()));
            c.other = Shared(src.and_then(|(p, from)| Some(Arc::new(self.d()?.doc.take(&p, &from)))));
        }
        if let Some(d) = self.d() {
            ch |= source_ui(ui, "calc", &mut c.src, &d.doc, c.doc.is_some(), true);
        }
        field(ui, t("Modus", "Mode"), |ui| ch |= blend_combo(ui, "calc-blend", &mut c.mode, false, 160.0));
        ch | slider(ui, t("Deckkraft", "Opacity"), &mut c.opacity, 0.0..=100.0, "%").changed()
    }

    // ---- Abfragen ----

    pub fn photo_ask_ui(&mut self, ui: &mut Ui, a: &mut PhotoAsk) -> End {
        let mut ok = "OK";
        match a {
            PhotoAsk::Align { how } => {
                let list = [
                    (Freedom::Perspective, t("Perspektive", "Perspective")),
                    (Freedom::Similar, t("Verschieben, drehen, skalieren", "Move, Rotate, Scale")),
                    (Freedom::Move, t("Nur verschieben", "Move Only")),
                ];
                field(ui, t("Verfahren", "Method"), |ui| _ = choice(ui, "align-how", how, &list, 170.0));
                hint(ui, t("Die unterste markierte Ebene bleibt liegen, die anderen werden daran ausgerichtet.", "The lowest selected layer stays in place, the others are aligned to it."));
            }
            PhotoAsk::Blend { how, even } => {
                field(ui, t("Verfahren", "Method"), |ui| _ = choice(ui, "blend-how", how, &[(Prefer::Center, t("Panorama", "Panorama")), (Prefer::Sharp, t("Schärfe stapeln", "Stack Focus"))], 170.0));
                ui.checkbox(even, t("Helligkeit und Farbe angleichen", "Match Brightness and Color"));
                hint(ui, t("Das Ergebnis liegt auf einer neuen Ebene, die Vorlagen werden ausgeblendet.", "The result goes to a new layer, the originals are hidden."));
            }
            PhotoAsk::Panorama { crop } => {
                hint(ui, t("Wähle Bilder, die sich zu etwa einem Drittel überlappen. Die Reihenfolge ist egal.", "Choose images that overlap by about a third. The order does not matter."));
                ui.checkbox(crop, t("Leere Ränder abschneiden", "Crop Empty Edges"));
                ok = t("Bilder wählen …", "Choose Images…");
            }
            PhotoAsk::Hdr { align, ghosts } => {
                hint(ui, t("Wähle zwei oder mehr Aufnahmen desselben Motivs mit unterschiedlicher Belichtung. Das Ergebnis hat 32 Bit je Kanal.", "Choose two or more shots of the same subject with different exposures. The result has 32 bits per channel."));
                ui.checkbox(align, t("Aufnahmen ausrichten", "Align Shots"));
                ui.checkbox(ghosts, t("Bewegtes nur aus einer Aufnahme", "Take Moving Objects from One Shot"));
                ok = t("Bilder wählen …", "Choose Images…");
            }
            PhotoAsk::Calc { a, b, mode, opacity, out } => {
                let Some(d) = self.d() else { return End::Cancel };
                section(ui, t("Quelle 1", "Source 1"));
                source_ui(ui, "calc-a", a, &d.doc, false, false);
                section(ui, t("Quelle 2", "Source 2"));
                source_ui(ui, "calc-b", b, &d.doc, false, false);
                section(ui, t("Ergebnis", "Result"));
                field(ui, t("Modus", "Mode"), |ui| _ = blend_combo(ui, "calc-mode", mode, false, 160.0));
                slider(ui, t("Deckkraft", "Opacity"), opacity, 0.0..=100.0, "%");
                field(ui, t("Ausgabe", "Output"), |ui| _ = choice(ui, "calc-out", out, &[(0, t("Neuer Kanal", "New Channel")), (1, t("Auswahl", "Selection")), (2, t("Neues Bild", "New Image"))], 160.0));
            }
        }
        footer(ui, ok, true)
    }

    pub fn photo_ask_done(&mut self, a: PhotoAsk) {
        let title = a.title();
        match a {
            PhotoAsk::Align { how } => self.align_layers(how, title),
            PhotoAsk::Blend { how, even } => self.blend_layers(how, even, title),
            PhotoAsk::Panorama { .. } | PhotoAsk::Hdr { .. } => {
                let v = self.picker().set_title(title).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_files().unwrap_or_default();
                if !v.is_empty() {
                    self.combine_files(v, a);
                }
            }
            PhotoAsk::Calc { a, b, mode, opacity, out } => {
                let Some(d) = self.d() else { return };
                let Some(m) = calc::calculate(&d.doc, &d.comp, &a, &b, mode, opacity / 100.0) else {
                    self.toast(t("Eine der Quellen ist leer.", "One of the sources is empty."));
                    return;
                };
                let (dpi, name) = (d.doc.dpi, stem(&d.title));
                match out {
                    0 => {
                        self.edit(title, |d, _| {
                            let n = format!("{} {}", t("Kanal", "Channel"), d.channels.len() + 1);
                            d.channels.push(Channel { name: n, spot: None, data: Arc::new(m) });
                            true
                        });
                    }
                    1 => {
                        self.edit(title, |d, _| {
                            d.selection = (!m.is_blank()).then(|| Arc::new(m));
                            true
                        });
                    }
                    _ => {
                        let mut doc = Document::from_layers(m.w, m.h, dpi, vec![Layer::raster(title, m.to_pixels(), 0, 0)]);
                        doc.color.mode = Mode::Gray;
                        doc.color.profile = Some(default_for(Mode::Gray));
                        self.add_doc(doc, format!("{name} {title}"), None, title);
                    }
                }
            }
        }
    }

    /// Rechnet auf einer Kopie im Hintergrund. Der Text erscheint danach als Hinweis.
    fn in_background(&mut self, name: &'static str, f: impl FnOnce(&mut Document) -> Result<String, String> + Send + 'static) {
        self.finish_modes();
        let Some(d) = self.d() else { return };
        let (uid, id, mut doc) = (d.uid, d.hist.current().id, d.doc.clone());
        self.spawn(name, move || {
            let r = f(&mut doc);
            Box::new(move |a: &mut App| match r {
                Ok(s) => {
                    a.replace_doc(uid, id, doc, name);
                    if !s.is_empty() {
                        a.toast(s);
                    }
                }
                Err(e) => a.toast(e),
            })
        });
    }
    fn align_layers(&mut self, how: Freedom, name: &'static str) {
        self.in_background(name, move |d| {
            let ids = rasters(d);
            let (at, base) = {
                let px: Vec<&PixelBuf> = ids.iter().filter_map(|i| d.layer(*i)).map(|l| &*l.pixels).collect();
                let l = d.layer(ids[0]).map_or((0, 0), |l| (l.x, l.y));
                (stitch::align(&px, how, Some(0)).0, l)
            };
            let mut lost = 0;
            for (i, h) in ids.iter().zip(at).skip(1) {
                let (Some(h), Some(l)) = (h, d.layer_mut(*i)) else {
                    lost += 1;
                    continue;
                };
                let to = |x: f32, y: f32| [1.0, 0.0, x, 0.0, 1.0, y, 0.0, 0.0, 1.0];
                let q = rect_quad(l.pixels.rect()).map(|p| map(&mul(&to(base.0 as f32, base.1 as f32), &h), p));
                let (p, x, y) = warp_quad(&l.pixels, &q);
                (l.pixels, l.x, l.y) = (Arc::new(p), x, y);
            }
            if lost + 1 == ids.len() {
                return Err(t("Die Ebenen haben zu wenig gemeinsam, um sie auszurichten.", "The layers have too little in common to align them.").into());
            }
            Ok(if lost > 0 { format!("{lost} {}", t("Ebenen passten nicht dazu und blieben liegen.", "layers did not match and stayed in place.")) } else { String::new() })
        });
    }
    fn blend_layers(&mut self, how: Prefer, even: bool, name: &'static str) {
        self.in_background(name, move |d| {
            let ids = rasters(d);
            let v: Vec<Placed> = ids.iter().filter_map(|i| d.layer(*i)).map(|l| Placed { px: (*l.pixels).clone(), x: l.x, y: l.y }).collect();
            let Some((p, x, y)) = stitch::blend(&v, how, even) else { return Err(t("Das Ergebnis wäre zu groß.", "The result would be too large.").into()) };
            for i in &ids {
                if let Some(l) = d.layer_mut(*i) {
                    l.visible = false;
                }
            }
            if let Some(top) = ids.last() {
                d.select_layer(*top);
            }
            d.insert_above_active(Layer::raster(t("Überblendung", "Blend"), p, x, y));
            Ok(String::new())
        });
    }
    /// Panorama oder HDR aus Dateien, das Ergebnis öffnet sich als neues Bild.
    pub fn combine_files(&mut self, files: Vec<PathBuf>, a: PhotoAsk) {
        if files.len() < 2 {
            self.toast(t("Dafür braucht es mindestens zwei Bilder.", "This needs at least two images."));
            return;
        }
        let title = a.title();
        self.spawn(title, move || {
            let r = files.iter().map(|p| load(p)).collect::<Result<Vec<_>, _>>().and_then(|v| match a {
                PhotoAsk::Hdr { align, ghosts } => {
                    let v = if align { stitch::onto_middle(&v) } else { v };
                    let p = stitch::hdr(&v, ghosts).ok_or_else(|| t("Die Aufnahmen sind unterschiedlich groß. Schalte das Ausrichten ein.", "The shots differ in size. Turn on alignment.").to_string())?;
                    Ok((p, 0))
                }
                PhotoAsk::Panorama { crop } => {
                    let v: Vec<PixelBuf> = v.into_iter().map(|p| if p.depth() == 32 { photo::develop(&p, &io::raw::start_values(&p)) } else { p }).collect();
                    let (p, lost) = stitch::panorama(&v).ok_or_else(|| t("Diese Bilder überlappen sich nicht genug für ein Panorama.", "These images do not overlap enough for a panorama.").to_string())?;
                    let r = if crop { stitch::full_part(&p) } else { p.rect() };
                    let mut p = if r.is_empty() || r == p.rect() { p } else { p.crop(r) };
                    if p.depth() == 32 {
                        p.set_depth(16);
                    }
                    Ok((p, lost))
                }
                _ => Err(String::new()),
            });
            let name = files.first().map_or_else(String::new, |p| stem(&file_name(p)));
            Box::new(move |a: &mut App| match r {
                Ok((p, lost)) => {
                    let depth = p.depth();
                    let mut d = Document::from_layers(p.w, p.h, 300.0, vec![Layer::raster(title, p, 0, 0)]);
                    d.depth = depth;
                    let kind = if depth == 32 { "HDR" } else { "Panorama" };
                    a.add_doc(d, format!("{name} {kind}"), None, title);
                    if lost > 0 {
                        a.toast(format!("{lost} {}", t("Bilder passten nicht dazu und fehlen im Panorama.", "images did not match and are missing from the panorama.")));
                    }
                }
                Err(e) => a.error(e),
            })
        });
    }

    // ---- Korrekturpinsel und Stempel in Perspektive ----

    /// Sorgt dafür, dass der Strich in die Maske der passenden Einstellungsebene geht.
    pub fn aim_correction(&mut self) -> bool {
        let i = self.opt.correct;
        let Some((uid, active)) = self.d().map(|d| (d.uid, d.doc.active)) else { return false };
        let same = self.corr == Some((uid, active, i)) && self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| l.mask.is_some());
        if !same {
            let Some((name, adj)) = corrections().into_iter().nth(i) else { return false };
            let ok = self.edit(name, |d, _| {
                let mut l = Layer::new(name, LayerKind::Adjustment(adj));
                let mut m = LayerMask::new(Mask::new(d.width, d.height, 0));
                m.outside = 0;
                l.mask = Some(m);
                d.insert_above_active(l);
                true
            });
            if !ok {
                return false;
            }
            self.corr = self.d().map(|d| (uid, d.doc.active, i));
            self.show_pane(crate::dock::Pane::Properties);
        }
        if let Some(d) = self.dm() {
            d.target = Target::Mask;
        }
        true
    }
    pub fn correct_options(&mut self, ui: &mut Ui) {
        let v = corrections();
        let list: Vec<(usize, &str)> = v.iter().enumerate().map(|(i, c)| (i, c.0)).collect();
        choice(ui, "correct", &mut self.opt.correct, &list, 130.0);
        if ui.add_enabled(self.corr.is_some(), Button::new(t("Neue Korrektur", "New Adjustment"))).on_hover_text(t("Der nächste Strich beginnt eine eigene Einstellungsebene", "The next stroke starts its own adjustment layer")).clicked() {
            self.corr = None;
        }
    }
    /// Bereitet die Quelle so vor, dass sie der Fluchtpunktfläche folgt.
    pub fn clone_in_plane(&mut self, l: &Layer, p: P, heal: bool) -> Option<PaintKind> {
        let Some(from) = self.clone_from else {
            self.toast(t("Zuerst mit gedrückter Alt-Taste eine Quelle anklicken.", "Alt-click a source first."));
            return None;
        };
        let h = plane_map(&self.d()?.plane?);
        let inv = invert(&h)?;
        let off = match (self.opt.aligned, self.plane_off) {
            (true, Some(o)) => o,
            _ => {
                let (a, b) = (map(&inv, from), map(&inv, p));
                [a[0] - b[0], a[1] - b[1]]
            }
        };
        (self.plane_off, self.clone_off) = (Some(off), None);
        let d = self.d()?;
        let img = if self.opt.all_layers { Arc::new(d.comp.render(&d.doc, l.rect())) } else { l.pixels.clone() };
        let to = mul(&mul(&h, &[1.0, 0.0, off[0], 0.0, 1.0, off[1], 0.0, 0.0, 1.0]), &inv);
        let (ox, oy) = (l.x as f32, l.y as f32);
        let side = |m: &[f32; 9], q: P| m[6] * q[0] + m[7] * q[1] + m[8];
        let sign = side(&to, p).signum();
        let source = Arc::new(img.each(&|s| {
            let mut o = s.plane_like(s.w, s.h);
            o.rows(|y, r| {
                for x in 0..r.len() {
                    let q = [x as f32 + 0.5 + ox, y as f32 + 0.5 + oy];
                    if side(&to, q) * sign > 1e-6 {
                        let c = map(&to, q);
                        r.put(x, s.sample(c[0] - ox, c[1] - oy, false));
                    }
                }
            });
            o
        }));
        Some(if heal { PaintKind::Heal { source, dx: 0, dy: 0 } } else { PaintKind::Clone { source, dx: 0, dy: 0 } })
    }
}

/// Markierte Pixelebenen von unten nach oben.
fn rasters(d: &Document) -> Vec<LayerId> {
    d.all_layers().iter().filter(|l| d.selected.contains(&l.id) && l.is_raster() && l.pixels.w > 0 && !l.lock_pixels && !l.lock_position).map(|l| l.id).collect()
}

/// Auswahl von Ebene und Kanal einer Quelle.
fn source_ui(ui: &mut Ui, id: &str, s: &mut Source, d: &Document, foreign: bool, color: bool) -> bool {
    let mut ch = false;
    if !foreign {
        let all = d.all_layers();
        let mut from: Vec<(From, &str)> = vec![(From::Merged, t("Alles Sichtbare", "Merged"))];
        from.extend(all.iter().rev().filter(|l| !matches!(l.kind, LayerKind::Adjustment(_))).map(|l| (From::Layer(l.id), l.name.as_str())));
        field(ui, t("Ebene", "Layer"), |ui| ch |= choice(ui, &format!("{id}-from"), &mut s.from, &from, 160.0));
    }
    let names = match d.color.mode {
        Mode::Cmyk => ["Cyan", "Magenta", t("Gelb", "Yellow")],
        Mode::Lab => [t("Helligkeit", "Lightness"), "a", "b"],
        _ => [t("Rot", "Red"), t("Grün", "Green"), t("Blau", "Blue")],
    };
    let mut list = vec![(Plane::Color, if color { t("Alle Farben", "All Colors") } else { t("Grau", "Gray") })];
    list.extend([Plane::Red, Plane::Green, Plane::Blue].into_iter().zip(names));
    list.push((Plane::Alpha, t("Transparenz", "Transparency")));
    if !foreign {
        if d.selection.is_some() {
            list.push((Plane::Selection, t("Auswahl", "Selection")));
        }
        list.extend(d.channels.iter().enumerate().map(|(i, c)| (Plane::Extra(i), c.name.as_str())));
    }
    field(ui, t("Kanal", "Channel"), |ui| ch |= choice(ui, &format!("{id}-plane"), &mut s.plane, &list, 160.0));
    ch | ui.checkbox(&mut s.invert, t("Umkehren", "Invert")).changed()
}

/// Alle Befehle dieses Moduls, für Tests und Doku.
pub fn commands() -> Vec<Cmd> {
    use Extra::*;
    [Develop, Gallery, Carve, Puppet, PerspWarp, Vanish, AutoAlign, AutoBlend, Panorama, Hdr, ApplyImage, Calculations, SplitScans, Sky, Focus, Hair].map(Cmd::X).to_vec()
}
