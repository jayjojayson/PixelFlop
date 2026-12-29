//! Ordnung im Bestand: doppelte Fotos finden und aufräumen, neue von Kamera oder Speicherkarte übernehmen.
//!
//! Gelöscht wird nie: Doppel wandern nach Rückfrage in den Papierkorb, auf der Karte bleibt alles, wie es ist.

use super::ask::PicsAsk;
use super::{Job, Place, Run, SMALL, glance, key, pictures};
use crate::app::App;
use crate::bridge::Stop;
use crate::dialogs::{Dialog, End, bytes, field, footer};
use crate::files::file_name;
use crate::icons::{self, Icon};
use crate::lang::t;
use crate::more::Ask;
use crate::plus::folder;
use crate::settings::dirs;
use crate::theme::{semibold, tk};
use crate::widgets::*;
use eframe::egui::*;
use pixelflop_core::intake::{self, Copier, Done, Folders, Found, Rule};
use pixelflop_core::shelf::{self, Photo};
use pixelflop_core::twins::{self, Item, Near, Twin};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Ergebnis der Suche nach Doppeln.
pub struct Twins {
    pub items: Arc<Vec<Item>>,
    pub near: Near,
    pub list: Vec<Twin>,
    /// Plätze der Fotos, die in den Papierkorb sollen
    pub out: HashSet<usize>,
}
impl Twins {
    fn group(&self, i: usize) -> Option<&Twin> {
        self.list.iter().find(|t| t.items.contains(&i))
    }
    /// Merkt ein Foto vor oder nimmt es zurück. Das letzte einer Gruppe bleibt immer.
    pub fn flip(&mut self, i: usize) -> bool {
        if self.out.remove(&i) {
            return true;
        }
        let rest = self.group(i).is_some_and(|g| g.items.iter().any(|j| *j != i && !self.out.contains(j)));
        if rest {
            self.out.insert(i);
        }
        rest
    }
    /// Merkt vor, was neben dem besten Foto seiner Gruppe sicher überflüssig ist. Serien und ähnliche Aufnahmen bleiben.
    pub fn suggest(&mut self) {
        self.out.clear();
        for g in &self.list {
            let best = &self.items[g.items[0]];
            self.out.extend(g.items[1..].iter().copied().filter(|i| self.items[*i].spare(best)));
        }
    }
    pub fn size(&self) -> u64 {
        self.out.iter().map(|i| self.items[*i].size).sum()
    }
}
/// Sucht Doppel in Ordnern samt Unterordnern. `tick` zählt mit.
pub fn search(folders: &[PathBuf], stop: &Stop, total: &AtomicUsize, tick: &AtomicUsize) -> Vec<Item> {
    let mut seen = HashSet::new();
    let list: Vec<PathBuf> = folders.iter().flat_map(|d| pictures(d, true)).filter(|p| seen.insert(p.clone())).collect();
    total.store(list.len(), Ordering::Relaxed);
    let cache = dirs().map(|d| d.data.join("thumbs")).filter(|c| c.is_dir());
    let mut v: Vec<Item> = list
        .into_par_iter()
        .filter(|_| !stop.on())
        .map(|p| {
            let mut q = Photo::new(p);
            let small = glance(&q.path, q.changed, cache.as_deref()).map(|(f, b)| {
                q.facts = Some(f);
                b
            });
            tick.fetch_add(1, Ordering::Relaxed);
            Item::new(&q, small.as_ref())
        })
        .collect();
    twins::same(&mut v, || stop.on());
    v
}
/// Ordner, die nicht schon in einem anderen der Liste stecken.
fn roots(mut v: Vec<PathBuf>) -> Vec<PathBuf> {
    v.retain(|d| d.is_dir());
    v.sort();
    v.dedup();
    let all = v.clone();
    v.retain(|d| !all.iter().any(|a| a != d && d.starts_with(a)));
    v
}
/// Steht die Datei noch so da wie bei der Suche?
fn still(i: &Item) -> bool {
    let p = Photo::new(i.path.clone());
    p.size == i.size && p.changed == i.changed && i.path.is_file()
}
/// Legt eine Datei in den Papierkorb; `bin` ersetzt ihn in Tests.
fn trash(p: &Path, bin: Option<&Path>) -> Result<(), String> {
    match bin {
        Some(b) => std::fs::create_dir_all(b).and_then(|()| std::fs::rename(p, b.join(p.file_name().unwrap_or_default()))).map_err(|e| e.to_string()),
        None => pixelflop_sys::bin::trash(p),
    }
}

