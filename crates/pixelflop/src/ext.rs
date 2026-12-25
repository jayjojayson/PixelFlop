//! Erweiterungen: Dateien mit Befehlen und 3D-Bausteinen von anderen, als lesbares Skript.
//!
//! Sie laufen in einem eigenen Gehege. Kein Netz, keine anderen Programme, kein Blick in Ordner,
//! und jede Datei öffnet oder schreibt PixelFlop erst, wenn die Person zugestimmt hat.

use crate::app::App;
use crate::bridge::Who;
use crate::cad::form::Form;
use crate::dialogs::{Dialog, End, field, footer};
use crate::extras::clean_name;
use crate::files::file_name;
use crate::lang::{de, msg, t};
use crate::more::{Ask, Extra};
use crate::script;
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_cad::brick::{self, Entry, Head, Input};
use pixelflop_cad::expr::Num;
use pixelflop_cad::model::Kind;
use pixelflop_cad::refs::PlaneRef;
use pixelflop_cad::solid::Op;
use pixelflop_core::io::write_atomic;
use serde_json::{Map, Value, json};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Dateiendung.
pub const EXT: &str = "pfext";

#[derive(Clone, Debug, PartialEq)]
pub struct Ext {
    pub path: PathBuf,
    pub head: Head,
    pub code: String,
    pub on: bool,
}
impl Ext {
    fn stem(&self) -> String {
        self.path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }
}

