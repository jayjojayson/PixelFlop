//! Smartobjekte: Inhalt bearbeiten, ersetzen, mit Dateien verknüpfen, als Paket sichern. Dazu Bilder in Rahmen.

use crate::app::App;
use crate::canvas::Act;
use crate::files::{encode_file, file_name, stem, with_ext};
use crate::icons::Icon;
use crate::lang::{de, loc, msg, t};
use crate::more::Extra;
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Document, Layer, LayerId, LayerKind};
use pixelflop_core::io::{self, project, write_atomic};
use pixelflop_core::smart::{FileLink, StackMode};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// So oft wird nach geänderten Dateien gesehen, in Sekunden.
const EVERY: f64 = 2.0;

/// Stand einer Datei: Änderungszeit und Länge.
pub type Stamp = (u64, u64);

/// Was über verknüpfte Dateien bekannt ist.
#[derive(Default)]
pub struct Links {
    last: f64,
    seen: HashMap<PathBuf, Option<Stamp>>,
    loading: HashSet<PathBuf>,
    /// Stände, die sich nicht lesen ließen; erst ein neuer Stand wird wieder versucht.
    bad: HashMap<PathBuf, Stamp>,
}

pub fn stamp(p: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(p).ok().filter(|m| m.is_file())?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some((t.as_millis() as u64, m.len()))
}
/// Pfade zu anderen Rechnern stehen womöglich in fremden Dateien und werden nicht von selbst angefasst.
fn remote(p: &str) -> bool {
    p.starts_with("\\\\") || p.starts_with("//")
}
/// Sucht die Datei dort, wo sie sein soll, sonst neben dem Dokument.
pub fn resolve(doc: Option<&Path>, link: &str) -> Option<PathBuf> {
    if remote(link) {
        return None;
    }
    let p = PathBuf::from(link);
    if p.is_absolute() && p.is_file() {
        return Some(p);
    }
    let dir = doc?.parent()?;
    let parts: Vec<&str> = link.split(['/', '\\']).filter(|s| !s.is_empty() && *s != "." && *s != "..").collect();
    let near = if p.is_absolute() { None } else { Some(parts.iter().fold(dir.to_path_buf(), |a, b| a.join(b))) };
    near.into_iter().chain(parts.last().map(|n| dir.join(n))).find(|p| p.is_file())
}

/// Alle Verknüpfungen eines Dokuments, auch in Smartobjekten innerhalb von Smartobjekten.
fn each_link(d: &mut Document, f: &mut dyn FnMut(&mut FileLink)) {
    for l in &mut d.layers {
        l.walk_mut(&mut |l| {
            let LayerKind::Smart(s) = &mut l.kind else { return };
            if let Some(k) = &mut s.link {
                f(k);
            }
            if s.inner.as_ref().is_some_and(|d| links_in(d)) {
                if let Some(d) = &mut s.inner {
                    each_link(Arc::make_mut(d), f);
                }
            }
        });
    }
}
fn links_in(d: &Document) -> bool {
    d.all_layers().iter().any(|l| matches!(&l.kind, LayerKind::Smart(s) if s.link.is_some() || s.inner.as_ref().is_some_and(|d| links_in(d))))
}
fn fonts_in(d: &Document, out: &mut std::collections::BTreeSet<String>) {
    for l in d.all_layers() {
        match &l.kind {
            LayerKind::Text(s) => out.extend(s.families()),
            LayerKind::Smart(s) => {
                if let Some(d) = &s.inner {
                    fonts_in(d, out);
                }
            }
            _ => {}
        }
    }
}

