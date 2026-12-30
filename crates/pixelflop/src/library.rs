//! Vorgaben: Pinsel, Formen, Verläufe, Stile, Muster, Farbfelder und eingestellte Werkzeuge, in Gruppen und mit Suche.
//!
//! Ein Name „Gruppe/Name“ ordnet eine Vorgabe ein. Muster liegen als Bilder im Ordner `patterns`, alles andere in `presets.json`.

use crate::app::App;
use crate::dialogs::{Dialog, field};
use crate::dock::Pane;
use crate::extras::clean_name;
use crate::files::{file_name, stem, with_ext};
use crate::icons::Icon;
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra};
use crate::settings::dirs;
use crate::theme::tk;
use crate::tools::{Tool, ToolOpts, gradient_presets};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::adjust::GradientStop;
use pixelflop_core::blend::BlendMode;
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::*;
use pixelflop_core::figures;
use pixelflop_core::io::presets::{self, Presets, split};
use pixelflop_core::io::{self, flat, write_atomic};
use pixelflop_core::paint::Brush;
use pixelflop_core::shape::SubPath;
use pixelflop_core::tile::{self, Texture};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Brushes,
    Shapes,
    Gradients,
    Styles,
    Patterns,
    Swatches,
    Tools,
}

/// Ein Werkzeug mit seinem Pinsel und den Einstellungen, die es wirklich benutzt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolPreset {
    pub tool: String,
    #[serde(default)]
    pub brush: Option<Brush>,
    #[serde(default)]
    pub opts: Map<String, Value>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    pub brushes: Vec<(String, Brush)>,
    pub shapes: Vec<(String, Vec<SubPath>)>,
    pub gradients: Vec<(String, Vec<GradientStop>)>,
    pub styles: Vec<(String, LayerStyle)>,
    pub swatches: Vec<(String, [u8; 3])>,
    pub tools: Vec<(String, ToolPreset)>,
    #[serde(skip)]
    dirty: bool,
    /// Suchtext je Paneel.
    #[serde(skip)]
    find: HashMap<Kind, String>,
}

macro_rules! each {
    ($s:expr, $k:expr, $v:ident => $e:expr, $other:expr) => {
        match $k {
            Kind::Brushes => { let $v = &mut $s.brushes; $e }
            Kind::Shapes => { let $v = &mut $s.shapes; $e }
            Kind::Gradients => { let $v = &mut $s.gradients; $e }
            Kind::Styles => { let $v = &mut $s.styles; $e }
            Kind::Swatches => { let $v = &mut $s.swatches; $e }
            Kind::Tools => { let $v = &mut $s.tools; $e }
            Kind::Patterns => $other,
        }
    };
}

/// Hängt an, ohne einen Namen doppelt zu vergeben.
fn add<T>(v: &mut Vec<(String, T)>, name: String, x: T) {
    let name = free_name(&name, &|n| v.iter().any(|e| e.0 == n));
    v.push((name, x));
}
fn free_name(name: &str, taken: &dyn Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.into();
    }
    (2..).map(|i| format!("{name} {i}")).find(|n| !taken(n)).unwrap_or_default()
}
/// „Gruppe/Name“, ohne Gruppe nur der Name.
pub fn join(group: &str, name: &str) -> String {
    let c = |s: &str| s.trim().replace('/', "∕");
    if group.trim().is_empty() { c(name) } else { format!("{}/{}", c(group), c(name)) }
}

impl Library {
    pub fn load(old: &mut crate::settings::Settings) -> Library {
        let l: Option<Library> = dirs().and_then(|d| std::fs::read(d.data.join("presets.json")).ok()).and_then(|b| serde_json::from_slice(&b).ok());
        let mut l = l.unwrap_or_default();
        // Bis 0.2.4 standen Pinsel und Formen bei den Einstellungen.
        let (b, s) = (std::mem::take(&mut old.brushes), std::mem::take(&mut old.shapes));
        l.dirty = !b.is_empty() || !s.is_empty();
        b.into_iter().for_each(|(n, x)| add(&mut l.brushes, n, x));
        s.into_iter().for_each(|(n, x)| add(&mut l.shapes, n, x));
        l
    }
    pub fn touch(&mut self) {
        self.dirty = true;
    }
    pub fn add_brush(&mut self, name: &str, b: Brush) {
        add(&mut self.brushes, name.into(), b);
        self.dirty = true;
    }
    fn names(&mut self, k: Kind) -> Vec<String> {
        each!(self, k, v => v.iter().map(|x| x.0.clone()).collect(), vec![])
    }
    fn rename(&mut self, k: Kind, i: usize, name: String) {
        let names = self.names(k);
        let name = free_name(&name, &|n| names.iter().enumerate().any(|(j, e)| j != i && e == n));
        each!(self, k, v => if let Some(x) = v.get_mut(i) { x.0 = name }, {});
        self.dirty = true;
    }
    fn remove(&mut self, k: Kind, i: usize) {
        each!(self, k, v => if i < v.len() { v.remove(i); }, {});
        self.dirty = true;
    }
}