thread_local! {
    static LIST: RefCell<Rc<Vec<Ext>>> = RefCell::default();
}
/// Installierte Erweiterungen.
pub fn list() -> Rc<Vec<Ext>> {
    LIST.with(|l| l.borrow().clone())
}
fn folder() -> Option<PathBuf> {
    dirs().map(|d| d.config.join("extensions"))
}
fn read(p: &Path) -> Result<(Head, String), String> {
    let n = std::fs::metadata(p).map_err(|e| e.to_string())?.len();
    if n > brick::LIMIT as u64 {
        return Err(msg(pixelflop_cad::Error::ScriptLimit.message(de())));
    }
    let code = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
    Ok((script::check(&code)?, code))
}
/// Liest den Ordner neu ein. Beschädigte Dateien bleiben liegen und fehlen in der Liste.
pub fn load(off: &[String]) {
    let mut v: Vec<Ext> = folder()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == EXT))
        .filter_map(|p| read(&p).ok().map(|(head, code)| Ext { path: p, head, code, on: true }))
        .collect();
    v.iter_mut().for_each(|e| e.on = !off.contains(&e.stem()));
    v.sort_by_key(|e| e.head.name.to_lowercase());
    LIST.with(|l| *l.borrow_mut() = Rc::new(v));
}
/// Eingeschaltete Befehle: Nummer, Erweiterung und Eintrag.
fn entries() -> Vec<(usize, String, Entry)> {
    list().iter().enumerate().filter(|e| e.1.on).flat_map(|(i, e)| e.head.entries.iter().enumerate().map(move |(k, x)| (i << 8 | k, e.head.name.clone(), x.clone())).collect::<Vec<_>>()).collect()
}
fn new_brick(e: &Ext, x: &Entry) -> Kind {
    let z = || Num::from("0");
    let values = x.fields.iter().map(|f| (f.key.clone(), f.input.num())).collect();
    Kind::Brick { code: e.code.clone(), part: x.key.clone(), on: PlaneRef::Xy, at: [z(), z(), z()], turn: z(), values, op: Op::New, targets: vec![] }
}
/// Ein neuer Schritt mit dem ersten Baustein, den es gibt.
pub fn first_brick() -> Option<Kind> {
    list().iter().filter(|e| e.on).find_map(|e| e.head.entries.iter().find(|x| x.brick).map(|x| new_brick(e, x)))
}
/// Auswahl des Bausteins und seine Angaben.
pub fn brick_ui(ui: &mut Ui, k: &mut Kind, v: &pixelflop_cad::expr::Vars, focus: &mut bool) {
    let Kind::Brick { code, part, values, .. } = k else { return };
    let head = Head::read(code).ok();
    let entry = head.as_ref().and_then(|h| h.brick(part));
    let l = list();
    let mut pick = None;
    field(ui, t("Baustein", "Part"), |ui| {
        ComboBox::from_id_salt("brick").width(118.0).selected_text(entry.map_or("–", |e| e.name.as_str())).show_ui(ui, |ui| {
            for e in l.iter().filter(|e| e.on) {
                for x in e.head.entries.iter().filter(|x| x.brick) {
                    if ui.selectable_label(e.code == *code && x.key == *part, &x.name).on_hover_text(&e.head.name).clicked() {
                        pick = Some((e.code.clone(), x.clone()));
                    }
                }
            }
        });
    });
    let (Some(head), Some(entry)) = (&head, entry) else {
        hint(ui, t("Das Skript dieses Bausteins ist beschädigt.", "The script of this part is damaged."));
        return;
    };
    for f in &entry.fields {
        let n = values.entry(f.key.clone()).or_insert_with(|| f.input.num());
        match &f.input {
            Input::Number { unit, .. } => _ = crate::cad::form::num_field(ui, &f.name, n, v, unit, focus),
            Input::Switch(_) => {
                let mut on = n.get(v).is_ok_and(|x| x != 0.0);
                if ui.checkbox(&mut on, &f.name).changed() {
                    *n = if on { "1" } else { "0" }.into();
                }
            }
            Input::Choice(c) => {
                let mut i = n.get(v).map_or(0, |x| x.max(0.0) as usize);
                let names: Vec<(usize, &str)> = c.iter().map(String::as_str).enumerate().collect();
                field(ui, &f.name, |ui| _ = choice(ui, &format!("brick-{}", f.key), &mut i, &names, 118.0));
                if n.get(v).ok() != Some(i as f64) {
                    *n = i.to_string().as_str().into();
                }
            }
            Input::Text(_) | Input::Color(_) => {}
        }
    }
    let by = [head.name.as_str(), &head.version, &head.author].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    hint(ui, &by);
    // Der Schritt behält sein Skript, auch wenn inzwischen eine neuere Fassung installiert ist.
    if let Some(e) = l.iter().find(|e| e.on && e.head.name == head.name && e.code != *code && e.head.brick(part).is_some()) {
        if ui.button(format!("{} {}", t("Auf installierte Fassung wechseln:", "Switch to installed version:"), e.head.version)).clicked() {
            *code = e.code.clone();
        }
    }
    if let Some((c, x)) = pick {
        // Gleichnamige Maße bleiben beim Wechsel stehen.
        let old = std::mem::take(values);
        *values = x.fields.iter().map(|f| (f.key.clone(), old.get(&f.key).cloned().unwrap_or_else(|| f.input.num()))).collect();
        (*code, *part) = (c, x.key);
    }
}