/// Fenster zum Übernehmen von einer Karte.
pub struct TakeAsk {
    cards: Vec<(String, PathBuf)>,
    pub from: Option<PathBuf>,
    pub rule: Rule,
    got: Arc<Mutex<Option<Vec<Found>>>>,
    pub list: Arc<Vec<Found>>,
    reading: bool,
    stop: Stop,
    /// Vorschau und die Wahl, für die sie gilt
    seen: Option<(Rule, Vec<(PathBuf, usize)>, usize, u64)>,
}
impl Drop for TakeAsk {
    fn drop(&mut self) {
        self.stop.set();
    }
}
impl TakeAsk {
    fn new(rule: Rule, cards: Vec<(String, PathBuf)>) -> Self {
        Self { cards, from: None, rule, got: Arc::default(), list: Arc::default(), reading: false, stop: Stop::default(), seen: None }
    }
    /// Liest die Quelle im Hintergrund.
    pub fn read(&mut self, from: PathBuf, ctx: &Context) {
        self.stop.set();
        (self.stop, self.got, self.list, self.seen) = (Stop::default(), Arc::default(), Arc::default(), None);
        (self.from, self.reading) = (Some(from.clone()), true);
        let (got, stop, ctx) = (self.got.clone(), self.stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let v = std::panic::catch_unwind(|| intake::scan(&from, |t| t + pixelflop_sys::clock::offset(t), || stop.on())).unwrap_or_default();
            if let Ok(mut g) = got.lock() {
                *g = Some(v);
            }
            ctx.request_repaint();
        });
    }
    fn poll(&mut self) {
        if let Some(v) = self.got.lock().ok().and_then(|mut g| g.take()) {
            (self.list, self.reading, self.seen) = (Arc::new(v), false, None);
        }
        if self.seen.as_ref().is_none_or(|s| s.0 != self.rule) {
            let plan = intake::plan(&self.list, &self.rule);
            let mut c = self.rule.to.as_ref().map(|d| Copier::new(d));
            let have = c.as_mut().map_or(0, |c| plan.iter().filter(|(i, p)| c.likely(self.list[*i].photo.size, p)).count());
            let size = plan.iter().map(|(i, _)| self.list[*i].photo.size).sum();
            self.seen = Some((self.rule.clone(), intake::outline(&plan), have, size));
        }
    }
    pub fn waiting(&self) -> bool {
        self.reading
    }
}

