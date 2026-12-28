//! Fenster des Assistenten: Gespräch mit einem Sprachmodell, Befehlszeile und Skripte.

use crate::ai::{Event, Link, Provider, Talk};
use crate::app::App;
use crate::bridge::{Poster, STOPPED, Stop};
use crate::icons::Icon;
use crate::lang::t;
use crate::mcp::Out;
use crate::remote::Res;
use crate::script;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::io::write_atomic;
use serde_json::Value;
use std::collections::HashMap;
use std::process::{Command, Stdio};

pub enum Line {
    /// Eingabe der Person.
    Me(String),
    Model(String),
    Tool { name: String, args: String, ok: Option<bool>, why: String },
    Note(String),
    Output(String),
    Error(String),
    Picture(TextureHandle),
}

#[derive(Default)]
pub struct Assist {
    pub open: bool,
    pub tab: usize,
    pub lines: Vec<Line>,
    pub input: String,
    past: Vec<String>,
    at: usize,
    run: Option<Stop>,
    talk: Option<Talk>,
    pub code: String,
    pub name: String,
    args: String,
    /// Schlüssel, der gerade eingetippt wird.
    key: Option<(Provider, String)>,
    models: HashMap<(Provider, bool), Option<Res<Vec<String>>>>,
}
impl Assist {
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }
    fn event(&mut self, ctx: &Context, e: Event) {
        match e {
            Event::Text(s) => self.lines.push(Line::Model(s)),
            Event::Note(s) => self.lines.push(Line::Note(s)),
            Event::Tool { name, args } => self.lines.push(Line::Tool { name, args, ok: None, why: String::new() }),
            Event::Done { ok, text, image } => {
                if let Some(Line::Tool { ok: o, why, .. }) = self.lines.iter_mut().rev().find(|l| matches!(l, Line::Tool { ok: None, .. })) {
                    (*o, *why) = (Some(ok), text);
                }
                if let Some(b) = image {
                    self.picture(ctx, &b);
                }
            }
        }
    }
    fn picture(&mut self, ctx: &Context, png: &[u8]) {
        let Ok(o) = pixelflop_core::io::open_bytes(png, "png", "") else { return };
        let Some(l) = o.doc.layers.first() else { return };
        let p = &l.pixels;
        let px: Vec<Color32> = (0..p.h as i32).flat_map(|y| (0..p.w as i32).map(move |x| (x, y))).map(|(x, y)| c32(p.get(x, y))).collect();
        let img = ColorImage::new([p.w as usize, p.h as usize], px);
        self.lines.push(Line::Picture(ctx.load_texture("assist", img, TextureOptions::LINEAR)));
    }
}

/// Befehle der Kommandozeile, die auch im Programm gehen.
const OUTER: [&str; 4] = ["convert", "info", "actions", "run"];

