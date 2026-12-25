//! PixelFlop ohne Fenster: dieselben Wege wie in der Oberfläche, bedient von Kommandozeile und MCP.

use crate::actions::{Action, Step};
use crate::app::App;
use crate::files::{self, file_name};
use crate::lang::{de, loc, msg, t};
use crate::settings::Settings;
use eframe::egui::Context;
use pixelflop_core::adjust::Adjustment;
use pixelflop_core::buffer::{IRect, PixelBuf};
use pixelflop_core::color::{self, Intent};
use pixelflop_core::document::{Document, Layer, LayerId, LayerKind};
use pixelflop_core::io::{self, flat, write_atomic};
use pixelflop_core::transform::{Resample, resample};
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

pub type Res<T> = Result<T, String>;

pub struct Remote<'a> {
    pub app: &'a mut App,
}

#[derive(Clone)]
pub struct SaveOpts {
    pub flat: flat::ExportOptions,
    pub overwrite: bool,
}

/// Das Programm ohne Fenster. Liest die Einstellungen, schreibt sie aber nie.
pub fn headless() -> App {
    App::new(&Context::default(), Settings { check_updates: false, ..Settings::load() })
}

impl<'a> Remote<'a> {
    pub fn on(app: &'a mut App) -> Self {
        Self { app }
    }
    /// Wartet auf Hintergrundarbeit und laufende Schritte.
    fn wait(&mut self) {
        loop {
            self.app.pump();
            if self.app.busy.is_empty() && !self.app.actions.playing() {
                return;
            }
            if !self.app.busy.is_empty() {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    pub fn focus(&mut self, uid: u64) -> Res<()> {
        let i = self.app.docs.iter().position(|d| d.uid == uid).ok_or_else(|| format!("{} {uid}.", t("Es gibt kein offenes Bild mit der Nummer", "There is no open image with the number")))?;
        self.app.set_space(false);
        self.app.cur = i;
        Ok(())
    }
    pub fn doc(&mut self, uid: u64) -> Res<&mut Document> {
        self.focus(uid)?;
        self.app.dm().map(|d| &mut d.doc).ok_or_else(String::new)
    }
    /// Öffnet eine Datei und gibt ihre Nummer und Hinweise zurück.
    pub fn open(&mut self, p: &Path) -> Res<(u64, Vec<String>)> {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
        let o = io::open(&p).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
        let uid = self.add(o.doc, file_name(&p));
        Ok((uid, o.notes.iter().map(|n| loc(n.text(de())).to_string()).collect()))
    }
    pub fn add(&mut self, doc: Document, title: String) -> u64 {
        self.app.add_doc(doc, title, None, t("Öffnen", "Open"));
        self.app.d().map_or(0, |d| d.uid)
    }
    /// Führt Schritte aus und hält beim ersten an, der nicht geht.
    pub fn run(&mut self, uid: u64, steps: Vec<Step>) -> Res<()> {
        self.focus(uid)?;
        self.app.toasts.clear();
        for (i, s) in steps.into_iter().enumerate() {
            let name = s.name();
            // Einzeln, damit Farben und andere Angaben für die folgenden Schritte gelten.
            let (fg, bg) = if let Step::Colors { fg, bg } = &s { (*fg, *bg) } else { (self.app.fg, self.app.bg) };
            self.app.start_play(String::new(), vec![s], uid);
            self.wait();
            (self.app.fg, self.app.bg) = (fg, bg);
            let why = self.app.toasts.iter().find(|t| t.bad).map(|t| t.text.clone());
            self.app.toasts.clear();
            if self.app.dialog.take().is_some() {
                return Err(format!("{} {} ({name}): {}", t("Schritt", "Step"), i + 1, t("Dieser Befehl braucht Angaben, die hier nicht möglich sind.", "This command needs input that is not possible here.")));
            }
            if let Some(w) = why {
                return Err(if i > 0 { format!("{} {}: {w}", t("Schritt", "Step"), i + 1) } else { w });
            }
        }
        Ok(())
    }
    /// Änderung am Dokument mit eigenem Protokollschritt.
    pub fn edit(&mut self, uid: u64, name: &str, f: impl FnOnce(&mut Document) -> Res<()>) -> Res<()> {
        self.focus(uid)?;
        let mut r = Err(String::new());
        self.app.edit(name, |d, _| {
            r = f(d);
            r.is_ok()
        });
        r
    }
    pub fn save(&mut self, uid: u64, p: &Path, o: &SaveOpts) -> Res<Vec<String>> {
        self.focus(uid)?;
        let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
        if !o.overwrite && p.exists() {
            return Err(format!("{} {}", t("Die Datei gibt es schon:", "The file already exists:"), p.display()));
        }
        if let Some(d) = p.parent().filter(|d| !d.is_dir()) {
            return Err(format!("{} {}", t("Den Ordner gibt es nicht:", "The folder does not exist:"), d.display()));
        }
        let d = self.app.d().ok_or_else(String::new)?;
        let (b, notes) = files::encode_file(&d.doc, &d.comp, &io::extension(&p), &o.flat).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
        write_atomic(&p, &b).map_err(|e| format!("{}: {}", p.display(), msg(e.message(de()))))?;
        Ok(notes.iter().map(|n| loc(n.text(de())).to_string()).collect())
    }
    /// Verkleinerte Ansicht als PNG, auf Wunsch nur eine Ebene.
    pub fn view(&mut self, uid: u64, side: u32, layer: Option<LayerId>, region: Option<[i32; 4]>) -> Res<Vec<u8>> {
        self.focus(uid)?;
        let d = self.app.d().ok_or_else(String::new)?;
        let (p, setup): (PixelBuf, _) = match layer {
            Some(id) => {
                let l = d.doc.layer(id).ok_or_else(|| t("Diese Ebene gibt es nicht.", "There is no such layer.").to_string())?;
                let mut l: Layer = l.clone();
                l.visible = true;
                (d.comp.render_layers(&d.doc, &[l], d.doc.rect()), d.doc.color.clone())
            }
            None => d.comp.output(&d.doc),
        };
        let p = match region {
            Some(r) => {
                let r = IRect::new(r[0], r[1], r[0].saturating_add(r[2]), r[1].saturating_add(r[3])).intersect(&p.rect());
                if r.is_empty() {
                    return Err(t("Der Ausschnitt liegt außerhalb des Bildes.", "The region lies outside the image.").into());
                }
                p.crop(r)
            }
            None => p,
        };
        let k = side.clamp(16, 4096) as f32 / p.w.max(p.h) as f32;
        let p = if k < 1.0 { resample(&p, ((p.w as f32 * k) as u32).max(1), ((p.h as f32 * k) as u32).max(1), Resample::Bicubic) } else { p };
        let p = setup.out(&p, &color::srgb(), Intent::Perceptual);
        flat::encode(&p, &Default::default(), &flat::ExportOptions { depth: 8, embed: false, ..Default::default() }).map_err(|e| msg(e.message(de())))
    }
    pub fn info(&mut self, uid: u64) -> Res<Value> {
        self.focus(uid)?;
        let d = self.app.d().ok_or_else(String::new)?;
        let doc = &d.doc;
        let sel = doc.selection.as_ref().map(|s| rect(s.bounds()));
        Ok(json!({
            "document": d.uid,
            "name": d.title,
            "width": doc.width,
            "height": doc.height,
            "dpi": doc.dpi,
            "mode": format!("{:?}", doc.color.mode),
            "depth": doc.depth,
            "profile": doc.color.profile().name,
            "unsaved_changes": d.dirty(),
            "active_layer": doc.active,
            "selection": sel,
            "channels": doc.channels.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
            "can_undo": d.hist.can_undo(),
            "can_redo": d.hist.can_redo(),
            "layers": layers(&doc.layers),
        }))
    }
    /// Aktion über ihren Namen oder aus einer Datei.
    pub fn action(&self, name: &str) -> Res<Action> {
        if let Some(a) = self.app.actions.list.iter().find(|a| a.name.eq_ignore_ascii_case(name)) {
            return Ok(a.clone());
        }
        let p = Path::new(name);
        if !p.is_file() {
            return Err(format!("{} „{name}“.", t("Es gibt keine Aktion namens", "There is no action named")));
        }
        let b = std::fs::read(p).map_err(|e| format!("{name}: {e}"))?;
        read_action(&b).ok_or_else(|| format!("{name}: {}", t("Das ist keine Aktionsdatei.", "This is not an action file.")))
    }
    pub fn close(&mut self, uid: u64) -> Res<()> {
        self.focus(uid)?;
        let i = self.app.cur;
        self.app.drop_doc(i);
        Ok(())
    }
}

/// Liest eine einzelne Aktion, eine Liste oder nur deren Schritte.
fn read_action(b: &[u8]) -> Option<Action> {
    if let Ok(a) = serde_json::from_slice::<Action>(b) {
        return Some(a);
    }
    if let Ok(v) = serde_json::from_slice::<Vec<Action>>(b) {
        return v.into_iter().next();
    }
    serde_json::from_slice::<Vec<Step>>(b).ok().map(|s| Action::new("", s))
}

fn rect(r: IRect) -> Value {
    json!([r.x0, r.y0, r.w(), r.h()])
}
/// Ebenen von oben nach unten.
fn layers(ls: &[Layer]) -> Vec<Value> {
    ls.iter()
        .rev()
        .map(|l| {
            let mut v = json!({
                "id": l.id,
                "name": l.name,
                "type": match &l.kind {
                    LayerKind::Raster => "raster",
                    LayerKind::Group { .. } => "group",
                    LayerKind::Adjustment(_) => "adjustment",
                    LayerKind::Fill(_) => "fill",
                    LayerKind::Text(_) => "text",
                    LayerKind::Shape(_) => "shape",
                    LayerKind::Smart(_) => "smart_object",
                },
                "visible": l.visible,
                "opacity": l.opacity,
                "blend": format!("{:?}", l.blend),
                "bounds": rect(l.content_bounds()),
            });
            let m = &mut v;
            if l.clip {
                m["clipped"] = true.into();
            }
            if l.mask.is_some() {
                m["mask"] = true.into();
            }
            if l.vector.is_some() {
                m["vector_mask"] = true.into();
            }
            if l.style.is_some() {
                m["style"] = true.into();
            }
            if l.lock_pixels || l.lock_position {
                m["locked"] = true.into();
            }
            match &l.kind {
                LayerKind::Text(s) => m["text"] = s.text.clone().into(),
                LayerKind::Adjustment(a) => m["adjustment"] = adjustment_id(a).into(),
                LayerKind::Group { children, .. } => m["layers"] = layers(children).into(),
                _ => {}
            }
            v
        })
        .collect()
}
/// Name einer Korrektur in Dateien und Befehlen.
pub fn adjustment_id(a: &Adjustment) -> String {
    match serde_json::to_value(a) {
        Ok(Value::String(s)) => s,
        Ok(Value::Object(m)) => m.keys().next().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}