impl App {
    /// Sucht in allen Ordnern der linken Spalte nach Doppeln.
    pub fn find_twins(&mut self) {
        let mut v = self.set.photo.folders.clone();
        if let Place::Folder(d) = &self.pics.place {
            v.push(d.clone());
        }
        let v = roots(v);
        if v.is_empty() {
            return self.toast(t("Öffne zuerst einen Ordner mit Fotos.", "Open a folder with photos first."));
        }
        let (done, total, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Stop::default());
        let name = t("Suche doppelte Fotos", "Finding duplicates");
        self.pics.run = Some(Run { name, done: done.clone(), total: total.clone(), stop: stop.clone() });
        let near = self.pics.twins.take().map(|t| t.near).unwrap_or_default();
        self.spawn(name, move || {
            let items = search(&v, &stop, &total, &done);
            let list = twins::find(&items, near);
            Box::new(move |a: &mut App| {
                a.pics.run = None;
                if !stop.on() {
                    a.pics.twins = Some(Twins { items: Arc::new(items), near, list, out: HashSet::new() });
                }
            })
        });
    }
    /// Ordnet das schon Gelesene mit anderer Genauigkeit neu.
    pub fn twins_near(&mut self, near: Near) {
        let Some(t) = &mut self.pics.twins else { return };
        t.near = near;
        t.out.clear();
        let items = t.items.clone();
        self.spawn(crate::lang::t("Vergleiche Fotos", "Comparing photos"), move || {
            let list = twins::find(&items, near);
            Box::new(move |a: &mut App| {
                if let Some(t) = a.pics.twins.as_mut().filter(|t| t.near == near && Arc::ptr_eq(&t.items, &items)) {
                    t.list = list;
                }
            })
        });
    }
    fn ask_trash(&mut self) {
        let Some(t) = self.pics.twins.as_ref().filter(|t| !t.out.is_empty()) else { return };
        let list = t.list.iter().flat_map(|g| &g.items).filter(|i| t.out.contains(i)).map(|i| t.items[*i].path.clone()).collect();
        let size = t.size();
        self.dialog = Some(Dialog::Ask(Ask::Pics(PicsAsk::Trash { list, size })));
    }
    /// Legt die vorgemerkten Doppel in den Papierkorb, samt ihren Begleitdateien.
    pub fn trash_twins(&mut self) {
        let Some(t) = &self.pics.twins else { return };
        let (items, out, bin) = (t.items.clone(), t.out.clone(), self.pics.bin.clone());
        let groups: Vec<Vec<usize>> = t.list.iter().filter(|g| g.items.iter().any(|i| out.contains(i))).map(|g| g.items.clone()).collect();
        let (done, stop) = (Arc::new(AtomicUsize::new(0)), Stop::default());
        let name = crate::lang::t("In den Papierkorb", "Moving to trash");
        self.pics.run = Some(Run { name, done: done.clone(), total: Arc::new(out.len().into()), stop: stop.clone() });
        self.spawn(name, move || {
            // Wer geht und welches Foto an seine Stelle tritt.
            let (mut gone, mut bad): (Vec<(usize, PathBuf)>, Vec<String>) = Default::default();
            for g in groups {
                let kept = g.iter().find(|i| !out.contains(i) && still(&items[**i]));
                for i in g.iter().copied().filter(|i| out.contains(i)) {
                    if stop.on() {
                        break;
                    }
                    let p = &items[i].path;
                    let r = match kept {
                        // Seit der Suche hat sich etwas geändert, dann lieber die Finger davon lassen.
                        Some(k) if still(&items[i]) && items[*k].path.is_file() => {
                            let more = shelf::belongings(p);
                            trash(p, bin.as_deref()).map(|()| {
                                more.iter().for_each(|m| _ = trash(m, bin.as_deref()));
                                gone.push((i, items[*k].path.clone()));
                            })
                        }
                        _ => Err(crate::lang::t("Die Gruppe hat sich seit der Suche geändert", "The group has changed since the search").into()),
                    };
                    if let Err(e) = r {
                        bad.push(format!("{}: {e}", file_name(p)));
                    }
                    done.fetch_add(1, Ordering::Relaxed);
                }
            }
            Box::new(move |a: &mut App| {
                a.pics.run = None;
                a.twins_gone(&items, &gone);
                if !bad.is_empty() {
                    let n = bad.len();
                    bad.truncate(4);
                    a.error(format!("{} {n}\n{}", crate::lang::t("Nicht verschoben:", "Not moved:"), bad.join("\n")));
                }
                if !gone.is_empty() {
                    a.toast(format!("{} {}", crate::lang::t("In den Papierkorb gelegt:", "Moved to trash:"), gone.len()));
                }
            })
        });
    }
    fn twins_gone(&mut self, items: &[Item], gone: &[(usize, PathBuf)]) {
        let ids: HashSet<usize> = gone.iter().map(|g| g.0).collect();
        if let Some(t) = &mut self.pics.twins {
            t.out.clear();
            t.list.iter_mut().for_each(|g| g.items.retain(|i| !ids.contains(i)));
            t.list.retain(|g| g.items.len() > 1);
        }
        // In Sammlungen tritt das behaltene Foto an die Stelle des Doppels.
        let to: HashMap<&PathBuf, &PathBuf> = gone.iter().map(|(i, k)| (&items[*i].path, k)).collect();
        for c in &mut self.pics.cols {
            let mut seen = HashSet::new();
            c.files = c.files.iter().map(|f| to.get(f).map_or_else(|| f.clone(), |k| (*k).clone())).filter(|f| seen.insert(f.clone())).collect();
        }
        self.pics.save_cols();
        self.photo_reload();
    }