/// Gelingt dasselbe Werkzeug noch vor der nächsten Nachricht?
fn mended(rest: &[Line], tool: &str) -> bool {
    rest.iter().take_while(|l| !matches!(l, Line::Me(_))).any(|l| matches!(l, Line::Tool { name, ok: Some(true), .. } if name == tool))
}
impl App {
    pub fn open_assist(&mut self, tab: usize) {
        let same = self.help.open && self.help.tab == tab;
        (self.help.open, self.help.tab) = (!same, tab);
        if self.help.code.is_empty() {
            self.help.code = script::example().into();
        }
    }
    pub fn assist_stop(&mut self) {
        if let Some(s) = self.help.run.take() {
            s.set();
            self.asked_tick();
            self.help.lines.push(Line::Note(t("Abgebrochen. Was schon geändert wurde, steht im Protokoll.", "Stopped. Changes made so far are in the history.").into()));
        }
    }
    /// Startet Arbeit in einem Faden; ihre Meldungen kommen nur an, solange sie nicht abgebrochen ist.
    fn assist_run(&mut self, f: impl FnOnce(&Poster, &Stop) -> Res<()> + Send + 'static) {
        let (stop, p) = (Stop::default(), self.poster());
        self.help.run = Some(stop.clone());
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&p, &stop))).unwrap_or_else(|_| Err(t("Das hat nicht geklappt.", "That did not work.").into()));
            p.post(move |a| {
                if stop.on() {
                    return;
                }
                a.help.run = None;
                if let Err(e) = r {
                    if e != STOPPED {
                        a.help.lines.push(Line::Error(e));
                    }
                }
            });
        });
    }
    /// Schickt eine Eingabe ab: mit `/` an das Programm, sonst an das Modell.
    pub fn assist_send(&mut self, text: &str) {
        let text = text.trim().to_string();
        if text.is_empty() || self.help.busy() {
            return;
        }
        self.help.past.retain(|p| *p != text);
        self.help.past.push(text.clone());
        self.help.at = self.help.past.len();
        self.help.lines.push(Line::Me(text.clone()));
        match text.strip_prefix('/') {
            Some(c) => self.command(c.trim()),
            None => self.question(text),
        }
    }
    fn question(&mut self, text: String) {
        let link = Link::new(&self.set.ai, &self.keys, self.set.ai.provider, false);
        if let Some(m) = link.missing(false) {
            self.help.lines.push(Line::Error(m.into()));
            return;
        }
        let mut talk = match self.help.talk.take() {
            Some(k) if k.uses(&link) => k,
            old => {
                if old.is_some() {
                    self.help.lines.push(Line::Note(t("Neues Gespräch, weil sich Dienst oder Modell geändert haben.", "New conversation because the service or model has changed.").into()));
                }
                Talk::new(link)
            }
        };
        let now = if let Some(d) = self.m() { format!("[Current 3D model: model {} \"{}\", {} bodies, {} steps]", d.uid, d.title, d.design.state().bodies.len(), d.design.model.steps.len()) } else { self.d().map_or("[No image is open]".to_string(), |d| {
            let l = d.doc.active_layer().map_or(String::new(), |l| format!(", active layer {} \"{}\"", l.id, l.name));
            format!("[Current image: document {} \"{}\", {} x {} px{l}{}]", d.uid, d.title, d.doc.width, d.doc.height, if d.doc.selection.is_some() { ", with a selection" } else { "" })
        }) };
        self.assist_run(move |p, stop| {
            let tool = |n: &str, v: Value| p.call(n, v, true, stop);
            let say = |e: Event| {
                let s = stop.clone();
                p.post(move |a| {
                    if !s.on() {
                        let c = a.ctx.clone();
                        a.help.event(&c, e);
                    }
                });
            };
            let r = talk.ask(&format!("{now}\n\n{text}"), stop, &tool, &say);
            p.post(move |a| {
                // Ein inzwischen begonnenes Gespräch geht vor.
                if a.help.talk.is_none() && !(a.help.lines.is_empty()) {
                    a.help.talk = Some(talk);
                }
            });
            r
        });
    }
    fn command(&mut self, line: &str) {
        let head = line.split_whitespace().next().unwrap_or_default().to_lowercase();
        if head.is_empty() || head == "help" {
            self.help.lines.push(Line::Output(console_help()));
            return;
        }
        if OUTER.contains(&head.as_str()) {
            let w = match script::words(line) {
                Ok(w) => w,
                Err(e) => return self.help.lines.push(Line::Error(e)),
            };
            self.assist_run(move |p, stop| outer(&w, p, stop));
            return;
        }
        match script::console(line, self.d().map(|d| d.uid), self.m().map(|d| d.uid)) {
            Err(e) => self.help.lines.push(Line::Error(e)),
            Ok((name, args)) => self.assist_run(move |p, stop| {
                let r = p.call(&name, args, false, stop)?;
                let quiet = !matches!(name.as_str(), "list_images" | "describe_image" | "list_options" | "save_image" | "list_models" | "describe_model" | "check_model" | "save_model" | "parts_list" | "sweep_joint" | "bolt_holes" | "save_animation" | "render_model" | "describe_drawing" | "view_drawing" | "cut_list" | "flat_pattern" | "nest_parts" | "mill_part" | "slice_model" | "laser_cut" | "analyze_part");
                p.post(move |a| match r {
                    Out::Image(b) => {
                        let c = a.ctx.clone();
                        a.help.picture(&c, &b);
                    }
                    Out::Json(_) if quiet => a.help.lines.push(Line::Note(t("Fertig.", "Done.").into())),
                    Out::Json(v) => a.help.lines.push(Line::Output(serde_json::to_string_pretty(&v).unwrap_or_default())),
                });
                Ok(())
            }),
        }
    }
    /// Führt den Befehl einer Erweiterung aus. Dauert es länger, erscheint das Fenster mit dem Knopf zum Anhalten.
    pub fn ext_go(&mut self, who: crate::bridge::Who, title: String, code: String, key: String, values: serde_json::Map<String, Value>) {
        self.help.lines.push(Line::Note(format!("{}: {title}", who.name)));
        self.assist_run(move |p, stop| {
            let (q, s) = (p.clone(), stop.clone());
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(4));
                q.post(move |a| if a.help.run.as_ref().is_some_and(|r| r.same(&s)) { (a.help.open, a.help.tab) = (true, 0) });
            });
            let q = p.clone();
            let r = script::run(&code, script::Start::Entry(key, values.into()), p.clone().for_ext(who), stop, move |l| q.post(move |a| a.help.lines.push(Line::Output(l))));
            if let Err(e) = r.as_ref().map_err(String::clone) {
                if e != STOPPED {
                    p.post(move |a| if !a.help.open { a.error(e) });
                }
            }
            r
        });
    }
    /// Führt das Skript im Editor aus.
    pub fn script_run(&mut self) {
        if self.help.busy() {
            return;
        }
        let code = self.help.code.clone();
        let args = script::words(&self.help.args).unwrap_or_default();
        self.help.lines.push(Line::Note(format!("{} {}", t("Skript gestartet", "Script started"), self.help.name)));
        self.assist_run(move |p, stop| {
            let q = p.clone();
            script::run(&code, script::Start::All(args), p.clone(), stop, move |l| q.post(move |a| a.help.lines.push(Line::Output(l))))?;
            p.post(|a| a.help.lines.push(Line::Note(t("Skript beendet.", "Script finished.").into())));
            Ok(())
        });
    }

    pub fn assist_ui(&mut self, ctx: &Context) {
        if self.asked.is_some() {
            self.help.open = true;
        }
        if !self.help.open {
            return;
        }
        let k = tk();
        let r = ctx.content_rect();
        let size = vec2(420.0, (r.height() - 190.0).clamp(320.0, 560.0));
        let at = pos2((r.max.x - self.set.sidebar - size.x - 40.0).max(60.0), r.max.y - size.y - 70.0);
        let frame = Frame::popup(&ctx.style_of(ctx.theme())).inner_margin(Margin::same(14)).corner_radius(k.rad(1.5));
        Window::new("assist").id(Id::unique("assist")).title_bar(false).resizable(true).default_pos(at).default_size(size).min_size(vec2(340.0, 280.0)).frame(frame).show(ctx, |ui| {
            if self.dialog.is_some() {
                ui.disable();
            }
            ui.horizontal(|ui| {
                for (i, n) in [t("Assistent", "Assistant"), t("Skripte", "Scripts")].into_iter().enumerate() {
                    if ui.selectable_label(self.help.tab == i, RichText::new(n).font(semibold(13.0))).clicked() {
                        self.help.tab = i;
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, 24.0, false, t("Schließen", "Close")).clicked() {
                        self.help.open = false;
                    }
                    if icon_button(ui, Icon::Settings, 24.0, false, t("Dienst und Modell einstellen", "Set service and model")).clicked() {
                        self.open_prefs(2);
                    }
                    if icon_button(ui, Icon::Trash, 24.0, false, t("Verlauf leeren", "Clear conversation")).clicked() {
                        self.assist_stop();
                        self.help.lines.clear();
                        self.help.talk = None;
                    }
                });
            });
            ui.add_space(4.0);
            if self.help.tab == 0 { self.chat_ui(ui) } else { self.script_ui(ui) }
        });
    }
    fn chat_ui(&mut self, ui: &mut Ui) {
        let foot = 92.0 + if self.asked.is_some() { 84.0 } else { 0.0 };
        self.lines_ui(ui, (ui.available_height() - foot).max(60.0));
        if self.asked.is_some() {
            self.asked_ui(ui);
        }
        ui.separator();
        let c = self.set.ai.conn(self.set.ai.provider);
        let who = if c.model.is_empty() { self.set.ai.provider.name().to_string() } else { format!("{} · {}", self.set.ai.provider.name(), c.model) };
        ui.horizontal(|ui| {
            hint(ui, &who);
            if self.help.busy() {
                ui.add(Spinner::new().size(12.0).color(tk().accent2));
            }
        });
        ui.horizontal(|ui| {
            let w = ui.available_width() - 44.0;
            let tip = t("Aufgabe beschreiben oder /Befehl, Hilfe mit /help", "Describe a task or enter /command, /help for help");
            let e = ui.add(TextEdit::singleline(&mut self.help.input).hint_text(tip).desired_width(w).margin(Margin::symmetric(8, 7)));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Nachricht", "Message")));
            if e.has_focus() && !self.help.past.is_empty() {
                let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
                if up || down {
                    let n = self.help.past.len();
                    self.help.at = if up { self.help.at.saturating_sub(1) } else { (self.help.at + 1).min(n) };
                    self.help.input = self.help.past.get(self.help.at).cloned().unwrap_or_default();
                }
            }
            let enter = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if self.help.busy() {
                if icon_button(ui, Icon::Close, 30.0, true, t("Anhalten", "Stop")).clicked() {
                    self.assist_stop();
                }
            } else if icon_button(ui, Icon::Check, 30.0, false, t("Senden", "Send")).clicked() || enter {
                let s = std::mem::take(&mut self.help.input);
                self.assist_send(&s);
                e.request_focus();
            }
        });
    }
    fn asked_ui(&mut self, ui: &mut Ui) {
        let k = tk();
        let Some(c) = &self.asked else { return };
        let what = match c.name.as_str() {
            "open_image" | "open_model" => t("möchte eine Datei öffnen:", "wants to open a file:"),
            "place_image" => t("möchte eine Datei einfügen:", "wants to insert a file:"),
            "save_image" | "save_model" | "save_animation" | "render_model" | "flat_pattern" | "nest_parts" | "mill_part" | "slice_model" | "laser_cut" => t("möchte eine Datei speichern:", "wants to save a file:"),
            "list_photos" | "view_photo" => t("möchte Fotos ansehen:", "wants to look at photos:"),
            "mark_photos" => t("möchte Fotos bewerten oder entwickeln. Die Originale bleiben unverändert:", "wants to rate or develop photos. The originals stay unchanged:"),
            "rename_photos" => t("möchte Fotos umbenennen:", "wants to rename photos:"),
            "export_photos" => t("möchte Kopien von Fotos sichern:", "wants to save copies of photos:"),
            "close_model" => t("möchte ein 3D-Modell schließen. Ungesichertes geht verloren.", "wants to close a 3D model. Unsaved changes are lost."),
            _ => t("möchte ein Bild schließen. Ungesichertes geht verloren.", "wants to close an image. Unsaved changes are lost."),
        };
        let who = c.who.as_ref().map_or_else(|| t("Das Modell", "The model").to_string(), |w| format!("{} „{}“", t("Die Erweiterung", "The extension"), w.name));
        let what = format!("{who} {what}");
        let path = match c.args["paths"].as_array() {
            Some(v) => v.iter().filter_map(|p| p.as_str()).map(|p| crate::files::file_name(std::path::Path::new(p))).collect::<Vec<_>>().join(", "),
            None => c.args["path"].as_str().unwrap_or_default().to_string(),
        };
        let over = c.args["overwrite"] == true;
        let mut go = None;
        Frame::new().fill(k.panel2).stroke(Stroke::new(1.0, k.accent)).corner_radius(k.rad(0.8)).inner_margin(Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(what).size(12.0));
            if !path.is_empty() {
                ui.add(Label::new(RichText::new(&path).size(11.5).color(k.accent2)).truncate()).on_hover_text(&path);
            }
            if over {
                ui.label(RichText::new(t("Eine vorhandene Datei wird dabei ersetzt.", "An existing file will be replaced.")).size(11.5).color(k.danger));
            }
            ui.horizontal(|ui| {
                if ui.button(t("Erlauben", "Allow")).clicked() {
                    go = Some(true);
                }
                if ui.button(t("Ablehnen", "Decline")).clicked() {
                    go = Some(false);
                }
            });
        });
        if let Some(y) = go {
            self.allow(y);
        }
    }
    fn lines_ui(&mut self, ui: &mut Ui, height: f32) {
        let k = tk();
        ScrollArea::vertical().id_salt("assist-lines").max_height(height).min_scrolled_height(height).auto_shrink(false).stick_to_bottom(true).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            if self.help.lines.is_empty() {
                hint(ui, t(
                    "Sag, was mit dem Bild geschehen soll, zum Beispiel „Mach das Foto wärmer und schreibe oben rechts das Datum hin“. Das Modell arbeitet mit denselben Werkzeugen wie du, jeder Schritt lässt sich rückgängig machen.",
                    "Say what should happen to the image, for example “Make the photo warmer and write the date at the top right”. The model uses the same tools as you do, and every step can be undone.",
                ));
                hint(ui, t("Mit / beginnen Befehle, die sofort und ohne Modell laufen: /gaussian Radius=4 oder /resize_image width=1200.", "Commands start with / and run at once without a model: /gaussian Radius=4 or /resize_image width=1200."));
                if !self.set.ai.provider.local() {
                    hint(ui, &format!("{} {}.", t("Deine Nachrichten und, falls erlaubt, Ansichten des Bildes gehen an", "Your messages and, if allowed, views of the image are sent to"), self.set.ai.provider.name()));
                }
            }
            for (i, l) in self.help.lines.iter().enumerate() {
                match l {
                    Line::Me(s) => {
                        Frame::new().fill(k.soft).corner_radius(k.rad(0.8)).inner_margin(Margin::symmetric(9, 6)).show(ui, |ui| ui.add(Label::new(s).wrap().selectable(true)));
                    }
                    Line::Model(s) => _ = ui.add(Label::new(s).wrap().selectable(true)),
                    Line::Note(s) => hint(ui, s),
                    Line::Output(s) => _ = ui.add(Label::new(RichText::new(s).monospace().size(11.0)).wrap().selectable(true)),
                    Line::Error(s) => _ = ui.add(Label::new(RichText::new(s).color(k.danger)).wrap().selectable(true)),
                    Line::Tool { name, args, ok, why } => {
                        let (mark, c) = match ok {
                            None => ("…", k.muted),
                            Some(true) => ("•", k.accent2),
                            // Ein Fehlversuch, den das Modell danach selbst verbessert hat, ist kein Fehler mehr.
                            Some(false) if mended(&self.help.lines[i + 1..], name) => ("↻", k.muted),
                            Some(false) => ("!", k.danger),
                        };
                        let r = ui.add(Label::new(RichText::new(format!("{mark} {name}  {args}")).size(11.0).color(c)).truncate());
                        if !why.is_empty() {
                            r.on_hover_text(if mark == "↻" { format!("{}\n{why}", t("Dieser Versuch passte nicht, das Modell hat ihn selbst verbessert:", "This attempt did not fit, the model corrected it itself:")) } else { why.clone() });
                        }
                    }
                    Line::Picture(x) => {
                        let s = x.resolution_vec2();
                        let z = (ui.available_width().min(260.0) / s.x).min(180.0 / s.y).min(1.0);
                        ui.image((x.id(), s * z));
                    }
                }
            }
        });
    }
    fn script_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.menu_button(t("Laden", "Load"), |ui| {
                let l = script::list();
                if l.is_empty() {
                    hint(ui, t("Noch keine gespeicherten Skripte", "No saved scripts yet"));
                }
                for (n, p) in l {
                    if ui.button(&n).clicked() {
                        match std::fs::read_to_string(&p) {
                            Ok(c) => (self.help.code, self.help.name) = (c, n),
                            Err(e) => self.error(e.to_string()),
                        }
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(t("Beispiel", "Example")).clicked() {
                    (self.help.code, self.help.name) = (script::example().into(), String::new());
                    ui.close();
                }
            });
            let e = ui.add(TextEdit::singleline(&mut self.help.name).hint_text(t("Name", "Name")).desired_width(140.0));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Name des Skripts", "Script name")));
            ui.add_enabled_ui(!self.help.name.trim().is_empty(), |ui| {
                if ui.button(t("Speichern", "Save")).clicked() {
                    self.script_save();
                }
            });
            if self.help.code.contains("//@") && ui.button(t("Installieren …", "Install…")).on_hover_text(t("Als Erweiterung ins Menü aufnehmen", "Add to the menu as an extension")).clicked() {
                self.ext_from_editor();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.help.busy() {
                    if ui.button(t("Anhalten", "Stop")).clicked() {
                        self.assist_stop();
                    }
                } else if primary(ui, t("Ausführen", "Run")).clicked() {
                    self.script_run();
                }
            });
        });
        let h = ui.available_height();
        ScrollArea::vertical().id_salt("code").max_height((h * 0.62).max(100.0)).min_scrolled_height((h * 0.62).max(100.0)).auto_shrink(false).show(ui, |ui| {
            let e = ui.add(TextEdit::multiline(&mut self.help.code).code_editor().desired_width(f32::INFINITY).desired_rows(14).font(FontId::monospace(11.5)));
            e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("Skript", "Script")));
        });
        ui.horizontal(|ui| {
            hint(ui, "args");
            ui.add(TextEdit::singleline(&mut self.help.args).hint_text(t("Angaben für das Skript", "Values for the script")).desired_width(f32::INFINITY));
        });
        self.lines_ui(ui, ui.available_height().max(40.0));
    }
    pub fn script_save(&mut self) {
        let n = crate::extras::clean_name(self.help.name.trim());
        let Some(d) = script::folder() else { return };
        let r = std::fs::create_dir_all(&d).map_err(|e| e.to_string()).and_then(|()| write_atomic(&d.join(format!("{n}.rhai")), self.help.code.as_bytes()).map_err(|e| e.message(crate::lang::de())));
        match r {
            Ok(()) => self.toast(format!("{} {n}", t("Gespeichert:", "Saved:"))),
            Err(e) => self.error(e),
        }
    }

    // ---- Einstellungen ----

    pub fn open_prefs(&mut self, tab: usize) {
        self.ctx.data_mut(|d| d.insert_temp(Id::unique("prefs-tab"), tab));
        self.dialog = Some(crate::dialogs::Dialog::Prefs);
    }
    pub fn prefs_ai(&mut self, ui: &mut Ui) {
        section(ui, t("Assistent", "Assistant"));
        crate::dialogs::field(ui, t("Dienst", "Service"), |ui| _ = choice(ui, "ai-who", &mut self.set.ai.provider, &Provider::CHAT.map(|p| (p, p.name())), 220.0));
        self.conn_ui(ui, self.set.ai.provider, false);
        ui.add_space(4.0);
        section(ui, t("Bilder erzeugen", "Generate Images"));
        crate::dialogs::field(ui, t("Dienst", "Service"), |ui| _ = choice(ui, "ai-paint", &mut self.set.ai.painter, &Provider::PAINT.map(|p| (p, p.name())), 220.0));
        self.conn_ui(ui, self.set.ai.painter, true);
        ui.add_space(4.0);
        section(ui, t("Andere Programme (MCP) und Kommandozeile", "Other Apps (MCP) and Command Line"));
        let mut on = self.set.ai.live;
        if ui.checkbox(&mut on, t("MCP-Clients dürfen im offenen Fenster mitarbeiten", "MCP clients may work in the open window")).on_hover_text(t("Nur Programme auf diesem Rechner. Ohne Haken arbeitet der MCP-Server unsichtbar mit eigenen Bildern.", "Only apps on this computer. When off, the MCP server works invisibly with its own images.")).changed() {
            self.set.ai.live = on;
            self.sync_live();
        }
        self.net_ui(ui);
        ui.horizontal(|ui| {
            if ui.button(t("MCP-Eintrag kopieren", "Copy MCP Entry")).on_hover_text(t("Für die Einstellungen des MCP-Clients, etwa LM Studio", "For the settings of the MCP client, such as LM Studio")).clicked() {
                ui.ctx().copy_text(mcp_entry());
                self.toast(t("Kopiert. Füge den Eintrag in die Einstellungen des MCP-Clients ein.", "Copied. Paste the entry into the settings of the MCP client."));
            }
            if cfg!(unix) && ui.button(t("Kommandozeile einrichten", "Set Up Command Line")).on_hover_text(t("Legt den Befehl „pixelflop“ in ~/.local/bin an", "Adds the command “pixelflop” to ~/.local/bin")).clicked() {
                match install_cli() {
                    Ok(m) => self.toast(m),
                    Err(e) => self.error(e),
                }
            }
        });
    }
    pub fn net_problem(&self) -> String {
        format!("{} {}: {}", t("Netzwerkzugang nicht möglich, Port", "Network access failed, port"), self.set.ai.net_port, self.net_error.as_deref().unwrap_or_default())
    }
    /// Zugang für Clients auf anderen Rechnern: Port, Adresse und Schlüssel.
    fn net_ui(&mut self, ui: &mut Ui) {
        let mut on = self.set.ai.net;
        if ui.checkbox(&mut on, t("Zugang über das Netzwerk (MCP über HTTP)", "Network access (MCP over HTTP)")).on_hover_text(t("Für eine KI auf einem anderen Rechner oder in einer virtuellen Maschine. Sie arbeitet im offenen Fenster und braucht den Schlüssel.", "For an AI on another computer or in a virtual machine. It works in the open window and needs the key.")).changed() {
            self.set.ai.net = on;
            self.sync_net();
        }
        if !on {
            return;
        }
        let k = tk();
        ui.indent("net", |ui| {
            crate::dialogs::field(ui, t("Port", "Port"), |ui| {
                let e = ui.add(DragValue::new(&mut self.set.ai.net_port).range(1024..=65535).speed(0.2));
                e.widget_info(|| WidgetInfo::labeled(Role::SpinButton, true, t("Port", "Port")));
                if (e.lost_focus() || e.drag_stopped()) && self.net.as_ref().is_none_or(|n| n.port != self.set.ai.net_port) {
                    self.sync_net();
                }
                if self.net_error.is_some() {
                    ui.label(RichText::new(self.net_problem()).size(11.5).color(k.danger));
                }
            });
            if ui.checkbox(&mut self.set.ai.net_ask, t("Vor dem Öffnen und Speichern von Dateien nachfragen", "Ask before opening and saving files")).changed() {
                self.sync_net();
            }
            let Some(n) = &self.net else { return };
            let url = format!("http://{}:{}/mcp", crate::net::own_address().unwrap_or_else(|| "127.0.0.1".into()), n.port);
            crate::dialogs::field(ui, t("Adresse", "Address"), |ui| _ = ui.add(Label::new(RichText::new(&url).monospace().size(12.0).color(k.accent2)).selectable(true)));
            ui.horizontal(|ui| {
                let copied = t("Kopiert. Der Eintrag enthält den Schlüssel, gib ihn nur an deine KI weiter.", "Copied. The entry contains the key, only pass it on to your AI.");
                if ui.button(t("Eintrag mit Schlüssel kopieren", "Copy Entry with Key")).clicked() {
                    match crate::net::key(false) {
                        Ok(key) => {
                            ui.ctx().copy_text(net_entry(&url, &key));
                            self.toast(copied);
                        }
                        Err(e) => self.error(e.to_string()),
                    }
                }
                if ui.button(t("Neuer Schlüssel", "New Key")).on_hover_text(t("Der alte gilt danach nicht mehr", "The old one stops working")).clicked() {
                    match crate::net::key(true) {
                        Ok(_) => {
                            self.sync_net();
                            self.toast(t("Neuer Schlüssel angelegt. Kopiere den Eintrag noch einmal.", "New key created. Copy the entry again."));
                        }
                        Err(e) => self.error(e.to_string()),
                    }
                }
            });
            hint(ui, t("Die Verbindung ist nicht verschlüsselt, nutze sie nur im eigenen Netz. Befehle laufen, sobald die Einstellungen geschlossen sind.", "The connection is not encrypted, use it only in your own network. Commands run once the settings are closed."));
        });
    }
    fn conn_ui(&mut self, ui: &mut Ui, p: Provider, paint: bool) {
        let salt = (p, paint);
        let mut fresh = false;
        if p.local() {
            crate::dialogs::field(ui, t("Adresse", "Address"), |ui| {
                let e = ui.add(TextEdit::singleline(&mut self.set.ai.conn_mut(p).url).id_salt(("url", salt)).hint_text(p.default_url()).desired_width(300.0));
                fresh = e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
        }
        if !p.local() || p == Provider::Custom {
            crate::dialogs::field(ui, t("Schlüssel", "Key"), |ui| {
                let saved = !self.keys.get(p).is_empty();
                let mut s = self.help.key.take().filter(|k| k.0 == p).map(|k| k.1).unwrap_or_default();
                let tip = if saved { t("gespeichert, zum Ersetzen neu eingeben", "saved, type to replace") } else { t("API-Schlüssel", "API key") };
                let e = ui.add(TextEdit::singleline(&mut s).id_salt(("key", salt)).password(true).hint_text(tip).desired_width(220.0));
                e.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, t("API-Schlüssel", "API key")));
                let mut set = None;
                if !s.is_empty() && (ui.button(t("Speichern", "Save")).clicked() || e.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                    set = Some(std::mem::take(&mut s));
                } else if saved && s.is_empty() && ui.button(t("Entfernen", "Remove")).clicked() {
                    set = Some(String::new());
                } else if let (Some(u), false) = (p.key_page(), saved) {
                    if s.is_empty() && ui.link(t("Schlüssel anlegen", "Create key")).clicked() {
                        ui.ctx().open_url(OpenUrl::new_tab(u));
                    }
                }
                if let Some(k) = set {
                    fresh = !k.is_empty();
                    if let Err(e) = self.keys.set(p, &k) {
                        self.error(e.to_string());
                    }
                }
                self.help.key = (!s.is_empty()).then_some((p, s)).or(self.help.key.take());
            });
        }
        crate::dialogs::field(ui, t("Modell", "Model"), |ui| {
            let hint_text = if p == Provider::Diffusion { t("wie im Programm eingestellt", "as set in that app") } else { t("Name des Modells", "Name of the model") };
            let known = self.help.models.get(&salt).cloned();
            let c = self.set.ai.conn_mut(p);
            let v = if paint { &mut c.image_model } else { &mut c.model };
            ui.add(TextEdit::singleline(v).id_salt(("model", salt)).hint_text(hint_text).desired_width(220.0));
            match known {
                Some(Some(Ok(l))) if !l.is_empty() => {
                    ComboBox::from_id_salt(("models", salt)).width(110.0).selected_text(t("Auswählen", "Choose")).show_ui(ui, |ui| {
                        for m in l {
                            ui.selectable_value(v, m.clone(), m);
                        }
                    });
                }
                Some(None) => _ = ui.add(Spinner::new().size(14.0)),
                _ => fresh |= ui.button(t("Modelle laden", "Load Models")).clicked(),
            }
        });
        match self.help.models.get(&salt) {
            Some(Some(Err(e))) => {
                ui.label(RichText::new(e).size(11.5).color(tk().danger));
            }
            Some(Some(Ok(l))) if l.is_empty() => hint(ui, t("Dort ist kein passendes Modell vorhanden.", "There is no suitable model.")),
            _ => {}
        }
        if !paint {
            ui.checkbox(&mut self.set.ai.conn_mut(p).sees, t("Das Modell darf das Bild ansehen", "The model may look at the image")).on_hover_text(t("Braucht ein Modell, das Bilder versteht. Ohne Haken kennt es nur Ebenen, Größen und Texte.", "Needs a model that understands images. When off, it only knows layers, sizes and texts."));
        }
        if fresh {
            self.load_models(p, paint);
        }
    }
    pub fn load_models(&mut self, p: Provider, paint: bool) {
        self.help.models.insert((p, paint), None);
        let (link, poster) = (Link::new(&self.set.ai, &self.keys, p, paint), self.poster());
        std::thread::spawn(move || {
            let r = link.models(paint, &Stop::default());
            poster.post(move |a| {
                // Lokal ist meist genau ein Modell geladen; online entscheidet die Person.
                if let (Ok(l), true, false) = (&r, p.local(), paint) {
                    let c = a.set.ai.conn_mut(p);
                    if let (true, Some(m)) = (c.model.is_empty(), l.first()) {
                        c.model = m.clone();
                    }
                }
                a.help.models.insert((p, paint), Some(r));
            });
        });
    }
}

