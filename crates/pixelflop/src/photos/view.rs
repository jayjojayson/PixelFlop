//! Oberfläche des Fotobereichs: Ordner, Übersicht, Einzelbild, Vergleich, Angaben und Diaschau.

use super::{Change, Drag, Half, Job, Place, View, parts};
use crate::app::App;
use crate::commands::{Cmd, menu_item};
use crate::system::{recent, sub};
use crate::files::file_name;
use crate::icons::{self, Icon};
use crate::lang::{Lang, lang, t};
use crate::layout::{area_frame, backdrop};
use crate::more::Extra;
use crate::mouse;
use crate::theme::{Theme, semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::area::Recipe;
use pixelflop_core::filters;
use pixelflop_core::meta::Side;
use pixelflop_core::photo;
use pixelflop_core::shelf::{self, Kind, Photo, Sort, Which};
use std::path::{Path, PathBuf};

/// Farben der Marken; Platz 0 heißt keine.
pub const COLORS: [Color32; 6] = [Color32::TRANSPARENT, Color32::from_rgb(226, 72, 72), Color32::from_rgb(236, 190, 52), Color32::from_rgb(72, 180, 96), Color32::from_rgb(74, 138, 236), Color32::from_rgb(160, 98, 220)];
const GOLD: Color32 = Color32::from_rgb(245, 178, 40);
pub fn label_name(i: u8) -> &'static str {
    [t("Keine Farbe", "No color"), t("Rot", "Red"), t("Gelb", "Yellow"), t("Grün", "Green"), t("Blau", "Blue"), t("Lila", "Purple")][i.min(5) as usize]
}

fn star(p: &Painter, c: Pos2, r: f32, color: Color32, full: bool) {
    let q: Vec<Pos2> = (0..10).map(|i| c + Vec2::angled(-std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0) * if i % 2 == 0 { r } else { r * 0.45 }).collect();
    if full {
        let mut m = Mesh::default();
        m.colored_vertex(c, color);
        q.iter().for_each(|v| m.colored_vertex(*v, color));
        (0..10).for_each(|i| m.add_triangle(0, 1 + i, 1 + (i + 1) % 10));
        p.add(m);
    } else {
        p.add(Shape::closed_line(q, Stroke::new(1.1, color)));
    }
}
/// Fünf Sterne zum Anklicken; ein Klick auf den letzten nimmt ihn zurück.
fn stars(ui: &mut Ui, v: u8, size: f32, least: bool) -> Option<u8> {
    let k = tk();
    let mut out = None;
    ui.spacing_mut().item_spacing.x = 1.0;
    for i in 1..=5u8 {
        let (r, s) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
        let tip = if least { format!("{} {i}", t("Mindestens so viele Sterne:", "At least this many stars:")) } else { format!("{i} {}", if i == 1 { t("Stern", "star") } else { t("Sterne", "stars") }) };
        s.widget_info(|| WidgetInfo::selected(Role::Button, true, i <= v, &tip));
        star(ui.painter(), r.center(), size * 0.42, if i <= v { GOLD } else if s.hovered() { k.text } else { k.muted }, i <= v);
        if s.on_hover_text(tip).clicked() {
            out = Some(if i == v { i - 1 } else { i });
        }
    }
    out
}
fn dot(ui: &mut Ui, i: u8, on: bool) -> Response {
    let k = tk();
    let (r, s) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
    let n = label_name(i);
    s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, n));
    if i == 0 {
        ui.painter().circle_stroke(r.center(), 6.0, Stroke::new(1.2, k.muted));
        ui.painter().line_segment([r.center() - vec2(4.0, -4.0), r.center() + vec2(4.0, -4.0)], Stroke::new(1.2, k.muted));
    } else {
        ui.painter().circle_filled(r.center(), 6.0, COLORS[i as usize]);
    }
    if on || s.hovered() {
        ui.painter().circle_stroke(r.center(), 8.5, Stroke::new(1.5, if on { k.text } else { k.border2 }));
    }
    s.on_hover_text(n)
}
fn fit(size: Vec2, r: Rect) -> Rect {
    let k = (r.width() / size.x.max(1.0)).min(r.height() / size.y.max(1.0));
    Rect::from_center_size(r.center(), size * k)
}
const UV: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };

pub fn exposure_text(s: &pixelflop_core::meta::Shot) -> String {
    let mut v = vec![];
    if s.time > 0.0 {
        v.push(if s.time < 0.4 { format!("1/{:.0} s", 1.0 / s.time) } else { format!("{} s", (s.time * 10.0).round() / 10.0) });
    }
    if s.aperture > 0.0 {
        v.push(format!("f/{}", (s.aperture * 10.0).round() / 10.0));
    }
    if s.iso > 0 {
        v.push(format!("ISO {}", s.iso));
    }
    if s.focal > 0.0 {
        v.push(format!("{} mm", s.focal.round()));
    }
    v.join("  ·  ")
}

/// Folge eines Klicks im Raster; ausgeführt wird erst nach dem Zeichnen.
enum Pick {
    One(PathBuf, Modifiers),
    Open(PathBuf),
    Group(PathBuf),
    /// Stapel aus Original und Fassungen auf- oder zuklappen
    Fold(PathBuf),
    Rate(PathBuf, u8),
}