/// Farben und Muster für Stellen, die nur einen Ausschnitt der Oberfläche kennen.
#[derive(Default)]
pub struct Shelf {
    pub gradients: Vec<(String, Vec<GradientStop>)>,
    pub patterns: Vec<(Arc<Texture>, TextureId)>,
}
fn shelf_id() -> Id {
    Id::unique("shelf")
}
pub fn shelf(ui: &Ui) -> Arc<Shelf> {
    let have = ui.data(|d| d.get_temp::<Arc<Shelf>>(shelf_id()));
    have.unwrap_or_else(|| {
        ui.data_mut(|d| d.insert_temp(shelf_id().with("want"), true));
        ui.ctx().request_repaint();
        Arc::default()
    })
}
/// Alle Verläufe zum Anklicken: erst die mitgelieferten, dann die eigenen.
pub fn gradient_row(ui: &mut Ui, size: Vec2) -> Option<Vec<GradientStop>> {
    let own = shelf(ui);
    let mut hit = None;
    let mut row = |ui: &mut Ui| {
        ui.horizontal_wrapped(|ui| {
            for (n, s) in gradient_presets().iter().map(|(n, s)| (*n, s)).chain(own.gradients.iter().map(|(n, s)| (n.as_str(), s))) {
                if gradient_bar(ui, s, size, n).clicked() {
                    hit = Some(s.clone());
                }
            }
        });
    };
    if own.gradients.len() > 20 {
        ScrollArea::vertical().id_salt("gradients").max_height(120.0).show(ui, row);
    } else {
        row(ui);
    }
    hit
}
/// Alle Bildmuster zum Anklicken.
pub fn pattern_row(ui: &mut Ui, cur: Option<&Texture>) -> Option<Arc<Texture>> {
    let own = shelf(ui);
    let mut hit = None;
    ScrollArea::vertical().id_salt("patterns").max_height(150.0).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(4.0);
            for (x, tex) in &own.patterns {
                let (r, s) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                let on = cur == Some(&**x);
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &x.name));
                paint_tile(ui.painter(), r, *tex, x.w, x.h, on, s.hovered());
                if s.on_hover_text(&x.name).clicked() {
                    hit = Some(x.clone());
                }
            }
        });
    });
    hit
}
fn paint_tile(p: &Painter, r: Rect, tex: TextureId, w: u32, h: u32, on: bool, hot: bool) {
    let k = tk();
    let f = (r.width() / w.max(h) as f32).max(0.5);
    p.image(tex, r, Rect::from_min_size(Pos2::ZERO, r.size() / f / vec2(w as f32, h as f32)), Color32::WHITE);
    p.rect_stroke(r, 2.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on || hot { k.accent } else { k.border2 }), StrokeKind::Inside);
}

/// Mitgelieferte Ebenenstile.
pub fn styles() -> Vec<(&'static str, LayerStyle)> {
    let base = LayerStyle::default;
    let make = |f: &dyn Fn(&mut LayerStyle)| {
        let mut s = base();
        f(&mut s);
        s
    };
    let ramp = |v: &[(f32, [u8; 3])], angle: f32| FillSpec::Gradient {
        gradient: GradientSpec { kind: GradientKind::Linear, stops: v.iter().map(|(p, c)| GradientStop { pos: *p, color: [c[0], c[1], c[2], 255] }).collect(), reverse: false, dither: true },
        angle,
        scale: 100.0,
    };
    vec![
        (t("Weicher Schatten", "Soft Shadow"), make(&|s| {
            (s.drop_shadow.on, s.drop_shadow.distance, s.drop_shadow.size, s.drop_shadow.opacity) = (true, 6.0, 18.0, 0.4);
        })),
        (t("Sticker", "Sticker"), make(&|s| {
            (s.stroke.on, s.stroke.size, s.stroke.color) = (true, 5.0, [255; 3]);
            (s.drop_shadow.on, s.drop_shadow.distance, s.drop_shadow.size) = (true, 4.0, 8.0);
        })),
        (t("Kontur schwarz", "Black Outline"), make(&|s| (s.stroke.on, s.stroke.size, s.stroke.color) = (true, 3.0, [0; 3]))),
        (t("Neon", "Neon"), make(&|s| {
            (s.color.on, s.color.fill) = (true, FillSpec::Solid([255, 240, 252, 255]));
            (s.outer_glow.on, s.outer_glow.color, s.outer_glow.size, s.outer_glow.opacity) = (true, [255, 60, 200], 22.0, 0.95);
            (s.inner_glow.on, s.inner_glow.color, s.inner_glow.size) = (true, [255, 120, 220], 6.0);
        })),
        (t("Gold", "Gold"), make(&|s| {
            (s.gradient.on, s.gradient.fill) = (true, ramp(&[(0.0, [120, 53, 15]), (0.4, [251, 191, 36]), (0.55, [255, 251, 235]), (0.7, [245, 158, 11]), (1.0, [146, 64, 14])], 90.0));
            (s.bevel.on, s.bevel.size, s.bevel.depth) = (true, 5.0, 130.0);
            (s.drop_shadow.on, s.drop_shadow.distance, s.drop_shadow.size) = (true, 3.0, 7.0);
        })),
        (t("Chrom", "Chrome"), make(&|s| {
            (s.gradient.on, s.gradient.fill) = (true, ramp(&[(0.0, [51, 65, 85]), (0.45, [226, 232, 240]), (0.5, [71, 85, 105]), (1.0, [248, 250, 252])], 90.0));
            (s.bevel.on, s.bevel.size) = (true, 4.0);
        })),
        (t("Knopf", "Button"), make(&|s| {
            (s.gradient.on, s.gradient.fill) = (true, ramp(&[(0.0, [37, 88, 200]), (1.0, [110, 165, 255])], 90.0));
            (s.inner_shadow.on, s.inner_shadow.color, s.inner_shadow.blend, s.inner_shadow.distance, s.inner_shadow.size, s.inner_shadow.opacity) = (true, [255; 3], BlendMode::Screen, 2.0, 3.0, 0.6);
            (s.drop_shadow.on, s.drop_shadow.distance, s.drop_shadow.size) = (true, 3.0, 6.0);
        })),
        (t("Eingeprägt", "Letterpress"), make(&|s| {
            (s.inner_shadow.on, s.inner_shadow.distance, s.inner_shadow.size, s.inner_shadow.opacity) = (true, 3.0, 5.0, 0.7);
            (s.drop_shadow.on, s.drop_shadow.color, s.drop_shadow.blend, s.drop_shadow.distance, s.drop_shadow.size, s.drop_shadow.opacity) = (true, [255; 3], BlendMode::Screen, 1.0, 1.0, 0.7);
        })),
        (t("Glas", "Glass"), make(&|s| {
            (s.color.on, s.color.opacity, s.color.fill) = (true, 0.35, FillSpec::Solid([200, 230, 255, 255]));
            (s.bevel.on, s.bevel.size, s.bevel.soften) = (true, 9.0, 3.0);
            (s.satin.on, s.satin.color, s.satin.blend, s.satin.opacity) = (true, [255; 3], BlendMode::Screen, 0.35);
        })),
    ]
}

