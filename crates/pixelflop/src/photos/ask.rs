//! Dialoge des Fotobereichs: Umbenennen, Sammlungen, Übertragen und Ausgabe samt Wasserzeichen.

use super::{Change, Drag, Place, glance, parts};
use crate::app::App;
use crate::dialogs::{Dialog, End, field, footer};
use crate::files::file_name;
use crate::lang::{de, msg, t};
use crate::more::Ask;
use crate::plus::folder;
use crate::theme::tk;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::area::Recipe;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::flat::Format;
use pixelflop_core::output::{Keep, Preset, Size, Watermark};
use pixelflop_core::shelf::{self, Collection, Pattern, Photo};
use pixelflop_core::transform::{Resample, resample};
use std::path::PathBuf;

pub struct Out {
    /// Leer heißt: das geöffnete Bild.
    pub files: Vec<PathBuf>,
    /// Gewählte Vorgabe; nach einer Änderung keine mehr
    pub at: Option<usize>,
    pub p: Preset,
    pub to: Option<PathBuf>,
    pub pattern: Pattern,
    pub name: String,
    base: Option<PixelBuf>,
    seen: Option<(Preset, TextureHandle)>,
}
pub enum PicsAsk {
    Rename { list: Vec<PathBuf>, pattern: Pattern },
    Collect { list: Vec<PathBuf>, into: Option<usize>, name: String, smart: bool },
    /// Welche Reglergruppen übertragen werden
    Paste { list: Vec<PathBuf>, r: Recipe, on: [bool; 5], areas: bool, add: bool },
    Look { name: String, r: Recipe },
    Output(Box<Out>),
    /// Doppelte Fotos, die in den Papierkorb sollen, und ihre Größe zusammen
    Trash { list: Vec<PathBuf>, size: u64 },
    Take(Box<super::stock::TakeAsk>),
}
impl PicsAsk {
    pub fn title(&self) -> &'static str {
        match self {
            PicsAsk::Rename { .. } => t("In Serie umbenennen", "Batch Rename"),
            PicsAsk::Collect { .. } => t("Sammlung", "Collection"),
            PicsAsk::Paste { .. } => t("Entwicklung übertragen", "Transfer Develop Settings"),
            PicsAsk::Look { .. } => t("Vorgabe sichern", "Save Preset"),
            PicsAsk::Output(_) => t("Mit Vorgabe ausgeben", "Output with Preset"),
            PicsAsk::Trash { .. } => t("Doppelte Fotos aufräumen", "Clean Up Duplicates"),
            PicsAsk::Take(_) => t("Kamera/Karte übernehmen", "Import Camera/Card"),
        }
    }
    pub fn width(&self) -> f32 {
        match self {
            PicsAsk::Output(_) => 700.0,
            PicsAsk::Rename { .. } | PicsAsk::Trash { .. } => 460.0,
            PicsAsk::Take(_) => 440.0,
            _ => 340.0,
        }
    }
}

fn number(ui: &mut Ui, v: &mut u32, r: std::ops::RangeInclusive<u32>, unit: &str) {
    ui.add_sized(vec2(90.0, 24.0), DragValue::new(v).range(r).suffix(unit));
}
pub(super) fn pattern_ui(ui: &mut Ui, p: &mut Pattern) {
    field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(&mut p.text).desired_width(200.0)));
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for (w, n) in [("{nr}", t("Nummer", "Number")), ("{datum}", t("Datum", "Date")), ("{zeit}", t("Uhrzeit", "Time")), ("{name}", t("Alter Name", "Old Name")), ("{kamera}", t("Kamera", "Camera")), ("{titel}", t("Titel", "Title"))] {
            if ui.small_button(n).on_hover_text(w).clicked() {
                p.text += w;
            }
        }
    });
    if ["{nr}", "{no}", "{n}"].iter().any(|w| p.text.to_lowercase().contains(w)) {
        field(ui, t("Beginnt bei", "Starts at"), |ui| number(ui, &mut p.start, 0..=999_999, ""));
        field(ui, t("Stellen", "Digits"), |ui| _ = ui.add_sized(vec2(90.0, 24.0), DragValue::new(&mut p.digits).range(1..=9)));
    }
}

