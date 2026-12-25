//! Öffnen, Speichern, Zwischenablage und Sicherungen über native Systemdialoge.

use crate::app::{App, Clip};
use crate::dialogs::{After, Dialog};
use crate::doc::Doc;
use crate::lang::{de, loc, msg, t};
use crate::settings::dirs;
use eframe::egui::{ColorImage, ViewportCommand};
use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::color::{self, Proof};
use pixelflop_core::compose::Compositor;
use pixelflop_core::document::{Document, Layer, size_ok};
use pixelflop_core::io::{self, project, psd, write_atomic};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
}
pub fn stem(title: &str) -> String {
    let p = Path::new(title);
    let known = p.extension().is_some_and(|e| io::OPEN_EXT.contains(&e.to_string_lossy().to_lowercase().as_str()));
    if known { p.file_stem().map_or_else(|| title.into(), |s| s.to_string_lossy().into_owned()) } else { title.into() }
}
/// Ergänzt die Endung, wenn der Dialog keine geliefert hat.
pub fn with_ext(p: PathBuf, ext: &str) -> PathBuf {
    if io::extension(&p) == ext {
        return p;
    }
    let mut s = p.into_os_string();
    s.push(".");
    s.push(ext);
    s.into()
}

/// Angaben neben einer automatischen Sicherung.
#[derive(Serialize, Deserialize, Clone)]
pub struct Backup {
    pub title: String,
    pub path: Option<PathBuf>,
    #[serde(skip)]
    pub file: PathBuf,
}

/// Ordner mit den Sicherungen dieses Programmlaufs. Die gesperrte Datei zeigt anderen Fenstern, dass er noch benutzt wird.
#[derive(Default)]
pub struct Session {
    dir: Option<PathBuf>,
    _lock: Option<File>,
}
impl Session {
    fn open(&mut self) -> Option<PathBuf> {
        if self.dir.is_none() {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            let dir = dirs()?.data.join("recovery").join(format!("{}-{now:x}", std::process::id()));
            std::fs::create_dir_all(&dir).ok()?;
            let f = File::create(dir.join("lock")).ok()?;
            f.try_lock().ok()?;
            (self.dir, self._lock) = (Some(dir), Some(f));
        }
        self.dir.clone()
    }
    /// Wie `files`, für Modelle des 3D-Bereichs.
    pub fn files3d(&self, uid: u64) -> Option<[PathBuf; 2]> {
        let d = self.dir.as_ref()?;
        Some([d.join(format!("{uid}.{}", pixelflop_cad::io::EXT)), d.join(format!("{uid}.json"))])
    }
    fn files(&self, uid: u64) -> Option<[PathBuf; 2]> {
        let d = self.dir.as_ref()?;
        Some([d.join(format!("{uid}.pixelflop")), d.join(format!("{uid}.json"))])
    }
    pub fn forget(&self, uid: u64) {
        for f in self.files(uid).into_iter().chain(self.files3d(uid)).flatten() {
            let _ = std::fs::remove_file(f);
        }
    }
    /// Beim regulären Ende bleibt nichts zurück.
    pub fn close(&mut self) {
        self._lock = None;
        if let Some(d) = self.dir.take() {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// Sicherungen abgestürzter Läufe. Ordner noch laufender Fenster sind gesperrt und bleiben unberührt.
fn orphans() -> (Vec<Backup>, Vec<PathBuf>) {
    let (mut v, mut old) = (vec![], vec![]);
    let Some(root) = dirs().map(|d| d.data.join("recovery")) else { return (v, old) };
    for dir in std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        if File::open(dir.join("lock")).is_ok_and(|f| f.try_lock().is_err()) {
            continue;
        }
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if ["pixelflop", pixelflop_cad::io::EXT].contains(&io::extension(&f).as_str()) {
                let info = std::fs::read(f.with_extension("json")).ok().and_then(|b| serde_json::from_slice::<Backup>(&b).ok());
                let mut b = info.unwrap_or(Backup { title: file_name(&f), path: None, file: PathBuf::new() });
                b.file = f;
                v.push(b);
            }
        }
        old.push(dir);
    }
    (v, old)
}

/// Fremde Formate, in denen Ebenen erhalten bleiben.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layered {
    Psd,
    Psb,
    Tiff,
    Ora,
    Kra,
    Xcf,
}
impl Layered {
    pub const ALL: [Layered; 6] = [Layered::Psd, Layered::Psb, Layered::Tiff, Layered::Ora, Layered::Kra, Layered::Xcf];
    pub fn name(self) -> &'static str {
        match self {
            Layered::Psd => "PSD",
            Layered::Psb => "PSB",
            Layered::Tiff => "TIFF",
            Layered::Ora => "OpenRaster",
            Layered::Kra => "Krita",
            Layered::Xcf => "XCF",
        }
    }
    /// Übliche Endung zuerst.
    pub fn ext(self) -> &'static [&'static str] {
        match self {
            Layered::Psd => &["psd"],
            Layered::Psb => &["psb"],
            Layered::Tiff => &["tif", "tiff"],
            Layered::Ora => &["ora"],
            Layered::Kra => &["kra"],
            Layered::Xcf => &["xcf"],
        }
    }
    pub fn title(self) -> String {
        format!("{} {} …", t("Kopie mit Ebenen als", "Save a Layered Copy as"), self.name())
    }
    pub fn encode(self, doc: &Document, comp: &Compositor) -> io::Result<(Vec<u8>, Vec<io::Note>)> {
        match self {
            Layered::Psd => psd::encode(doc, comp, false),
            Layered::Psb => psd::encode(doc, comp, true),
            Layered::Tiff => io::flat::encode_layered(doc, comp),
            Layered::Ora => io::ora::encode(doc),
            Layered::Kra => io::kra::encode(doc),
            Layered::Xcf => io::xcf::encode(doc),
        }
    }
}