/// Einstellungen, die zu einem Werkzeug gehören.
fn opts_of(x: Tool) -> Vec<&'static str> {
    use Tool::*;
    let shape = ["shape_mode", "shape_fill", "shape_fill_fg", "shape_stroke", "shape_stroke_width", "shape_stroke_pos", "shape_dash", "radius", "sides", "star_points", "star_inner", "path_op"];
    let mut v: Vec<&str> = match x {
        Move => vec!["auto_select"],
        Frame => vec!["frame_round"],
        Artboard => vec!["board_color"],
        MarqueeRect | MarqueeEllipse | MarqueeRow | MarqueeCol => vec!["combine", "feather", "antialias", "marquee", "marquee_size"],
        Lasso | LassoPoly | LassoMagnet => vec!["combine", "feather", "antialias"],
        ObjectSelect => vec!["combine", "object_lasso", "all_layers"],
        SelectBrush => vec!["combine", "veil", "veil_color"],
        QuickSelect | Wand => vec!["combine", "antialias", "tolerance", "contiguous", "all_layers"],
        Bucket => vec!["tolerance", "contiguous", "antialias", "all_layers", "fill_opacity", "fill_gap", "fill_under", "fill_kind", "fill_rim"],
        EraserMagic => vec!["tolerance", "contiguous", "antialias", "all_layers", "fill_opacity"],
        Crop => vec!["crop_ratio", "crop_delete"],
        PerspCrop => vec!["persp_size"],
        Eyedropper => vec!["sample", "loupe"],
        SpotHeal => vec!["all_layers"],
        Stamp | Heal => vec!["aligned", "all_layers", "in_plane", "clone_turn", "clone_scale"],
        Patch => vec!["patch_target"],
        ContentMove => vec!["move_extend"],
        PatternStamp => vec!["aligned", "pattern"],
        Mixer => vec!["mixer"],
        Correct => vec!["correct"],
        EraserBg => vec!["bg_tolerance", "bg_sample", "bg_contiguous", "bg_protect"],
        Gradient => vec!["gradient", "gradient_live", "gradient_kind", "gradient_reverse", "gradient_dither", "fill_opacity"],
        Blur | Sharpen | Smudge => vec!["all_layers"],
        Liquify => vec!["liquify"],
        Dodge | Burn => vec!["tone"],
        Sponge => vec!["saturate"],
        ShapeOwn => shape.iter().copied().chain(["figure"]).collect(),
        Pen | PenCurve | PenFree => shape.to_vec(),
        x if x.is_shape() => shape.to_vec(),
        _ => vec![],
    };
    if x.mirrors() {
        v.push("symmetry");
    }
    v
}

/// Eine Zeile oder Kachel im Paneel.
struct Entry {
    name: String,
    own: Option<usize>,
    on: bool,
}
enum Act {
    Rename(usize),
    Remove(usize),
    SaveGroup(String),
    RenameGroup(String),
    RemoveGroup(String),
}

type Paint<'a> = &'a mut dyn FnMut(&mut App, &Ui, Rect, usize, &Response);

impl App {
    /// Schreibt Geändertes und frischt die geteilte Auswahl auf.
    pub fn library_tick(&mut self) {
        let ctx = self.ctx.clone();
        let want = ctx.data_mut(|d| d.remove_temp::<bool>(shelf_id().with("want"))).is_some();
        let have = || ctx.data(|d| d.get_temp::<Arc<Shelf>>(shelf_id())).is_some();
        if want || self.lib.dirty && have() || self.x.fresh_patterns && have() {
            let patterns = self.patterns().into_iter().filter_map(|(n, p)| Some((Texture::new(split(&n).1, &p)?, self.pattern_tex(&ctx, &n, &p)))).collect();
            ctx.data_mut(|d| d.insert_temp(shelf_id(), Arc::new(Shelf { gradients: self.lib.gradients.clone(), patterns })));
        }
        self.x.fresh_patterns = false;
        if std::mem::take(&mut self.lib.dirty) {
            if let (Some(d), Ok(b)) = (dirs(), serde_json::to_vec(&self.lib)) {
                let r = std::fs::create_dir_all(&d.data).map_err(io::Error::from).and_then(|()| write_atomic(&d.data.join("presets.json"), &b));
                if let Err(e) = r {
                    self.error(msg(e.message(de())));
                }
            }
        }
    }

