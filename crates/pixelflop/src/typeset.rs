//! Alles rund um Text: Formate, Glyphen, Suchen und Ersetzen, Rechtschreibung, Text auf Pfaden und in Formen.
//! Dazu die Sammlung fertiger und eigener Formen.

use crate::app::App;
use crate::commands::Cmd;
use crate::dialogs::Dialog;
use crate::doc::Target;
use crate::icons::Icon;
use crate::lang::{Lang, lang, t};
use crate::more::{Ask, Extra};
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::tools::Tool;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::document::{Document, FillSpec, Layer, LayerId, LayerKind, StrokePos};
use pixelflop_core::figures;
use pixelflop_core::shape::{self, ShapeKind, ShapeSpec, SubPath, map_subs};
use pixelflop_core::text::{self as typo, Flow, Look, Par, StyleOf, TextSpec, TextStyle};
use pixelflop_core::web;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Default)]
pub struct Typeset {
    pub open: bool,
    pub tab: usize,
    /// Schreibmarke im Eingabefeld, in Zeichen.
    pub cursor: usize,
    /// Markierung, die das Eingabefeld beim nächsten Bild übernimmt.
    pub pick: Option<(usize, usize)>,
    /// Name des nächsten Formats und das Format, das gerade umbenannt wird.
    name: String,
    renaming: Option<usize>,
    find: Find,
    glyphs: Glyphs,
    spell: Spell,
    /// Vorschaubilder der Formen.
    figs: HashMap<String, TextureHandle>,
}
#[derive(Default)]
struct Find {
    what: String,
    with: String,
    case: bool,
    word: bool,
    /// Zuletzt gezeigte Stelle.
    at: Option<(LayerId, usize)>,
}
#[derive(Default)]
struct Glyphs {
    /// Schrift, zu der Zeichen und Bilder gehören.
    font: (String, bool, bool),
    chars: Vec<char>,
    query: String,
    tex: HashMap<char, TextureHandle>,
    recent: Vec<char>,
}
#[derive(Default)]
struct Spell {
    /// Gefundene Wörterbücher, gesucht beim ersten Bedarf.
    known: Option<Vec<(String, PathBuf)>>,
    name: String,
    dict: Option<Arc<spellbook::Dictionary>>,
    loading: bool,
    skip: BTreeSet<String>,
    /// Vorschläge für ein Wort.
    ideas: Option<(String, Vec<String>)>,
}

/// Bekannte OpenType-Merkmale mit Namen.
fn tag_name(tag: &str) -> Option<String> {
    Some(
        match tag {
            "smcp" => t("Kapitälchen", "Small Caps"),
            "c2sc" => t("Kapitälchen aus Großbuchstaben", "Small Caps from Capitals"),
            "onum" => t("Mediävalziffern", "Oldstyle Figures"),
            "lnum" => t("Versalziffern", "Lining Figures"),
            "tnum" => t("Tabellenziffern", "Tabular Figures"),
            "pnum" => t("Proportionale Ziffern", "Proportional Figures"),
            "frac" => t("Brüche", "Fractions"),
            "ordn" => t("Ordnungszeichen", "Ordinals"),
            "zero" => t("Null mit Strich", "Slashed Zero"),
            "sups" => t("Hochgestellte Zeichen", "Superior Characters"),
            "sinf" | "subs" => t("Tiefgestellte Zeichen", "Inferior Characters"),
            "dlig" => t("Bedingte Ligaturen", "Discretionary Ligatures"),
            "hlig" => t("Historische Ligaturen", "Historical Ligatures"),
            "swsh" => t("Schwungbuchstaben", "Swashes"),
            "salt" => t("Alternative Zeichen", "Stylistic Alternates"),
            "titl" => t("Titelschrift", "Titling"),
            "case" => t("Zeichen für Versalsatz", "Case-Sensitive Forms"),
            _ => {
                let n = tag.strip_prefix("ss").and_then(|n| n.parse::<u32>().ok())?;
                return Some(format!("{} {n}", t("Formatsatz", "Stylistic Set")));
            }
        }
        .into(),
    )
}

/// Zahl mit Beschriftung in einer Zeile.
fn row(ui: &mut Ui, name: &str, v: &mut f32, r: std::ops::RangeInclusive<f32>, unit: &str) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        let (rect, x) = ui.allocate_exact_size(vec2(118.0, 22.0), Sense::hover());
        x.widget_info(|| WidgetInfo::labeled(Role::Label, true, name));
        ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, name, FontId::proportional(11.5), tk().muted);
        ch = ui.add(DragValue::new(v).range(r).speed(0.5).max_decimals(1).suffix(unit)).on_hover_text(name).changed();
    });
    ch
}