impl App {
    fn pics_dialog(&mut self, a: PicsAsk) {
        self.dialog = Some(Dialog::Ask(Ask::Pics(a)));
    }
    /// Markierte Fotos oder ein Hinweis, dass welche fehlen.
    fn pics_chosen(&mut self) -> Option<Vec<PathBuf>> {
        let v = self.pics.chosen();
        if v.is_empty() {
            self.toast(t("Dafür erst Fotos markieren.", "Select photos first."));
            return None;
        }
        Some(v)
    }
    pub fn ask_rename(&mut self) {
        if let Some(list) = self.pics_chosen() {
            let pattern = self.set.photo.pattern.clone();
            self.pics_dialog(PicsAsk::Rename { list, pattern });
        }
    }
    pub fn ask_collect(&mut self) {
        let list = self.pics.chosen();
        let smart = list.is_empty();
        self.pics_dialog(PicsAsk::Collect { list, into: None, name: String::new(), smart });
    }
    pub fn ask_paste(&mut self) {
        let Some(r) = self.pics.clip.clone() else {
            return self.toast(t("Kopiere zuerst die Entwicklung eines Fotos.", "Copy the develop settings of a photo first."));
        };
        if let Some(list) = self.pics_chosen() {
            self.pics_dialog(PicsAsk::Paste { list, areas: !r.areas.is_empty(), r, on: [true; 5], add: false });
        }
    }
    pub fn ask_output(&mut self) {
        let Some(files) = self.pics_chosen() else { return };
        let base = self.pics.photo(&files[0]).and_then(|p| {
            let dev = p.side.as_ref().and_then(|s| s.develop.clone());
            let img = match dev {
                Some(v) => shelf::picture(&p.path, &std::fs::read(&p.path).ok()?, Some(&v), 900).ok()?.0,
                None => glance(&p.path, p.changed, None)?.1,
            };
            Some(img)
        });
        self.output_dialog(files, base);
    }
    /// Dasselbe für das geöffnete Bild.
    pub fn output_doc(&mut self) {
        let Some(d) = self.d() else { return };
        let (b, setup) = d.comp.output(&d.doc);
        let b = pixelflop_core::color::to_srgb(b, &setup);
        let k = 900.0 / b.w.max(b.h) as f32;
        let n = |v: u32| ((v as f32 * k) as u32).max(1);
        let mut b = if k < 1.0 { resample(&b, n(b.w), n(b.h), Resample::Bilinear) } else { b };
        b.set_depth(8);
        self.output_dialog(vec![], Some(b));
    }
    fn output_dialog(&mut self, files: Vec<PathBuf>, base: Option<PixelBuf>) {
        let id = Id::unique("last-output");
        let last: Option<(usize, Option<PathBuf>)> = self.ctx.data(|d| d.get_temp(id));
        let all = self.set.photo.presets();
        let (at, to) = last.unwrap_or_default();
        let at = at.min(all.len() - 1);
        self.pics_dialog(PicsAsk::Output(Box::new(Out { files, at: Some(at), p: all[at].clone(), to, pattern: Pattern { text: "{name}".into(), ..Default::default() }, name: String::new(), base, seen: None })));
    }