/// Schreibt das Dokument und alle verknüpften Dateien in einen neuen Ordner. Liefert ihn und die fehlenden Dateien.
fn package(mut doc: Document, home: Option<&Path>, title: &str, into: &Path) -> io::Result<(PathBuf, Vec<String>)> {
    let name = crate::extras::clean_name(title);
    let dir = (1..).map(|i| into.join(if i == 1 { name.clone() } else { format!("{name} {i}") })).find(|p| !p.exists()).unwrap_or_else(|| into.join(&name));
    let sub = t("Dateien", "Files");
    std::fs::create_dir_all(dir.join(sub))?;
    let (mut done, mut missing): (HashMap<PathBuf, String>, Vec<String>) = Default::default();
    let mut bad = None;
    each_link(&mut doc, &mut |k| {
        let Some(from) = resolve(home, &k.path) else {
            missing.push(k.path.clone());
            return;
        };
        if let Some(p) = done.get(&from) {
            k.path = p.clone();
            return;
        }
        let (st, ext) = (from.file_stem().unwrap_or_default().to_string_lossy().into_owned(), io::extension(&from));
        let n = (1..).map(|i| if i == 1 { format!("{st}.{ext}") } else { format!("{st} {i}.{ext}") }).find(|n| !dir.join(sub).join(n).exists()).unwrap_or_default();
        match std::fs::copy(&from, dir.join(sub).join(&n)) {
            Ok(_) => {
                let rel = format!("{sub}/{n}");
                (k.time, k.len) = stamp(&dir.join(sub).join(&n)).unwrap_or((k.time, k.len));
                done.insert(from, rel.clone());
                k.path = rel;
            }
            Err(e) => bad = Some(e),
        }
    });
    if let Some(e) = bad {
        return Err(e.into());
    }
    let mut fonts = Default::default();
    fonts_in(&doc, &mut fonts);
    if !fonts.is_empty() {
        let list = fonts.into_iter().collect::<Vec<_>>().join("\n");
        write_atomic(&dir.join(t("Schriften.txt", "Fonts.txt")), format!("{list}\n").as_bytes())?;
    }
    write_atomic(&dir.join(format!("{name}.{}", io::OWN)), &project::encode(&doc)?)?;
    Ok((dir, missing))
}

impl App {
    fn smart(&self) -> Option<(LayerId, &pixelflop_core::document::SmartObject)> {
        let l = self.d()?.doc.active_layer()?;
        if let LayerKind::Smart(s) = &l.kind { Some((l.id, s)) } else { None }
    }
    fn need_smart(&mut self) -> Option<LayerId> {
        let id = self.smart().map(|s| s.0);
        if id.is_none() {
            self.toast(t("Dafür zuerst ein Smartobjekt auswählen.", "Select a smart object first."));
        }
        id
    }