pub enum ExtAsk {
    Manage { drop: Option<usize> },
    Install { head: Head, code: String },
    Run { at: usize, name: String, entry: Entry, values: Map<String, Value> },
}
impl ExtAsk {
    pub fn title(&self) -> &'static str {
        match self {
            ExtAsk::Manage { .. } => t("Erweiterungen", "Extensions"),
            ExtAsk::Install { .. } => t("Erweiterung installieren", "Install Extension"),
            ExtAsk::Run { .. } => t("Erweiterung", "Extension"),
        }
    }
    pub fn width(&self) -> f32 {
        if matches!(self, ExtAsk::Run { .. }) { 340.0 } else { 460.0 }
    }
}
fn default(i: &Input) -> Value {
    match i {
        Input::Number { v, whole: true, .. } => (*v as i64).into(),
        Input::Number { v, .. } => json!(v),
        Input::Switch(b) => (*b).into(),
        Input::Choice(c) => c[0].clone().into(),
        Input::Text(s) => s.clone().into(),
        Input::Color([r, g, b]) => format!("#{r:02x}{g:02x}{b:02x}").into(),
    }
}
fn value_ui(ui: &mut Ui, key: &str, name: &str, input: &Input, v: &mut Value) {
    match input {
        Input::Switch(_) => {
            let mut on = v == true;
            if ui.checkbox(&mut on, name).changed() {
                *v = on.into();
            }
        }
        _ => field(ui, name, |ui| match input {
            Input::Number { min, max, unit, whole, .. } => {
                let mut x = v.as_f64().unwrap_or(*min);
                let tail = if unit.is_empty() { String::new() } else { format!(" {unit}") };
                let speed = if *whole { 0.1 } else { ((max - min) / 500.0).clamp(0.01, 5.0) };
                ui.add_sized(vec2(110.0, 24.0), DragValue::new(&mut x).range(*min..=*max).speed(speed).max_decimals(if *whole { 0 } else { 3 }).suffix(tail));
                *v = if *whole { (x.round() as i64).into() } else { json!(x) };
            }
            Input::Choice(c) => {
                let mut i = c.iter().position(|x| v == x.as_str()).unwrap_or(0);
                let l: Vec<(usize, &str)> = c.iter().map(String::as_str).enumerate().collect();
                choice(ui, &format!("ext-{key}"), &mut i, &l, 170.0);
                *v = c[i].clone().into();
            }
            Input::Color(_) => {
                let n = v.as_str().and_then(|s| u32::from_str_radix(s.trim_start_matches('#'), 16).ok()).unwrap_or(0);
                let mut c = [(n >> 16) as u8, (n >> 8) as u8, n as u8, 255];
                if color_button(ui, &mut c, false, name) {
                    *v = format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]).into();
                }
            }
            _ => {
                let mut s = v.as_str().unwrap_or_default().to_string();
                if ui.add(TextEdit::singleline(&mut s).desired_width(180.0).char_limit(2000)).changed() {
                    *v = s.into();
                }
            }
        }),
    }
}

impl App {
    /// Untermenü mit den Befehlen aller Erweiterungen.
    pub fn ext_menu(&self, ui: &mut Ui, go: &mut Option<crate::commands::Cmd>) {
        use crate::commands::{Cmd::X, menu_item};
        let mut last = String::new();
        for (i, ext, x) in entries() {
            // Bausteine gehören in den 3D-Bereich; dort stehen sie auch unter den Maschinenteilen.
            if x.brick && self.m().is_none() {
                continue;
            }
            if last != ext && !last.is_empty() {
                crate::custom::line(ui);
            }
            last = ext;
            menu_item(ui, X(Extra::Ext(i)), x.name, true, None, go);
        }
        if !last.is_empty() {
            crate::custom::line(ui);
        }
        menu_item(ui, X(Extra::Extensions), Extra::Extensions.name().into(), true, None, go);
    }
    pub fn ext_manage(&mut self) {
        self.dialog = Some(Dialog::Ask(Ask::Ext(ExtAsk::Manage { drop: None })));
    }
    /// Zeigt, was eine Erweiterung enthält und darf, bevor sie installiert wird.
    pub fn ext_offer(&mut self, p: &Path) {
        match read(p) {
            Ok((head, code)) => self.dialog = Some(Dialog::Ask(Ask::Ext(ExtAsk::Install { head, code }))),
            Err(e) => self.error(format!("{}: {e}", file_name(p))),
        }
    }
    /// Das Skript im Editor als Erweiterung anbieten.
    pub fn ext_from_editor(&mut self) {
        match script::check(&self.help.code) {
            Ok(head) => self.dialog = Some(Dialog::Ask(Ask::Ext(ExtAsk::Install { head, code: self.help.code.clone() }))),
            Err(e) => self.error(e),
        }
    }
    pub fn ext_install(&mut self, head: &Head, code: &str) {
        let Some(d) = folder() else { return };
        // Gleicher Name ersetzt die alte Fassung, auch wenn deren Datei anders heißt.
        let p = list().iter().find(|e| e.head.name == head.name).map_or_else(|| d.join(format!("{}.{EXT}", clean_name(&head.name))), |e| e.path.clone());
        let r = std::fs::create_dir_all(&d).map_err(|e| e.to_string()).and_then(|()| write_atomic(&p, code.as_bytes()).map_err(|e| e.message(de())));
        if let Err(e) = r {
            return self.error(e);
        }
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.set.ext_off.retain(|x| *x != stem);
        self.set.save();
        load(&self.set.ext_off);
        self.toast(format!("{} {}", t("Installiert:", "Installed:"), head.name));
    }
    /// Startet einen Befehl oder setzt einen Baustein.
    pub fn ext_start(&mut self, at: usize) {
        let l = list();
        let Some(e) = l.get(at >> 8).filter(|e| e.on) else { return };
        let Some(x) = e.head.entries.get(at & 255) else { return };
        if x.brick {
            if self.m().is_none() {
                self.cad_new();
            }
            self.cad_rest();
            self.form_with(new_brick(e, x));
            return;
        }
        let values: Map<String, Value> = x.fields.iter().map(|f| (f.key.clone(), default(&f.input))).collect();
        if values.is_empty() {
            return self.ext_run(at, values);
        }
        self.dialog = Some(Dialog::Ask(Ask::Ext(ExtAsk::Run { at, name: e.head.name.clone(), entry: x.clone(), values })));
    }
    pub fn ext_run(&mut self, at: usize, values: Map<String, Value>) {
        if self.help.busy() {
            return self.toast(t("Es läuft noch eine andere Aufgabe des Assistenten.", "The assistant is still busy with another task."));
        }
        let l = list();
        let Some((e, x)) = l.get(at >> 8).and_then(|e| Some((e, e.head.entries.get(at & 255)?))) else { return };
        let who = Who { name: e.head.name.as_str().into(), files: e.head.files };
        self.ext_go(who, x.name.clone(), e.code.clone(), x.key.clone(), values);
    }