    pub fn pics_ask_ui(&mut self, ui: &mut Ui, a: &mut PicsAsk) -> End {
        match a {
            PicsAsk::Rename { list, pattern } => {
                pattern_ui(ui, pattern);
                let photos: Vec<&Photo> = list.iter().filter_map(|p| self.pics.photo(p)).collect();
                let plan = shelf::plan(&photos, pattern);
                section(ui, t("Vorschau", "Preview"));
                ScrollArea::vertical().max_height(190.0).auto_shrink([false, true]).show_rows(ui, 17.0, plan.len(), |ui, r| {
                    for (a, b) in &plan[r] {
                        ui.add(Label::new(RichText::new(format!("{}  →  {}", file_name(a), file_name(b))).size(11.5).color(if a == b { tk().muted } else { tk().text })).truncate());
                    }
                });
                hint(ui, t("RAW und JPEG derselben Aufnahme behalten den gleichen Namen. Rückgängig machen ist möglich.", "RAW and JPEG of the same shot keep the same name. This can be undone."));
                footer(ui, t("Umbenennen", "Rename"), plan.iter().any(|(a, b)| a != b))
            }
            PicsAsk::Collect { list, into, name, smart } => {
                dot_value(ui, smart, false, format!("{} ({})", t("Markierte Fotos aufnehmen", "Add the selected photos"), list.len()));
                dot_value(ui, smart, true, t("Klug: alles, was zum jetzigen Filter passt", "Smart: everything that matches the current filter"));
                ui.add_space(6.0);
                if !*smart {
                    let mut opts = vec![(None, t("Neue Sammlung", "New Collection"))];
                    opts.extend(self.pics.cols.iter().enumerate().filter(|c| c.1.rule.is_none()).map(|(i, c)| (Some(i), c.name.as_str())));
                    field(ui, t("Ziel", "Target"), |ui| _ = choice(ui, "collect-into", into, &opts, 180.0));
                }
                let new = *smart || into.is_none();
                if new {
                    field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(180.0)));
                }
                if *smart {
                    hint(ui, t("Sucht in den Ordnern der linken Spalte, samt Unterordnern.", "Searches the folders in the left column, including subfolders."));
                }
                footer(ui, "OK", if *smart { !name.trim().is_empty() && !self.set.photo.folders.is_empty() } else { !list.is_empty() && (!new || !name.trim().is_empty()) })
            }
            PicsAsk::Paste { list, r, on, areas, add } => {
                hint(ui, &format!("{} {}", list.len(), t("Fotos bekommen diese Einstellungen. Die Originale bleiben unverändert.", "photos get these settings. The originals stay unchanged.")));
                ui.add_space(4.0);
                for (i, (n, _)) in parts().into_iter().enumerate() {
                    tick(ui, &mut on[i], n);
                }
                if !r.areas.is_empty() {
                    tick(ui, areas, format!("{} ({})", t("Bereiche", "Areas"), r.areas.len()));
                    ui.add_enabled_ui(*areas, |ui| ui.indent("bereiche", |ui| tick(ui, add, t("Vorhandene Bereiche behalten", "Keep existing areas"))));
                }
                footer(ui, t("Übertragen", "Transfer"), on.contains(&true) || *areas)
            }
            PicsAsk::Look { name, .. } => {
                field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(180.0)));
                footer(ui, "OK", !name.trim().is_empty())
            }
            PicsAsk::Output(o) => self.output_ui(ui, o),
            PicsAsk::Trash { list, size } => self.trash_ui(ui, list, *size),
            PicsAsk::Take(a) => self.take_ui(ui, a),
        }
    }
    fn output_ui(&mut self, ui: &mut Ui, o: &mut Out) -> End {
        let k = tk();
        let before = o.p.clone();
        ui.columns(2, |c| {
            let ui = &mut c[0];
            let all = self.set.photo.presets();
            let own = self.set.photo.outputs.len();
            field(ui, t("Vorgabe", "Preset"), |ui| {
                ComboBox::from_id_salt("output-preset").selected_text(o.at.and_then(|i| all.get(i)).map_or(t("Eigene Werte", "Custom"), |p| p.name.as_str())).width(170.0).show_ui(ui, |ui| {
                    for (i, p) in all.iter().enumerate() {
                        if ui.selectable_label(o.at == Some(i), &p.name).clicked() {
                            // Das Wasserzeichen bleibt, wenn die neue Vorgabe keines mitbringt.
                            let mark = o.p.mark.take();
                            o.p = p.clone();
                            o.p.mark = o.p.mark.take().or(mark);
                            o.at = Some(i);
                        }
                    }
                });
                if let Some(i) = o.at.filter(|i| *i < own) {
                    if icon_button(ui, crate::icons::Icon::Trash, 24.0, false, t("Vorgabe löschen", "Delete Preset")).clicked() {
                        self.set.photo.outputs.remove(i);
                        self.set.save();
                        o.at = None;
                    }
                }
            });
            let p = &mut o.p;
            field(ui, t("Format", "Format"), |ui| _ = choice(ui, "output-format", &mut p.format, &[(Format::Jpeg, "JPEG"), (Format::Png, "PNG"), (Format::WebP, "WebP"), (Format::Tiff, "TIFF")], 110.0));
            if p.format == Format::Jpeg {
                let mut q = p.quality as f32;
                if slider(ui, t("Güte", "Quality"), &mut q, 1.0..=100.0, "").changed() {
                    p.quality = q.round() as u8;
                }
                let mut on = p.limit.is_some();
                ui.horizontal(|ui| {
                    if tick(ui, &mut on, t("Höchstens", "At most")).changed() {
                        p.limit = on.then_some(500);
                    }
                    if let Some(l) = &mut p.limit {
                        number(ui, l, 20..=50_000, " KB");
                    }
                });
            }
            let mut kind = match p.size { Size::Keep => 0, Size::Long(_) => 1, Size::Box(_) => 2, Size::Paper { .. } => 3 };
            field(ui, t("Größe", "Size"), |ui| {
                if choice(ui, "output-size", &mut kind, &[(0, t("Volle Größe", "Full Size")), (1, t("Längere Seite", "Longer Side")), (2, t("Höchstmaße", "Maximum Size")), (3, t("Papier", "Paper"))], 130.0) {
                    p.size = match kind { 0 => Size::Keep, 1 => Size::Long(2048), 2 => Size::Box([1920, 1080]), _ => Size::Paper { mm: [100.0, 150.0], dpi: 300.0 } };
                }
            });
            match &mut p.size {
                Size::Keep => {}
                Size::Long(n) => field(ui, "", |ui| number(ui, n, 16..=30_000, " px")),
                Size::Box(b) => field(ui, "", |ui| b.iter_mut().for_each(|v| number(ui, v, 16..=30_000, " px"))),
                Size::Paper { mm, dpi } => {
                    field(ui, "", |ui| mm.iter_mut().for_each(|v| _ = ui.add_sized(vec2(80.0, 24.0), DragValue::new(v).range(10.0..=2000.0).suffix(" mm"))));
                    field(ui, t("Auflösung", "Resolution"), |ui| _ = ui.add_sized(vec2(90.0, 24.0), DragValue::new(dpi).range(36.0..=1200.0).suffix(" dpi")));
                }
            }
            if p.size != Size::Keep {
                tick(ui, &mut p.grow, t("Kleinere Bilder vergrößern", "Enlarge smaller images"));
            }
            field(ui, t("Schärfen", "Sharpen"), |ui| _ = choice(ui, "output-sharpen", &mut p.sharpen, &[(0, t("Aus", "Off")), (1, t("Leicht", "Light")), (2, t("Mittel", "Medium")), (3, t("Stark", "Strong"))], 110.0));
            field(ui, t("Angaben", "Metadata"), |ui| _ = choice(ui, "output-keep", &mut p.keep, &[(Keep::All, t("Alle", "All")), (Keep::NoPlace, t("Ohne Aufnahmeort", "Without Location")), (Keep::Rights, t("Nur Urheber", "Author Only")), (Keep::Nothing, t("Keine", "None"))], 150.0));
            tick(ui, &mut p.srgb, t("Farben nach sRGB umrechnen", "Convert colors to sRGB"));
            section(ui, t("Ablage", "Destination"));
            folder(ui, t("Ordner", "Folder"), t("Ordner für die Ausgabe", "Output Folder"), &mut o.to);
            if o.to.is_none() && !o.files.is_empty() {
                hint(ui, t("Ohne Ordner landen die Dateien neben den Originalen.", "Without a folder, the files are saved next to the originals."));
            }
            if !o.files.is_empty() {
                pattern_ui(ui, &mut o.pattern);
            }

            let ui = &mut c[1];
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 210.0), Sense::hover());
            ui.painter().rect(r, k.rad(0.6), k.panel3, Stroke::new(1.0, k.border), StrokeKind::Inside);
            if let Some(b) = &o.base {
                let p = Preset { size: Size::Keep, ..o.p.clone() };
                if o.seen.as_ref().is_none_or(|s| s.0 != p) && !ui.input(|i| i.pointer.any_down() && o.seen.is_some() && i.pointer.delta() != Vec2::ZERO) {
                    let logo = super::logo(&p).ok().flatten();
                    let mut q = p.render(b, &Default::default(), logo.as_ref());
                    q.set_depth(8);
                    let tex = ui.load_texture("ausgabe", ColorImage::from_rgba_unmultiplied([q.w as usize, q.h as usize], &q.data), TextureOptions::LINEAR);
                    o.seen = Some((p, tex));
                }
                if let Some((_, tex)) = &o.seen {
                    let s = tex.resolution_vec2();
                    let q = Rect::from_center_size(r.center(), s * ((r.width() - 12.0) / s.x).min((r.height() - 12.0) / s.y));
                    ui.painter().image(tex.id(), q, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
                }
            }
            section(ui, t("Wasserzeichen", "Watermark"));
            let mut on = o.p.mark.is_some();
            if tick(ui, &mut on, t("Wasserzeichen einsetzen", "Add Watermark")).changed() {
                o.p.mark = on.then(Watermark::default);
            }
            if let Some(m) = &mut o.p.mark {
                ui.horizontal(|ui| {
                    if ui.selectable_label(m.image.is_none(), t("Text", "Text")).clicked() {
                        m.image = None;
                    }
                    if ui.selectable_label(m.image.is_some(), t("Bild …", "Image…")).clicked() {
                        if let Some(f) = rfd::FileDialog::new().set_title(t("Bild für das Wasserzeichen", "Watermark Image")).add_filter(t("Bilder", "Images"), &["png", "svg", "webp", "tif", "tiff", "jpg", "jpeg"]).pick_file() {
                            m.image = Some(f);
                        }
                    }
                });
                match &m.image {
                    Some(f) => hint(ui, &file_name(f)),
                    None => {
                        ui.add(TextEdit::singleline(&mut m.text).desired_width(f32::INFINITY));
                        ui.horizontal(|ui| {
                            let name = if m.family.is_empty() { t("Schrift", "Font").to_string() } else { m.family.clone() };
                            if let Some(f) = font_button(ui, "mark-font", &name, 140.0, None, pixelflop_core::text::families()) {
                                m.family = f;
                            }
                            ui.toggle_value(&mut m.bold, RichText::new("B").strong()).on_hover_text(t("Fett", "Bold"));
                            color_button(ui, &mut m.color, false, t("Farbe", "Color"));
                        });
                    }
                }
                slider(ui, t("Breite", "Width"), &mut m.size, 2.0..=100.0, "%");
                slider(ui, t("Deckkraft", "Opacity"), &mut m.opacity, 0.0..=100.0, "%");
                slider(ui, t("Randabstand", "Margin"), &mut m.margin, 0.0..=30.0, "%");
                slider(ui, t("Winkel", "Angle"), &mut m.angle, -90.0..=90.0, "°");
                ui.horizontal(|ui| {
                    // Neun Plätze zum Anklicken.
                    let (r, _) = ui.allocate_exact_size(vec2(66.0, 48.0), Sense::hover());
                    ui.painter().rect_stroke(r, 3.0, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                    for i in 0..9u8 {
                        let q = Rect::from_min_size(r.min + vec2((i % 3) as f32 * 22.0, (i / 3) as f32 * 16.0), vec2(22.0, 16.0));
                        let s = ui.interact(q, ui.scope_id().with(("platz", i)), Sense::click());
                        let cur = m.at == [i % 3, i / 3] && !m.tile;
                        s.widget_info(|| WidgetInfo::selected(Role::Button, true, cur, format!("{} {}", t("Platz", "Position"), i + 1)));
                        ui.painter().circle_filled(q.center(), if cur { 5.0 } else { 2.5 }, if cur { k.accent } else if s.hovered() { k.text } else { k.muted });
                        if s.clicked() {
                            (m.at, m.tile) = ([i % 3, i / 3], false);
                        }
                    }
                    ui.vertical(|ui| {
                        tick(ui, &mut m.tile, t("Über das ganze Bild", "Across the whole image"));
                        tick(ui, &mut m.shadow, t("Schatten", "Shadow"));
                    });
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut o.name).hint_text(t("Name der Vorgabe", "Preset name")).desired_width(150.0));
                if ui.add_enabled_ui(!o.name.trim().is_empty(), |ui| crate::widgets::primary(ui, t("Sichern", "Save"))).inner.clicked() {
                    let p = Preset { name: o.name.trim().into(), ..o.p.clone() };
                    let v = &mut self.set.photo.outputs;
                    v.retain(|q| q.name != p.name);
                    v.push(p);
                    o.at = Some(v.len() - 1);
                    o.name.clear();
                    self.set.save();
                }
            });
        });
        if o.p != before && o.at.is_some_and(|i| self.set.photo.presets().get(i).is_none_or(|p| Preset { mark: None, ..p.clone() } != Preset { mark: None, ..o.p.clone() })) {
            o.at = None;
        }
        footer(ui, t("Ausgeben", "Export"), !o.files.is_empty() || o.to.is_some())
    }

    pub fn pics_ask_done(&mut self, a: PicsAsk) {
        match a {
            PicsAsk::Trash { .. } => self.trash_twins(),
            PicsAsk::Take(a) => self.take_now(&a),
            PicsAsk::Rename { list, pattern } => {
                let photos: Vec<&Photo> = list.iter().filter_map(|p| self.pics.photo(p)).collect();
                let plan = shelf::plan(&photos, &pattern);
                self.set.photo.pattern = pattern;
                self.set.save();
                self.photo_rename(plan);
            }
            PicsAsk::Collect { list, into, name, smart } => {
                let name = name.trim().to_string();
                if smart {
                    let c = Collection { name, files: vec![], rule: Some((self.set.photo.folders.clone(), self.pics.filter.clone())) };
                    self.pics.cols.push(c);
                } else if let Some(c) = into.and_then(|i| self.pics.cols.get_mut(i)) {
                    for p in list {
                        if !c.files.contains(&p) {
                            c.files.push(p);
                        }
                    }
                } else {
                    self.pics.cols.push(Collection { name, files: list, rule: None });
                }
                self.pics.save_cols();
                if matches!(self.pics.place, Place::Collection(_)) {
                    self.photo_reload();
                }
                self.toast(t("Sammlung gesichert.", "Collection saved."));
            }
            PicsAsk::Paste { list, r, on, areas, add } => {
                let which = parts().into_iter().zip(on).filter(|p| p.1).flat_map(|p| p.0.1).collect();
                let areas = match (areas, add) {
                    (false, _) => Change::Keep,
                    (true, true) => Change::More(r.areas),
                    (true, false) => Change::All(r.areas),
                };
                self.photo_change(list, Drag { v: r.v, which, from: None, areas });
            }
            PicsAsk::Look { name, r } => {
                let name = name.trim().to_string();
                self.set.photo.looks.retain(|l| l.0 != name);
                self.set.photo.looks.push((name, r));
                self.set.save();
            }
            PicsAsk::Output(o) => {
                let o = *o;
                if let Some(at) = o.at {
                    self.ctx.data_mut(|d| d.insert_temp(Id::unique("last-output"), (at, o.to.clone())));
                }
                if o.files.is_empty() {
                    if let Some(to) = o.to {
                        self.output_doc_now(o.p, to);
                    }
                } else {
                    self.photo_output(o.files, o.p, o.to, o.pattern);
                }
            }
        }
    }
    fn output_doc_now(&mut self, p: Preset, to: PathBuf) {
        let Some(d) = self.d() else { return };
        let (b, setup) = d.comp.output(&d.doc);
        let (dpi, info, title) = (d.doc.dpi, d.doc.info.clone(), crate::files::stem(&d.title));
        self.spawn(t("Ausgabe", "Output"), move || {
            let r = super::logo(&p).and_then(|l| p.encode(&b, &setup, dpi, &info, l.as_ref()).map_err(|e| msg(e.message(de())).to_string())).and_then(|b| {
                let f = crate::actions::free_name(&to, &title, p.format.ext());
                pixelflop_core::io::write_atomic(&f, &b).map(|()| f).map_err(|e| msg(e.message(de())).to_string())
            });
            Box::new(move |a: &mut App| match r {
                Ok(f) => a.toast(format!("{} {}", t("Gesichert:", "Saved:"), file_name(&f))),
                Err(e) => a.error(e),
            })
        });
    }
}