    /// Vorgaben eines Paneels mit Suche und Gruppen. Meldet die angeklickte und ob Alt gedrückt war.
    fn shelf_ui(&mut self, ui: &mut Ui, kind: Kind, list: &[Entry], size: Vec2, paint: Paint) -> Option<(usize, bool)> {
        let mut act = None;
        let mut hit = None;
        let mut q = self.lib.find.get(&kind).cloned().unwrap_or_default();
        if list.len() > 24 || !q.is_empty() {
            ui.add(TextEdit::singleline(&mut q).hint_text(t("Vorgaben suchen", "Search presets")).desired_width(f32::INFINITY));
            self.lib.find.insert(kind, q.clone());
        }
        let q = q.trim().to_lowercase();
        let mut groups: Vec<(&str, Vec<usize>)> = vec![("", vec![])];
        for (i, e) in list.iter().enumerate().filter(|(_, e)| q.is_empty() || e.name.to_lowercase().contains(&q)) {
            let g = split(&e.name).0;
            match groups.iter_mut().find(|x| x.0 == g) {
                Some(x) => x.1.push(i),
                None => groups.push((g, vec![i])),
            }
        }
        if groups.iter().all(|g| g.1.is_empty()) {
            hint(ui, t("Nichts gefunden.", "Nothing found."));
        }
        let many = groups.len() > 6 && q.is_empty();
        for (g, v) in groups.iter().filter(|g| !g.1.is_empty()) {
            let mut cells = |ui: &mut Ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                ui.horizontal_wrapped(|ui| {
                    for i in v {
                        let e = &list[*i];
                        let size = if size.x > 0.0 { size } else { vec2(ui.available_width(), size.y) };
                        let (r, s) = ui.allocate_exact_size(size, Sense::click());
                        let name = split(&e.name).1;
                        s.widget_info(|| WidgetInfo::selected(Role::Button, true, e.on, name));
                        if ui.is_rect_visible(r) {
                            paint(self, ui, r, *i, &s);
                        }
                        if s.clicked() {
                            hit = Some((*i, ui.input(|i| i.modifiers.alt)));
                        }
                        if let Some(o) = e.own {
                            s.context_menu(|ui| {
                                for (n, a) in [(t("Umbenennen und einordnen …", "Rename and Group…"), Act::Rename(o)), (t("Löschen", "Delete"), Act::Remove(o))] {
                                    if ui.add(Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked() {
                                        act = Some(a);
                                        ui.close();
                                    }
                                }
                            });
                        }
                        s.on_hover_text(name);
                    }
                });
            };
            if g.is_empty() {
                cells(ui);
                ui.add_space(4.0);
                continue;
            }
            let head = RichText::new(format!("{g}  ({})", v.len())).size(12.0).color(tk().text);
            let open = CollapsingHeader::new(head).id_salt((kind, *g)).default_open(!many).open((!q.is_empty()).then_some(true)).show_unindented(ui, cells);
            open.header_response.context_menu(|ui| {
                for (n, a) in [(t("Gruppe sichern …", "Save Group…"), Act::SaveGroup((*g).into())), (t("Gruppe umbenennen …", "Rename Group…"), Act::RenameGroup((*g).into())), (t("Gruppe löschen", "Delete Group"), Act::RemoveGroup((*g).into()))] {
                    if ui.add(Button::new(n).wrap_mode(TextWrapMode::Extend)).clicked() {
                        act = Some(a);
                        ui.close();
                    }
                }
            });
        }
        match act {
            Some(Act::Rename(i)) => {
                let n = self.preset_names(kind).get(i).cloned().unwrap_or_default();
                let (g, n) = split(&n);
                self.dialog = Some(Dialog::Ask(Ask::Preset { kind, index: Some(i), name: n.into(), group: g.into(), was: String::new() }));
            }
            Some(Act::RenameGroup(g)) => self.dialog = Some(Dialog::Ask(Ask::Preset { kind, index: None, name: String::new(), group: g.clone(), was: g })),
            Some(Act::Remove(i)) => self.preset_remove(kind, i),
            Some(Act::RemoveGroup(g)) => {
                let names = self.preset_names(kind);
                (0..names.len()).rev().filter(|i| split(&names[*i]).0 == g).for_each(|i| self.preset_remove(kind, i));
                self.toast(format!("„{g}“ {}", t("ist gelöscht.", "has been deleted.")));
            }
            Some(Act::SaveGroup(g)) => self.save_presets(kind, Some(&g)),
            None => {}
        }
        hit
    }
    /// Knöpfe zum Laden und Sichern unter den Vorgaben.
    fn shelf_foot(&mut self, ui: &mut Ui, kind: Kind) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button(t("Laden …", "Load…")).on_hover_text(t("Eigene Sammlungen und Vorgabedateien vieler anderer Programme", "Your own collections and preset files of many other programs")).clicked() {
                self.load_presets();
            }
            let own = !self.preset_names(kind).is_empty() || kind == Kind::Swatches;
            if ui.add_enabled(own, Button::new(t("Sichern …", "Save…"))).clicked() {
                self.save_presets(kind, None);
            }
        });
    }

    fn preset_names(&mut self, k: Kind) -> Vec<String> {
        if k == Kind::Patterns { self.own_patterns().iter().map(|p| p.0.clone()).collect() } else { self.lib.names(k) }
    }
    fn preset_remove(&mut self, k: Kind, i: usize) {
        match k {
            Kind::Patterns => self.drop_pattern(i),
            Kind::Shapes => {
                self.lib.remove(k, i);
                self.typo.figs.retain(|k, _| !k.starts_with("own "));
                self.opt.figure = 0;
            }
            _ => self.lib.remove(k, i),
        }
    }
    /// Übernimmt Name und Gruppe aus dem Dialog; ohne Platz gilt es der ganzen Gruppe.
    pub fn preset_rename(&mut self, k: Kind, i: Option<usize>, name: &str, group: &str, was: &str) {
        let names = self.preset_names(k);
        let list: Vec<(usize, String)> = match i {
            Some(i) if !name.trim().is_empty() => vec![(i, join(group, name))],
            Some(_) => return,
            None => names.iter().enumerate().filter(|(_, n)| split(n).0 == was).map(|(i, n)| (i, join(group, split(n).1))).collect(),
        };
        for (i, n) in list {
            if k == Kind::Patterns { self.move_pattern(i, &n) } else { self.lib.rename(k, i, n) }
        }
        self.typo.figs.retain(|k, _| !k.starts_with("own "));
    }

    // ---- Laden und Sichern ----

    pub fn load_presets(&mut self) {
        if let Some(v) = self.picker().set_title(t("Vorgaben laden", "Load Presets")).add_filter(t("Vorgaben", "Presets"), presets::EXT).pick_files() {
            v.into_iter().for_each(|p| self.import_presets(p));
        }
    }
    pub fn import_presets(&mut self, p: PathBuf) {
        self.spawn(t("Lade Vorgaben", "Loading presets"), move || {
            let r = std::fs::read(&p).map_err(io::Error::from).and_then(|b| presets::read(&b, &io::extension(&p)));
            Box::new(move |a: &mut App| match r {
                Ok(s) => a.add_presets(s, &stem(&file_name(&p))),
                Err(e) => a.error(format!("{}: {}", file_name(&p), msg(e.message(de())))),
            })
        });
    }
    /// Nimmt eine Sammlung auf; was keine Gruppe hat, kommt in eine mit dem Namen der Datei.
    pub fn add_presets(&mut self, s: Presets, file: &str) {
        let tools: Vec<(String, ToolPreset)> = s.tools.iter().filter_map(|(n, v)| Some((n.clone(), serde_json::from_value(v.clone()).ok()?))).collect();
        let n = s.count() + tools.len() - s.tools.len();
        let place = |n: &str| if split(n).0.is_empty() { join(file, n) } else { n.to_string() };
        let first = [
            (s.brushes.len(), Pane::Brushes), (s.gradients.len(), Pane::Gradients), (s.styles.len(), Pane::Styles), (s.shapes.len(), Pane::Shapes), (s.swatches.len(), Pane::Swatches), (tools.len(), Pane::ToolPresets), (s.patterns.len(), Pane::Patterns),
        ];
        for x in &s.patterns {
            self.add_pattern(&place(&x.name), &x.to_pixels());
        }
        let l = &mut self.lib;
        s.brushes.into_iter().for_each(|(n, x)| add(&mut l.brushes, place(&n), x));
        s.gradients.into_iter().for_each(|(n, x)| add(&mut l.gradients, place(&n), x));
        s.styles.into_iter().for_each(|(n, x)| add(&mut l.styles, place(&n), x));
        s.shapes.into_iter().for_each(|(n, x)| add(&mut l.shapes, place(&n), unit(x)));
        s.swatches.into_iter().for_each(|(n, x)| add(&mut l.swatches, place(&n), x));
        tools.into_iter().for_each(|(n, x)| add(&mut l.tools, place(&n), x));
        l.dirty = true;
        if let Some((_, x)) = first.iter().find(|f| f.0 > 0) {
            self.show_pane(*x);
        }
        self.toast(format!("„{file}“: {n} {}", t("Vorgaben geladen", "presets loaded")));
    }
    /// Eigene Vorgaben einer Art, auf Wunsch nur eine Gruppe.
    pub fn collect(&mut self, k: Kind, group: Option<&str>) -> Presets {
        fn some<T: Clone>(v: &[(String, T)], g: Option<&str>) -> Vec<(String, T)> {
            v.iter().filter(|x| g.is_none_or(|g| split(&x.0).0 == g)).cloned().collect()
        }
        let mut o = Presets::default();
        match k {
            Kind::Brushes => o.brushes = some(&self.lib.brushes, group),
            Kind::Shapes => o.shapes = some(&self.lib.shapes, group),
            Kind::Gradients => o.gradients = some(&self.lib.gradients, group),
            Kind::Styles => o.styles = some(&self.lib.styles, group),
            Kind::Tools => o.tools = some(&self.lib.tools, group).into_iter().map(|(n, p)| (n, serde_json::to_value(p).unwrap_or_default())).collect(),
            Kind::Swatches => {
                if group.is_none() {
                    o.swatches = self.set.swatches.iter().map(|c| (hex(*c), *c)).collect();
                }
                o.swatches.extend(some(&self.lib.swatches, group));
            }
            Kind::Patterns => o.patterns = self.own_patterns().iter().filter(|p| group.is_none_or(|g| split(&p.0).0 == g)).filter_map(|(n, p, _)| Texture::new(n, p)).collect(),
        }
        o
    }
    fn save_presets(&mut self, k: Kind, group: Option<&str>) {
        let name = clean_name(group.unwrap_or(t("Meine Vorgaben", "My Presets")));
        let mut f = self.picker().set_title(t("Vorgaben sichern", "Save Presets")).set_file_name(format!("{name}.pfset")).add_filter("PixelFlop", &["pfset"]);
        if k == Kind::Swatches {
            f = f.add_filter("ASE", &["ase"]).add_filter("ACO", &["aco"]).add_filter("GPL", &["gpl"]);
        }
        if let Some(p) = f.save_file() {
            self.export_presets(k, group, p);
        }
    }
    pub fn export_presets(&mut self, k: Kind, group: Option<&str>, p: PathBuf) {
        let s = self.collect(k, group);
        let e = io::extension(&p);
        let (p, b) = if k == Kind::Swatches && ["ase", "aco", "gpl"].contains(&e.as_str()) {
            (p, presets::write_swatches(&s.swatches, &e))
        } else {
            (if e == "pfset" { p } else { with_ext(p, "pfset") }, serde_json::to_vec(&s).unwrap_or_default())
        };
        match write_atomic(&p, &b) {
            Ok(()) => self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p))),
            Err(e) => self.error(msg(e.message(de()))),
        }
    }

    // ---- Paneele ----

    pub fn swatches_panel(&mut self, ui: &mut Ui) {
        let loose = self.set.swatches.clone();
        let nl = loose.len();
        let all: Vec<[u8; 3]> = loose.iter().copied().chain(self.lib.swatches.iter().map(|s| s.1)).collect();
        let mut del = None;
        let list: Vec<Entry> = self.lib.swatches.iter().enumerate().map(|(i, s)| Entry { name: s.0.clone(), own: Some(i), on: false }).collect();
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        let mut hit = None;
        ui.horizontal_wrapped(|ui| {
            for (i, c) in loose.iter().enumerate() {
                let r = swatch(ui, rgb(*c), Vec2::splat(21.0), &hex(*c));
                if r.clicked() {
                    hit = Some((i, ui.input(|i| i.modifiers.alt)));
                }
                r.context_menu(|ui| {
                    if ui.add(Button::new(t("Benennen und einordnen …", "Name and Group…")).wrap_mode(TextWrapMode::Extend)).clicked() {
                        // Benannte Farben ziehen in die Sammlung um.
                        del = Some((i, true));
                        ui.close();
                    }
                    if ui.add(Button::new(t("Löschen", "Delete"))).clicked() {
                        del = Some((i, false));
                        ui.close();
                    }
                });
                r.on_hover_text(format!("{}\n{}", hex(*c), t("Alt: Hintergrund, Rechtsklick: mehr", "Alt: background, right-click: more")));
            }
            if icon_button(ui, Icon::Plus, 21.0, false, t("Vordergrundfarbe hinzufügen", "Add foreground color")).clicked() {
                let c = [self.fg[0], self.fg[1], self.fg[2]];
                if !self.set.swatches.contains(&c) {
                    self.set.swatches.push(c);
                }
            }
        });
        if let Some((i, name)) = del {
            let c = self.set.swatches.remove(i);
            if name {
                add(&mut self.lib.swatches, hex(c), c);
                self.lib.touch();
                self.dialog = Some(Dialog::Ask(Ask::Preset { kind: Kind::Swatches, index: Some(self.lib.swatches.len() - 1), name: hex(c), group: String::new(), was: String::new() }));
            }
        }
        if !list.is_empty() {
            ui.add_space(4.0);
            let colors: Vec<[u8; 3]> = self.lib.swatches.iter().map(|s| s.1).collect();
            let h = self.shelf_ui(ui, Kind::Swatches, &list, Vec2::splat(21.0), &mut |_, ui, r, i, s| {
                let k = tk();
                ui.painter().rect(r, 4.0, rgb(colors[i]), Stroke::new(1.0, if s.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
            });
            hit = hit.or(h.map(|(i, alt)| (i + nl, alt)));
        }
        if let Some((c, alt)) = hit.and_then(|(i, alt)| Some((all.get(i)?, alt))) {
            let v = [c[0], c[1], c[2], 255];
            if alt { self.bg = v } else { self.fg = v }
        }
        self.shelf_foot(ui, Kind::Swatches);
    }

    pub fn gradients_panel(&mut self, ui: &mut Ui) {
        let base = gradient_presets();
        let nb = base.len();
        let list: Vec<Entry> = base.iter().map(|b| (b.0.to_string(), None)).chain(self.lib.gradients.iter().enumerate().map(|(i, g)| (g.0.clone(), Some(i)))).map(|(name, own)| Entry { name, own, on: false }).collect();
        let hit = self.shelf_ui(ui, Kind::Gradients, &list, vec2(56.0, 24.0), &mut |a, ui, r, i, s| {
            let g = base.get(i).map(|b| &b.1).or_else(|| a.lib.gradients.get(i - nb).map(|g| &g.1));
            if let Some(g) = g {
                paint_gradient(ui.painter(), r, g);
            }
            ui.painter().rect_stroke(r, 3.0, Stroke::new(1.0, if s.hovered() { tk().accent } else { tk().border2 }), StrokeKind::Inside);
        });
        if let Some((i, _)) = hit {
            let g = base.get(i).map(|b| b.1.clone()).unwrap_or_else(|| self.lib.gradients[i - nb].1.clone());
            self.use_gradient(g);
        }
        ui.add_space(4.0);
        if ui.button(t("Verlauf des Werkzeugs aufnehmen", "Add Tool Gradient")).clicked() {
            let s = self.gradient_spec().stops;
            let n = format!("{} {}", t("Verlauf", "Gradient"), self.lib.gradients.len() + 1);
            add(&mut self.lib.gradients, n, s);
            self.lib.touch();
        }
        self.shelf_foot(ui, Kind::Gradients);
    }
    /// Ein Klick färbt die aktive Verlaufsebene um, sonst gilt der Verlauf dem Werkzeug.
    fn use_gradient(&mut self, g: Vec<GradientStop>) {
        let fits = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(&l.kind, LayerKind::Fill(FillSpec::Gradient { .. })));
        if fits {
            self.tweak(t("Verlauf", "Gradient"), |d| {
                if let Some(LayerKind::Fill(FillSpec::Gradient { gradient, .. })) = d.active_mut().map(|l| &mut l.kind) {
                    gradient.stops = g;
                }
            });
            return;
        }
        (self.opt.gradient, self.opt.gradient_live) = (g, 0);
        self.set_tool(Tool::Gradient);
    }

    pub fn styles_panel(&mut self, ui: &mut Ui) {
        let base = styles();
        let nb = base.len();
        let list: Vec<Entry> = base.iter().map(|b| (b.0.to_string(), None)).chain(self.lib.styles.iter().enumerate().map(|(i, g)| (g.0.clone(), Some(i)))).map(|(name, own)| Entry { name, own, on: false }).collect();
        let hit = self.shelf_ui(ui, Kind::Styles, &list, Vec2::splat(46.0), &mut |a, ui, r, i, s| {
            let k = tk();
            let Some(st) = base.get(i).map(|b| b.1.clone()).or_else(|| a.lib.styles.get(i - nb).map(|g| g.1.clone())) else { return };
            // Der Schlüssel folgt dem Inhalt, damit Umsortiertes nicht das falsche Bild zeigt.
            let key = format!("stil {:x}", hash(&serde_json::to_vec(&st).unwrap_or_default()));
            let tex = a.x.tex.entry(key).or_insert_with(|| ui.ctx().load_texture("stil", style_image(&st), TextureOptions::LINEAR)).id();
            ui.painter().rect_filled(r, k.rad(0.6), Color32::from_gray(150));
            ui.painter().image(tex, r, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
            ui.painter().rect_stroke(r, k.rad(0.6), Stroke::new(1.0, if s.hovered() { k.accent } else { k.border2 }), StrokeKind::Inside);
        });
        if let Some((i, _)) = hit {
            let s = base.get(i).map(|b| b.1.clone()).unwrap_or_else(|| self.lib.styles[i - nb].1.clone());
            self.use_style(s);
        }
        ui.add_space(4.0);
        let st = self.d().and_then(|d| d.doc.active_layer()).and_then(|l| Some((l.name.clone(), l.style.clone()?)));
        if ui.add_enabled(st.is_some(), Button::new(t("Stil der Ebene aufnehmen", "Add Style of Layer"))).clicked() {
            if let Some((n, s)) = st {
                add(&mut self.lib.styles, join("", &n), *s);
                self.lib.touch();
            }
        }
        self.shelf_foot(ui, Kind::Styles);
    }
    pub fn use_style(&mut self, s: LayerStyle) {
        let ok = self.edit(t("Ebenenstil", "Layer Style"), |d, _| {
            let mut any = false;
            for i in d.selected.clone() {
                if let Some(l) = d.layer_mut(i) {
                    l.style = Some(Box::new(s.clone()));
                    any = true;
                }
            }
            any
        });
        if !ok {
            self.toast(t("Keine Ebene ausgewählt.", "No layer selected."));
        }
    }

    pub fn patterns_panel(&mut self, ui: &mut Ui) {
        let nb = tile::patterns().len();
        let v = self.patterns();
        let list: Vec<Entry> = v.iter().enumerate().map(|(i, p)| Entry { name: p.0.clone(), own: i.checked_sub(nb), on: i == self.opt.pattern }).collect();
        let hit = self.shelf_ui(ui, Kind::Patterns, &list, Vec2::splat(44.0), &mut |a, ui, r, i, s| {
            let (n, p) = &v[i];
            let tex = a.pattern_tex(ui.ctx(), n, p);
            paint_tile(ui.painter(), r, tex, p.w, p.h, i == a.opt.pattern, s.hovered());
        });
        if let Some((i, _)) = hit {
            self.opt.pattern = i;
            let fits = self.d().and_then(|d| d.doc.active_layer()).is_some_and(|l| matches!(&l.kind, LayerKind::Fill(FillSpec::Tile { .. } | FillSpec::Pattern { .. })));
            if let (true, Some(image)) = (fits, Texture::new(split(&v[i].0).1, &v[i].1)) {
                self.tweak(t("Muster", "Pattern"), |d| {
                    if let Some(l) = d.active_mut() {
                        let scale = if let LayerKind::Fill(FillSpec::Tile { scale, .. }) = &l.kind { *scale } else { 100.0 };
                        l.kind = LayerKind::Fill(FillSpec::Tile { image, scale });
                    }
                });
            }
        }
        ui.add_space(4.0);
        if ui.add_enabled(!self.docs.is_empty(), Button::new(crate::commands::Cmd::DefinePattern.name())).on_hover_text(t("Nimmt die Auswahl oder das ganze Bild als Kachel", "Uses the selection or the whole image as a tile")).clicked() {
            self.define_pattern();
        }
        self.shelf_foot(ui, Kind::Patterns);
    }

    /// Auswahl der Pinsel für ein Werkzeug.
    pub fn brush_shelf(&mut self, ui: &mut Ui, x: Tool) {
        let base = pixelflop_core::paint::presets();
        let nb = base.len();
        let list: Vec<Entry> = base.iter().map(|b| (t(b.0, b.1).to_string(), None)).chain(self.lib.brushes.iter().enumerate().map(|(i, g)| (g.0.clone(), Some(i)))).map(|(name, own)| Entry { name, own, on: false }).collect();
        let hit = self.shelf_ui(ui, Kind::Brushes, &list, vec2(56.0, 42.0), &mut |a, ui, r, i, s| {
            let k = tk();
            let Some(b) = base.get(i).map(|b| b.2.clone()).or_else(|| a.lib.brushes.get(i - nb).map(|b| b.1.clone())) else { return };
            let n = split(&list[i].name).1;
            ui.painter().rect(r, k.rad(0.6), k.panel2, Stroke::new(1.0, if s.hovered() { k.accent } else { k.border }), StrokeKind::Inside);
            // Ein echter Probestrich zeigt den Charakter des Pinsels.
            let tex = a.brush_sample(ui.ctx(), &format!("{i} {n} {}", b.size), &b);
            ui.painter().image(tex, Rect::from_min_size(r.min, vec2(r.width(), 30.0)), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), k.text);
            ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.center_bottom() - vec2(0.0, 2.0), Align2::CENTER_BOTTOM, n, FontId::proportional(9.0), k.muted);
        });
        if let Some((i, _)) = hit {
            let b = base.get(i).map(|b| b.2.clone()).unwrap_or_else(|| self.lib.brushes[i - nb].1.clone());
            let keep = self.opt.brush(x);
            // Beim Radierer und Co. bleibt die eingestellte Deckkraft erhalten.
            *self.opt.brush_mut(x) = Brush { opacity: keep.opacity, ..b };
        }
        self.shelf_foot(ui, Kind::Brushes);
    }

    /// Alle Formen: mitgelieferte und eigene.
    pub fn figures_panel(&mut self, ui: &mut Ui) {
        let nb = figures::all().len();
        let on = |a: &App, i: usize| a.tool == Tool::ShapeOwn && a.opt.figure == i;
        let list: Vec<Entry> = figures::all().iter().map(|f| (t(f.de, f.en).to_string(), None)).chain(self.lib.shapes.iter().enumerate().map(|(i, s)| (s.0.clone(), Some(i)))).enumerate().map(|(i, (name, own))| Entry { name, own, on: on(self, i) }).collect();
        let hit = self.shelf_ui(ui, Kind::Shapes, &list, Vec2::splat(40.0), &mut |a, ui, r, i, s| {
            let k = tk();
            let on = on(a, i);
            ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else if s.hovered() { k.panel3 } else { Color32::TRANSPARENT });
            let Some(path) = figures::all().get(i).map(|f| &f.path).or_else(|| a.lib.shapes.get(i - nb).map(|s| &s.1)) else { return };
            let key = if i < nb { figures::all()[i].en.to_string() } else { format!("own {}", list[i].name) };
            let tex = a.typo.figs.entry(key).or_insert_with(|| ui.ctx().load_texture("figure", crate::typeset::figure_image(path), TextureOptions::LINEAR));
            ui.painter().image(tex.id(), r.shrink(5.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), if on { k.accent2 } else { k.text });
        });
        ui.add_space(4.0);
        if ui.add_enabled(!self.docs.is_empty(), Button::new(Extra::KeepShape.name())).clicked() {
            self.run(crate::commands::Cmd::X(Extra::KeepShape));
        }
        self.shelf_foot(ui, Kind::Shapes);
        if let Some((i, _)) = hit {
            self.opt.figure = i;
            self.set_tool(Tool::ShapeOwn);
        }
    }
    pub fn keep_shape(&mut self, name: String, path: Vec<SubPath>) {
        add(&mut self.lib.shapes, join("", &name), path);
        self.lib.touch();
        let name = self.lib.shapes.last().map(|s| s.0.clone()).unwrap_or_default();
        self.opt.figure = figures::all().len() + self.lib.shapes.len() - 1;
        self.toast(format!("„{name}“ {}", t("ist jetzt im Paneel „Formen“.", "is now in the Shapes panel.")));
    }

    // ---- Werkzeugvorgaben ----

    pub fn tool_preset(&mut self) -> ToolPreset {
        let x = self.tool;
        let all = serde_json::to_value(&self.opt).unwrap_or_default();
        let mut opts: Map<String, Value> = opts_of(x).into_iter().filter_map(|k| Some((k.to_string(), all.get(k)?.clone()))).collect();
        // Plätze in Sammlungen ändern sich, Namen bleiben.
        if opts.remove("pattern").is_some() {
            if let Some((n, _)) = self.patterns().get(self.opt.pattern) {
                opts.insert("pattern_name".into(), n.clone().into());
            }
        }
        if opts.remove("figure").is_some() {
            opts.insert("figure_name".into(), self.figure_names().get(self.opt.figure).cloned().into());
        }
        ToolPreset { tool: format!("{x:?}"), brush: x.has_brush().then(|| self.opt.brush(x)), opts }
    }
    fn figure_names(&self) -> Vec<String> {
        figures::all().iter().map(|f| f.en.to_string()).chain(self.lib.shapes.iter().map(|s| s.0.clone())).collect()
    }
    pub fn use_tool_preset(&mut self, p: &ToolPreset) {
        let Some(x) = Tool::ALL.iter().copied().find(|x| format!("{x:?}") == p.tool) else {
            self.toast(t("Dieses Werkzeug gibt es hier nicht.", "This tool does not exist here."));
            return;
        };
        self.set_tool(x);
        let mut all = serde_json::to_value(&self.opt).unwrap_or_default();
        if let Some(o) = all.as_object_mut() {
            let ok = opts_of(x);
            for (k, v) in p.opts.iter().filter(|(k, _)| ok.contains(&k.as_str())) {
                o.insert(k.clone(), v.clone());
            }
        }
        match serde_json::from_value::<ToolOpts>(all) {
            Ok(o) => self.opt = o,
            Err(_) => return self.toast(t("Diese Vorgabe passt nicht zu dieser Version.", "This preset does not fit this version.")),
        }
        let name = |k: &str| p.opts.get(k).and_then(Value::as_str);
        if let Some(i) = name("pattern_name").and_then(|n| self.patterns().iter().position(|p| p.0 == n)) {
            self.opt.pattern = i;
        }
        if let Some(i) = name("figure_name").and_then(|n| self.figure_names().iter().position(|p| p == n)) {
            self.opt.figure = i;
        }
        if let Some(b) = &p.brush {
            *self.opt.brush_mut(x) = b.clone();
        }
    }
    pub fn tool_presets_panel(&mut self, ui: &mut Ui) {
        if self.lib.tools.is_empty() {
            hint(ui, t("Merkt sich ein Werkzeug mit allen Einstellungen, etwa einen Pinsel oder ein Freistellformat.", "Remembers a tool with all its settings, such as a brush or a crop format."));
            ui.add_space(4.0);
        }
        let list: Vec<Entry> = self.lib.tools.iter().enumerate().map(|(i, s)| Entry { name: s.0.clone(), own: Some(i), on: false }).collect();
        if !list.is_empty() {
            let hit = self.shelf_ui(ui, Kind::Tools, &list, vec2(0.0, 27.0), &mut |a, ui, r, i, s| {
                let k = tk();
                if s.hovered() {
                    ui.painter().rect_filled(r, k.rad(0.6), k.panel3);
                }
                let icon = Tool::ALL.iter().find(|x| a.lib.tools.get(i).is_some_and(|p| p.1.tool == format!("{x:?}"))).map_or(Icon::Settings, |x| x.icon());
                crate::icons::paint(ui.painter(), Rect::from_center_size(r.left_center() + vec2(15.0, 0.0), Vec2::splat(17.0)), icon, k.accent2);
                ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(r.left_center() + vec2(31.0, 0.0), Align2::LEFT_CENTER, split(&list[i].name).1, FontId::proportional(12.0), k.text);
            });
            if let Some(p) = hit.and_then(|(i, _)| self.lib.tools.get(i)).map(|p| p.1.clone()) {
                self.use_tool_preset(&p);
            }
        }
        if ui.button(t("Aktuelles Werkzeug aufnehmen", "Add Current Tool")).clicked() {
            let p = self.tool_preset();
            let n = match &p.brush {
                Some(b) => format!("{} {:.0} px", self.tool.name(), b.size),
                None => self.tool.name().to_string(),
            };
            add(&mut self.lib.tools, n, p);
            self.lib.touch();
        }
        self.shelf_foot(ui, Kind::Tools);
    }
}