    pub fn ext_ui(&mut self, ui: &mut Ui, a: &mut ExtAsk) -> End {
        let k = tk();
        match a {
            ExtAsk::Run { name, entry, values, .. } => {
                ui.label(RichText::new(&entry.name).font(semibold(14.0)));
                hint(ui, name);
                ui.add_space(6.0);
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for f in &entry.fields {
                        value_ui(ui, &f.key, &f.name, &f.input, values.entry(f.key.clone()).or_insert_with(|| default(&f.input)));
                    }
                });
                footer(ui, t("Ausführen", "Run"), true)
            }
            ExtAsk::Install { head, code } => {
                about(ui, head);
                ui.add_space(6.0);
                let n = |b| head.entries.iter().filter(|e| e.brick == b).map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ");
                for (what, l) in [(t("Befehle", "Commands"), n(false)), (t("3D-Bausteine", "3D parts"), n(true))] {
                    if !l.is_empty() {
                        ui.label(RichText::new(format!("{what}: {l}")).size(12.0));
                    }
                }
                ui.add_space(6.0);
                Frame::new().fill(k.panel2).corner_radius(k.rad(0.8)).inner_margin(Margin::same(9)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if !head.entries.iter().all(|e| e.brick) {
                        ui.label(RichText::new(t("Darf deine offenen Bilder und Modelle ändern. Jeder Schritt lässt sich rückgängig machen.", "May change your open images and models. Every step can be undone.")).size(12.0));
                    }
                    if head.files {
                        ui.label(RichText::new(t("Möchte Dateien öffnen und speichern. Du wirst jedes Mal gefragt.", "Wants to open and save files. You are asked every time.")).size(12.0).color(k.danger));
                    } else {
                        ui.label(RichText::new(t("Kann keine Dateien öffnen oder speichern.", "Cannot open or save files.")).size(12.0));
                    }
                    ui.label(RichText::new(t("Kein Zugang zum Internet und zu anderen Programmen.", "No access to the internet or other apps.")).size(12.0));
                });
                if let Some(old) = list().iter().find(|e| e.head.name == head.name) {
                    ui.add_space(4.0);
                    hint(ui, &format!("{} {}", t("Ersetzt die installierte Fassung", "Replaces the installed version"), old.head.version));
                }
                ui.add_space(4.0);
                CollapsingHeader::new(t("Skript ansehen", "View script")).show(ui, |ui| {
                    ScrollArea::both().max_height(220.0).show(ui, |ui| {
                        ui.add(TextEdit::multiline(&mut code.as_str()).code_editor().desired_width(f32::INFINITY).font(FontId::monospace(11.0)));
                    });
                });
                footer(ui, t("Installieren", "Install"), true)
            }
            ExtAsk::Manage { drop } => {
                let l = list();
                let mut end = End::Open;
                if l.is_empty() {
                    hint(ui, t("Erweiterungen fügen eigene Befehle und 3D-Bausteine hinzu. Es sind Dateien mit der Endung .pfext, die du auch selbst schreiben kannst.", "Extensions add your own commands and 3D parts. They are files ending in .pfext, which you can also write yourself."));
                }
                ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    for (i, e) in l.iter().enumerate() {
                        Frame::new().fill(k.panel2).corner_radius(k.rad(0.8)).inner_margin(Margin::same(9)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            about(ui, &e.head);
                            ui.horizontal(|ui| {
                                let mut on = e.on;
                                if ui.checkbox(&mut on, t("Eingeschaltet", "Enabled")).changed() {
                                    let s = e.stem();
                                    self.set.ext_off.retain(|x| *x != s);
                                    if !on {
                                        self.set.ext_off.push(s);
                                    }
                                    self.set.save();
                                    load(&self.set.ext_off);
                                }
                                if ui.button(t("Bearbeiten", "Edit")).clicked() {
                                    (self.help.code, self.help.name) = (e.code.clone(), e.stem());
                                    (self.help.open, self.help.tab) = (true, 1);
                                    end = End::Cancel;
                                }
                                if *drop == Some(i) {
                                    if ui.button(RichText::new(t("Wirklich entfernen", "Really remove")).color(k.danger)).clicked() {
                                        if let Err(e) = std::fs::remove_file(&e.path) {
                                            self.error(e.to_string());
                                        }
                                        load(&self.set.ext_off);
                                        *drop = None;
                                    }
                                } else if ui.button(t("Entfernen …", "Remove…")).clicked() {
                                    *drop = Some(i);
                                }
                            });
                        });
                        ui.add_space(5.0);
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(t("Datei installieren …", "Install File…")).clicked() {
                        if let Some(p) = self.picker().set_title(t("Erweiterung installieren", "Install Extension")).add_filter(t("Erweiterung", "Extension"), &[EXT]).pick_file() {
                            self.ext_offer(&p);
                            // Der Hinweis zur neuen Datei tritt an die Stelle dieses Fensters.
                            if let Some(Dialog::Ask(Ask::Ext(x))) = self.dialog.take() {
                                *a = x;
                            }
                        }
                    }
                    if ui.button(t("Eigene schreiben", "Write Your Own")).clicked() {
                        (self.help.code, self.help.name) = (example().into(), String::new());
                        (self.help.open, self.help.tab) = (true, 1);
                        end = End::Cancel;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if primary(ui, t("Schließen", "Close")).clicked() {
                            end = End::Cancel;
                        }
                    });
                });
                end
            }
        }
    }
    pub fn ext_done(&mut self, a: ExtAsk) {
        match a {
            ExtAsk::Run { at, values, .. } => self.ext_run(at, values),
            ExtAsk::Install { head, code } => self.ext_install(&head, &code),
            ExtAsk::Manage { .. } => {}
        }
    }
    /// Öffnet einen neuen Schritt ohne eigenen Befehl.
    fn form_with(&mut self, kind: Kind) {
        let Some(d) = self.mm() else { return };
        d.ground();
        d.film_close();
        d.sel.clear();
        let old = d.design.model.clone();
        let id = d.design.model.push(kind.clone());
        d.open_form(Form::new(id, true, kind, crate::cad::form::Part::Plane, true, old));
    }
}
fn about(ui: &mut Ui, h: &Head) {
    ui.label(RichText::new(&h.name).font(semibold(14.0)));
    let by = [h.version.as_str(), &h.author].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
    if !by.is_empty() {
        hint(ui, &by);
    }
    if !h.about.is_empty() {
        ui.add(Label::new(RichText::new(&h.about).size(12.0)).wrap());
    }
}