/// Feinheiten von Zeichen und Absatz für das Paneel „Eigenschaften“; `own` nennt einen gewünschten Befehl.
pub fn fine_ui(ui: &mut Ui, s: &mut TextSpec, own: &mut Option<Extra>) -> bool {
    let mut ch = false;
    let salt = ui.scope_id();
    CollapsingHeader::new(t("Zeichen", "Character")).id_salt(salt.with("fine")).show_unindented(ui, |ui| {
        let f = &mut s.fine;
        ch |= row(ui, t("Grundlinie", "Baseline Shift"), &mut f.shift, -300.0..=300.0, " %");
        for (n, v) in [(t("Zeichenbreite", "Horizontal Scale"), &mut f.wide), (t("Zeichenhöhe", "Vertical Scale"), &mut f.tall)] {
            let mut p = *v * 100.0;
            if row(ui, n, &mut p, 10.0..=1000.0, " %") {
                *v = p / 100.0;
                ch = true;
            }
        }
        ui.horizontal(|ui| {
            for (v, n, tip) in [(1, "x²", t("Hochgestellt", "Superscript")), (-1, "x₂", t("Tiefgestellt", "Subscript"))] {
                if ui.add(Button::selectable(f.script == v, n).min_size(vec2(26.0, 22.0))).on_hover_text(tip).clicked() {
                    f.script = if f.script == v { 0 } else { v };
                    ch = true;
                }
            }
            ch |= ui.checkbox(&mut f.kerning, t("Unterschneidung", "Kerning")).on_hover_text(t("Setzt Zeichenpaare wie AV enger, wenn die Schrift es vorsieht. Von Hand: Alt und Pfeil links oder rechts beim Tippen.", "Tightens pairs such as AV if the font provides it. By hand: Alt and left or right arrow while typing.")).changed();
        });
        let mut lig = !f.tags.iter().any(|t| t == "-liga");
        if ui.checkbox(&mut lig, t("Ligaturen", "Ligatures")).changed() {
            f.tags.retain(|t| t != "-liga" && t != "-clig");
            if !lig {
                f.tags.extend(["-liga".into(), "-clig".into()]);
            }
            ch = true;
        }
        let tags = ui.data_mut(|d| {
            let key = (s.family.clone(), s.bold, s.italic);
            let c = d.get_temp_mut_or_default::<Option<((String, bool, bool), Arc<Vec<String>>)>>(Id::unique("font-tags"));
            match c {
                Some(c) if c.0 == key => c.1.clone(),
                _ => {
                    let v = Arc::new(typo::tags_of(&key.0, key.1, key.2));
                    *c = Some((key, v.clone()));
                    v
                }
            }
        });
        let list: Vec<(&String, String)> = tags.iter().filter_map(|t| Some((t, tag_name(t)?))).collect();
        let f = &mut s.fine;
        let on = f.tags.iter().filter(|t| !t.starts_with('-')).count();
        let title = if on > 0 { format!("OpenType ({on})") } else { "OpenType".into() };
        let b = ui.add_enabled(!list.is_empty(), Button::new(title));
        if list.is_empty() {
            b.on_disabled_hover_text(t("Diese Schrift bringt keine wählbaren Merkmale mit.", "This font has no selectable features."));
        } else {
            Popup::from_toggle_button_response(&b).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for (tag, name) in list {
                        let mut on = f.tags.contains(tag);
                        if ui.checkbox(&mut on, name).on_hover_text(tag).changed() {
                            f.tags.retain(|t| t != tag);
                            if on {
                                f.tags.push(tag.clone());
                            }
                            ch = true;
                        }
                    }
                });
            });
        }
    });
    CollapsingHeader::new(t("Absatz", "Paragraph")).id_salt(salt.with("par")).show_unindented(ui, |ui| {
        let i = &mut s.indent;
        for (n, v, r) in [
            (t("Erste Zeile", "First Line Indent"), &mut i.first, -3000.0..=3000.0),
            (t("Einzug links", "Left Indent"), &mut i.left, 0.0..=10000.0),
            (t("Einzug rechts", "Right Indent"), &mut i.right, 0.0..=10000.0),
            (t("Abstand davor", "Space Before"), &mut i.before, -1000.0..=10000.0),
            (t("Abstand danach", "Space After"), &mut i.after, -1000.0..=10000.0),
        ] {
            ch |= row(ui, n, v, r, " px");
        }
    });
    if let Some(f) = &mut s.flow {
        CollapsingHeader::new(t("Pfad und Form", "Path and Shape")).id_salt(salt.with("flow")).default_open(true).show_unindented(ui, |ui| {
            match f {
                Flow::On { at, flip, .. } => {
                    let mut p = *at * 100.0;
                    if row(ui, t("Anfang", "Start"), &mut p, 0.0..=100.0, " %") {
                        *at = p / 100.0;
                        ch = true;
                    }
                    ch |= ui.checkbox(flip, t("Andere Seite des Pfads", "Other side of the path")).changed();
                }
                Flow::In { inset, .. } => ch |= row(ui, t("Abstand zum Rand", "Inset"), inset, 0.0..=2000.0, " px"),
            }
            if ui.button(Extra::Unflow.name()).clicked() {
                *own = Some(Extra::Unflow);
            }
        });
        if s.overflows() {
            ui.label(RichText::new(t("Der Text passt nicht ganz in die Form.", "The text does not fit into the shape.")).size(11.5).color(tk().danger));
        }
    }
    ch
}

fn is_text(l: &Layer) -> bool {
    matches!(l.kind, LayerKind::Text(_))
}
fn spec(l: &mut Layer) -> Option<&mut TextSpec> {
    match &mut l.kind {
        LayerKind::Text(s) => Some(s),
        _ => None,
    }
}
/// Wörter mit ihrer Lage in Zeichen. Zahlen und Kürzel aus Großbuchstaben zählen nicht.
fn words(s: &str) -> Vec<(usize, usize, String)> {
    let c: Vec<char> = s.chars().collect();
    let (mut v, mut i) = (vec![], 0);
    while i < c.len() {
        let e = i + c[i..].iter().enumerate().take_while(|(k, x)| x.is_alphanumeric() || (matches!(x, '\'' | '’') && *k > 0 && c.get(i + k + 1).is_some_and(|n| n.is_alphabetic()))).count();
        if e > i {
            let w: String = c[i..e].iter().collect();
            if e - i > 1 && !w.chars().any(char::is_numeric) && w.chars().any(char::is_lowercase) {
                v.push((i, e, w.replace('’', "'")));
            }
            i = e;
        } else {
            i += 1;
        }
    }
    v
}

/// Fläche oder Linie, der Text folgen soll: der Arbeitspfad oder die markierte Form.
fn guide(d: &crate::doc::Doc) -> Option<(Vec<SubPath>, Option<LayerId>)> {
    if !d.path_work.is_empty() {
        return Some((d.path_work.clone(), None));
    }
    let l = d.doc.selected.iter().filter_map(|i| d.doc.layer(*i)).find(|l| matches!(l.kind, LayerKind::Shape(_)))?;
    match &l.kind {
        LayerKind::Shape(s) => Some((s.doc_subs(), Some(l.id))),
        _ => None,
    }
}