    pub fn smart_cmd(&mut self, x: Extra) {
        let title = x.name().trim_end_matches(['…', ' ']);
        match x {
            Extra::SmartEdit => {
                if let Some(id) = self.need_smart() {
                    self.smart_edit(id);
                }
            }
            Extra::SmartReplace | Extra::SmartRelink => {
                let Some(id) = self.need_smart() else { return };
                let linked = x == Extra::SmartRelink || self.smart().is_some_and(|s| s.1.link.is_some());
                if let Some(p) = self.picker().set_title(title).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_file() {
                    self.smart_file(id, p, linked);
                }
            }
            Extra::SmartExport => self.smart_export(title),
            Extra::SmartEmbed => {
                let Some(id) = self.need_smart() else { return };
                self.edit(title, |d, _| match d.layer_mut(id).map(|l| &mut l.kind) {
                    Some(LayerKind::Smart(s)) => s.link.take().is_some(),
                    _ => false,
                });
            }
            Extra::LinksUpdate => {
                self.links.bad.clear();
                let n = self.links_check(true);
                if n == 0 {
                    self.toast(t("Alle Verknüpfungen sind auf dem neuesten Stand.", "All links are up to date."));
                }
            }
            Extra::PlaceLinked => self.place_dialog(true),
            Extra::Package => {
                if let Some(p) = self.picker().set_title(title).pick_folder() {
                    self.package_to(p);
                }
            }
            Extra::LoadStack => {
                let v = self.picker().set_title(title).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_files();
                if let Some(v) = v.filter(|v| !v.is_empty()) {
                    self.load_layers(v);
                }
            }
            Extra::Stack(i) => {
                let mode = i.checked_sub(1).and_then(|i| StackMode::ALL.get(i).copied());
                let ok = self.edit(title, |d, c| {
                    if d.selected_roots().len() > 1 && !d.to_smart(c) {
                        return false;
                    }
                    d.set_stack(d.active, mode, c)
                });
                if !ok && self.smart().is_none_or(|s| s.1.inner.is_none()) {
                    self.toast(t("Dafür mehrere Ebenen markieren oder ein Smartobjekt mit mehreren Ebenen auswählen.", "Select several layers, or a smart object with several layers."));
                }
            }
            Extra::FrameFrom => {
                if !self.edit(title, |d, _| d.frame_from_active()) {
                    self.toast(t("Einen Rahmen ergeben Bilder, Texte und geschlossene Formen.", "Images, type and closed shapes can become a frame."));
                }
            }
            Extra::FramePlace | Extra::FrameCover | Extra::FrameContain => {
                let Some(f) = self.d().and_then(|d| d.doc.frame_of(d.doc.active)) else {
                    self.toast(t("Dafür zuerst einen Rahmen auswählen.", "Select a frame first."));
                    return;
                };
                if x == Extra::FramePlace {
                    self.place_dialog(false);
                } else {
                    self.edit(title, |d, _| d.fit_frame(f, x == Extra::FrameCover));
                }
            }
            _ => {}
        }
    }

    // ---- Inhalt ----