impl App {
    pub fn photos_layout(&mut self, ui: &mut Ui, busy: bool) {
        let k = tk();
        let g = k.gap as i8;
        self.pics.collect(&self.ctx.clone());
        if self.pics.stale && !ui.input(|i| i.pointer.any_down()) {
            self.pics.arrange(&self.set.photo);
        }
        let mut want = vec![];
        if !self.ui.panels_hidden {
            Panel::left("photo-places").resizable(true).show_separator_line(k.lines).default_size(210.0).size_range(150.0..=380.0).frame(area_frame(k.panel, Margin { left: g, right: 0, top: g, bottom: g })).show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| self.photo_places(ui)));
            });
            if self.pics.twins.is_none() {
            Panel::right("photo-info").resizable(true).show_separator_line(k.lines).default_size(290.0).size_range(240.0..=460.0).frame(area_frame(k.panel, Margin { left: 0, right: g, top: g, bottom: g })).show(ui, |ui| {
                if busy {
                    ui.disable();
                }
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| Frame::new().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| self.photo_info(ui)));
            });
            }
        }
        CentralPanel::default().frame(Frame::new().outer_margin(Margin::same(g))).show(ui, |ui| {
            if busy {
                ui.disable();
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            let h = 40.0 * k.density;
            if self.pics.twins.is_some() {
                backdrop(ui.painter(), ui.available_rect_before_wrap());
                return self.twins_view(ui, &mut want);
            }
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
            ui.painter().rect_filled(r, if k.gap > 0.0 { k.rad(0.9) } else { CornerRadius::ZERO }, k.bar2);
            let mut bar = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            ScrollArea::horizontal().scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden).show(&mut bar, |ui| ui.horizontal_centered(|ui| self.photo_bar(ui)));
            let area = ui.available_rect_before_wrap();
            backdrop(ui.painter(), area);
            if self.pics.place == Place::Nothing || self.pics.all.is_empty() && !self.pics.scanning {
                self.photo_empty(ui, area);
            } else {
                match self.pics.view {
                    View::Grid => self.photo_grid(ui, &mut want),
                    View::Single => {
                        let v: Vec<PathBuf> = self.pics.cur.clone().into_iter().collect();
                        self.photo_big(ui, area, &v, &mut want);
                    }
                    View::Compare => {
                        let v = self.pics.sel.clone();
                        self.photo_big(ui, area, &v, &mut want);
                    }
                }
            }
        });
        // Danach alles andere, damit Blättern und Suchen nicht warten müssen.
        if want.len() < 40 {
            for i in 0..self.pics.shown.len() {
                let i = self.pics.shown[i];
                if self.pics.all[i].facts.is_none() && !self.pics.failed(&self.pics.all[i].path.clone()) {
                    self.pics.small_tex(i, &mut want);
                    if want.len() > 80 {
                        break;
                    }
                }
            }
            for i in 0..self.pics.all.len() {
                if want.len() > 80 {
                    break;
                }
                if self.pics.all[i].facts.is_none() && !self.pics.failed(&self.pics.all[i].path.clone()) {
                    self.pics.small_tex(i, &mut want);
                }
            }
        }
        if let Some(p) = self.pics.need.take() {
            self.pics.big_tex(&p, 1024, &mut want);
        }
        self.slideshow(ui, &mut want);
        self.pics.order(want);
    }

    fn photo_empty(&mut self, ui: &mut Ui, r: Rect) {
        let k = tk();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(Rect::from_center_size(r.center(), vec2(420.0f32.min(r.width()), 270.0))).layout(Layout::top_down(Align::Center)));
        let (i, _) = ui.allocate_exact_size(Vec2::splat(54.0), Sense::hover());
        icons::paint(ui.painter(), i, Icon::Image, k.accent2);
        ui.add_space(10.0);
        let empty = self.pics.place != Place::Nothing;
        ui.label(RichText::new(if empty { t("Hier sind keine Bilder", "No images here") } else { t("Fotos ansehen, bewerten und entwickeln", "View, rate and develop photos") }).font(semibold(17.0)));
        ui.add_space(6.0);
        ui.label(RichText::new(t("Die Originale bleiben unverändert. Bewertungen und Einstellungen liegen in kleinen Dateien daneben.", "The originals stay unchanged. Ratings and settings are kept in small files next to them.")).color(k.muted));
        ui.add_space(14.0);
        if primary(&mut ui, t("Ordner öffnen …", "Open Folder…")).clicked() {
            self.run(Cmd::X(Extra::PicsFolder));
        }
        ui.add_space(8.0);
        if ui.button(Extra::PicsTake.name()).clicked() {
            self.run(Cmd::X(Extra::PicsTake));
        }
    }

    // ---- Linke Spalte ----

    fn photo_places(&mut self, ui: &mut Ui) {
        let k = tk();
        let row = |ui: &mut Ui, icon: Icon, name: &str, on: bool, deep: usize| {
            let (r, s) = ui.allocate_exact_size(vec2(ui.available_width(), 25.0 * k.density), Sense::click());
            s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
            if on || s.hovered() {
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else { k.panel3 });
            }
            let x = r.min.x + 6.0 + deep as f32 * 13.0;
            let c = if on { k.accent2 } else { k.text };
            icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 8.0, r.center().y), Vec2::splat(15.0)), icon, c);
            let job = text::LayoutJob::simple_singleline(name.into(), FontId::proportional(12.5), c);
            let g = ui.painter().layout_job(text::LayoutJob { wrap: text::TextWrapping::truncate_at_width((r.max.x - x - 26.0).max(10.0)), ..job });
            ui.painter().galley(pos2(x + 21.0, r.center().y - g.size().y / 2.0), g, c);
            s
        };
        let (mut go, mut gone, mut cmd, mut drop_col) = (None, None, None, None);
        ui.spacing_mut().item_spacing.y = 1.0;
        section(ui, t("Ordner", "Folders"));
        let here = if let Place::Folder(d) = &self.pics.place { Some(d.clone()) } else { None };
        for (i, d) in self.set.photo.folders.iter().enumerate() {
            let s = row(ui, Icon::Folder, &file_name(d), here.as_ref() == Some(d), 0).on_hover_text(d.display().to_string());
            if s.clicked() {
                go = Some(Place::Folder(d.clone()));
            }
            s.context_menu(|ui| {
                if ui.button(t("Aus der Liste nehmen", "Remove from List")).clicked() {
                    gone = Some(i);
                }
            });
            // Weg vom gemerkten Ordner zum gezeigten und dessen Unterordner.
            let Some(h) = here.as_ref().filter(|h| h.starts_with(d)) else { continue };
            let mut way: Vec<&Path> = h.ancestors().take_while(|a| *a != d.as_path()).collect();
            way.reverse();
            for (n, a) in way.iter().enumerate() {
                if row(ui, Icon::Folder, &file_name(a), *a == h.as_path(), n + 1).clicked() {
                    go = Some(Place::Folder(a.to_path_buf()));
                }
            }
            for s in &self.pics.subs {
                if row(ui, Icon::Folder, &file_name(s), false, way.len() + 1).clicked() {
                    go = Some(Place::Folder(s.clone()));
                }
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if primary(ui, t("Ordner öffnen …", "Open Folder…")).clicked() {
                cmd = Some(Extra::PicsFolder);
            }
        });
        ui.add_space(3.0);
        for (x, s) in [(Extra::PicsTake, Extra::PicsTake.name()), (Extra::PicsTwins, t("Doppelte finden", "Find Duplicates"))] {
            if ui.button(s).on_hover_text(x.name()).clicked() {
                cmd = Some(x);
            }
            ui.add_space(3.0);
        }
        if tick(ui, &mut self.set.photo.deep, t("Unterordner einbeziehen", "Include subfolders")).changed() {
            self.set.save();
            cmd = Some(Extra::PicsReload);
        }
        section(ui, t("Sammlungen", "Collections"));
        for (i, c) in self.pics.cols.iter().enumerate() {
            let s = row(ui, if c.rule.is_some() { Icon::Search } else { Icon::Star }, &c.name, self.pics.place == Place::Collection(i), 0);
            let s = s.on_hover_text(if c.rule.is_some() { t("Kluge Sammlung: zeigt immer, was gerade zum Filter passt", "Smart collection: always shows what currently matches the filter").to_string() } else { format!("{} {}", c.files.len(), t("Fotos", "photos")) });
            if s.clicked() {
                go = Some(Place::Collection(i));
            }
            s.context_menu(|ui| {
                if ui.button(t("Sammlung löschen", "Delete Collection")).clicked() {
                    drop_col = Some(i);
                }
            });
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Zur Sammlung hinzufügen …", "Add to Collection…")).clicked() {
                cmd = Some(Extra::PicsCollect);
            }
        });
        let words = self.pics.keywords();
        if !words.is_empty() {
            section(ui, t("Stichwörter", "Keywords"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for (w, n) in words.into_iter().take(200) {
                    let on = self.pics.filter.keywords.contains(&w);
                    if ui.add(Button::selectable(on, RichText::new(format!("{w}  {n}")).size(11.5)).frame_when_inactive(true)).clicked() {
                        if on { self.pics.filter.keywords.retain(|k| *k != w) } else { self.pics.filter.keywords.push(w) }
                        self.pics.stale = true;
                    }
                }
            });
        }
        if let Some(i) = gone {
            self.set.photo.folders.remove(i);
            self.set.save();
        }
        if let Some(i) = drop_col {
            self.pics.cols.remove(i);
            self.pics.save_cols();
            match self.pics.place {
                Place::Collection(c) if c == i => {
                    self.pics.place = Place::Nothing;
                    self.pics.set_all(vec![]);
                }
                Place::Collection(c) if c > i => self.pics.place = Place::Collection(c - 1),
                _ => {}
            }
        }
        if let Some(p) = go {
            self.photo_place(p);
        }
        if let Some(x) = cmd {
            self.run(Cmd::X(x));
        }
    }

    // ---- Leiste ----

    fn photo_bar(&mut self, ui: &mut Ui) {
        let mut cmd = None;
        for (v, i, x) in [(View::Grid, Icon::Grid, Extra::PicsGrid), (View::Single, Icon::Image, Extra::PicsSingle), (View::Compare, Icon::PhotoCompare, Extra::PicsCompare)] {
            if icon_button(ui, i, 26.0, self.pics.view == v, x.name()).clicked() {
                cmd = Some(x);
            }
        }
        if icon_button(ui, Icon::StepPlay, 26.0, false, Extra::PicsShow.name()).clicked() {
            cmd = Some(Extra::PicsShow);
        }
        vline(ui);
        let f = &mut self.pics.filter;
        let old = f.clone();
        ui.add(TextEdit::singleline(&mut f.text).id(Id::unique("photo-search")).hint_text(t("Suchen, auch iso>800", "Search, also iso>800")).desired_width(150.0))
            .on_hover_text(t("Name, Stichwort, Kamera oder Datum. Auch Vergleiche: iso>800, f<2.8, mm>100, jahr=2025", "Name, keyword, camera or date. Comparisons work too: iso>800, f<2.8, mm>100, year=2025"));
        ui.scope(|ui| {
            if let Some(v) = stars(ui, f.stars, 19.0, true) {
                f.stars = v;
            }
        });
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for i in 1..=5u8 {
                let on = f.labels >> i & 1 == 1;
                if dot(ui, i, on).clicked() {
                    f.labels ^= 1 << i;
                }
            }
        });
        choice(ui, "photo-which", &mut f.which, &[(Which::All, t("Alle Dateien", "All Files")), (Which::Raw, t("Nur RAW", "RAW Only")), (Which::Other, t("Ohne RAW", "Without RAW")), (Which::Developed, t("Entwickelt", "Developed")), (Which::Grouped, t("Serien", "Series"))], 104.0);
        choice(ui, "photo-rejects", &mut f.rejects, &[(0, t("Ohne Aussortierte", "Hide Rejected")), (1, t("Mit Aussortierten", "Show Rejected")), (2, t("Nur Aussortierte", "Only Rejected"))], 132.0);
        if !f.is_plain() && icon_button(ui, Icon::Close, 24.0, false, t("Filter aufheben", "Clear Filter")).clicked() {
            *f = Default::default();
        }
        if *f != old {
            self.pics.stale = true;
        }
        vline(ui);
        let set = &mut self.set.photo;
        let was = set.clone();
        choice(ui, "photo-sort", &mut set.sort, &[(Sort::Taken, t("Aufnahmezeit", "Capture Time")), (Sort::Name, t("Name", "Name")), (Sort::Rating, t("Sterne", "Stars")), (Sort::Label, t("Farbe", "Color")), (Sort::Size, t("Dateigröße", "File Size"))], 112.0);
        if icon_button(ui, if set.down { Icon::SortDown } else { Icon::SortUp }, 24.0, false, t("Reihenfolge umkehren", "Reverse Order")).clicked() {
            set.down = !set.down;
        }
        if was != *set {
            self.pics.stale = true;
            self.set.save();
        }
        if let Some(x) = cmd {
            self.run(Cmd::X(x));
        }
    }

    // ---- Übersicht ----

    fn photo_grid(&mut self, ui: &mut Ui, want: &mut Vec<Job>) {
        let k = tk();
        let (gap, foot) = (8.0, 38.0);
        let w = ui.available_width() - 14.0 - gap;
        let cols = ((w / (self.set.photo.thumb + gap)).floor() as usize).max(1);
        self.pics.per_row = cols;
        let cw = (w / cols as f32) - gap;
        let ch = cw * 0.74 + foot;
        let n = self.pics.shown.len();
        let rows = n.div_ceil(cols);
        let mut pick = None;
        let mut cmd = None;
        if n == 0 && !self.pics.scanning {
            ui.painter().text(ui.available_rect_before_wrap().center(), Align2::CENTER_CENTER, t("Kein Foto passt zum Filter.", "No photo matches the filter."), FontId::proportional(14.0), k.muted);
            return;
        }
        ScrollArea::vertical().id_salt("photo-grid").auto_shrink(false).show_viewport(ui, |ui, view| {
            let (area, back) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * (ch + gap) + gap), Sense::click());
            if back.clicked() {
                self.pics.sel.clear();
            }
            let cell = |i: usize| Rect::from_min_size(area.min + vec2(gap + (i % cols) as f32 * (cw + gap), gap + (i / cols) as f32 * (ch + gap)), vec2(cw, ch));
            if std::mem::take(&mut self.pics.scroll) {
                if let Some(i) = self.pics.cur.as_ref().and_then(|c| self.pics.shown.iter().position(|i| self.pics.all[*i].path == *c)) {
                    ui.scroll_to_rect(cell(i).expand(gap), None);
                }
            }
            let first = ((view.min.y - gap) / (ch + gap)).floor().max(0.0) as usize;
            let last = ((view.max.y / (ch + gap)).ceil() as usize).min(rows);
            for i in first * cols..(last * cols).min(n) {
                let at = self.pics.shown[i];
                let r = cell(i);
                let path = self.pics.all[at].path.clone();
                let s = ui.interact(r, ui.scope_id().with(("foto", &path)), Sense::click());
                let on = self.pics.sel.contains(&path);
                let cur = self.pics.cur.as_ref() == Some(&path);
                let name = self.pics.all[at].name();
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &name));
                let p = ui.painter().with_clip_rect(r.expand(6.0).intersect(ui.clip_rect()));
                // Ein zugeklappter Stapel zeigt die Kanten der Bilder darunter.
                if self.pics.stack_of(&path).is_some_and(|o| !self.pics.open.contains(&o)) {
                    for d in [5.0, 2.5] {
                        p.rect(Rect::from_min_max(pos2(r.min.x + d * 1.6, r.max.y - 12.0), pos2(r.max.x - d * 1.6, r.max.y + d)), k.rad(0.8), k.panel2, Stroke::new(1.0, k.border2), StrokeKind::Inside);
                    }
                }
                p.rect(r, k.rad(0.8), if on { k.soft } else if s.hovered() { k.panel2 } else { k.panel }, Stroke::new(if cur { 2.0 } else { 1.0 }, if on || cur { k.accent } else { k.border }), StrokeKind::Inside);
                let pic = Rect::from_min_max(r.min + Vec2::splat(6.0), pos2(r.max.x - 6.0, r.max.y - foot));
                let m = self.pics.all[at].marks();
                match self.pics.small_tex(at, want) {
                    Some(tex) => {
                        let size = self.pics.small[&path].1.as_ref().map_or(Vec2::splat(1.0), |t| t.resolution_vec2());
                        let q = fit(size, pic);
                        p.image(tex, q, UV, if m.reject { Color32::from_white_alpha(70) } else { Color32::WHITE });
                    }
                    None => icons::paint(&p, Rect::from_center_size(pic.center(), Vec2::splat(24.0)), if self.pics.failed(&path) { Icon::Warn } else { Icon::Image }, k.border2),
                }
                self.badges(ui, &p, pic, &path, &m, &mut pick);
                // Haken zum Sammeln ohne Taste, sobald etwas markiert ist oder die Maus darauf zeigt.
                let c = pic.right_bottom() - Vec2::splat(12.0);
                let tick = ui.interact(Rect::from_center_size(c, Vec2::splat(22.0)), ui.scope_id().with(("haken", &path)), Sense::click());
                let near = s.hovered() || tick.hovered();
                if near || on && self.pics.sel.len() > 1 {
                    p.circle(c, 8.0, if on { k.accent } else { Color32::from_black_alpha(130) }, Stroke::new(1.3, Color32::WHITE));
                    if on {
                        p.add(Shape::line(vec![c + vec2(-3.5, 0.2), c + vec2(-0.9, 2.9), c + vec2(3.8, -2.8)], Stroke::new(1.8, Color32::WHITE)));
                    }
                }
                if tick.on_hover_text(t("Zur Auswahl hinzufügen", "Add to selection")).clicked() {
                    pick = Some(Pick::One(path.clone(), Modifiers::COMMAND));
                }
                let g = p.layout_job(text::LayoutJob { wrap: text::TextWrapping::truncate_at_width(cw - 16.0), ..text::LayoutJob::simple_singleline(name, FontId::proportional(11.5), k.text) });
                p.galley(pos2(r.min.x + 8.0, r.max.y - foot + 5.0), g, k.text);
                // Sterne lassen sich gleich hier vergeben.
                for i in 1..=5u8 {
                    let c = pos2(r.min.x + 7.0 + i as f32 * 13.0 - 5.0, r.max.y - 11.0);
                    let b = ui.interact(Rect::from_center_size(c, Vec2::splat(13.0)), ui.scope_id().with(("stern", &path, i)), Sense::click());
                    if i <= m.info.rating {
                        star(&p, c, 5.5, GOLD, true);
                    } else if s.hovered() || b.hovered() {
                        star(&p, c, 5.0, k.muted, false);
                    }
                    if b.clicked() {
                        pick = Some(Pick::Rate(path.clone(), if m.info.rating == i { i - 1 } else { i }));
                    }
                }
                if m.label > 0 {
                    p.circle_filled(pos2(r.max.x - 13.0, r.max.y - 11.0), 5.0, COLORS[m.label as usize]);
                }
                if s.double_clicked() {
                    pick = Some(Pick::Open(path));
                } else if s.clicked() {
                    pick = Some(Pick::One(path, ui.input(|i| i.modifiers)));
                } else if s.secondary_clicked() && !on {
                    pick = Some(Pick::One(path, Modifiers::NONE));
                }
                s.context_menu(|ui| crate::system::tall(ui, |ui| self.photo_menu(ui, &mut cmd)));
            }
        });
        self.photo_pick(pick);
        if let Some(c) = cmd {
            self.run(c);
        }
    }
    /// Kennzeichen auf der Vorschau: Serie, RAW, entwickelt, aussortiert.
    fn badges(&self, ui: &Ui, p: &Painter, r: Rect, path: &Path, m: &Side, pick: &mut Option<Pick>) {
        let k = tk();
        let mut x = r.min.x + 3.0;
        let mut put = |s: String, c: Color32| {
            let g = p.layout_no_wrap(s, semibold(9.5), Color32::WHITE);
            let q = Rect::from_min_size(pos2(x, r.min.y + 3.0), g.size() + vec2(8.0, 4.0));
            p.rect_filled(q, 4.0, c);
            p.galley(q.min + vec2(4.0, 2.0), g, Color32::WHITE);
            x = q.max.x + 3.0;
            q
        };
        if let Some(g) = self.pics.group(path) {
            let q = put(format!("{} {}", if g.kind == Kind::Burst { t("Serie", "Series") } else { t("Reihe", "Bracket") }, g.items.len()), if g.kind == Kind::Burst { Color32::from_rgb(52, 110, 200) } else { Color32::from_rgb(170, 96, 30) });
            if g.items[g.best] == path {
                star(p, pos2(r.max.x - 10.0, r.min.y + 11.0), 6.5, Color32::WHITE, true);
            }
            let s = ui.interact(q, ui.scope_id().with(("serie", path)), Sense::click()).on_hover_text(t("Klick markiert die ganze Serie", "Click to select the whole series"));
            if s.clicked() {
                *pick = Some(Pick::Group(path.into()));
            }
        }
        if let Some(o) = self.pics.stack_of(path) {
            let open = self.pics.open.contains(&o);
            let n = if open { if o == path { t("Original", "Original").to_string() } else { t("Geändert", "Changed").to_string() } } else { format!("{} {}", t("Stapel", "Stack"), self.pics.stack(&o).len()) };
            let q = put(n, Color32::from_rgb(28, 128, 112));
            let s = ui.interact(q, ui.scope_id().with(("stapel", path)), Sense::click()).on_hover_text(if open { t("Klick legt Original und geänderte Fassung wieder zusammen", "Click to stack the original and the changed version again") } else { t("Klick zeigt Original und geänderte Fassung nebeneinander", "Click to show the original and the changed version side by side") });
            s.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("{} {}", t("Stapel", "Stack"), file_name(&o))));
            if s.clicked() {
                *pick = Some(Pick::Fold(o));
            }
        }
        if shelf::is_raw(path) {
            put("RAW".into(), Color32::from_black_alpha(150));
        }
        if m.develop.is_some() {
            put(t("Entwickelt", "Developed").into(), Color32::from_black_alpha(150));
        }
        if m.reject {
            icons::paint(p, Rect::from_center_size(r.center(), Vec2::splat(30.0)), Icon::Close, k.danger);
        }
    }
    fn photo_pick(&mut self, pick: Option<Pick>) {
        match pick {
            Some(Pick::One(p, m)) => {
                let last = self.pics.cur.replace(p.clone());
                if m.command {
                    if self.pics.sel.contains(&p) { self.pics.sel.retain(|q| *q != p) } else { self.pics.sel.push(p) }
                } else if m.shift {
                    let at = |p: &PathBuf| self.pics.shown.iter().position(|i| self.pics.all[*i].path == *p);
                    if let (Some(a), Some(b)) = (last.as_ref().and_then(at), at(&p)) {
                        self.pics.sel = self.pics.shown[a.min(b)..=a.max(b)].iter().map(|i| self.pics.all[*i].path.clone()).collect();
                    }
                } else {
                    self.pics.sel = vec![p];
                }
            }
            Some(Pick::Open(p)) => {
                self.pics.sel = vec![p.clone()];
                self.pics.cur = Some(p);
                self.run(Cmd::X(Extra::PicsSingle));
            }
            Some(Pick::Group(p)) => {
                if let Some(g) = self.pics.group(&p) {
                    self.pics.sel = g.items.clone();
                    self.pics.cur = Some(p);
                }
            }
            Some(Pick::Fold(o)) => {
                if !self.pics.open.remove(&o) {
                    self.pics.open.insert(o);
                }
                self.pics.stale = true;
            }
            Some(Pick::Rate(p, n)) => {
                let list = if self.pics.sel.contains(&p) { self.pics.chosen() } else { vec![p] };
                self.photo_mark(&list, |s| s.info.rating = n);
            }
            None => {}
        }
    }
    fn photo_menu(&mut self, ui: &mut Ui, cmd: &mut Option<Cmd>) {
        ui.set_min_width(230.0);
        ui.horizontal(|ui| {
            for i in 0..=5u8 {
                if dot(ui, i, false).clicked() {
                    let v = self.pics.chosen();
                    self.photo_mark(&v, |s| s.label = i);
                    ui.close();
                }
            }
        });
        for g in [&[Extra::PicsEdit, Extra::PicsSingle, Extra::PicsCompare][..], &[Extra::PicsCopy, Extra::PicsPut, Extra::PicsPaste, Extra::PicsReset], &[Extra::PicsHdr, Extra::PicsPano], &[Extra::PicsRename, Extra::PicsCollect, Extra::PicsOutput]] {
            crate::custom::line(ui);
            for x in g {
                menu_item(ui, Cmd::X(*x), x.name().into(), true, None, cmd);
            }
        }
    }

    // ---- Einzelbild und Vergleich ----

    fn photo_big(&mut self, ui: &mut Ui, area: Rect, list: &[PathBuf], want: &mut Vec<Job>) {
        let k = tk();
        let n = list.len().clamp(1, 9);
        let cols = match n {
            1 => 1,
            2 => if area.width() > area.height() { 2 } else { 1 },
            3 => if area.width() > area.height() * 1.4 { 3 } else { 2 },
            4 => 2,
            _ => 3,
        };
        let rows = n.div_ceil(cols);
        let gap = 8.0;
        let size = vec2((area.width() - gap) / cols as f32 - gap, (area.height() - gap) / rows as f32 - gap);
        let many = n > 1;
        let (mut pick, mut out) = (None, None);
        // „Original“ gilt nur für dieses Foto und nur, solange nichts verstellt wird. Die Teilung bleibt beim Blättern.
        if self.pics.half == Half::Before && (self.pics.half_of.as_ref() != list.first() || self.pics.drag.is_some()) {
            self.pics.half = Half::After;
        }
        let changed = !many && list.first().is_some_and(|p| self.pics.edited(p));
        let half = if changed { self.pics.half } else { Half::After };
        let sharpest = list.iter().filter_map(|p| Some((p, self.pics.photo(p)?.facts.as_ref()?.sharp))).fold(0.0f32, |a, b| a.max(b.1));
        for (i, path) in list.iter().take(9).enumerate() {
            let r = Rect::from_min_size(area.min + Vec2::splat(gap) + vec2((i % cols) as f32 * (size.x + gap), (i / cols) as f32 * (size.y + gap)), size);
            let foot = 30.0;
            let pic = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - foot));
            let s = ui.interact(pic, ui.scope_id().with(("gross", i)), Sense::click_and_drag());
            if many {
                ui.painter().rect_stroke(r, k.rad(0.6), Stroke::new(if self.pics.cur.as_ref() == Some(path) { 2.0 } else { 1.0 }, if self.pics.cur.as_ref() == Some(path) { k.accent } else { k.border }), StrokeKind::Outside);
            }
            // Beim Hineinzoomen lohnt das volle Bild.
            let ppp = ui.pixels_per_point();
            let need = pic.width().max(pic.height()) * ppp * self.pics.zoom;
            let side = if need > 2200.0 { 8192.min(ui.input(|i| i.max_texture_side) as u32) } else { 2048 };
            if let Some((tex, ts, sharp)) = self.pics.big_tex(path, side, want).or_else(|| self.pics.big_tex(path, 2048, want)) {
                let base = fit(ts, pic);
                let q = Rect::from_center_size(base.center() + self.pics.pan * base.size() * self.pics.zoom, base.size() * self.pics.zoom);
                let before = if half == Half::After { None } else { self.pics.before_tex(path, side, want).or_else(|| self.pics.before_tex(path, 2048, want)) };
                let clip = pic.intersect(ui.clip_rect());
                let p = ui.painter();
                let chip = |at: Pos2, right: bool, s: &str| {
                    let g = p.layout_no_wrap(s.into(), semibold(11.0), Color32::WHITE);
                    let size = g.size() + vec2(14.0, 7.0);
                    let c = Rect::from_min_size(if right { at - vec2(size.x, 0.0) } else { at }, size);
                    p.with_clip_rect(clip).rect_filled(c, 5.0, Color32::from_black_alpha(150));
                    p.with_clip_rect(clip).galley(c.min + vec2(7.0, 3.5), g, Color32::WHITE);
                };
                match before {
                    Some((old, os)) => {
                        // Ist die Fassung anders zugeschnitten, liegen beide Bilder mittig übereinander.
                        let b = fit(os, pic);
                        let b = Rect::from_center_size(b.center() + self.pics.pan * base.size() * self.pics.zoom, b.size() * self.pics.zoom);
                        let seen = q.union(b).intersect(pic);
                        if half == Half::Before {
                            p.with_clip_rect(clip).image(old, b, UV, Color32::WHITE);
                            chip(seen.min + Vec2::splat(8.0), false, t("Original", "Original"));
                        } else {
                            let x = seen.min.x + seen.width() * self.pics.split;
                            p.with_clip_rect(clip.with_max_x(x)).image(old, b, UV, Color32::WHITE);
                            p.with_clip_rect(clip.with_min_x(x)).image(tex, q, UV, Color32::WHITE);
                            chip(seen.min + Vec2::splat(8.0), false, t("Original", "Original"));
                            chip(seen.right_top() + vec2(-8.0, 8.0), true, t("Bearbeitet", "Edited"));
                            let line = Rect::from_x_y_ranges(x - 9.0..=x + 9.0, seen.y_range());
                            let l = ui.interact(line, ui.scope_id().with("teilung"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                            l.widget_info(|| WidgetInfo::slider(true, self.pics.split as f64, t("Trennlinie zwischen Original und Bearbeitet", "Divider between original and edited")));
                            if let (true, Some(at)) = (l.dragged(), l.interact_pointer_pos()) {
                                self.pics.split = ((at.x - seen.min.x) / seen.width().max(1.0)).clamp(0.0, 1.0);
                            }
                            if l.double_clicked() {
                                self.pics.split = 0.5;
                            }
                            p.vline(x, seen.y_range(), Stroke::new(4.0, Color32::from_black_alpha(90)));
                            p.vline(x, seen.y_range(), Stroke::new(2.0, Color32::WHITE));
                            let c = pos2(x, seen.center().y);
                            p.circle(c, 14.0, if l.hovered() || l.dragged() { k.accent } else { Color32::from_black_alpha(170) }, Stroke::new(2.0, Color32::WHITE));
                            for d in [-1.0, 1.0] {
                                p.add(Shape::line(vec![c + vec2(d * 4.0, -4.5), c + vec2(d * 8.5, 0.0), c + vec2(d * 4.0, 4.5)], Stroke::new(1.8, Color32::WHITE)));
                            }
                        }
                    }
                    None => _ = p.with_clip_rect(clip).image(tex, q, UV, Color32::WHITE),
                }
                if !sharp || half != Half::After && before.is_none() {
                    ui.put(Rect::from_center_size(pic.right_top() + vec2(-18.0, 18.0), Vec2::splat(16.0)), Spinner::new().size(16.0).color(k.accent2));
                }
                let taken = !many && half != Half::Before && self.area_canvas(ui, &s, q, clip, path);
                let job = mouse::drag(ui, &s, mouse::Place::Photos, taken, None);
                let (mut f, mut by) = if s.hovered() { mouse::wheel(ui, mouse::Place::Photos) } else { (1.0, Vec2::ZERO) };
                match job {
                    Some(mouse::Job::Pan) => by += s.drag_delta(),
                    Some(mouse::Job::Zoom) => f *= mouse::pull(s.drag_delta()),
                    _ => {}
                }
                self.pics.pan += by / (base.size() * self.pics.zoom);
                if let Some(at) = s.hover_pos().or(s.interact_pointer_pos()) {
                    if f != 1.0 {
                        let z = (self.pics.zoom * f).clamp(1.0, 32.0);
                        // Der Punkt unter dem Zeiger bleibt stehen.
                        let d = (at - base.center()) / base.size();
                        self.pics.pan = d / z - (d / self.pics.zoom - self.pics.pan);
                        self.pics.zoom = z;
                    }
                }
                if s.double_clicked() && !taken || mouse::tapped(&s) == mouse::Tap::Full {
                    let full = self.pics.photo(path).and_then(|p| p.facts.as_ref()).map_or(ts.x, |f| f.w as f32);
                    let z = if self.pics.zoom > 1.01 { 1.0 } else { (full / (base.width() * ppp)).clamp(1.5, 32.0) };
                    self.pics.pan = if z == 1.0 { Vec2::ZERO } else { s.interact_pointer_pos().map_or(Vec2::ZERO, |a| { let d = (a - base.center()) / base.size(); d / z - d }) };
                    self.pics.zoom = z;
                }
            } else if self.pics.failed(path) {
                ui.painter().text(pic.center(), Align2::CENTER_CENTER, t("Dieses Bild lässt sich nicht lesen.", "This image cannot be read."), FontId::proportional(13.0), k.muted);
            } else {
                ui.put(Rect::from_center_size(pic.center(), Vec2::splat(28.0)), Spinner::new().size(28.0).color(k.accent2));
            }
            let l = 0.5 - 0.5 / self.pics.zoom;
            self.pics.pan = self.pics.pan.clamp(Vec2::splat(-l), Vec2::splat(l));
            self.mouse_taps(&s);
            if s.clicked() && many {
                self.pics.cur = Some(path.clone());
            }
            let Some(p) = self.pics.photo(path) else { continue };
            let (m, shot, f) = (p.marks(), p.shot().map(exposure_text).unwrap_or_default(), p.facts.as_ref().map_or(0.0, |f| f.sharp));
            let bar = Rect::from_min_max(pos2(r.min.x, r.max.y - foot), r.max);
            ui.painter().rect_filled(bar, 0.0, k.panel.gamma_multiply(0.85));
            let mut b = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(8.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
            if let Some(v) = stars(&mut b, m.info.rating, 18.0, false) {
                pick = Some(Pick::Rate(path.clone(), v));
            }
            if m.label > 0 {
                let (q, _) = b.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                b.painter().circle_filled(q.center(), 5.0, COLORS[m.label as usize]);
            }
            if !many {
                b.add_space(12.0);
                b.spacing_mut().item_spacing.x = 3.0;
                for (h, n, tip) in [
                    (Half::After, t("Bearbeitet", "Edited"), t("Nur das bearbeitete Foto", "Only the edited photo").to_string()),
                    (Half::Before, t("Original", "Original"), format!("{} (B)", t("Das Foto vor der Bearbeitung", "The photo before editing"))),
                    (Half::Split, t("Geteilt", "Split"), format!("{} (T)", t("Links das Original, rechts das Bearbeitete. Die Linie lässt sich ziehen.", "Original on the left, edited on the right. Drag the line."))),
                ] {
                    let s = b.add_enabled(changed, Button::selectable(half == h, RichText::new(n).size(11.5)).frame_when_inactive(true));
                    if s.on_hover_text(tip).on_disabled_hover_text(t("Dieses Foto ist noch nicht bearbeitet.", "This photo has not been edited yet.")).clicked() {
                        self.pics.half = h;
                        self.pics.half_of = Some(path.clone());
                    }
                }
                b.add_space(8.0);
            }
            b.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if many && icon_button(ui, Icon::Close, 22.0, false, t("Aus dem Vergleich nehmen", "Remove from Comparison")).clicked() {
                    out = Some(path.clone());
                }
                if many && sharpest > 0.0 {
                    ui.label(RichText::new(format!("{} {:.0} %", t("Schärfe", "Sharpness"), f / sharpest * 100.0)).size(11.5).color(if f == sharpest { k.accent2 } else { k.muted })).on_hover_text(t("Verglichen mit dem schärfsten Bild dieser Auswahl", "Compared with the sharpest image of this selection"));
                }
                ui.add(Label::new(RichText::new(if shot.is_empty() { file_name(path) } else { format!("{}   {shot}", file_name(path)) }).size(11.5).color(k.muted)).truncate());
            });
        }
        if let Some(Pick::Rate(p, n)) = pick {
            self.photo_mark(&[p], |s| s.info.rating = n);
        }
        if let Some(p) = out {
            self.pics.sel.retain(|q| *q != p);
            if self.pics.sel.len() < 2 {
                self.pics.view = View::Grid;
            }
        }
    }

    // ---- Rechte Spalte ----

    fn photo_info(&mut self, ui: &mut Ui) {
        let k = tk();
        let sel = self.pics.chosen();
        let Some(cur) = self.pics.current().filter(|p| sel.contains(&p.path)).or_else(|| sel.first().and_then(|p| self.pics.photo(p))).cloned() else {
            hint(ui, t("Markiere ein Foto, um es zu bewerten und zu entwickeln.", "Select a photo to rate and develop it."));
            ui.add_space(8.0);
            for (a, b) in [
                ("0 – 5", t("Sterne", "Stars")),
                ("6 – 9", t("Farbe", "Color")),
                ("X", t("Aussortieren", "Reject")),
                (t("Leertaste", "Space"), t("Einzelbild", "Single Photo")),
                ("C", t("Vergleichen", "Compare")),
                ("B", Extra::PicsBefore.name()),
                ("T", Extra::PicsSplit.name()),
                ("S", t("Diaschau", "Slideshow")),
                ("E", Extra::PicsEdit.name()),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized(vec2(70.0, 18.0), Label::new(RichText::new(a).size(12.0).color(k.accent2)));
                    ui.label(RichText::new(b).size(12.0).color(k.muted));
                });
            }
            return;
        };
        let m = cur.marks();
        ui.add(Label::new(RichText::new(if sel.len() > 1 { format!("{} {}", sel.len(), t("Fotos markiert", "photos selected")) } else { cur.name() }).font(semibold(13.5))).truncate());
        let small = |ui: &mut Ui, s: String| {
            if !s.is_empty() {
                ui.add(Label::new(RichText::new(s).size(11.5).color(k.muted)).wrap());
            }
        };
        if let Some(f) = &cur.facts {
            small(ui, format!("{} × {} px  ·  {:.1} MP  ·  {:.1} MB", f.w, f.h, f.w as f64 * f.h as f64 / 1e6, cur.size as f64 / 1e6));
        }
        if let Some(s) = cur.shot() {
            let [y, mo, d, h, mi, _] = shelf::date(cur.when());
            small(ui, format!("{y:04}-{mo:02}-{d:02}  {h:02}:{mi:02}"));
            small(ui, exposure_text(s));
            small(ui, [s.model.as_str(), s.lens.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  "));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(v) = stars(ui, m.info.rating, 22.0, false) {
                self.photo_mark(&sel, |s| s.info.rating = v);
            }
            ui.add_space(8.0);
            if ui.add(Button::selectable(m.reject, t("Aussortiert", "Rejected")).frame_when_inactive(true)).clicked() {
                self.photo_mark(&sel, |s| s.reject = !m.reject);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for i in 0..=5u8 {
                if dot(ui, i, m.label == i).clicked() {
                    self.photo_mark(&sel, |s| s.label = i);
                }
            }
        });
        ui.add_space(8.0);
        let tip = if self.pics.pairs.contains_key(&cur.path) { t("Öffnet diese Fassung mit ihren Ebenen. Speichern erneuert sie, das Original bleibt unverändert.", "Opens this version with its layers. Saving updates it, the original stays unchanged.") } else { t("Beim Speichern entsteht eine geänderte Fassung neben dem Original. Das Original bleibt unverändert.", "Saving creates a changed version next to the original. The original stays unchanged.") };
        if primary(ui, Extra::PicsEdit.name()).on_hover_text(format!("{tip} (E)")).clicked() {
            self.run(Cmd::X(Extra::PicsEdit));
        }
        self.photo_dev(ui, &cur, &sel);
        section(ui, t("Stichwörter", "Keywords"));
        let mut gone = None;
        if !m.info.keywords.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                for w in &m.info.keywords {
                    if ui.button(RichText::new(format!("{w}  ×")).size(11.5)).on_hover_text(t("Klick entfernt das Stichwort", "Click to remove the keyword")).clicked() {
                        gone = Some(w.clone());
                    }
                }
            });
        }
        if let Some(w) = gone {
            self.photo_mark(&sel, |s| s.info.keywords.retain(|k| *k != w));
        }
        let e = ui.add(TextEdit::singleline(&mut self.pics.words).id(Id::unique("photo-words")).hint_text(t("Hinzufügen, mit Komma getrennt", "Add, separated by commas")).desired_width(f32::INFINITY));
        if e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let new: Vec<String> = std::mem::take(&mut self.pics.words).split([',', ';']).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect();
            self.photo_mark(&sel, |s| {
                for w in &new {
                    if !s.info.keywords.iter().any(|k| k.to_lowercase() == w.to_lowercase()) {
                        s.info.keywords.push(w.clone());
                    }
                }
            });
            e.request_focus();
        }
    }

    fn photo_dev(&mut self, ui: &mut Ui, cur: &Photo, sel: &[PathBuf]) {
        section(ui, t("Entwicklung", "Develop"));
        let k = tk();
        if sel.len() > 1 {
            Frame::new().fill(k.soft).corner_radius(k.rad(0.8)).inner_margin(Margin::symmetric(9, 7)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(t("{} Fotos gemeinsam einstellen", "Adjust {} photos together").replace("{}", &sel.len().to_string())).font(semibold(12.5)).color(k.accent2));
                dot_value(ui, &mut (self.pics.alone, self.pics.shift), (false, false), t("Alle bekommen denselben Wert", "All get the same value")).clicked().then(|| (self.pics.alone, self.pics.shift) = (false, false));
                dot_value(ui, &mut (self.pics.alone, self.pics.shift), (false, true), t("Unterschiede behalten", "Keep differences")).on_hover_text(t("Jedes Foto ändert sich um denselben Betrag, ausgehend von seinem eigenen Wert.", "Each photo changes by the same amount, starting from its own value.")).clicked().then(|| (self.pics.alone, self.pics.shift) = (false, true));
                dot_value(ui, &mut self.pics.alone, true, t("Nur das aktuelle Foto", "Only the current photo"));
            });
            ui.add_space(4.0);
        }
        let mut cmd = None;
        let has = self.pics.clip.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (n, x, on) in [(t("Kopieren", "Copy"), Extra::PicsCopy, true), (t("Einfügen", "Paste"), Extra::PicsPut, has), (t("Auswahl …", "Choose…"), Extra::PicsPaste, has), (t("Zurücksetzen", "Reset"), Extra::PicsReset, true)] {
                if ui.add_enabled(on, Button::new(n)).on_hover_text(x.name()).clicked() {
                    cmd = Some(x);
                }
            }
        });
        let mut pick: Option<Recipe> = None;
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("photo-looks").selected_text(t("Vorgaben", "Presets")).width(130.0).show_ui(ui, |ui| {
                for (n, v) in &self.set.photo.looks {
                    if ui.selectable_label(false, n).clicked() {
                        pick = Some(v.clone());
                    }
                }
            });
            if icon_button(ui, Icon::Plus, 24.0, false, t("Als Vorgabe sichern …", "Save as Preset…")).clicked() {
                if let Some(r) = self.photo_recipe(&cur.path) {
                    self.dialog = Some(crate::dialogs::Dialog::Ask(crate::more::Ask::Pics(super::ask::PicsAsk::Look { name: String::new(), r })));
                }
            }
        });
        if let Some(v) = pick {
            self.photo_apply(sel.to_vec(), v, true);
        }
        if let Some(x) = cmd {
            self.run(Cmd::X(x));
        }
        let path = &cur.path;
        let Some(r) = self.photo_recipe(path) else {
            ui.horizontal(|ui| {
                ui.add(Spinner::new().size(13.0).color(tk().accent2));
                hint(ui, t("Rohdaten werden gelesen", "Reading raw data"));
            });
            self.pics.need = Some(path.clone());
            return;
        };
        self.area_list(ui, path, &r);
        let v = r.v.clone();
        let drag = self.pics.drag.as_ref().filter(|_| self.pics.cur.as_ref() == Some(path));
        let mut n = drag.map_or_else(|| v.clone(), |d| d.v.clone());
        let old = self.pics.local.sel.and_then(|id| r.area(id));
        let mut area = old.map(|a| match drag.map(|d| &d.areas) {
            Some(Change::Put(b)) if b.id == a.id => b.clone(),
            _ => a.clone(),
        });
        let Some(f) = filters::find("develop") else { return };
        let mut held = false;
        if let Some(a) = &mut area {
            held = self.area_sliders(ui, a);
        } else {
            for (title, r) in parts() {
                section(ui, title);
                for i in r {
                    let p = &f.params[i];
                    let s = slider(ui, t(p.de, p.en), &mut n[i], p.min..=p.max, p.unit);
                    held |= s.dragged() || s.has_focus() && s.changed();
                }
            }
        }
        // Was gerade auf dem Foto gezogen wird, geht vor.
        if self.pics.local.busy() {
            return;
        }
        let which: Vec<usize> = (0..photo::COUNT).filter(|i| n[*i] != v[*i]).collect();
        let all = sel.len() > 1 && !self.pics.alone;
        let areas = area.filter(|a| Some(a) != old).map_or(Change::Keep, Change::Put);
        let same = which.is_empty() && matches!(areas, Change::Keep);
        let new = Drag { from: (all && self.pics.shift).then(|| v.clone()), v: n, which, areas };
        if held {
            self.pics.cur = Some(path.clone());
            self.pics.drag = Some(new);
        } else {
            self.pics.drag = None;
            if !same {
                // Erst beim Loslassen in die Datei schreiben.
                self.photo_change(if all { sel.to_vec() } else { vec![path.clone()] }, new);
            }
        }
    }

    // ---- Diaschau ----

    fn slideshow(&mut self, ui: &mut Ui, want: &mut Vec<Job>) {
        let Some(s) = &mut self.pics.show else { return };
        let now = ui.input(|i| i.time);
        let (pause, n) = (self.set.photo.pause.max(0.5) as f64, s.list.len());
        let next = s.list[(s.at + 1) % n].clone();
        let (cur, from) = (s.list[s.at].clone(), s.from.clone());
        let ctx = ui.ctx().clone();
        let r = ctx.content_rect();
        let ready = self.pics.big_tex(&cur, 2048, want).is_some_and(|b| b.2);
        let ahead = self.pics.big_tex(&next, 2048, want).is_some_and(|b| b.2);
        let old = from.as_ref().and_then(|p| self.pics.big_tex(p, 2048, want));
        let new = self.pics.big_tex(&cur, 2048, want);
        let Some(s) = &mut self.pics.show else { return };
        if !ready {
            s.since = now;
        }
        let gone = now - s.since;
        const FADE: f64 = 0.6;
        let mut key = None;
        Area::new(Id::unique("photo-show")).order(Order::Foreground).fixed_pos(r.min).show(&ctx, |ui| {
            let resp = ui.allocate_rect(r, Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, file_name(&cur)));
            let p = ui.painter();
            p.rect_filled(r, 0.0, Color32::BLACK);
            let a = (gone / FADE).clamp(0.0, 1.0) as f32;
            if let (Some((id, ts, _)), true) = (old, a < 1.0) {
                p.image(id, fit(ts, r), UV, Color32::WHITE.gamma_multiply(1.0 - a));
            }
            if let Some((id, ts, _)) = new {
                p.image(id, fit(ts, r), UV, Color32::WHITE.gamma_multiply(if from.is_some() { a } else { 1.0 }));
            }
            let moved = ui.input(|i| i.pointer.time_since_last_movement()) < 2.0;
            if moved {
                let bar = Rect::from_center_size(r.center_bottom() - vec2(0.0, 40.0), vec2(330.0, 44.0));
                p.rect_filled(bar, 12.0, Color32::from_black_alpha(190));
                let mut b = ui.new_child(UiBuilder::new().max_rect(bar.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
                b.visuals_mut().override_text_color = Some(Color32::WHITE);
                for (i, n, k) in [(Icon::StepBack, t("Voriges Bild", "Previous Image"), Key::ArrowLeft), (if s.paused { Icon::StepPlay } else { Icon::Pause }, t("Anhalten oder fortsetzen", "Pause or Resume"), Key::Space), (Icon::StepNext, t("Nächstes Bild", "Next Image"), Key::ArrowRight)] {
                    let (q, x) = b.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                    x.widget_info(|| WidgetInfo::labeled(Role::Button, true, n));
                    icons::paint(b.painter(), q.shrink(5.0), i, if x.hovered() { Color32::WHITE } else { Color32::from_gray(190) });
                    if x.on_hover_text(n).clicked() {
                        key = Some(k);
                    }
                }
                b.label(format!("{} / {n}", s.at + 1));
                b.add(DragValue::new(&mut self.set.photo.pause).range(0.5..=60.0).speed(0.1).max_decimals(1).suffix(" s"));
                let (q, x) = b.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                x.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("Diaschau beenden", "End Slideshow")));
                icons::paint(b.painter(), q.shrink(6.0), Icon::Close, Color32::from_gray(210));
                if x.clicked() {
                    key = Some(Key::Escape);
                }
            } else if !s.paused {
                ui.set_cursor_icon(CursorIcon::None);
            }
            if resp.clicked() && key.is_none() {
                key = Some(Key::ArrowRight);
            }
        });
        if !s.paused && key.is_none() && n > 1 && gone >= pause && ahead {
            s.from = Some(cur);
            s.at = (s.at + 1) % n;
            s.since = now;
        }
        if let Some(k) = key {
            self.show_key(k);
        }
        ctx.request_repaint_after_secs(if gone < FADE + 0.1 { 0.016 } else { 0.1 });
    }

    // ---- Menü und Fußzeile ----

    pub fn photo_bar_menu(&mut self, ui: &mut Ui) {
        use Cmd::*;
        let mut go = None;
        let has = !self.pics.sel.is_empty();
        let mark = |s: &App, x: Extra| match x {
            Extra::PicsGrid => Some(s.pics.view == View::Grid),
            Extra::PicsSingle => Some(s.pics.view == View::Single),
            Extra::PicsCompare => Some(s.pics.view == View::Compare),
            Extra::PicsBefore => Some(s.pics.view == View::Single && s.pics.half == Half::Before),
            Extra::PicsSplit => Some(s.pics.view == View::Single && s.pics.half == Half::Split),
            Extra::Simple => Some(s.set.simple),
            Extra::Expert => Some(!s.set.simple),
            _ => None,
        };
        let list = |ui: &mut Ui, s: &App, go: &mut Option<Cmd>, v: &[Option<Cmd>]| {
            ui.set_min_width(230.0);
            for c in v {
                match c {
                    None => crate::custom::line(ui),
                    Some(c) => {
                        // Ohne geöffnetes Bild gelten hier trotzdem Rückgängig, Auswahl und Zoom.
                        let m = if let X(x) = c { mark(s, *x) } else { None };
                        menu_item(ui, *c, c.name(), true, m, go);
                    }
                }
            }
        };
        let x = |e: Extra| Some(X(e));
        MenuBar::new().ui(ui, |ui| {
            sub(ui, t("Datei", "File"), |ui| {
                list(ui, self, &mut go, &[x(Extra::PicsFolder), x(Extra::PicsTake), x(Extra::PicsReload), x(Extra::PicsTwins), None, Some(New), x(Extra::NewModel), Some(Open)]);
                ui.add_enabled_ui(!self.set.recent.is_empty(), |ui| sub(ui, t("Zuletzt verwendet", "Open Recent"), |ui| recent(ui, self, &mut go)));
                list(ui, self, &mut go, &[None, x(Extra::PicsRename), x(Extra::PicsOutput), x(Extra::ContactSheet), None, Some(Close), Some(Quit)]);
            });
            sub(ui, t("Bearbeiten", "Edit"), |ui| list(ui, self, &mut go, &[Some(Undo), Some(Redo), None, Some(Copy), Some(Paste), None, Some(SelAll), Some(Deselect), x(Extra::PicsBest), None, x(Extra::Assistant), Some(Palette), Some(Prefs)]));
            sub(ui, t("Foto", "Photo"), |ui| {
                ui.add_enabled_ui(has || crate::system::recording(), |ui| list(ui, self, &mut go, &[x(Extra::PicsEdit), None, x(Extra::PicsCopy), x(Extra::PicsPut), x(Extra::PicsPaste), x(Extra::PicsReset), None, x(Extra::PicsHdr), x(Extra::PicsPano), None, x(Extra::PicsCollect)]));
            });
            sub(ui, t("Ansicht", "View"), |ui| {
                list(ui, self, &mut go, &[x(Extra::PicsGrid), x(Extra::PicsSingle), x(Extra::PicsCompare), x(Extra::PicsBefore), x(Extra::PicsSplit), x(Extra::PicsShow), None, Some(ZoomIn), Some(ZoomOut), Some(Fit), None, Some(HidePanels), Some(Fullscreen), x(Extra::Simple), x(Extra::Expert)]);
                sub(ui, t("Theme", "Theme"), |ui| Theme::ALL.into_iter().for_each(|x| menu_item(ui, SetTheme(x), x.name().into(), true, Some(self.set.theme == x), &mut go)));
                sub(ui, t("Sprache", "Language"), |ui| Lang::ALL.into_iter().for_each(|x| menu_item(ui, Language(x), x.name().into(), true, Some(lang() == x), &mut go)));
            });
            sub(ui, t("Hilfe", "Help"), |ui| list(ui, self, &mut go, &[x(Extra::Help), x(Extra::Intro), None, Some(Shortcuts), x(Extra::Connect), Some(CheckUpdate), Some(Website), x(Extra::Issues), None, Some(About)]));
        });
        if let Some(c) = go {
            self.run(c);
        }
    }
    pub fn photo_status(&mut self, ui: &mut Ui) {
        let k = tk();
        let small = |s: String| RichText::new(s).size(11.5).color(k.muted);
        let (all, shown, sel) = (self.pics.all.len(), self.pics.shown.len(), self.pics.sel.len());
        let mut s = format!("{shown} {} {all} {}", t("von", "of"), t("Fotos", "photos"));
        if sel > 0 {
            s += &format!("  ·  {sel} {}", t("markiert", "selected"));
        }
        ui.label(small(s));
        let read = self.pics.all.iter().filter(|p| p.facts.is_some() || self.pics.failed(&p.path)).count();
        if self.pics.scanning || read < all {
            vline(ui);
            ui.add(Spinner::new().size(13.0).color(k.accent2));
            ui.label(small(format!("{} {read} / {all}", t("Lese Fotos", "Reading photos"))));
        }
        if let Some(r) = &self.pics.run {
            vline(ui);
            let n = r.done.load(std::sync::atomic::Ordering::Relaxed);
            let total = r.total.load(std::sync::atomic::Ordering::Relaxed);
            ui.add(ProgressBar::new(n as f32 / total.max(1) as f32).desired_width(140.0).desired_height(10.0));
            ui.label(small(format!("{} {n} / {total}", r.name)));
            if ui.small_button(t("Abbrechen", "Cancel")).clicked() {
                r.stop.set();
            }
            ui.ctx().request_repaint_after_secs(0.2);
        } else if let Some(b) = self.busy.first() {
            vline(ui);
            ui.add(Spinner::new().size(13.0).color(k.accent2));
            ui.label(small(format!("{b} …")));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            let set = &mut self.set.photo;
            let mut save = false;
            if self.pics.view == View::Grid {
                ui.spacing_mut().slider_width = 110.0;
                let s = ui.add(Slider::new(&mut set.thumb, 90.0..=400.0).show_value(false)).on_hover_text(t("Größe der Vorschau", "Preview size"));
                save = s.drag_stopped() || s.changed() && !s.dragged();
            }
            if tick(ui, &mut set.stack, RichText::new(t("Serien stapeln", "Stack Series")).size(11.5)).on_hover_text(t("Zeigt von jeder Serie nur das beste Bild", "Shows only the best image of each series")).changed() {
                self.pics.stale = true;
                save = true;
            }
            if save {
                self.set.save();
            }
        });
    }
}