impl App {
    /// Befehle zu Text und Formen.
    pub fn type_cmd(&mut self, x: Extra) {
        let name = x.name().trim_end_matches(['…', ' ']);
        let need = |a: &mut App| a.toast(t("Dafür zuerst eine Textebene auswählen.", "Select a type layer first."));
        match x {
            Extra::Styles | Extra::Glyphs | Extra::FindText | Extra::Spelling => {
                self.typo.tab = [Extra::Styles, Extra::Glyphs, Extra::FindText, Extra::Spelling].iter().position(|e| *e == x).unwrap_or(0);
                self.typo.open = true;
            }
            Extra::ToPoint | Extra::ToBox | Extra::Unflow => {
                let mut texts = 0;
                let ok = self.edit(name, |d, _| {
                    let mut any = false;
                    for i in d.selected.clone() {
                        let Some(l) = d.layer_mut(i) else { continue };
                        let Some(s) = spec(l) else { continue };
                        texts += 1;
                        let done = match x {
                            Extra::ToPoint => s.to_point(),
                            Extra::ToBox => s.to_box(),
                            _ => unflow(s),
                        };
                        if done {
                            any = true;
                            l.rerender();
                        }
                    }
                    any
                });
                if !ok && texts == 0 {
                    need(self);
                }
            }
            Extra::OnPath | Extra::InShape => self.flow_text(x == Extra::InShape),
            Extra::FixFonts => {
                let list = self.d().map(|d| missing(&d.doc)).unwrap_or_default();
                if list.is_empty() {
                    self.toast(t("Alle verwendeten Schriften sind installiert.", "All fonts in use are installed."));
                } else {
                    self.dialog = Some(Dialog::Ask(Ask::Fonts(list.into_iter().map(|f| (f, typo::default_family())).collect())));
                }
            }
            Extra::SelShape => {
                let Some(d) = self.d() else { return };
                let Some(sel) = d.doc.selection.clone() else {
                    self.toast(t("Dafür zuerst etwas auswählen.", "Select something first."));
                    return;
                };
                let subs = crate::panels::selection_path(&sel);
                let fg = self.fg;
                self.edit(name, |d, _| {
                    let id = d.insert_above_active(Layer::shape(t("Form", "Shape"), path_shape(subs, d.width as f32, d.height as f32, fg)));
                    d.selection = None;
                    id > 0
                });
            }
            Extra::KeepShape => {
                let path = self.d().and_then(|d| match d.doc.active_layer().map(|l| &l.kind) {
                    Some(LayerKind::Shape(s)) => Some(s.doc_subs()),
                    _ => Some(d.path_work.clone()).filter(|p| !p.is_empty()),
                });
                match path.and_then(|p| figures::normal(&p)) {
                    Some((path, w, h)) => {
                        // Immer auf dasselbe Maß, damit alle Formen gleich behandelt werden.
                        let k = 100.0 / w.max(h);
                        let mut path = path;
                        map_subs(&mut path, &|p| [p[0] * k, p[1] * k]);
                        let n = self.set.shapes.len() + 1;
                        let name = self.d().and_then(|d| d.doc.active_layer()).filter(|l| matches!(l.kind, LayerKind::Shape(_))).map_or_else(|| format!("{} {n}", t("Form", "Shape")), |l| l.name.clone());
                        self.dialog = Some(Dialog::Ask(Ask::KeepShape { name, path }));
                    }
                    None => self.toast(t("Dafür zuerst eine Form auswählen oder einen Pfad zeichnen.", "Select a shape or draw a path first.")),
                }
            }
            Extra::CopyCss | Extra::CopySvg => {
                let Some(d) = self.d() else { return };
                let Some(l) = d.doc.active_layer() else { return };
                let out = if x == Extra::CopyCss { Ok(web::css(l)) } else { web::svg(&d.doc, l) };
                match out {
                    Ok(s) => {
                        self.ctx.copy_text(s);
                        self.toast(t("In die Zwischenablage kopiert.", "Copied to the clipboard."));
                    }
                    Err(_) => self.toast(t("Diese Ebene ist leer.", "This layer is empty.")),
                }
            }
            _ => {}
        }
    }

