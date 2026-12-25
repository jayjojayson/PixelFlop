//! Anzeige „Einfach“: nur das Nötigste, mit derselben Werkzeugleiste links.
//!
//! Nichts wird abgeschaltet. Aktionen, Skripte und der Assistent können weiterhin alles.

use crate::app::App;
use crate::commands::{Cmd, menu_item};
use crate::lang::{Lang, t};
use crate::more::Extra;
use crate::theme::Theme;
use crate::tools::Tool;
use crate::widgets::primary;
use eframe::egui::*;

const TOOLS: &[Tool] = {
    use Tool::*;
    &[
        Move, MarqueeRect, MarqueeEllipse, Lasso, Wand, Crop, Eyedropper, SpotHeal, Brush, Pencil, Eraser, Gradient, Bucket, Text, ShapeRect, ShapeEllipse, ShapeTriangle, ShapeStar, ShapeLine, ShapeArrow, ShapeHeart, ShapeBubble,
        Hand, Zoom,
    ]
};
/// Filter, die sich ohne Vorwissen bedienen lassen.
const FILTERS: &[&str] = &["gaussian", "sharpen", "motion", "mosaic", "oilpaint", "emboss", "vignette"];

/// Menüs in der Reihenfolge der vollen Anzeige; `None` ist eine Trennlinie.
fn menus() -> Vec<(&'static str, Vec<Option<Cmd>>)> {
    use Cmd::*;
    let s = |v: &[Cmd]| v.iter().map(|c| Some(*c)).collect::<Vec<_>>();
    let join = |v: Vec<Vec<Option<Cmd>>>| v.join(&None);
    vec![
        (t("Datei", "File"), join(vec![s(&[New, X(Extra::NewModel), Open, Place]), s(&[Save, SaveAs, Export]), s(&[X(Extra::ToRelief)]), s(&[Print]), s(&[Close, Quit])])),
        (t("Bearbeiten", "Edit"), join(vec![s(&[Undo, Redo]), s(&[Cut, Copy, Paste, Clear]), s(&[FillFg, Transform]), s(&[X(Extra::MakeImage), X(Extra::Assistant)]), s(&[Palette, Prefs])])),
        (t("Bild", "Image"), join(vec![s(&[ImageSize, CanvasSize, CropSel]), s(&[RotCw, RotCcw, FlipH, FlipV])])),
        (t("Ebene", "Layer"), join(vec![s(&[NewLayer, DupLayer, DelLayer, RenameLayer]), s(&[LayerUp, LayerDown]), s(&[Merge, Flatten])])),
        (t("Auswahl", "Select"), join(vec![s(&[SelAll, Deselect, Inverse]), s(&[X(Extra::Subject)])])),
        (t("Filter", "Filter"), FILTERS.iter().filter(|f| pixelflop_core::filters::find(f).is_some()).map(|f| Some(Filter(f))).collect()),
        (t("Ansicht", "View"), join(vec![s(&[ZoomIn, ZoomOut, Fit, Zoom100]), s(&[Rulers, Grid, Fullscreen]), s(&[X(Extra::Simple), X(Extra::Expert)])])),
        (t("Hilfe", "Help"), join(vec![s(&[Shortcuts, CheckUpdate, Website, About])])),
    ]
}