/// Endungen, die `encode_file` schreibt.
pub fn encodes() -> Vec<&'static str> {
    let mut v = vec!["pixelflop", "pdf"];
    v.extend(Layered::ALL.iter().flat_map(|l| l.ext()));
    v.extend(io::flat::Format::ALL.iter().map(|f| f.ext()));
    v.push("jpeg");
    v.sort_unstable();
    v.dedup();
    v
}
/// Schreibt ein Dokument in dem Format, das zur Endung gehört; mit Ebenen, wo es geht.
pub fn encode_file(doc: &Document, comp: &Compositor, ext: &str, o: &io::flat::ExportOptions) -> io::Result<(Vec<u8>, Vec<io::Note>)> {
    if ext == "pixelflop" {
        return project::encode(doc).map(|b| (b, vec![]));
    }
    // Ein TIFF mit nur einer Ebene braucht keinen Ebenenteil.
    let simple = matches!(ext, "tif" | "tiff") && doc.layers.len() == 1 && doc.channels.is_empty();
    if let Some(l) = Layered::ALL.into_iter().find(|l| l.ext().contains(&ext)).filter(|_| !simple) {
        return l.encode(doc, comp);
    }
    let (p, color) = comp.output(doc);
    if ext == "pdf" {
        return io::pdf::encode(&p, &color, &io::pdf::Page::exact(p.w, p.h, doc.dpi)).map(|b| (b, vec![]));
    }
    let format = io::flat::Format::from_ext(ext).ok_or_else(|| io::Error::Unsupported(ext.into()))?;
    io::flat::encode(&p, &color, &io::flat::ExportOptions { format, ..o.clone() }).map(|b| (b, vec![]))
}

impl App {
    pub fn picker(&self) -> rfd::FileDialog {
        let dir = self.m().map_or_else(|| self.d().and_then(|d| d.path.as_ref()), |m| m.path.as_ref()).or(self.set.recent.first()).and_then(|p| p.parent()).filter(|p| p.is_dir());
        let f = rfd::FileDialog::new();
        match dir {
            Some(d) => f.set_directory(d),
            None => f,
        }
    }