    /// Lässt Text auf einem Pfad oder in einer Form laufen. Ohne Textebene entsteht eine neue.
    fn flow_text(&mut self, inside: bool) {
        let Some((path, from)) = self.d().and_then(guide) else {
            self.toast(t("Dafür einen Pfad zeichnen oder eine Form auswählen, gern zusammen mit einer Textebene.", "Draw a path or select a shape, together with a type layer if you like."));
            return;
        };
        if !inside && path.iter().all(|s| s.anchors.len() < 2) || inside && shape::combined(&path).is_none() {
            return;
        }
        let flow = if inside { Flow::In { path, inset: 0.0 } } else { Flow::On { path, at: 0.0, flip: false } };
        let text = self.d().and_then(|d| d.doc.selected.iter().copied().find(|i| d.doc.layer(*i).is_some_and(is_text)));
        let name = if inside { Extra::InShape.name() } else { Extra::OnPath.name() };
        if let Some(id) = text {
            self.edit(name, |d, _| {
                let Some(l) = d.layer_mut(id) else { return false };
                if let Some(s) = spec(l) {
                    // Die Größe bleibt, Lage und Drehung kommen vom Pfad.
                    let k = s.matrix[2].hypot(s.matrix[3]);
                    s.scale_type(k);
                    (s.matrix, s.box_width, s.flow) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], None, Some(flow));
                }
                l.rerender();
                d.select_layer(id);
                true
            });
        } else {
            let mut s = self.next_text();
            (s.matrix, s.flow) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], Some(flow));
            self.finish_modes();
            let Some(d) = self.dm() else { return };
            if let Some(i) = from {
                d.select_layer(i);
            }
            let id = d.doc.insert_above_active(Layer::text("Text", s));
            d.target = Target::Pixels;
            self.set_tool(Tool::Text);
            (self.text, self.text_focus) = (Some(id), true);
        }
    }

    // ---- Formate ----

    /// Ändert Text und Formate. Beim Tippen gilt das für den bearbeiteten Text, sonst für alle markierten Textebenen.
    fn typeset(&mut self, name: &str, f: impl Fn(&mut Document, &[LayerId], Option<(usize, usize)>) -> bool) {
        if let Some(id) = self.text {
            let sel = self.text_sel;
            if let Some(d) = self.dm() {
                f(&mut d.doc, &[id], sel);
                d.touch_all();
            }
            return;
        }
        self.edit(name, |d, _| {
            let ids: Vec<LayerId> = d.selected.iter().copied().filter(|i| d.layer(*i).is_some_and(is_text)).collect();
            f(d, &ids, None)
        });
    }
    /// Format an der Schreibmarke oder am Anfang des aktiven Textes.
    fn current(&self) -> Option<(Look, Par)> {
        let d = self.d()?;
        let l = self.text.and_then(|i| d.doc.layer(i)).or(d.doc.active_layer())?;
        let LayerKind::Text(s) = &l.kind else { return None };
        let at = self.text_sel.filter(|_| self.text.is_some()).map_or(0, |s| s.0);
        Some((s.look_at(at), s.par_at(s.par_of(at))))
    }

    pub fn typeset_ui(&mut self, ctx: &Context) {
        if !self.typo.open || self.cad.on || self.docs.is_empty() {
            return;
        }
        let k = tk();
        let r = ctx.content_rect();
        let size = vec2(370.0, 420.0);
        let at = pos2((r.max.x - self.set.sidebar - size.x - 40.0).max(60.0), 110.0);
        let frame = Frame::popup(&ctx.style_of(ctx.theme())).inner_margin(Margin::same(14)).corner_radius(k.rad(1.5));
        Window::new("typeset").id(Id::unique("typeset")).title_bar(false).resizable(true).default_pos(at).default_size(size).min_size(vec2(350.0, 260.0)).frame(frame).show(ctx, |ui| {
            if self.dialog.is_some() {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for (i, n) in [t("Formate", "Styles"), t("Glyphen", "Glyphs"), t("Suchen", "Find"), t("Rechtschreibung", "Spelling")].into_iter().enumerate() {
                    if ui.selectable_label(self.typo.tab == i, RichText::new(n).font(semibold(12.0))).clicked() {
                        self.typo.tab = i;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, 22.0, false, t("Schließen", "Close")).clicked() {
                        self.typo.open = false;
                    }
                });
            });
            ui.add_space(6.0);
            match self.typo.tab {
                0 => _ = ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.styles_ui(ui)),
                1 => self.glyphs_ui(ui),
                2 => self.find_ui(ui),
                _ => self.spell_ui(ui),
            }
        });
    }

    fn styles_ui(&mut self, ui: &mut Ui) {
        let Some(d) = self.d() else { return };
        let styles = d.doc.text_styles.clone();
        let cur = self.current();
        let mut act: Option<(u8, usize)> = None;
        let k = tk();
        for (par, head) in [(false, t("Zeichenformate", "Character Styles")), (true, t("Absatzformate", "Paragraph Styles"))] {
            section(ui, head);
            let mut none = true;
            for (i, s) in styles.iter().enumerate().filter(|s| matches!(s.1.of, StyleOf::Par(_)) == par) {
                none = false;
                let on = cur.as_ref().is_some_and(|c| if par { c.1.indent.style.as_ref() } else { c.0.fine.style.as_ref() } == Some(&s.name));
                ui.horizontal(|ui| {
                    if self.typo.renaming == Some(i) {
                        let e = ui.add(TextEdit::singleline(&mut self.typo.name).desired_width(170.0));
                        e.request_focus();
                        if ui.input(|i| i.key_pressed(Key::Enter)) || e.clicked_elsewhere() {
                            act = Some((3, i));
                        }
                        return;
                    }
                    // Weicht der Text vom Format ab, zeigt das ein Plus.
                    let off = on && cur.as_ref().is_some_and(|c| match &s.of { StyleOf::Look(l) => *l != c.0, StyleOf::Par(p) => *p != c.1 });
                    let n = if off { format!("{} +", s.name) } else { s.name.clone() };
                    let b = ui.add_sized(vec2(170.0, 24.0), Button::selectable(on, RichText::new(n).color(k.text)).truncate()).on_hover_text(t("Klick wendet das Format an, Doppelklick benennt es um", "Click applies the style, double-click renames it"));
                    if b.double_clicked() {
                        (self.typo.renaming, self.typo.name) = (Some(i), s.name.clone());
                    } else if b.clicked() {
                        act = Some((0, i));
                    }
                    ui.add_enabled_ui(cur.is_some(), |ui| {
                        if icon_button(ui, Icon::Redo, 22.0, false, t("Format an den Text anpassen", "Redefine the style from the text")).clicked() {
                            act = Some((1, i));
                        }
                    });
                    if icon_button(ui, Icon::Trash, 22.0, false, t("Format löschen", "Delete style")).clicked() {
                        act = Some((2, i));
                    }
                });
            }
            if none {
                hint(ui, t("Noch keine.", "None yet."));
            }
            let new = if par { t("Neues Absatzformat aus dem Text", "New Paragraph Style from Text") } else { t("Neues Zeichenformat aus dem Text", "New Character Style from Text") };
            if ui.add_enabled(cur.is_some(), Button::new(new)).clicked() {
                act = Some((4 + u8::from(par), 0));
            }
            ui.add_space(8.0);
        }
        hint(ui, t("Wird ein Format angepasst, ändern sich alle Texte, die ihm folgen.", "When a style is redefined, all text that follows it changes."));
        let Some((what, i)) = act else { return };
        match what {
            0 => {
                let s = styles[i].clone();
                self.typeset(t("Format anwenden", "Apply Style"), |d, ids, sel| {
                    for id in ids {
                        let Some(l) = d.layer_mut(*id) else { continue };
                        match (spec(l), &s.of) {
                            (Some(x), StyleOf::Look(v)) => x.set_range(sel, v),
                            (Some(x), StyleOf::Par(v)) => x.set_pars(sel, v),
                            _ => {}
                        }
                        l.rerender();
                    }
                    !ids.is_empty()
                });
            }
            3 => {
                let name = self.typo.name.trim().to_string();
                self.typo.renaming = None;
                if !name.is_empty() && !styles.iter().any(|s| s.name == name) {
                    let new = TextStyle { name: name.clone(), of: named(styles[i].of.clone(), &name) };
                    self.restyle_all(t("Format umbenennen", "Rename Style"), i, Some(new));
                }
            }
            1 => {
                let Some((l, p)) = cur else { return };
                let of = if matches!(styles[i].of, StyleOf::Par(_)) { StyleOf::Par(p) } else { StyleOf::Look(l) };
                let new = TextStyle { name: styles[i].name.clone(), of: named(of, &styles[i].name) };
                self.restyle_all(t("Format anpassen", "Redefine Style"), i, Some(new));
            }
            2 => self.restyle_all(t("Format löschen", "Delete Style"), i, None),
            _ => {
                let Some((l, p)) = cur else { return };
                let (of, base) = if what == 5 { (StyleOf::Par(p), t("Absatzformat", "Paragraph Style")) } else { (StyleOf::Look(l), t("Zeichenformat", "Character Style")) };
                let name = (1..).map(|n| format!("{base} {n}")).find(|n| !styles.iter().any(|s| s.name == *n)).unwrap_or_default();
                let new = TextStyle { name: name.clone(), of: named(of, &name) };
                self.typeset(t("Neues Format", "New Style"), |d, ids, sel| {
                    d.text_styles.push(new.clone());
                    for id in ids {
                        match (d.layer_mut(*id).and_then(spec), &new.of) {
                            (Some(x), StyleOf::Look(v)) => x.set_range(sel, v),
                            (Some(x), StyleOf::Par(v)) => x.set_pars(sel, v),
                            _ => {}
                        }
                    }
                    true
                });
                (self.typo.renaming, self.typo.name) = (Some(styles.len()), name);
            }
        }
    }
    /// Ändert oder löscht ein Format samt allen Texten, die ihm folgen.
    fn restyle_all(&mut self, title: &str, i: usize, new: Option<TextStyle>) {
        self.typeset(title, |d, _, _| {
            let Some(old) = d.text_styles.get(i).cloned() else { return false };
            for l in &mut d.layers {
                l.walk_mut(&mut |l| {
                    if spec(l).is_some_and(|s| s.follow(&old.name, &old.of, new.as_ref())) {
                        l.rerender();
                    }
                });
            }
            match &new {
                Some(n) => d.text_styles[i] = n.clone(),
                None => _ = d.text_styles.remove(i),
            }
            true
        });
    }

    // ---- Glyphen ----

    fn glyphs_ui(&mut self, ui: &mut Ui) {
        let look = self.current().map(|c| c.0);
        let font = look.map_or_else(|| (typo::default_family(), false, false), |l| (l.family, l.bold, l.italic));
        let g = &mut self.typo.glyphs;
        if g.font != font {
            g.chars = typo::chars_of(&font.0, font.1, font.2);
            g.tex.clear();
            g.font = font;
        }
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut g.query).hint_text(t("Zeichen oder Code, etwa 20AC", "Character or code, e.g. 20AC")).desired_width(180.0));
            ui.add(Label::new(RichText::new(&g.font.0).size(11.5).color(tk().muted)).truncate());
        });
        let q = g.query.trim().to_lowercase();
        let shown: Vec<char> = if q.is_empty() {
            g.recent.iter().chain(&g.chars).copied().collect()
        } else {
            let code = u32::from_str_radix(q.trim_start_matches("u+"), 16).ok().and_then(char::from_u32);
            let one = |c: char| q.chars().count() == 1 && c.to_lowercase().eq(q.chars());
            g.chars.iter().copied().filter(|c| Some(*c) == code || one(*c)).collect()
        };
        let mut pick = None;
        let cell = 34.0;
        let n = ((ui.available_width() - 12.0) / (cell + 3.0)).floor().max(1.0) as usize;
        ui.spacing_mut().item_spacing = Vec2::splat(3.0);
        ScrollArea::vertical().auto_shrink(false).max_height(ui.available_height() - 24.0).show_rows(ui, cell, shown.len().div_ceil(n), |ui, rows| {
            for r in rows {
                ui.horizontal(|ui| {
                    for (i, c) in shown.iter().enumerate().skip(r * n).take(n) {
                        let (rect, s) = ui.allocate_exact_size(Vec2::splat(cell), Sense::click());
                        s.widget_info(|| WidgetInfo::labeled(Role::Button, true, c.to_string()));
                        let k = tk();
                        ui.painter().rect_filled(rect, k.rad(0.5), if s.hovered() { k.soft } else { k.panel3 });
                        if g.query.is_empty() && i < g.recent.len() {
                            ui.painter().rect_stroke(rect, k.rad(0.5), Stroke::new(1.0, k.border2), StrokeKind::Inside);
                        }
                        let tex = g.tex.entry(*c).or_insert_with(|| ui.ctx().load_texture("glyph", glyph_image(&g.font, *c), TextureOptions::LINEAR));
                        ui.painter().image(tex.id(), rect.shrink(3.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), k.text);
                        if s.clicked() {
                            pick = Some(*c);
                        }
                        s.on_hover_text(format!("U+{:04X}", *c as u32));
                    }
                });
            }
        });
        ui.add_space(3.0);
        hint(ui, t("Ein Klick fügt das Zeichen an der Schreibmarke ein.", "A click inserts the character at the cursor."));
        let Some(c) = pick else { return };
        g.recent.retain(|x| *x != c);
        g.recent.insert(0, c);
        g.recent.truncate(n);
        let (at, editing) = (self.text_sel.unwrap_or((self.typo.cursor, self.typo.cursor)), self.text.is_some());
        if self.current().is_none() {
            self.toast(t("Dafür zuerst eine Textebene auswählen.", "Select a type layer first."));
            return;
        }
        self.typeset(t("Zeichen einfügen", "Insert Character"), |d, ids, _| {
            for id in ids {
                let Some(l) = d.layer_mut(*id) else { continue };
                if let Some(s) = spec(l) {
                    let n = s.text.chars().count();
                    let (a, b) = if editing { at } else { (n, n) };
                    s.splice(a, b, &[c]);
                }
                l.rerender();
            }
            !ids.is_empty()
        });
        if editing {
            self.typo.pick = Some((at.0 + 1, at.0 + 1));
            self.text_sel = None;
        }
    }

    // ---- Suchen und Ersetzen ----

    /// Alle Textebenen von oben nach unten, gesperrte nur zum Ansehen.
    fn texts(&self) -> Vec<(LayerId, TextSpec, bool)> {
        let Some(d) = self.d() else { return vec![] };
        d.doc.all_layers().iter().rev().filter_map(|l| if let LayerKind::Text(s) = &l.kind { Some((l.id, s.clone(), l.lock_pixels)) } else { None }).collect()
    }
    /// Öffnet einen Text zum Bearbeiten und markiert eine Stelle.
    fn show_text(&mut self, id: LayerId, range: (usize, usize)) {
        if self.text != Some(id) {
            self.finish_modes();
            if let Some(d) = self.dm() {
                d.select_layer(id);
            }
            self.set_tool(Tool::Text);
            self.text = Some(id);
        }
        self.text_sel = Some(range);
        self.typo.pick = Some(range);
    }
    /// Tauscht eine Stelle in einem Text aus.
    fn put_text(&mut self, title: &str, id: LayerId, at: (usize, usize), with: &str) {
        let with: Vec<char> = with.chars().collect();
        let f = |d: &mut Document| {
            let Some(l) = d.layer_mut(id).filter(|l| !l.lock_pixels) else { return false };
            if let Some(s) = spec(l) {
                s.splice(at.0, at.1, &with);
            }
            l.rerender();
            true
        };
        if self.text == Some(id) {
            if let Some(d) = self.dm() {
                f(&mut d.doc);
                d.touch_all();
            }
            let e = at.0 + with.len();
            (self.text_sel, self.typo.pick) = (None, Some((e, e)));
        } else {
            self.edit(title, |d, _| f(d));
        }
    }

    fn find_ui(&mut self, ui: &mut Ui) {
        let texts = self.texts();
        let f = &mut self.typo.find;
        let w = ui.available_width();
        let mut again = false;
        let e = ui.add(TextEdit::singleline(&mut f.what).hint_text(t("Suchen nach", "Find what")).desired_width(w));
        again |= e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        ui.add(TextEdit::singleline(&mut f.with).hint_text(t("Ersetzen durch", "Replace with")).desired_width(w));
        ui.checkbox(&mut f.case, t("Groß- und Kleinschreibung beachten", "Match case"));
        ui.checkbox(&mut f.word, t("Nur ganze Wörter", "Whole words only"));
        let hits: Vec<(LayerId, (usize, usize))> = texts.iter().flat_map(|(id, s, _)| s.find(&f.what, f.case, f.word).into_iter().map(|r| (*id, r))).collect();
        let now = f.at.and_then(|a| hits.iter().position(|h| (h.0, h.1.0) == a));
        ui.add_space(4.0);
        if !f.what.is_empty() {
            hint(ui, &if let Some(i) = now { format!("{} / {}", i + 1, hits.len()) } else { format!("{} {}", hits.len(), t("Fundstellen", "matches")) });
        }
        let (mut one, mut all) = (false, false);
        ui.add_enabled_ui(!hits.is_empty(), |ui| {
            ui.horizontal_wrapped(|ui| {
                again |= primary(ui, t("Weitersuchen", "Find Next")).clicked();
                one = ui.add_enabled(now.is_some(), Button::new(t("Ersetzen", "Replace"))).clicked();
                all = ui.button(t("Alle ersetzen", "Replace All")).clicked();
            });
        });
        if hits.is_empty() {
            return;
        }
        let (what, with, case, word) = (f.what.clone(), f.with.clone(), f.case, f.word);
        if all {
            self.finish_modes();
            let mut n = 0;
            self.edit(t("Text ersetzen", "Replace Text"), |d, _| {
                for l in &mut d.layers {
                    l.walk_mut(&mut |l| {
                        let k = if l.lock_pixels { 0 } else { spec(l).map_or(0, |s| s.replace(&what, &with, case, word)) };
                        if k > 0 {
                            n += k;
                            l.rerender();
                        }
                    });
                }
                n > 0
            });
            self.typo.find.at = None;
            self.toast(format!("{n} {}", t("Stellen ersetzt.", "matches replaced.")));
            return;
        }
        if let (true, Some(i)) = (one, now) {
            let (id, r) = hits[i];
            self.put_text(t("Text ersetzen", "Replace Text"), id, r, &with);
            // Die nächste Stelle hinter der Ersetzung, in diesem Text oder den folgenden.
            let next = self.texts().iter().flat_map(|(id, s, _)| s.find(&what, case, word).into_iter().map(|r| (*id, r))).collect::<Vec<_>>();
            let from = r.0 + with.chars().count();
            let order: Vec<LayerId> = texts.iter().map(|t| t.0).collect();
            let rank = |i: LayerId| order.iter().position(|o| *o == i);
            let h = next.iter().find(|h| h.0 == id && h.1.0 >= from).or_else(|| next.iter().find(|h| rank(h.0) > rank(id))).or(next.first()).copied();
            self.typo.find.at = h.map(|h| (h.0, h.1.0));
            if let Some((id, r)) = h {
                self.show_text(id, r);
            }
        } else if again {
            let (id, r) = hits[now.map_or(0, |i| (i + 1) % hits.len())];
            self.typo.find.at = Some((id, r.0));
            self.show_text(id, r);
        }
    }

    // ---- Rechtschreibung ----

    fn spell_ui(&mut self, ui: &mut Ui) {
        let s = &mut self.typo.spell;
        let known = s.known.get_or_insert_with(dictionaries).clone();
        if s.name.is_empty() {
            // Zuerst das zuletzt benutzte, dann eines in der Sprache der Oberfläche.
            let code = match lang() { Lang::De => "de", Lang::En => "en", Lang::Fr => "fr", Lang::Es => "es" };
            s.name = known.iter().find(|k| k.0 == self.set.dictionary).or_else(|| known.iter().find(|k| k.0.to_lowercase().starts_with(code))).or(known.first()).map_or(String::new(), |k| k.0.clone());
        }
        let mut add = false;
        let mut load = s.dict.is_none() && !s.loading && !s.name.is_empty();
        ui.horizontal(|ui| {
            if !known.is_empty() {
                let list: Vec<(usize, &str)> = known.iter().enumerate().map(|k| (k.0, k.1.0.as_str())).collect();
                let mut i = known.iter().position(|k| k.0 == s.name).unwrap_or(0);
                if choice(ui, "spell-dict", &mut i, &list, 130.0) {
                    s.name = known[i].0.clone();
                    load = true;
                }
            }
            add = ui.button(t("Wörterbuch laden …", "Load Dictionary…")).on_hover_text(t("Eine .dic-Datei im Hunspell-Format, die zugehörige .aff liegt daneben", "A .dic file in Hunspell format with its .aff next to it")).clicked();
        });
        if known.is_empty() {
            ui.add_space(4.0);
            hint(ui, t("Auf diesem Rechner wurde kein Wörterbuch gefunden. PixelFlop liest Hunspell-Wörterbücher, wie sie viele Schreib- und Mailprogramme mitbringen.", "No dictionary was found on this computer. PixelFlop reads Hunspell dictionaries, as shipped with many office and mail programs."));
        }
        if add {
            self.add_dictionary();
            return;
        }
        if load {
            self.load_dictionary();
            return;
        }
        let Some(dict) = self.typo.spell.dict.clone() else {
            if self.typo.spell.loading {
                ui.spinner();
            }
            return;
        };
        let mut wrong = vec![];
        for (id, s, locked) in self.texts() {
            for (a, b, w) in words(&s.text) {
                if !self.typo.spell.skip.contains(&w) && !self.set.words.contains(&w) && !dict.check(&w) {
                    wrong.push((id, (a, b), w, locked));
                }
            }
        }
        ui.add_space(6.0);
        if wrong.is_empty() {
            ui.label(t("Keine Fehler gefunden.", "No mistakes found."));
            return;
        }
        let now = wrong.iter().position(|w| self.text == Some(w.0) && self.text_sel == Some(w.1)).unwrap_or(0);
        let (id, at, w, locked) = wrong[now].clone();
        let sp = &mut self.typo.spell;
        if sp.ideas.as_ref().is_none_or(|i| i.0 != w) {
            let mut v = vec![];
            dict.suggest(&w, &mut v);
            sp.ideas = Some((w.clone(), v));
        }
        let ideas = sp.ideas.as_ref().map(|i| i.1.clone()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(RichText::new(&w).font(semibold(14.0)).color(tk().danger));
            hint(ui, &format!("{} / {}", now + 1, wrong.len()));
        });
        let mut act = None;
        ui.add_enabled_ui(!locked, |ui| {
            ui.horizontal_wrapped(|ui| {
                for i in ideas.iter().take(8) {
                    if ui.button(i).clicked() {
                        act = Some(i.clone());
                    }
                }
            });
        });
        if ideas.is_empty() {
            hint(ui, t("Keine Vorschläge.", "No suggestions."));
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button(t("Zeigen", "Show")).clicked() {
                self.show_text(id, at);
            }
            if ui.button(t("Weiter", "Next")).clicked() {
                let n = &wrong[(now + 1) % wrong.len()];
                self.show_text(n.0, n.1);
            }
            if ui.button(t("Ignorieren", "Ignore")).clicked() {
                self.typo.spell.skip.insert(w.clone());
            }
            if ui.button(t("Wort merken", "Add Word")).clicked() {
                self.set.words.insert(w.clone());
                self.set.save();
            }
        });
        if let Some(with) = act {
            self.put_text(t("Rechtschreibung", "Spelling"), id, at, &with);
        }
    }
    fn load_dictionary(&mut self) {
        let s = &mut self.typo.spell;
        let Some(p) = s.known.iter().flatten().find(|k| k.0 == s.name).map(|k| k.1.clone()) else { return };
        (s.dict, s.loading, s.ideas) = (None, true, None);
        let name = s.name.clone();
        self.set.dictionary = name.clone();
        self.spawn(t("Lade Wörterbuch", "Loading dictionary"), move || {
            let d = read_dictionary(&p);
            Box::new(move |a: &mut App| {
                let s = &mut a.typo.spell;
                s.loading = false;
                if s.name != name {
                    return;
                }
                match d {
                    Some(d) => s.dict = Some(Arc::new(d)),
                    None => {
                        // Nicht immer wieder versuchen.
                        s.known.iter_mut().for_each(|k| k.retain(|k| k.0 != name));
                        s.name.clear();
                        a.error(t("Dieses Wörterbuch lässt sich nicht lesen.", "This dictionary cannot be read."));
                    }
                }
            })
        });
    }
    fn add_dictionary(&mut self) {
        let Some(p) = self.picker().add_filter("Hunspell", &["dic", "aff"]).pick_file() else { return };
        let (dic, aff) = (p.with_extension("dic"), p.with_extension("aff"));
        let ok = dirs().map(|d| d.data.join("dictionaries")).is_some_and(|dir| {
            let to = |p: &PathBuf| Some(dir.join(p.file_name()?));
            std::fs::create_dir_all(&dir).is_ok() && [&dic, &aff].into_iter().all(|p| to(p).is_some_and(|t| std::fs::copy(p, t).is_ok()))
        });
        if !ok {
            self.error(t("Zu einem Wörterbuch gehören zwei Dateien mit gleichem Namen: .dic und .aff.", "A dictionary consists of two files with the same name: .dic and .aff."));
            return;
        }
        let s = &mut self.typo.spell;
        (s.known, s.dict) = (None, None);
        s.name = dic.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    }

    // ---- Formen ----

    /// Pfad der gewählten Form mit Breite und Höhe.
    pub fn figure(&self) -> Option<(Vec<SubPath>, f32, f32)> {
        let i = self.opt.figure;
        let n = figures::all().len();
        figures::normal(figures::all().get(i).map(|f| &f.path).or_else(|| self.set.shapes.get(i - n).map(|s| &s.1))?)
    }
    /// Paneel mit allen Formen zum Anklicken.
    pub fn figures_panel(&mut self, ui: &mut Ui) {
        let k = tk();
        let own = figures::all().len();
        let list: Vec<(String, String)> = figures::all().iter().map(|f| (t(f.de, f.en).to_string(), f.en.to_string())).chain(self.set.shapes.iter().map(|s| (s.0.clone(), format!("own {}", s.0)))).collect();
        let (mut pick, mut del) = (None, None);
        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
        ui.horizontal_wrapped(|ui| {
            for (i, (name, key)) in list.iter().enumerate() {
                let (r, s) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
                let on = self.tool == Tool::ShapeOwn && self.opt.figure == i;
                s.widget_info(|| WidgetInfo::selected(Role::Button, true, on, name));
                ui.painter().rect_filled(r, k.rad(0.6), if on { k.soft } else if s.hovered() { k.panel3 } else { Color32::TRANSPARENT });
                let path = figures::all().get(i).map_or_else(|| &self.set.shapes[i - own].1, |f| &f.path);
                let tex = self.typo.figs.entry(key.clone()).or_insert_with(|| ui.ctx().load_texture("figure", figure_image(path), TextureOptions::LINEAR));
                ui.painter().image(tex.id(), r.shrink(5.0), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), if on { k.accent2 } else { k.text });
                if s.clicked() {
                    pick = Some(i);
                }
                if i >= own && s.secondary_clicked() {
                    del = Some(i - own);
                }
                s.on_hover_text(if i >= own { format!("{name}\n{}", t("Rechtsklick entfernt", "Right-click removes")) } else { name.clone() });
            }
        });
        ui.add_space(4.0);
        if ui.add_enabled(!self.docs.is_empty(), Button::new(Extra::KeepShape.name())).clicked() {
            self.run(Cmd::X(Extra::KeepShape));
        }
        if let Some(i) = pick {
            self.opt.figure = i;
            self.set_tool(Tool::ShapeOwn);
        }
        if let Some(i) = del {
            let (n, _) = self.set.shapes.remove(i);
            self.typo.figs.remove(&format!("own {n}"));
            self.opt.figure = 0;
            self.set.save();
        }
    }
    pub fn keep_shape(&mut self, name: String, path: Vec<SubPath>) {
        let mut name = name.trim().to_string();
        while self.set.shapes.iter().any(|s| s.0 == name) {
            name.push_str(" 2");
        }
        self.set.shapes.push((name.clone(), path));
        self.set.save();
        self.opt.figure = figures::all().len() + self.set.shapes.len() - 1;
        self.toast(format!("„{name}“ {}", t("ist jetzt im Paneel „Formen“.", "is now in the Shapes panel.")));
    }

    // ---- Fehlende Schriften ----

    /// Meldet nach dem Öffnen Schriften, die es hier nicht gibt.
    pub fn check_fonts(&mut self) {
        if self.dialog.is_none() && self.d().is_some_and(|d| !missing(&d.doc).is_empty()) {
            self.type_cmd(Extra::FixFonts);
        }
    }
    pub fn swap_fonts(&mut self, list: &[(String, String)]) {
        self.edit(t("Schriften ersetzen", "Replace Fonts"), |d, _| {
            for l in &mut d.layers {
                l.walk_mut(&mut |l| {
                    let Some(s) = spec(l) else { return };
                    let old = s.clone();
                    list.iter().for_each(|(a, b)| s.swap_family(a, b));
                    if *s != old {
                        l.rerender();
                    }
                });
            }
            for s in &mut d.text_styles {
                if let StyleOf::Look(l) = &mut s.of {
                    if let Some(p) = list.iter().find(|p| p.0 == l.family) {
                        l.family = p.1.clone();
                    }
                }
            }
            true
        });
    }
}