impl App {
    /// Gehört ein Befehl zur eingestellten Anzeige?
    pub fn shows(&self, c: Cmd) -> bool {
        !self.set.simple || self.m().is_some() || matches!(c, Cmd::Recent(_) | Cmd::SetTheme(_) | Cmd::FollowSystem | Cmd::Language(_) | Cmd::HidePanels) || menus().iter().any(|m| m.1.contains(&Some(c)))
    }
    /// Sichtbare Werkzeuge jeder Gruppe.
    pub fn tool_groups(&self) -> Vec<Vec<Tool>> {
        self.toolbar().into_iter().map(|g| g.into_iter().filter(|x| self.shows_tool(*x)).collect()).collect()
    }
    pub fn shows_tool(&self, x: Tool) -> bool {
        !self.set.simple || TOOLS.contains(&x)
    }
    pub fn set_simple(&mut self, on: bool) {
        self.set.simple = on;
        if on {
            if !self.shows_tool(self.tool) {
                self.set_tool(Tool::Brush);
            }
            // Gemerkte Werkzeuge, die es hier nicht gibt, machen Platz.
            self.group.retain(|_, x| TOOLS.contains(x));
            self.docks.simple = None;
        }
        self.set.save();
    }
    pub fn simple_menus(&mut self, ui: &mut Ui, mark: &dyn Fn(Cmd, &App) -> Option<bool>, go: &mut Option<Cmd>) {
        let has = self.d().is_some();
        for (mi, (name, list)) in menus().into_iter().enumerate() {
            ui.menu_button(name, |ui| {
                ui.set_min_width(220.0);
                for c in list {
                    match c {
                        None => crate::custom::line(ui),
                        Some(c) => menu_item(ui, c, self.label(c), has, mark(c, self), go),
                    }
                    if c == Some(Cmd::Open) && !self.set.recent.is_empty() {
                        ui.menu_button(t("Zuletzt verwendet", "Open Recent"), |ui| {
                            for (i, p) in self.set.recent.iter().enumerate() {
                                if ui.add(Button::new(p.file_name().unwrap_or_default().to_string_lossy()).wrap_mode(TextWrapMode::Extend)).clicked() {
                                    *go = Some(Cmd::Recent(i));
                                    ui.close();
                                }
                            }
                        });
                    }
                }
                if mi == 6 {
                    ui.menu_button(t("Theme", "Theme"), |ui| Theme::ALL.into_iter().for_each(|x| menu_item(ui, Cmd::SetTheme(x), x.name().into(), has, mark(Cmd::SetTheme(x), self), go)));
                    ui.menu_button(t("Sprache", "Language"), |ui| Lang::ALL.into_iter().for_each(|x| menu_item(ui, Cmd::Language(x), x.name().into(), has, mark(Cmd::Language(x), self), go)));
                }
            });
        }
    }
    /// Umschalter zwischen beiden Anzeigen, für Einstellungen und Startbild.
    pub fn view_choice(&mut self, ui: &mut Ui) {
        for (on, n, tip) in [
            (true, t("Einfach", "Simple"), t("Nur das Nötigste: Malen, Text, Formen, Zuschneiden und einfache Filter", "Just the essentials: painting, text, shapes, cropping and simple filters")),
            (false, t("Experte", "Expert"), t("Alle Werkzeuge, Filter, Farbeinstellungen und Paneele", "All tools, filters, color settings and panels")),
        ] {
            if ui.selectable_label(self.set.simple == on, n).on_hover_text(tip).clicked() && self.set.simple != on {
                self.set_simple(on);
            }
        }
    }

    /// Optionsleiste mit den Angaben, die man wirklich braucht. `false` überlässt sie der vollen Fassung.
    pub fn simple_options(&mut self, ui: &mut Ui) -> bool {
        let tool = self.tool;
        let bar = |ui: &mut Ui, n: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str, log: bool| {
            ui.label(RichText::new(n).color(crate::theme::tk().muted).size(11.5));
            ui.spacing_mut().slider_width = 140.0;
            ui.add(Slider::new(v, r).logarithmic(log).suffix(unit).max_decimals(0)).on_hover_text(n);
            ui.add_space(6.0);
        };
        match tool {
            Tool::Move => {
                if ui.button(Cmd::Transform.name()).clicked() {
                    self.run(Cmd::Transform);
                }
            }
            x if x.paints() => {
                let b = self.opt.brush_mut(x);
                bar(ui, t("Größe", "Size"), &mut b.size, 1.0..=500.0, " px", true);
                let mut p = b.opacity * 100.0;
                bar(ui, t("Deckkraft", "Opacity"), &mut p, 1.0..=100.0, " %", false);
                b.opacity = p / 100.0;
            }
            Tool::Wand | Tool::Bucket => {
                let mut v = self.opt.tolerance as f32;
                bar(ui, t("Toleranz", "Tolerance"), &mut v, 0.0..=255.0, "", false);
                self.opt.tolerance = v as u32;
            }
            x if x.selects() => {
                let has = self.d().is_some_and(|d| d.doc.selection.is_some());
                for c in [Cmd::Deselect, Cmd::CropSel] {
                    if ui.add_enabled(has, Button::new(c.name())).clicked() {
                        self.run(c);
                    }
                }
            }
            Tool::Crop => {
                if primary(ui, t("Freistellen", "Crop")).clicked() {
                    self.commit_crop();
                }
                if ui.button(t("Zurücksetzen", "Reset")).clicked() {
                    self.start_crop();
                }
            }
            Tool::Eyedropper => crate::widgets::hint(ui, tool.tip()),
            _ => return false,
        }
        true
    }
}