fn console_help() -> String {
    t(
        "/Name name=wert …   Werkzeug, Menübefehl, Filter oder Korrektur

/add_text text=\"Hallo\" x=40 y=40 size=60
/gaussian Radius=4
/FlipH
/BrightnessContrast contrast=20
/save_image path=/Pfad/bild.png
/list_options kind=commands      auch filters, adjustments, fonts …
/describe_image

Im 3D-Bereich:
/set_parameter name=breite value=40
/add_feature feature={\"type\":\"primitive\",\"shape\":\"box\",\"size\":[\"breite\",20,10]}
/save_model path=/Pfad/teil.stl

Wie auf der Kommandozeile:
/convert a.psd b.png --to Ordner --format jpg
/info Datei
/run Skript
/actions",
        "/name name=value …   tool, menu command, filter or adjustment

/add_text text=\"Hello\" x=40 y=40 size=60
/gaussian Radius=4
/FlipH
/BrightnessContrast contrast=20
/save_image path=/path/image.png
/list_options kind=commands      also filters, adjustments, fonts …
/describe_image

In the 3D area:
/set_parameter name=width value=40
/add_feature feature={\"type\":\"primitive\",\"shape\":\"box\",\"size\":[\"width\",20,10]}
/save_model path=/path/part.stl

As on the command line:
/convert a.psd b.png --to folder --format jpg
/info file
/run script
/actions",
    )
    .into()
}

/// Der eigene Programmpfad. In einem AppImage zählt die Datei selbst, nicht ihr Inhalt.
pub fn exe() -> std::path::PathBuf {
    let own = std::env::var_os("APPIMAGE").map(Into::into).or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| "pixelflop".into());
    let own: std::path::PathBuf = own;
    // Unter Windows schreibt nur das eigene Konsolenprogramm in die Konsole.
    let con = own.with_file_name("pixelflop-cli.exe");
    if cfg!(windows) && con.is_file() { con } else { own }
}
pub fn mcp_entry() -> String {
    serde_json::to_string_pretty(&serde_json::json!({"mcpServers": {"pixelflop": {"command": exe().display().to_string(), "args": ["mcp"]}}})).unwrap_or_default()
}
/// Eintrag für einen Client auf einem anderen Rechner.
pub fn net_entry(url: &str, key: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({"mcpServers": {"pixelflop": {"type": "http", "url": url, "headers": {"Authorization": format!("Bearer {key}")}}}})).unwrap_or_default()
}
/// Führt einen Befehl der Kommandozeile als eigenes Programm aus und zeigt, was es schreibt.
fn outer(args: &[String], p: &Poster, stop: &Stop) -> Res<()> {
    let mut c = Command::new(exe()).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let pipes: Vec<Box<dyn std::io::Read + Send>> = c.stdout.take().map(|o| Box::new(o) as _).into_iter().chain(c.stderr.take().map(|o| Box::new(o) as _)).collect();
    let mut readers = vec![];
    for r in pipes {
        let p = p.clone();
        readers.push(std::thread::spawn(move || {
            for l in std::io::BufRead::lines(std::io::BufReader::new(r)).map_while(Result::ok) {
                p.post(move |a| a.help.lines.push(Line::Output(l)));
            }
        }));
    }
    loop {
        if stop.on() {
            let _ = c.kill();
        }
        match c.try_wait() {
            Ok(Some(s)) => {
                readers.into_iter().for_each(|r| _ = r.join());
                return if s.success() { Ok(()) } else { Err(t("Der Befehl meldet Fehler.", "The command reported errors.").into()) };
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(30)),
            Err(e) => return Err(e.to_string()),
        }
    }
}
#[cfg(unix)]
fn install_cli() -> Res<String> {
    let home = std::env::var_os("HOME").ok_or("HOME")?;
    let dir = std::path::Path::new(&home).join(".local/bin");
    let to = dir.join("pixelflop");
    let from = exe();
    if let Ok(m) = std::fs::symlink_metadata(&to) {
        // Nur eigene Verweise ersetzen, nie eine fremde Datei.
        if !m.is_symlink() {
            return Err(format!("{} {}", t("Dort liegt schon eine andere Datei:", "Another file already exists there:"), to.display()));
        }
        std::fs::remove_file(&to).map_err(|e| e.to_string())?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::os::unix::fs::symlink(&from, &to).map_err(|e| e.to_string())?;
    let known = std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|p| p == dir));
    Ok(if known { t("Eingerichtet. Im Terminal startet jetzt „pixelflop“.", "Done. “pixelflop” now works in the terminal.").into() } else { t("Eingerichtet. Falls das Terminal „pixelflop“ nicht findet, nimm ~/.local/bin in den Suchpfad (PATH) auf.", "Done. If the terminal does not find “pixelflop”, add ~/.local/bin to the search path (PATH).").into() })
}
#[cfg(not(unix))]
fn install_cli() -> Res<String> {
    Err(String::new())
}