/// Löst Text von Pfad oder Form. Aus einer Form wird Absatztext gleicher Breite.
fn unflow(s: &mut TextSpec) -> bool {
    let Some(f) = s.flow.take() else { return false };
    let (path, inside) = match f {
        Flow::On { path, .. } => (path, false),
        Flow::In { path, .. } => (path, true),
    };
    let at = if inside {
        shape::combined(&path).map(|p| {
            s.box_width = Some(p.bounds().width());
            [p.bounds().left(), p.bounds().top() + s.size]
        })
    } else {
        path.iter().find_map(|p| p.anchors.first()).map(|a| a.p)
    };
    if let Some(p) = at {
        let m = s.matrix;
        s.matrix[4] += m[0] * p[0] + m[2] * p[1];
        s.matrix[5] += m[1] * p[0] + m[3] * p[1];
    }
    true
}
fn named(mut of: StyleOf, name: &str) -> StyleOf {
    match &mut of {
        StyleOf::Look(l) => l.fine.style = Some(name.into()),
        StyleOf::Par(p) => p.indent.style = Some(name.into()),
    }
    of
}
fn missing(d: &Document) -> Vec<String> {
    let s: BTreeSet<String> = d.all_layers().iter().filter_map(|l| if let LayerKind::Text(s) = &l.kind { Some(s.missing()) } else { None }).flatten().collect();
    s.into_iter().collect()
}
fn path_shape(subs: Vec<SubPath>, w: f32, h: f32, c: [u8; 4]) -> ShapeSpec {
    ShapeSpec { kind: ShapeKind::Path(subs), w, h, matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], fill: Some(FillSpec::Solid(c)), stroke: None, stroke_width: 1.0, stroke_pos: StrokePos::Center, dash: 0.0 }
}
/// Weißes Bild mit der Deckung einer Maske, zum Einfärben beim Zeichnen.
fn tinted(size: usize, draw: impl Fn(&mut dyn FnMut(i32, i32, u8))) -> ColorImage {
    let mut img = ColorImage::filled([size, size], Color32::TRANSPARENT);
    draw(&mut |x, y, a| {
        if (0..size as i32).contains(&x) && (0..size as i32).contains(&y) {
            img[(x as usize, y as usize)] = Color32::from_white_alpha(a);
        }
    });
    img
}
fn figure_image(path: &[SubPath]) -> ColorImage {
    const N: f32 = 64.0;
    tinted(N as usize, |put| {
        let Some((mut p, w, h)) = figures::normal(path) else { return };
        let k = (N - 2.0) / w.max(h);
        map_subs(&mut p, &|q| [q[0] * k + (N - w * k) / 2.0, q[1] * k + (N - h * k) / 2.0]);
        if let Some((m, x, y)) = shape::combined(&p).as_ref().and_then(shape::rasterize_path) {
            m.data.iter().enumerate().for_each(|(i, a)| put(x + (i as u32 % m.w) as i32, y + (i as u32 / m.w) as i32, *a));
        }
    })
}
fn glyph_image(font: &(String, bool, bool), c: char) -> ColorImage {
    const N: f32 = 56.0;
    let s = TextSpec { text: c.into(), family: font.0.clone(), bold: font.1, italic: font.2, size: 36.0, color: [255; 4], ..Default::default() };
    let w = typo::outlines(&s).iter().map(|p| p.1.bounds()).map(|b| (b.left(), b.right())).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)));
    let (l, r) = w.unwrap_or_default();
    let (p, x, y) = typo::render(&TextSpec { matrix: [1.0, 0.0, 0.0, 1.0, (N - r - l) / 2.0, 40.0], ..s });
    tinted(N as usize, |put| {
        for v in 0..p.h as i32 {
            for u in 0..p.w as i32 {
                put(x + u, y + v, p.get(u, v)[3]);
            }
        }
    })
}