    pub(super) fn twins_view(&mut self, ui: &mut Ui, want: &mut Vec<Job>) {
        let k = tk();
        let Some(mut t) = self.pics.twins.take() else { return };
        let (mut near, mut ask, mut close, mut show) = (t.near, false, false, None);
        let area = ui.available_rect_before_wrap();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area.shrink2(vec2(14.0, 10.0))).layout(Layout::top_down(Align::Min)));
        let ui = &mut ui;
        ui.horizontal(|ui| {
            let n: usize = t.list.iter().map(|g| g.items.len()).sum();
            ui.label(RichText::new(crate::lang::t("Doppelte Fotos", "Duplicate Photos")).font(semibold(16.0)));
            ui.label(RichText::new(format!("{}: {}  ·  {}: {n}", crate::lang::t("Gruppen", "Groups"), t.list.len(), crate::lang::t("Dateien", "Files"))).color(k.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| close = ui.button(crate::lang::t("Fertig", "Done")).clicked());
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            choice(ui, "twins-near", &mut near, &[(Near::Same, crate::lang::t("Genau gleiche Dateien", "Identical files")), (Near::Alike, crate::lang::t("Gleiches Bild", "Same image")), (Near::Similar, crate::lang::t("Auch ähnliche Aufnahmen", "Similar shots as well"))], 176.0);
            let tip = crate::lang::t("Merkt Kopien und kleinere Fassungen vor, das erste Foto jeder Gruppe bleibt. Aufnahmen aus Serien musst du selbst wählen.", "Marks copies and smaller versions; the first photo of each group stays. Shots from bursts are yours to choose.");
            if ui.add_enabled(!t.list.is_empty(), Button::new(crate::lang::t("Überzählige vormerken", "Mark Extras"))).on_hover_text(tip).clicked() {
                t.suggest();
            }
            if ui.add_enabled(!t.out.is_empty(), Button::new(crate::lang::t("Nichts vormerken", "Unmark All"))).clicked() {
                t.out.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!t.out.is_empty(), |ui| ask = primary(ui, crate::lang::t("In den Papierkorb …", "Move to Trash…")).clicked());
                if !t.out.is_empty() {
                    ui.label(RichText::new(format!("{}: {}  ·  {}", crate::lang::t("Vorgemerkt", "Marked"), t.out.len(), bytes(t.size() as usize))).color(k.muted));
                }
            });
        });
        ui.add_space(4.0);
        hint(ui, crate::lang::t("Ein Klick auf ein Foto merkt es für den Papierkorb vor. Von jeder Gruppe bleibt immer mindestens eines.", "Click a photo to mark it for the trash. At least one photo of each group always stays."));
        ui.add_space(6.0);
        if t.list.is_empty() {
            let r = ui.available_rect_before_wrap();
            icons::paint(ui.painter(), Rect::from_center_size(r.center() - vec2(0.0, 24.0), Vec2::splat(44.0)), Icon::Check, k.ok);
            ui.painter().text(r.center() + vec2(0.0, 18.0), Align2::CENTER_CENTER, crate::lang::t("Keine doppelten Fotos gefunden", "No duplicate photos found"), semibold(15.0), k.text);
        }
        const CARD: Vec2 = vec2(196.0, 188.0);
        const HEAD: f32 = 30.0;
        let gap = 10.0;
        let wide = ui.available_width() - 14.0;
        let cols = ((wide + gap) / (CARD.x + gap)).floor().max(1.0) as usize;
        let high = |g: &Twin| HEAD + g.items.len().div_ceil(cols) as f32 * (CARD.y + gap) + 6.0;
        let total: f32 = t.list.iter().map(high).sum();
        let mut flip = None;
        ScrollArea::vertical().id_salt("twins").auto_shrink(false).show_viewport(ui, |ui, view| {
            let (all, _) = ui.allocate_exact_size(vec2(wide, total), Sense::hover());
            let mut y = 0.0;
            for g in &t.list {
                let h = high(g);
                let top = y;
                y += h;
                if y < view.min.y - 200.0 || top > view.max.y + 200.0 {
                    continue;
                }
                let at = all.min + vec2(0.0, top);
                let p = ui.painter().clone();
                let name = if g.exact { crate::lang::t("Genau gleich", "Identical") } else if t.near == Near::Similar { crate::lang::t("Ähnlich", "Similar") } else { crate::lang::t("Gleiches Bild", "Same image") };
                let r = p.text(at + vec2(0.0, 12.0), Align2::LEFT_CENTER, name, semibold(12.5), if g.exact { k.accent2 } else { k.text });
                let r = p.text(r.right_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, format!("{} {}", g.items.len(), crate::lang::t("Dateien", "files")), FontId::proportional(11.5), k.muted);
                p.hline(r.max.x + 12.0..=all.max.x, at.y + 12.5, Stroke::new(1.0, k.border2));
                for (n, i) in g.items.iter().copied().enumerate() {
                    let c = Rect::from_min_size(at + vec2((n % cols) as f32 * (CARD.x + gap), HEAD + (n / cols) as f32 * (CARD.y + gap)), CARD);
                    let q = &t.items[i];
                    let out = t.out.contains(&i);
                    let s = ui.interact(c, ui.scope_id().with(("twin", i)), Sense::click());
                    let file = file_name(&q.path);
                    s.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, out, &file));
                    p.rect(c, k.rad(0.8), if s.hovered() { k.panel3 } else { k.panel2 }, Stroke::new(if out { 1.6 } else { 1.0 }, if out { k.danger } else { k.border2 }), StrokeKind::Inside);
                    let pic = Rect::from_min_size(c.min + vec2(6.0, 6.0), vec2(CARD.x - 12.0, 122.0));
                    if let Some(tex) = self.pics.loose_tex(&q.path, q.changed, want) {
                        let z = tex.1 * (pic.width() / tex.1.x).min(pic.height() / tex.1.y);
                        p.image(tex.0, Rect::from_center_size(pic.center(), z), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(if out { 0.35 } else { 1.0 }));
                    } else {
                        icons::paint(&p, Rect::from_center_size(pic.center(), Vec2::splat(24.0)), Icon::Image, k.muted);
                    }
                    if out {
                        icons::paint(&p, Rect::from_center_size(pic.center(), Vec2::splat(30.0)), Icon::Trash, k.danger);
                    } else if q.marked {
                        icons::paint(&p, Rect::from_center_size(pic.right_top() + vec2(-9.0, 9.0), Vec2::splat(14.0)), Icon::Star, Color32::from_rgb(245, 178, 40));
                    }
                    let line = |y: f32, s: String, font: FontId, c: Color32| {
                        let g = p.layout_job(text::LayoutJob { wrap: text::TextWrapping::truncate_at_width(CARD.x - 16.0), ..text::LayoutJob::simple_singleline(s, font, c) });
                        p.galley(pos2(pic.min.x + 2.0, y), g, c);
                    };
                    line(c.min.y + 132.0, file, semibold(12.0), if out { k.muted } else { k.text });
                    line(c.min.y + 149.0, q.path.parent().map(file_name).unwrap_or_default(), FontId::proportional(11.0), k.muted);
                    let [yy, m, d, ..] = shelf::date(q.when);
                    let px = if q.w > 0 { format!("{} × {}  ·  ", q.w, q.h) } else { String::new() };
                    line(c.min.y + 165.0, format!("{px}{}  ·  {d:02}.{m:02}.{yy}", bytes(q.size as usize)), FontId::proportional(11.0), k.muted);
                    if s.clicked() {
                        flip = Some(i);
                    }
                    s.context_menu(|ui| {
                        if ui.button(crate::lang::t("In „Fotos“ zeigen", "Show in Photos")).clicked() {
                            show = Some(q.path.clone());
                            ui.close();
                        }
                    });
                    s.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(q.path.display().to_string());
                }
            }
        });
        if let Some(i) = flip
            && !t.flip(i)
        {
            self.toast(crate::lang::t("Mindestens ein Foto jeder Gruppe bleibt.", "At least one photo of each group stays."));
        }
        let again = near != t.near;
        if !close {
            self.pics.twins = Some(t);
        }
        if again {
            self.twins_near(near);
        }
        if ask {
            self.ask_trash();
        }
        if let Some(p) = show {
            self.pics.twins = None;
            self.pics.filter = Default::default();
            if let Some(d) = p.parent() {
                self.photo_folder(d.into());
            }
            self.pics.go = Some(p);
            self.photo_reload();
        }
    }
    pub(super) fn trash_ui(&mut self, ui: &mut Ui, list: &[PathBuf], size: u64) -> End {
        ui.label(RichText::new(format!("{} {}  ·  {}", t("In den Papierkorb legen:", "Move to trash:"), list.len(), bytes(size as usize))).font(semibold(13.5)));
        ui.add_space(6.0);
        ScrollArea::vertical().max_height(190.0).auto_shrink([false, true]).show_rows(ui, 17.0, list.len(), |ui, r| {
            for p in &list[r] {
                ui.add(Label::new(RichText::new(format!("{}  ·  {}", file_name(p), p.parent().map(file_name).unwrap_or_default())).size(11.5).color(tk().muted)).truncate()).on_hover_text(p.display().to_string());
            }
        });
        ui.add_space(4.0);
        hint(ui, t("Von jeder Gruppe bleibt mindestens ein Foto. Aus dem Papierkorb lassen sich die Dateien jederzeit zurückholen.", "At least one photo of each group stays. You can restore the files from the trash at any time."));
        footer(ui, t("In den Papierkorb", "Move to Trash"), !list.is_empty())
    }

    // ---- Übernehmen ----

    pub fn ask_take(&mut self) {
        let mut a = TakeAsk::new(self.set.photo.take.clone(), self.pics.cards.clone().unwrap_or_else(intake::cards));
        if a.rule.to.is_none() {
            a.rule.to = directories::UserDirs::new().and_then(|u| u.picture_dir().map(Path::to_path_buf)).filter(|d| d.is_dir());
        }
        if let Some((_, d)) = a.cards.first().cloned() {
            a.read(d, &self.ctx.clone());
        }
        self.dialog = Some(Dialog::Ask(Ask::Pics(PicsAsk::Take(Box::new(a)))));
    }
    pub(super) fn take_ui(&mut self, ui: &mut Ui, a: &mut TakeAsk) -> End {
        let k = tk();
        a.poll();
        field(ui, t("Von", "From"), |ui| {
            let (mut go, mut pick) = (None, false);
            let name = a.from.as_ref().map_or_else(|| t("Karte oder Ordner wählen …", "Choose Card or Folder…").into(), |d| a.cards.iter().find(|c| c.1 == *d).map_or_else(|| file_name(d), |c| c.0.clone()));
            ComboBox::from_id_salt("take-from").width(230.0).selected_text(name).show_ui(ui, |ui| {
                for (n, d) in &a.cards {
                    if ui.selectable_label(a.from.as_ref() == Some(d), n).on_hover_text(d.display().to_string()).clicked() {
                        go = Some(d.clone());
                    }
                }
                pick = ui.selectable_label(false, t("Anderer Ordner …", "Other Folder…")).clicked();
            });
            if icon_button(ui, Icon::Update, 24.0, false, t("Nach Karten suchen", "Look for Cards")).clicked() {
                a.cards = intake::cards();
                go = a.cards.first().map(|c| c.1.clone()).or(a.from.clone());
            }
            if pick {
                go = rfd::FileDialog::new().set_title(t("Karte oder Ordner mit neuen Fotos", "Card or Folder with New Photos")).pick_folder();
            }
            if let Some(d) = go {
                a.read(d, ui.ctx());
            }
        });
        let (n, films) = (a.list.len(), a.list.iter().filter(|f| f.video).count());
        ui.horizontal(|ui| {
            ui.add_space(118.0);
            if a.reading {
                ui.add(Spinner::new().size(13.0).color(k.accent2));
                ui.label(RichText::new(t("Lese die Aufnahmen …", "Reading the shots…")).size(11.5).color(k.muted));
            } else if a.from.is_none() {
                hint(ui, t("Keine Karte gefunden. Manche Kameras zeigen sich nicht als Laufwerk, dann hilft ein Kartenleser.", "No card found. Some cameras do not appear as a drive; use a card reader then."));
            } else {
                let have = a.seen.as_ref().map_or(0, |s| s.2);
                let mut s = format!("{}: {}", t("Fotos", "Photos"), n - films);
                if films > 0 {
                    s += &format!("  ·  {}: {films}", t("Videos", "Videos"));
                }
                s += &format!("  ·  {}", bytes(a.seen.as_ref().map_or(0, |s| s.3) as usize));
                if have > 0 {
                    s += &format!("  ·  {}: {have}", t("wohl schon da", "probably there already"));
                }
                hint(ui, &s);
            }
        });
        ui.add_space(4.0);
        let r = &mut a.rule;
        folder(ui, t("Nach", "To"), t("Ordner für die Fotos", "Folder for the Photos"), &mut r.to);
        let day = a.list.first().map_or_else(|| { let n = crate::update::now() as i64; n + pixelflop_sys::clock::offset(n) }, |f| f.when);
        let names = Folders::ALL.map(|f| if f == Folders::Flat { t("Keine Unterordner", "No subfolders").to_string() } else { f.path(day).to_string_lossy().replace('\\', "/") });
        let opts: Vec<(Folders, &str)> = Folders::ALL.into_iter().zip(names.iter().map(String::as_str)).collect();
        field(ui, t("Ordner nach Datum", "Date folders"), |ui| _ = choice(ui, "take-folders", &mut r.folders, &opts, 180.0));
        ui.checkbox(&mut r.videos, t("Auch Videos übernehmen", "Import videos as well"));
        ui.checkbox(&mut r.rename, t("Dabei umbenennen", "Rename while importing"));
        if r.rename {
            super::ask::pattern_ui(ui, &mut r.pattern);
        }
        ui.checkbox(&mut r.twice, t("Zweite Sicherung an einem anderen Ort", "Second backup in another place"));
        if r.twice {
            folder(ui, t("Sicherung nach", "Back up to"), t("Ordner für die zweite Sicherung", "Folder for the Second Backup"), &mut r.backup);
        }
        let mut ok = !a.reading && r.to.is_some() && (!r.twice || r.backup.is_some());
        let mut bad = |ui: &mut Ui, s: &str| {
            ui.label(RichText::new(s).size(11.5).color(k.danger));
            ok = false;
        };
        if a.from.as_ref().is_some_and(|f| a.rule.clash(f)) {
            bad(ui, t("Quelle, Ziel und Sicherung müssen verschiedene Ordner sein, keiner im anderen.", "Source, target and backup must be separate folders, none inside another."));
        } else if let Some(d) = a.rule.places().into_iter().find(|d| !d.is_dir()) {
            bad(ui, &format!("{} {}", t("Diesen Ordner gibt es gerade nicht:", "This folder is currently missing:"), d.display()));
        }
        if let Some((_, out, ..)) = a.seen.as_ref().filter(|s| !s.1.is_empty()) {
            section(ui, t("Vorschau", "Preview"));
            ScrollArea::vertical().max_height(130.0).auto_shrink([false, true]).show_rows(ui, 17.0, out.len(), |ui, r| {
                for (d, n) in &out[r] {
                    let d = if d.as_os_str().is_empty() { a.rule.to.as_deref().map(file_name).unwrap_or_default() } else { d.to_string_lossy().replace('\\', "/") };
                    ui.label(RichText::new(format!("{d}  ·  {n}")).size(11.5));
                }
            });
        }
        ui.add_space(4.0);
        hint(ui, t("Auf der Karte bleibt alles, wie es ist. Vorhandene Dateien werden nie überschrieben, schon übernommene ausgelassen, und jede Kopie wird geprüft.", "Everything on the card stays as it is. Existing files are never overwritten, files imported before are skipped, and every copy is verified."));
        let any = a.seen.as_ref().is_some_and(|s| !s.1.is_empty());
        footer(ui, t("Übernehmen", "Import"), ok && any)
    }
    pub fn take_now(&mut self, a: &TakeAsk) {
        self.set.photo.take = a.rule.clone();
        self.set.save();
        let (list, rule) = (a.list.clone(), a.rule.clone());
        let plan = intake::plan(&list, &rule);
        let (done, stop) = (Arc::new(AtomicUsize::new(0)), Stop::default());
        let name = t("Übernehme Fotos", "Importing photos");
        self.pics.run = Some(Run { name, done: done.clone(), total: Arc::new(plan.len().into()), stop: stop.clone() });
        self.spawn(name, move || {
            let mut to: Vec<Copier> = rule.places().into_iter().map(|d| Copier::new(d)).collect();
            let (mut new, mut had, mut bad): (Vec<PathBuf>, usize, Vec<String>) = Default::default();
            'all: for (i, rel) in &plan {
                if stop.on() {
                    break;
                }
                let from = &list[*i].photo.path;
                for (n, c) in to.iter_mut().enumerate() {
                    match c.copy(from, rel) {
                        Ok(d) => {
                            let fresh = matches!(d, Done::New(_));
                            let (Done::New(at) | Done::Had(at)) = d;
                            // Bewertungen von der Karte kommen nur zu neuen Kopien, sonst gälten sie doppelt.
                            if fresh {
                                for (a, b) in intake::sides(from, &at) {
                                    if !b.exists() && std::fs::copy(&a, &b).is_err() {
                                        bad.push(file_name(&a));
                                    }
                                }
                            }
                            match (n, fresh) {
                                (0, true) => new.push(at),
                                (0, false) => had += 1,
                                _ => {}
                            }
                        }
                        Err(e) => {
                            bad.push(format!("{}: {e}", file_name(from)));
                            // Volles oder verschwundenes Laufwerk: Der Rest ginge genauso schief.
                            if matches!(e.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::NotFound) {
                                break 'all;
                            }
                        }
                    }
                }
                done.fetch_add(1, Ordering::Relaxed);
            }
            let (whole, home) = (done.load(Ordering::Relaxed) == plan.len(), rule.to.clone());
            Box::new(move |a: &mut App| {
                a.pics.run = None;
                if !bad.is_empty() || !whole {
                    let n = bad.len();
                    bad.truncate(4);
                    let head = if whole { t("Nicht kopiert:", "Not copied:") } else { t("Es wurde nicht alles übernommen, die Karte bitte noch nicht leeren. Fehler:", "Not everything was imported, please do not erase the card yet. Errors:") };
                    a.error(format!("{head} {n}\n{}", bad.join("\n")));
                }
                let mut s = format!("{} {}", t("Übernommen und geprüft:", "Imported and verified:"), new.len());
                if had > 0 {
                    s += &format!("  ·  {} {had}", t("Schon da:", "There already:"));
                }
                a.toast(s);
                if let Some(d) = home.filter(|_| !new.is_empty()) {
                    // Zeigt gleich, was gekommen ist: den Tag, wenn es nur einer war, sonst das Ganze.
                    let mut days: Vec<&Path> = new.iter().filter_map(|p| p.parent()).collect();
                    days.dedup();
                    let one = if let [d] = days[..] { Some(d.to_path_buf()) } else { None };
                    a.set.photo.deep |= one.is_none();
                    if !a.set.photo.folders.iter().any(|f| d.starts_with(f)) {
                        a.set.photo.folders.push(d.clone());
                    }
                    a.pics.go = new.iter().find(|p| !intake::VIDEO.contains(&pixelflop_core::io::extension(p).as_str())).cloned();
                    a.photo_folder(one.unwrap_or(d));
                }
            })
        });
    }
}

impl super::Photos {
    /// Kleines Bild einer Datei, die nicht im gezeigten Ordner liegen muss.
    fn loose_tex(&mut self, p: &Path, changed: u64, want: &mut Vec<Job>) -> Option<(TextureId, Vec2)> {
        let k = key(p, changed, None, SMALL);
        if let Some(e) = self.loose.get_mut(p) {
            e.1 = self.frame;
            return e.0.as_ref().map(|t| (t.id(), t.resolution_vec2()));
        }
        want.push(Job { path: p.into(), changed, dev: None, side: SMALL, key: k, tint: None, frame: self.frame, live: false });
        None
    }
}