    pub fn open_dialog(&mut self) {
        let models = [&[pixelflop_cad::io::EXT][..], &pixelflop_cad::io::IN[..]].concat();
        let all = [io::OPEN_EXT, &models[..]].concat();
        let files = self
            .picker()
            .set_title(t("Öffnen", "Open"))
            .add_filter(t("Bilder und 3D-Modelle", "Images and 3D models"), &all)
            .add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT)
            .add_filter(t("3D-Modelle", "3D models"), &models)
            .add_filter("PixelFlop", &["pixelflop"])
            .add_filter("PSD, PSB", &["psd", "psb"])
            .add_filter(t("Rohdaten von Kameras", "Camera raw files"), io::raw::EXT)
            .add_filter("OpenRaster, Krita, XCF, PDN", &["ora", "kra", "xcf", "pdn"])
            .add_filter(t("Alle Dateien", "All files"), &["*"])
            .pick_files();
        for f in files.into_iter().flatten() {
            self.open_path(f);
        }
    }

    /// Lädt im Hintergrund und öffnet einen neuen Tab. Ist die Datei schon offen, wird nur gewechselt.
    pub fn open_path(&mut self, p: PathBuf) {
        let p = std::path::absolute(&p).unwrap_or(p);
        if self.cad_open(&p) {
            return;
        }
        if let Some(i) = self.docs.iter().position(|d| d.path.as_ref() == Some(&p)) {
            self.set_space(false);
            self.finish_modes();
            self.cur = i;
            return;
        }
        let label = format!("{} {}", t("Öffne", "Opening"), file_name(&p));
        self.spawn(&label, move || {
            if let Some(done) = crate::photo::open_raw(&p) {
                return done;
            }
            let r = io::open(&p);
            Box::new(move |a: &mut App| match r {
                Ok(o) => {
                    // Nur das eigene Format lässt sich verlustfrei an Ort und Stelle speichern.
                    a.add_doc(o.doc, file_name(&p), Some(p.clone()), t("Öffnen", "Open"));
                    a.set.add_recent(&p);
                    a.set.save();
                    if !o.notes.is_empty() {
                        let s: Vec<_> = o.notes.iter().map(|n| loc(n.text(de()))).collect();
                        a.toast(s.join("\n"));
                    }
                    a.check_fonts();
                }
                Err(e) => {
                    a.set.recent.retain(|r| *r != p || p.exists());
                    a.error(format!("{}: {}", file_name(&p), msg(e.message(de()))));
                }
            })
        });
    }
    pub fn add_doc(&mut self, doc: Document, title: String, path: Option<PathBuf>, first: &str) {
        self.set_space(false);
        self.finish_modes();
        let steps = self.set.history_steps;
        let mut d = Doc::new(doc, title, path, first, steps);
        d.comp = self.compositor();
        self.docs.push(d);
        self.cur = self.docs.len() - 1;
        self.act = crate::canvas::Act::None;
        if self.tool == crate::tools::Tool::Crop {
            self.start_crop();
        }
        self.ctx.request_repaint();
    }

    pub fn place_dialog(&mut self) {
        let Some(p) = self.picker().set_title(t("Bild platzieren", "Place Image")).add_filter(t("Alle Bildformate", "All image formats"), io::OPEN_EXT).pick_file() else { return };
        let uid = self.d().map(|d| d.uid);
        self.spawn(t("Platziere Bild", "Placing image"), move || {
            let r = io::open(&p).map(|o| {
                let c = pixelflop_core::compose::Compositor::default();
                {
                    let (p, color) = c.output(&o.doc);
                    (p, color.profile())
                }
            });
            Box::new(move |a: &mut App| {
                let (buf, profile) = match r {
                    Ok(b) => b,
                    Err(e) => return a.error(msg(e.message(de()))),
                };
                if a.d().map(|d| d.uid) != uid {
                    return;
                }
                let name = stem(&file_name(&p));
                let ok = a.edit(t("Platzieren", "Place"), |d, c| {
                    let buf = d.take(&buf, &profile);
                    let (x, y) = ((d.width as i32 - buf.w as i32) / 2, (d.height as i32 - buf.h as i32) / 2);
                    d.insert_above_active(Layer::raster(name, buf, x, y));
                    d.to_smart(c)
                });
                if ok {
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

    /// Speichert als `.pixelflop`. Andere Formate entstehen über Export. Gibt zurück, ob gespeichert wurde.
    pub fn save(&mut self, i: usize, save_as: bool) -> bool {
        self.finish_modes();
        let Some(d) = self.docs.get(i) else { return false };
        let own = d.path.clone().filter(|p| !save_as && io::extension(p) == "pixelflop");
        let path = match own {
            Some(p) => p,
            None => {
                let f = self
                    .picker()
                    .set_title(t("Projekt speichern", "Save Project"))
                    .add_filter("PixelFlop", &["pixelflop"])
                    .set_file_name(format!("{}.pixelflop", stem(&d.title)));
                match f.save_file() {
                    Some(p) => with_ext(p, "pixelflop"),
                    None => return false,
                }
            }
        };
        let Some(d) = self.docs.get_mut(i) else { return false };
        match project::encode(&d.doc).and_then(|b| write_atomic(&path, &b)) {
            Ok(()) => {
                d.saved = Some(d.hist.current().id);
                d.title = file_name(&path);
                d.path = Some(path.clone());
                let uid = d.uid;
                self.session.forget(uid);
                self.set.add_recent(&path);
                self.set.save();
                self.toast(format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&path)));
                true
            }
            Err(e) => {
                self.error(format!("{} {}", t("Speichern fehlgeschlagen.", "Saving failed."), msg(e.message(de()))));
                false
            }
        }
    }
    /// Kopie in einem fremden Format, das Ebenen behält.
    pub fn save_layered(&mut self, f: Layered) {
        let Some(d) = self.d() else { return };
        let Some(p) = self.picker().set_title(f.title().trim_end_matches([' ', '…'])).add_filter(f.name(), f.ext()).set_file_name(format!("{}.{}", stem(&d.title), f.ext()[0])).save_file() else { return };
        let (doc, comp, p) = (d.doc.clone(), d.comp.clone(), if f.ext().contains(&io::extension(&p).as_str()) { p } else { with_ext(p, f.ext()[0]) });
        self.spawn(t("Schreibe Datei", "Writing file"), move || {
            let r = f.encode(&doc, &comp).and_then(|(b, n)| write_atomic(&p, &b).map(|()| n));
            Box::new(move |a: &mut App| match r {
                Ok(n) => {
                    let mut s = format!("{} {}", t("Gespeichert:", "Saved:"), file_name(&p));
                    for n in n {
                        s += "\n";
                        s += loc(n.text(de()));
                    }
                    a.toast(s);
                }
                Err(e) => a.error(msg(e.message(de()))),
            })
        });
    }
    pub fn export_name(&self) -> String {
        self.d().map_or_else(String::new, |d| stem(&d.title))
    }
    pub fn pick_export(&self, ext: &str, name: &str) -> Option<PathBuf> {
        let f = self.picker().set_title(t("Exportieren", "Export")).add_filter(name, &[ext]).set_file_name(format!("{}.{ext}", self.export_name()));
        f.save_file().map(|p| match io::flat::Format::from_ext(&io::extension(&p)) {
            Some(f) if f.ext() == ext => p,
            _ => with_ext(p, ext),
        })
    }

    // ---- Schließen ----

    pub fn close(&mut self, i: usize) {
        self.finish_modes();
        let Some(d) = self.docs.get(i) else { return };
        if d.dirty() {
            let uid = d.uid;
            self.set_space(false);
            self.cur = i;
            self.dialog = Some(Dialog::Unsaved { uid, after: After::One });
            return;
        }
        self.drop_doc(i);
    }
    pub fn drop_doc(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        let d = self.docs.remove(i);
        self.session.forget(d.uid);
        if self.cur > i || self.cur >= self.docs.len() {
            self.cur = self.cur.saturating_sub(1);
        }
        self.act = crate::canvas::Act::None;
        self.ui.canvas = None;
        self.ui.hist = None;
        (self.xf, self.text) = (None, None);
        self.crop = None;
        if self.docs.is_empty() && !self.cad.docs.is_empty() {
            self.cad.on = true;
        }
        if self.tool == crate::tools::Tool::Crop {
            self.start_crop();
        }
    }
    pub fn close_all(&mut self, quit: bool) {
        self.close_next(if quit { After::Quit } else { After::All });
    }
    /// Schließt nacheinander alles und fragt bei jedem ungesicherten Bild nach.
    pub fn close_next(&mut self, after: After) {
        self.finish_modes();
        if after == After::One {
            return;
        }
        if let Some(i) = self.cad.docs.iter().position(crate::cad::CadDoc::dirty) {
            self.set_space(true);
            self.cad.cur = i;
            let uid = self.cad.docs[i].uid;
            self.dialog = Some(Dialog::Unsaved { uid, after });
            return;
        }
        if let Some(i) = self.docs.iter().position(Doc::dirty) {
            self.set_space(false);
            self.cur = i;
            let uid = self.docs[i].uid;
            self.dialog = Some(Dialog::Unsaved { uid, after });
            return;
        }
        match after {
            After::One => {}
            After::All => {
                while !self.docs.is_empty() {
                    self.drop_doc(0);
                }
                while !self.cad.docs.is_empty() {
                    self.cad_drop(0);
                }
            }
            After::Quit => self.exit(),
            After::Update => self.install_update(),
        }
    }
    pub fn exit(&mut self) {
        self.quit = true;
        self.session.close();
        self.ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    /// Letzte Station vor dem Ende. „Beenden“ über das Dock oder Abmelden fragt nicht nach,
    /// deshalb wird Ungesichertes hier noch weggeschrieben und beim nächsten Start angeboten.
    pub fn leave(&mut self) {
        self.finish_modes();
        let dirty: Vec<_> = self.docs.iter().filter(|d| d.dirty()).collect();
        if self.quit || dirty.is_empty() && !self.cad.docs.iter().any(crate::cad::CadDoc::dirty) {
            self.session.close();
            return;
        }
        if self.session.open().is_none() {
            return;
        }
        for d in self.cad.docs.iter().filter(|d| d.dirty()) {
            if let Some([file, info]) = self.session.files3d(d.uid) {
                let b = Backup { title: d.title.clone(), path: d.path.clone(), file: PathBuf::new() };
                let _ = crate::cad::backup(&d.to_save(), &b, &file, &info);
            }
        }
        for d in self.docs.iter().filter(|d| d.dirty()) {
            if let Some([file, info]) = self.session.files(d.uid) {
                let b = Backup { title: d.title.clone(), path: d.path.clone(), file: PathBuf::new() };
                let _ = project::encode(&d.doc).and_then(|x| write_atomic(&file, &x)).and_then(|()| write_atomic(&info, &serde_json::to_vec(&b).unwrap_or_default()));
            }
        }
    }

    // ---- Zwischenablage ----

    pub fn copy(&mut self, merged: bool) {
        self.finish_modes();
        let Some(d) = self.d() else { return };
        let r = if merged { d.doc.copy_merged(&d.comp) } else { d.doc.copy_pixels() };
        let r = r.filter(|b| b.0.w > 0 && b.0.h > 0).map(|(b, x, y)| {
            let mut b = Arc::new(b);
            d.doc.adopt(&mut b);
            let seen = color::to_screen((*b).clone(), &d.doc.color, &Proof::default());
            Clip { buf: Arc::unwrap_or_clone(b), profile: d.doc.color.profile(), seen, x, y }
        });
        let Some(c) = r else {
            self.toast(t("Hier gibt es nichts zu kopieren.", "There is nothing to copy here."));
            return;
        };
        self.ctx.copy_image(ColorImage::from_rgba_unmultiplied([c.seen.w as usize, c.seen.h as usize], &c.seen.data));
        self.clip = Some(c);
        self.toast(t("Kopiert.", "Copied."));
    }
    /// Fügt ein Bild ein. Stammt es von uns selbst, kommt es an seine alte Stelle.
    pub fn paste(&mut self, img: Option<Arc<ColorImage>>) {
        use crate::more::PasteHow;
        let how = std::mem::take(&mut self.paste_how);
        if how == PasteHow::Plain {
            crate::actions::note(crate::actions::Step::Paste);
        }
        let own = self.clip.as_ref();
        let (buf, at, profile) = match (img, own) {
            (Some(i), own) => {
                let [w, h] = i.resolution();
                match own {
                    Some(c) if c.seen.w as usize == w && c.seen.h as usize == h && same(&c.seen, &i) => (c.buf.clone(), Some((c.x, c.y)), c.profile.clone()),
                    _ => {
                        let data: Vec<u8> = i.pixels().iter().flat_map(|p| p.to_srgba_unmultiplied()).collect();
                        let Some(b) = PixelBuf::from_raw(w as u32, h as u32, data) else { return };
                        (b, None, color::srgb())
                    }
                }
            }
            (None, Some(c)) => (c.buf.clone(), Some((c.x, c.y)), c.profile.clone()),
            (None, None) => {
                self.toast(t("In der Zwischenablage liegt kein Bild.", "The clipboard holds no image."));
                return;
            }
        };
        if !size_ok(buf.w, buf.h) {
            return;
        }
        if self.docs.is_empty() {
            let (w, h) = (buf.w, buf.h);
            let depth = buf.depth();
            let mut doc = Document::from_layers(w, h, 72.0, vec![Layer::raster(t("Ebene 1", "Layer 1"), buf, 0, 0)]);
            doc.depth = depth;
            doc.color.mode = profile.mode;
            doc.color.profile = Some(profile);
            self.add_doc(doc, t("Zwischenablage", "Clipboard").into(), None, t("Einfügen", "Paste"));
            return;
        }
        let center = self.d().and_then(|d| d.view).map(|v| v.center);
        self.edit(t("Einfügen", "Paste"), |d, _| {
            let r = d.rect();
            let (w, h) = (buf.w as i32, buf.h as i32);
            let target = d.selection.clone().filter(|_| matches!(how, PasteHow::Into | PasteHow::Outside));
            let at = if target.is_some() { None } else { at };
            let center = target.as_ref().map(|s| s.bounds()).map(|b| [(b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0]).or(center);
            let inside = at.filter(|(x, y)| !pixelflop_core::buffer::IRect::from_size(*x, *y, buf.w, buf.h).intersect(&r).is_empty());
            let (x, y) = inside.unwrap_or_else(|| {
                let c = center.filter(|c| r.contains(c[0] as i32, c[1] as i32) && w < r.w() && h < r.h()).unwrap_or([r.w() as f32 / 2.0, r.h() as f32 / 2.0]);
                (c[0] as i32 - w / 2, c[1] as i32 - h / 2)
            });
            let n = d.next_name(t("Ebene", "Layer"));
            let buf = d.take(&buf, &profile);
            d.insert_above_active(Layer::raster(n, buf, x, y));
            if let Some(s) = &target {
                crate::more::mask_pasted(d, s, how == PasteHow::Outside);
            }
            d.selection = None;
            true
        });
    }

    // ---- Sicherungen ----

    pub fn offer_recovery(&mut self) {
        let (v, dirs) = orphans();
        if v.is_empty() {
            for d in dirs {
                let _ = std::fs::remove_dir_all(d);
            }
        } else {
            self.dialog = Some(Dialog::Recovery { files: v, dirs });
        }
    }
    pub fn recover(&mut self, v: Vec<Backup>, dirs: Vec<PathBuf>) {
        let mut failed = 0;
        for b in v {
            if io::extension(&b.file) == pixelflop_cad::io::EXT {
                match std::fs::read(&b.file).ok().and_then(|x| pixelflop_cad::io::load(&x).ok()) {
                    Some(m) => {
                        self.cad_add(m, b.title, b.path);
                        if let Some(d) = self.mm() {
                            d.mark_lost();
                        }
                    }
                    None => failed += 1,
                }
                continue;
            }
            match io::open(&b.file) {
                Ok(o) => {
                    self.add_doc(o.doc, b.title, b.path, t("Wiederhergestellt", "Recovered"));
                    if let Some(d) = self.dm() {
                        // Gilt als ungesichert, bis der Nutzer selbst speichert.
                        d.saved = Some(u64::MAX);
                        d.autosaved = u64::MAX;
                    }
                }
                Err(_) => failed += 1,
            }
        }
        if failed > 0 {
            // Unlesbares bleibt liegen, statt es stillschweigend zu löschen.
            self.error(t("Nicht alle Sicherungen ließen sich lesen. Die Dateien bleiben erhalten.", "Some backups could not be read. The files are kept."));
            return;
        }
        self.last_autosave = f64::NEG_INFINITY;
        self.autosave_tick();
        self.old_backups = dirs;
    }
    /// Räumt Sicherungen früherer Läufe weg, sobald alles Wiederhergestellte neu gesichert ist.
    pub fn clear_backups(&mut self) {
        if self.docs.iter().all(|d| d.autosaved != u64::MAX) && self.cad.docs.iter().all(|d| d.autosaved != u64::MAX) {
            for d in std::mem::take(&mut self.old_backups) {
                let _ = std::fs::remove_dir_all(d);
            }
        }
    }
    pub fn autosave_tick(&mut self) {
        self.update_tick();
        let now = self.ctx.time();
        let every = self.set.autosave_minutes as f64 * 60.0;
        if every <= 0.0 || now - self.last_autosave < every {
            return;
        }
        self.last_autosave = now;
        self.ctx.request_repaint_after_secs(every as f32 + 1.0);
        let due: Vec<_> = self.docs.iter().filter(|d| d.dirty() && d.autosaved != d.hist.current().id).map(|d| (d.uid, d.hist.current().id, d.hist.current().doc.clone(), d.title.clone(), d.path.clone())).collect();
        if due.is_empty() && !self.cad.docs.iter().any(crate::cad::CadDoc::dirty) {
            return;
        }
        if self.session.open().is_none() {
            return;
        }
        self.cad_autosave();
        for (uid, id, doc, title, path) in due {
            let Some([file, info]) = self.session.files(uid) else { continue };
            self.spawn(t("Sichere", "Backing up"), move || {
                let b = Backup { title, path, file: PathBuf::new() };
                let r = project::encode(&doc).and_then(|d| write_atomic(&file, &d)).and_then(|()| write_atomic(&info, &serde_json::to_vec(&b).unwrap_or_default()));
                Box::new(move |a: &mut App| {
                    match (r, a.by_uid(uid)) {
                        (Ok(()), Some(d)) => d.autosaved = id,
                        // Inzwischen geschlossen: Sicherung wieder entfernen.
                        (Ok(()), None) => a.session.forget(uid),
                        (Err(e), _) => a.error(format!("{} {}", t("Die automatische Sicherung ist fehlgeschlagen.", "The automatic backup failed."), msg(e.message(de())))),
                    }
                    a.clear_backups();
                })
            });
        }
    }
}

fn same(a: &PixelBuf, b: &ColorImage) -> bool {
    // Halbtransparente Farben runden beim Weg über das System, daher mit Spielraum.
    a.data.chunks_exact(4).zip(b.pixels()).step_by(97).all(|(p, q)| {
        let q = q.to_srgba_unmultiplied();
        p[3].abs_diff(q[3]) < 3 && (p[3] < 40 || (0..3).all(|c| p[c].abs_diff(q[c]) < 8))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(stem("Foto.2024.jpg"), "Foto.2024");
        assert_eq!(stem("Version 1.5"), "Version 1.5");
        assert_eq!(with_ext("a/b.c".into(), "png"), PathBuf::from("a/b.c.png"));
        assert_eq!(with_ext("a/b.PNG".into(), "png"), PathBuf::from("a/b.PNG"));
    }
}