/// Sucht Hunspell-Wörterbücher: eigene zuerst, dann die des Systems und verbreiteter Programme.
fn dictionaries() -> Vec<(String, PathBuf)> {
    let mut dirs: Vec<PathBuf> = crate::settings::dirs().map(|d| d.data.join("dictionaries")).into_iter().collect();
    if let Some(b) = directories::BaseDirs::new() {
        dirs.push(b.home_dir().join("Library/Spelling"));
        dirs.push(b.data_dir().join("hunspell"));
    }
    dirs.extend(["/Library/Spelling", "/usr/share/hunspell", "/usr/share/myspell/dicts", "/usr/share/myspell", "/opt/homebrew/share/hunspell", "/usr/local/share/hunspell"].map(PathBuf::from));
    for p in ["/Applications/LibreOffice.app/Contents/Resources/extensions", "/usr/lib/libreoffice/share/extensions", "/opt/libreoffice/share/extensions", "C:\\Program Files\\LibreOffice\\share\\extensions"] {
        dirs.extend(std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()));
    }
    let mut v: Vec<(String, PathBuf)> = vec![];
    for d in dirs {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "dic") && p.with_extension("aff").exists()) {
            let n = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            if !v.iter().any(|k| k.0 == n) {
                v.push((n, p));
            }
        }
    }
    v.sort();
    v
}
/// Liest ein Wörterbuch; ältere liegen in einer Kodierung mit einem Byte je Zeichen vor.
fn read_dictionary(p: &std::path::Path) -> Option<spellbook::Dictionary> {
    let text = |p: &std::path::Path| {
        let b = std::fs::read(p).ok()?;
        Some(String::from_utf8(b).unwrap_or_else(|e| e.as_bytes().iter().map(|b| *b as char).collect()))
    };
    let (aff, dic) = (text(&p.with_extension("aff"))?, text(p)?);
    spellbook::Dictionary::new(aff.trim_start_matches('\u{feff}'), dic.trim_start_matches('\u{feff}')).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_skip_numbers_and_acronyms() {
        let v = words("Der USB-Stick don't kostet 5kg, Öl’s");
        assert_eq!(v.iter().map(|w| w.2.as_str()).collect::<Vec<_>>(), ["Der", "Stick", "don't", "kostet", "Öl's"]);
        assert_eq!((v[1].0, v[1].1), (8, 13));
    }
    #[test]
    fn dictionaries_check_and_suggest() {
        let d = std::env::temp_dir().join(format!("pixelflop-dic-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("xx.aff"), "SET ISO8859-1\nTRY esianrtolcdugmphbyfvkwzäöü\nSFX N Y 1\nSFX N 0 en .\n").unwrap();
        std::fs::write(d.join("xx.dic"), b"2\nT\xfcr/N\nHaus\n").unwrap();
        let x = read_dictionary(&d.join("xx.dic")).unwrap();
        assert!(x.check("Türen") && x.check("Haus") && !x.check("Huas"));
        let mut v = vec![];
        x.suggest("Huas", &mut v);
        assert!(v.iter().any(|w| w == "Haus"), "{v:?}");
    }
}