    /// Öffnet den Inhalt als eigenes Bild. Beim Speichern landet er wieder im Smartobjekt.
    pub fn smart_edit(&mut self, id: LayerId) {
        self.finish_modes();
        let Some(d) = self.d() else { return };
        let uid = d.uid;
        let Some(l) = d.doc.layer(id) else { return };
        let LayerKind::Smart(s) = &l.kind else { return };
        if let Some(k) = &s.link {
            match resolve(d.path.as_deref(), &k.path) {
                Some(p) => self.open_path(p),
                None => self.error(format!("{} {}", t("Die verknüpfte Datei fehlt:", "The linked file is missing:"), k.path)),
            }
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.parent == Some((uid, id))) {
            self.cur = i;
            return;
        }
        let title = format!("{} ({})", l.name, t("Inhalt", "Contents"));
        let Some(inner) = d.doc.smart_content(id) else { return };
        self.add_doc(inner, title, None, t("Öffnen", "Open"));
        if let Some(d) = self.dm() {
            d.parent = Some((uid, id));
            d.saved = Some(d.hist.current().id);
        }
        self.toast(t("Speichern übernimmt den Inhalt in das Smartobjekt.", "Saving puts the contents back into the smart object."));
    }
    /// Schreibt den bearbeiteten Inhalt zurück. `None`, wenn das äußere Bild nicht mehr da ist.
    pub fn smart_store(&mut self, i: usize) -> Option<bool> {
        let d = self.docs.get(i)?;
        let (uid, id) = d.parent?;
        let (inner, now, step) = (d.doc.clone(), self.cur, d.hist.current().id);
        let at = self.docs.iter().position(|d| d.uid == uid && d.doc.layer(id).is_some_and(|l| matches!(l.kind, LayerKind::Smart(_))))?;
        self.cur = at;
        let ok = self.edit(t("Smartobjekt bearbeiten", "Edit Smart Object"), |d, c| d.set_smart_content(id, inner, c, false));
        self.cur = now;
        if ok {
            if let Some(d) = self.docs.get_mut(i) {
                d.saved = Some(step);
                let own = d.uid;
                self.session.forget(own);
            }
            self.toast(format!("{} {}", t("Übernommen in", "Stored in"), self.docs[at].title));
        } else {
            self.error(t("Der Inhalt ist leer und wurde nicht übernommen.", "The contents are empty and were not stored."));
        }
        Some(ok)
    }
    /// Ersetzt den Inhalt eines Smartobjekts durch eine Datei und verknüpft ihn auf Wunsch mit ihr.
    pub fn smart_file(&mut self, id: LayerId, p: PathBuf, linked: bool) {
        let p = std::path::absolute(&p).unwrap_or(p);
        let Some(uid) = self.d().map(|d| d.uid) else { return };
        self.spawn(t("Lade Datei", "Loading file"), move || {
            let now = stamp(&p);
            let r = io::open(&p);
            Box::new(move |a: &mut App| {
                let o = match r {
                    Ok(o) => o.doc,
                    Err(e) => return a.error(format!("{}: {}", file_name(&p), msg(e.message(de())))),
                };
                if a.d().map(|d| d.uid) != Some(uid) {
                    return;
                }
                a.edit(t("Inhalt ersetzen", "Replace Contents"), |d, c| {
                    if !d.set_smart_content(id, o, c, true) {
                        return false;
                    }
                    if let Some(LayerKind::Smart(s)) = d.layer_mut(id).map(|l| &mut l.kind) {
                        s.link = linked.then(|| link_to(&p, now));
                    }
                    true
                });
            })
        });
    }
    fn smart_export(&mut self, title: &str) {
        let Some(id) = self.need_smart() else { return };
        let Some(d) = self.d() else { return };
        let Some((doc, name)) = d.doc.smart_content(id).zip(d.doc.layer(id).map(|l| crate::extras::clean_name(&l.name))) else { return };
        let first = if doc.layers.len() > 1 { io::OWN } else { "png" };
        let mut f = self.picker().set_title(title).set_file_name(format!("{name}.{first}"));
        let list: [(&str, &[&str]); 6] = [("PixelFlop", &[io::OWN, io::OWN_OLD]), ("PNG", &["png"]), ("PSD", &["psd"]), ("TIFF", &["tif", "tiff"]), ("JPEG", &["jpg", "jpeg"]), ("PDF", &["pdf"])];
        for (n, e) in list.iter().filter(|l| l.1[0] == first).chain(list.iter().filter(|l| l.1[0] != first)) {
            f = f.add_filter(*n, e);
        }
        if let Some(p) = f.save_file() {
            let p = if crate::files::encodes().contains(&io::current(&io::extension(&p))) { p } else { with_ext(p, first) };
            self.smart_export_to(doc, p);
        }
    }
    pub fn smart_export_to(&mut self, doc: Document, p: PathBuf) {
        self.spawn(t("Schreibe Datei", "Writing file"), move || {
            let o = io::flat::ExportOptions { dpi: doc.dpi, ..Default::default() };
            let r = encode_file(&doc, &Compositor::default(), &io::extension(&p), &o).and_then(|b| write_atomic(&p, &b.0));
            Box::new(move |a: &mut App| match r {
                Ok(()) => a.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p))),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }

    // ---- Platzieren ----

    pub fn place_dialog(&mut self, linked: bool) {
        let title = if linked { t("Verknüpft platzieren", "Place Linked") } else { t("Bild platzieren", "Place Image") };
        if let Some(p) = self.picker().set_title(title).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_file() {
            self.place_file(p, linked);
        }
    }
    /// Setzt eine Datei als Smartobjekt ein, in einen ausgewählten Rahmen oder frei zum Skalieren.
    pub fn place_file(&mut self, p: PathBuf, linked: bool) {
        let p = std::path::absolute(&p).unwrap_or(p);
        let Some(uid) = self.d().map(|d| d.uid) else { return };
        self.spawn(t("Platziere Bild", "Placing image"), move || {
            let now = stamp(&p);
            let r = io::open(&p);
            Box::new(move |a: &mut App| {
                let o = match r {
                    Ok(o) => o.doc,
                    Err(e) => return a.error(msg(e.message(de()))),
                };
                if a.d().map(|d| d.uid) != Some(uid) {
                    return;
                }
                let name = stem(&file_name(&p));
                let mut framed = false;
                let ok = a.edit(t("Platzieren", "Place"), |d, c| {
                    let Some(mut l) = d.smart_layer(&name, o, c) else { return false };
                    if let (LayerKind::Smart(s), true) = (&mut l.kind, linked) {
                        s.link = Some(link_to(&p, now));
                    }
                    if let Some(f) = d.frame_of(d.active) {
                        framed = true;
                        return d.fill_frame(f, l);
                    }
                    d.insert_above_active(l);
                    true
                });
                if ok && !framed {
                    a.start_transform();
                    // Zu große Bilder gleich passend einsetzen.
                    if let (Some(x), Some((w, h))) = (&mut a.xf, a.docs.get(a.cur).map(|d| (d.doc.width as f32, d.doc.height as f32))) {
                        let k = (w / x.rect[2]).min(h / x.rect[3]).min(1.0);
                        if k < 1.0 {
                            let mut v = x.values();
                            (v[2], v[3]) = (k * 100.0, k * 100.0);
                            x.set_values(v);
                            a.render_transform();
                        }
                    }
                }
            })
        });
    }
    /// Öffnet mehrere Dateien als Ebenen eines neuen Bildes.
    pub fn load_layers(&mut self, files: Vec<PathBuf>) {
        self.spawn(t("Lade Dateien", "Loading files"), move || {
            let c = Compositor::default();
            let mut doc: Option<Document> = None;
            let mut failed = vec![];
            for p in &files {
                let Ok(o) = io::open(p) else {
                    failed.push(file_name(p));
                    continue;
                };
                let (b, setup) = c.output(&o.doc);
                let d = doc.get_or_insert_with(|| {
                    let mut d = Document::from_layers(b.w, b.h, o.doc.dpi, vec![]);
                    d.depth = o.doc.depth;
                    d.color = setup.clone();
                    d
                });
                let b = d.take(&b, &setup.profile());
                (d.width, d.height) = (d.width.max(b.w), d.height.max(b.h));
                d.layers.push(Layer::raster(stem(&file_name(p)), b, 0, 0));
            }
            Box::new(move |a: &mut App| {
                if let Some(mut d) = doc {
                    // Kleinere Bilder liegen in der Mitte.
                    let (w, h) = (d.width as i32, d.height as i32);
                    d.layers.iter_mut().for_each(|l| l.translate((w - l.pixels.w as i32) / 2, (h - l.pixels.h as i32) / 2));
                    if let Some(id) = d.layers.last().map(|l| l.id) {
                        d.select_layer(id);
                    }
                    d.selected = d.layers.iter().map(|l| l.id).collect();
                    a.add_doc(d, t("Ebenen aus Dateien", "Layers from Files").into(), None, t("Laden", "Load"));
                }
                if !failed.is_empty() {
                    a.error(format!("{} {}", t("Nicht lesbar:", "Could not read:"), failed.join(", ")));
                }
            })
        });
    }

    // ---- Verknüpfungen ----

    pub fn package_to(&mut self, into: PathBuf) {
        self.finish_modes();
        let Some(d) = self.d() else { return };
        let (doc, home, title) = (d.doc.clone(), d.path.clone(), stem(&d.title));
        self.spawn(t("Sichere Paket", "Saving package"), move || {
            let r = package(doc, home.as_deref(), &title, &into);
            Box::new(move |a: &mut App| match r {
                Ok((p, missing)) if missing.is_empty() => a.toast(format!("{} {}", t("Paket gesichert:", "Package saved:"), file_name(&p))),
                Ok((_, missing)) => a.error(format!("{} {}", t("Das Paket ist gesichert, aber diese Dateien fehlen:", "The package is saved, but these files are missing:"), missing.join(", "))),
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }
    /// Sieht regelmäßig nach, ob sich verknüpfte Dateien geändert haben.
    pub fn links_tick(&mut self) {
        let now = self.ctx.time();
        if now - self.links.last < EVERY {
            return;
        }
        self.links.last = now;
        self.links_check(false);
        if self.cad_links_tick() || !self.links.seen.is_empty() {
            self.ctx.request_repaint_after_secs(EVERY as f32 + 0.1);
        }
    }
    /// Lädt geänderte Dateien nach und liefert ihre Zahl.
    fn links_check(&mut self, force: bool) -> usize {
        // Mitten in einer Bewegung ändert sich nichts unter der Hand.
        if !force && (self.xf.is_some() || self.warp.is_some() || self.text.is_some() || !matches!(self.act, Act::None) || self.docs.iter().any(|d| d.preview.is_some())) {
            return 0;
        }
        let mut want: HashMap<PathBuf, Stamp> = HashMap::new();
        self.links.seen.clear();
        for d in &self.docs {
            for l in d.doc.all_layers() {
                let LayerKind::Smart(s) = &l.kind else { continue };
                let Some((k, p)) = s.link.as_ref().and_then(|k| Some((k, resolve(d.path.as_deref(), &k.path)?))) else { continue };
                let now = *self.links.seen.entry(p.clone()).or_insert_with(|| stamp(&p));
                if let Some(n) = now.filter(|n| *n != (k.time, k.len) && self.links.bad.get(&p) != Some(n) && !self.links.loading.contains(&p)) {
                    want.insert(p, n);
                }
            }
        }
        let n = want.len();
        for (p, now) in want {
            self.links.loading.insert(p.clone());
            self.spawn(t("Aktualisiere Verknüpfung", "Updating link"), move || {
                let r = io::open(&p);
                Box::new(move |a: &mut App| {
                    a.links.loading.remove(&p);
                    match r {
                        Ok(o) => a.link_changed(&p, now, &o.doc),
                        Err(_) => _ = a.links.bad.insert(p, now),
                    }
                })
            });
        }
        n
    }
    fn link_changed(&mut self, p: &Path, now: Stamp, new: &Document) {
        self.finish_modes();
        let keep = self.cur;
        for i in 0..self.docs.len() {
            let d = &self.docs[i];
            let ids: Vec<LayerId> = d.doc.all_layers().iter().filter(|l| matches!(&l.kind, LayerKind::Smart(s) if s.link.as_ref().is_some_and(|k| (k.time, k.len) != now && resolve(d.path.as_deref(), &k.path).as_deref() == Some(p)))).map(|l| l.id).collect();
            if ids.is_empty() {
                continue;
            }
            self.cur = i;
            let ok = self.edit(t("Verknüpfung aktualisieren", "Update Link"), |d, c| {
                let mut any = false;
                for id in &ids {
                    any |= d.set_smart_content(*id, new.clone(), c, true);
                    if let Some(LayerKind::Smart(s)) = d.layer_mut(*id).map(|l| &mut l.kind) {
                        if let Some(k) = &mut s.link {
                            (k.time, k.len) = now;
                        }
                    }
                }
                any
            });
            if ok {
                self.toast(format!("{} {}", t("Neu geladen:", "Reloaded:"), file_name(p)));
            } else {
                self.links.bad.insert(p.into(), now);
            }
        }
        self.cur = keep;
    }

    // ---- Paneel „Eigenschaften“ ----

    /// Angaben und Schaltflächen eines Smartobjekts.
    pub fn smart_props(&mut self, ui: &mut Ui) {
        let Some((_, s)) = self.smart() else { return };
        let (link, stack) = (s.link.clone(), s.stack);
        let count = s.inner.as_ref().map_or(1, |d| d.layers.len());
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for x in [Extra::SmartEdit, Extra::SmartReplace, Extra::SmartExport] {
                if ui.button(RichText::new(x.name()).size(11.5)).clicked() {
                    go = Some(x);
                }
            }
        });
        if count > 1 {
            hint(ui, &format!("{count} {}", t("Ebenen im Smartobjekt", "layers in the smart object")));
            let mut m = stack.and_then(|m| StackMode::ALL.iter().position(|x| *x == m)).map_or(0, |i| i + 1);
            let mut list = vec![(0, t("Übereinander", "Stacked"))];
            list.extend(StackMode::ALL.iter().enumerate().map(|(i, m)| (i + 1, loc(m.name(de())))));
            let was = m;
            crate::dialogs::field(ui, t("Verrechnen", "Combine"), |ui| _ = choice(ui, "stack-mode", &mut m, &list, 150.0));
            if m != was {
                go = Some(Extra::Stack(m));
            }
        }
        if let Some(k) = &link {
            section(ui, t("Verknüpfte Datei", "Linked File"));
            let found = resolve(self.d().and_then(|d| d.path.as_deref()), &k.path);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                let k2 = crate::theme::tk();
                crate::icons::paint(ui.painter(), r, if found.is_some() { Icon::Link } else { Icon::Warn }, if found.is_some() { k2.accent2 } else { k2.danger });
                ui.add(Label::new(file_name(Path::new(&k.path))).truncate()).on_hover_text(&k.path);
            });
            if found.is_none() {
                hint(ui, t("Die Datei wurde nicht gefunden. Das Bild zeigt den letzten Stand.", "The file was not found. The image shows its last state."));
            } else {
                hint(ui, t("Ändert sich die Datei, ändert sich das Bild mit.", "When the file changes, the image follows."));
            }
            ui.horizontal_wrapped(|ui| {
                for x in [Extra::SmartRelink, Extra::SmartEmbed] {
                    if ui.button(RichText::new(x.name()).size(11.5)).clicked() {
                        go = Some(x);
                    }
                }
            });
        }
        if let Some(x) = go {
            self.run(crate::commands::Cmd::X(x));
        }
    }
    pub fn frame_props(&mut self, ui: &mut Ui) {
        section(ui, t("Rahmen", "Frame"));
        let mut go = None;
        ui.horizontal_wrapped(|ui| {
            for x in [Extra::FramePlace, Extra::FrameCover, Extra::FrameContain] {
                if ui.button(RichText::new(x.name()).size(11.5)).clicked() {
                    go = Some(x);
                }
            }
        });
        hint(ui, t("Das Bild im Rahmen ist eine eigene Ebene und lässt sich darin verschieben.", "The image in the frame is a layer of its own and can be moved inside it."));
        if let Some(x) = go {
            self.run(crate::commands::Cmd::X(x));
        }
    }
}

fn link_to(p: &Path, now: Option<Stamp>) -> FileLink {
    let (time, len) = now.unwrap_or_default();
    FileLink { path: p.to_string_lossy().into_owned(), time, len }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_next_to_the_document() {
        let d = std::env::temp_dir().join(format!("pixelflop-links-{}", std::process::id()));
        std::fs::create_dir_all(d.join("Dateien")).unwrap();
        std::fs::write(d.join("Dateien/a.png"), b"x").unwrap();
        std::fs::write(d.join("b.png"), b"x").unwrap();
        let doc = d.join("bild.pfp");
        assert_eq!(resolve(Some(&doc), "Dateien/a.png"), Some(d.join("Dateien/a.png")));
        assert_eq!(resolve(Some(&doc), "/gibt/es/nicht/b.png"), Some(d.join("b.png")));
        assert_eq!(resolve(Some(&doc), "C:\\Bilder\\b.png"), Some(d.join("b.png")));
        assert_eq!(resolve(Some(&doc), "../../etc/hosts"), None, "nichts außerhalb des Ordners");
        assert_eq!(resolve(Some(&doc), "\\\\rechner\\b.png"), None);
        assert_eq!(resolve(None, "b.png"), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