/// Vorlage zum Abwandeln: ein Befehl für Bilder und ein 3D-Baustein.
pub fn example() -> &'static str {
    t(
        "//@ name: Meine Erweiterung
//@ version: 1.0
//@ author:
//@ about: Ein Rahmen für Bilder und ein Kabelhalter für den 3D-Druck.
//
// Jede Zeile „command“ ergibt einen Menüpunkt, jede Zeile „brick“ einen 3D-Baustein.
// Die Zeilen „param“ darunter sind seine Angaben: Name | Beschriftung | Vorgabe | Bereich | Einheit.
// Mit „//@ files: ask“ darf die Erweiterung nach Dateien fragen.

//@ command: rahmen | Rahmen zeichnen
//@ param: breite | Breite | 20 | 1..500 | px
//@ param: farbe | Farbe | #ffffff
fn rahmen(p) {
    let bild = current();
    let b = p.breite;
    bild.add_shape(#{ shape: \"rectangle\", rect: [b / 2, b / 2, bild.width - b, bild.height - b],
                      stroke: p.farbe, stroke_width: b });
}

//@ brick: halter | Kabelhalter
//@ param: kabel | Kabel | 6.0 | 1..40 | mm
//@ param: anzahl | Anzahl | 3 | 1..20
//@ param: hoehe | Höhe | 10.0 | 2..100 | mm
//@ param: wand | Wand | 2.0 | 0.8..10 | mm
fn halter(p) {
    let weite = p.kabel + 2 * p.wand;
    let teile = [box(p.anzahl * weite, p.wand, p.hoehe)];
    for i in 0..p.anzahl {
        let x = (i - (p.anzahl - 1) / 2.0) * weite;
        let ring = tube(weite, p.kabel, p.hoehe) - box(p.kabel * 0.7, weite, p.hoehe * 3).move(0, weite / 2, -p.hoehe);
        teile.push(ring.move(x, weite / 2, 0));
    }
    join(teile)
}
",
        "//@ name: My Extension