/// Dialog für Name und Gruppe.
pub fn preset_fields(ui: &mut Ui, name: &mut String, group: &mut String, whole: bool, known: &[String]) {
    if !whole {
        field(ui, t("Name", "Name"), |ui| _ = ui.add(TextEdit::singleline(name).desired_width(170.0)));
    }
    field(ui, t("Gruppe", "Group"), |ui| {
        ui.add(TextEdit::singleline(group).desired_width(if known.is_empty() { 170.0 } else { 140.0 }));
        if !known.is_empty() {
            let b = icon_button(ui, Icon::Down, 22.0, false, t("Vorhandene Gruppen", "Existing groups"));
            Popup::menu(&b).show(|ui| {
                for g in known {
                    if ui.add(Button::new(g).wrap_mode(TextWrapMode::Extend)).clicked() {
                        group.clone_from(g);
                    }
                }
            });
        }
    });
}
impl App {
    pub fn preset_groups(&mut self, k: Kind) -> Vec<String> {
        let mut v: Vec<String> = self.preset_names(k).iter().map(|n| split(n).0.to_string()).filter(|g| !g.is_empty()).collect();
        v.sort();
        v.dedup();
        v
    }
}

fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}
fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, v| (h ^ *v as u64).wrapping_mul(0x100_0000_01b3))
}
/// Bringt eine Form auf das Maß der Sammlung: längere Seite 100.
fn unit(path: Vec<SubPath>) -> Vec<SubPath> {
    let Some((mut p, w, h)) = figures::normal(&path) else { return path };
    let k = 100.0 / w.max(h);
    pixelflop_core::shape::map_subs(&mut p, &|q| [q[0] * k, q[1] * k]);
    p
}
/// Ein abgerundetes Quadrat im Stil.
fn style_image(s: &LayerStyle) -> ColorImage {
    const N: i32 = 92;
    let mut p = PixelBuf::new(52, 52);
    for y in 0..52 {
        for x in 0..52 {
            let d = |v: i32| ((v as f32 - 25.5).abs() - 17.5).max(0.0);
            let a = (8.5 - (d(x).powi(2) + d(y).powi(2)).sqrt()).clamp(0.0, 1.0);
            p.set(x, y, [214, 219, 230, (a * 255.0) as u8]);
        }
    }
    let mut l = Layer::raster("", p, (N - 52) / 2, (N - 52) / 2);
    l.style = Some(Box::new(LayerStyle { visible: true, ..s.clone() }));
    let d = Document::from_layers(N as u32, N as u32, 72.0, vec![l]);
    let b = Compositor::default().flatten(&d);
    ColorImage::from_rgba_unmultiplied([N as usize; 2], &b.data)
}
/// Muster als PNG in den Ordner der Muster.
pub fn write_pattern(path: &std::path::Path, p: &PixelBuf) -> io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    write_atomic(path, &flat::encode(p, &Default::default(), &flat::ExportOptions::default())?)
}