//@ version: 1.0
//@ author:
//@ about: A frame for images and a cable holder for 3D printing.
//
// Every “command” line becomes a menu item, every “brick” line a 3D part.
// The “param” lines below it are its values: name | label | default | range | unit.
// With “//@ files: ask” the extension may ask for files.

//@ command: frame | Draw Frame
//@ param: width | Width | 20 | 1..500 | px
//@ param: color | Color | #ffffff
fn frame(p) {
    let image = current();
    let w = p.width;
    image.add_shape(#{ shape: \"rectangle\", rect: [w / 2, w / 2, image.width - w, image.height - w],
                       stroke: p.color, stroke_width: w });
}

//@ brick: holder | Cable Holder
//@ param: cable | Cable | 6.0 | 1..40 | mm
//@ param: count | Count | 3 | 1..20
//@ param: height | Height | 10.0 | 2..100 | mm
//@ param: wall | Wall | 2.0 | 0.8..10 | mm
fn holder(p) {
    let pitch = p.cable + 2 * p.wall;
    let parts = [box(p.count * pitch, p.wall, p.height)];
    for i in 0..p.count {
        let x = (i - (p.count - 1) / 2.0) * pitch;
        let ring = tube(pitch, p.cable, p.height) - box(p.cable * 0.7, pitch, p.height * 3).move(0, pitch / 2, -p.height);
        parts.push(ring.move(x, pitch / 2, 0));
    }
    join(parts)
}
",
    )
}
