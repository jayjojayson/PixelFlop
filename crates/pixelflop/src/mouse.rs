//! Freie Mausbelegung: welche Taste dreht, verschiebt, zoomt und einen Rahmen aufzieht, was ein Klick auslöst und was das Rad tut.
//! Die Bereiche fragen nur nach der Aufgabe einer Taste. Die Links-Taste ohne Zusatz gehört dem Werkzeug, wo eines arbeitet.

use crate::commands::{Cmd, keys_text};
use crate::lang::t;
use eframe::egui::*;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Btn {
    Left,
    Right,
    Middle,
    Side1,
    Side2,
}
impl Btn {
    pub const ALL: [Btn; 5] = [Btn::Left, Btn::Right, Btn::Middle, Btn::Side1, Btn::Side2];
    pub fn egui(self) -> PointerButton {
        [PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle, PointerButton::Extra1, PointerButton::Extra2][self as usize]
    }
    pub fn name(self) -> &'static str {
        match self {
            Btn::Left => t("Links", "Left"),
            Btn::Right => t("Rechts", "Right"),
            Btn::Middle => t("Mitte", "Middle"),
            Btn::Side1 => t("Seitentaste 1", "Side Button 1"),
            Btn::Side2 => t("Seitentaste 2", "Side Button 2"),
        }
    }
}

/// Zusatztasten als Bits. Der Wert ist zugleich der Vorrang, wenn mehrere Belegungen passen.
pub type Mods = u8;
pub const SHIFT: Mods = 1;
pub const CMD: Mods = 2;
/// Nur auf dem Mac eine eigene Taste.
pub const CTRL: Mods = 4;
pub const ALT: Mods = 8;
pub const SPACE: Mods = 16;
/// Mit diesen Tasten zieht auch dort die Ansicht mit, wo links sonst dem Werkzeug gehört.
const OWN: Mods = SPACE | ALT | CTRL;

pub fn mods(i: &InputState) -> Mods {
    let m = i.modifiers;
    [(m.shift, SHIFT), (m.command, CMD), (m.ctrl && !m.command, CTRL), (m.alt, ALT), (i.key_down(Key::Space), SPACE)].iter().filter(|x| x.0).map(|x| x.1).sum()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Grip {
    pub btn: Btn,
    pub mods: Mods,
}
impl Grip {
    pub const fn new(btn: Btn, mods: Mods) -> Self {
        Self { btn, mods }
    }
    pub fn name(self) -> String {
        let m = Modifiers { alt: self.mods & ALT > 0, shift: self.mods & SHIFT > 0, command: self.mods & CMD > 0, ctrl: self.mods & CTRL > 0, mac_cmd: false };
        let keys = keys_text(m, Key::A);
        let keys = keys.trim_end_matches('A').trim_end_matches('+');
        [if self.mods & SPACE > 0 { t("Leertaste", "Space") } else { "" }, keys, self.btn.name()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" + ")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Place {
    Model,
    Image,
    Photos,
    Sheet,
}
impl Place {
    pub const ALL: [Place; 4] = [Place::Image, Place::Photos, Place::Model, Place::Sheet];
    pub fn name(self) -> &'static str {
        match self {
            Place::Model => t("3D-Modell und Rendern", "3D Model and Rendering"),
            Place::Image => t("Bild", "Image"),
            Place::Photos => t("Fotos", "Photos"),
            Place::Sheet => t("Zeichnungsblatt", "Drawing Sheet"),
        }
    }
    pub fn jobs(self) -> &'static [Job] {
        match self {
            Place::Model => &[Job::Turn, Job::Pan, Job::Zoom, Job::Box],
            Place::Image => &[Job::Pan, Job::Zoom, Job::Turn],
            _ => &[Job::Pan, Job::Zoom],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Job {
    Turn,
    Pan,
    Zoom,
    Box,
}
impl Job {
    pub fn name(self) -> &'static str {
        match self {
            Job::Turn => t("Drehen", "Rotate"),
            Job::Pan => t("Verschieben", "Pan"),
            Job::Zoom => t("Zoomen", "Zoom"),
            Job::Box => t("Auswahlrahmen", "Selection Box"),
        }
    }
}

/// Was das Rad und zwei Finger auf dem Trackpad tun.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Wheel {
    Zoom,
    /// Verschieben, mit Alt zoomen.
    Pan,
}

/// Aufgabe eines Klicks, der nichts zieht.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub enum Tap {
    #[default]
    None,
    Fit,
    Full,
    Search,
    Undo,
    Redo,
    Panels,
}
impl Tap {
    pub const ALL: [Tap; 7] = [Tap::None, Tap::Fit, Tap::Full, Tap::Search, Tap::Undo, Tap::Redo, Tap::Panels];
    pub fn name(self) -> &'static str {
        match self {
            Tap::None => t("Nichts", "Nothing"),
            Tap::Fit => t("Alles zeigen", "Show All"),
            Tap::Full => t("100 % oder Grundansicht", "100% or Home View"),
            Tap::Search => t("Befehle suchen", "Search Commands"),
            Tap::Undo => t("Rückgängig", "Undo"),
            Tap::Redo => t("Wiederherstellen", "Redo"),
            Tap::Panels => t("Paneele ein- und ausblenden", "Show or Hide Panels"),
        }
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Mouse {
    pub binds: Vec<(Place, Job, Grip)>,
    /// Rad nach Bereich, in der Reihenfolge von `Place`.
    pub wheel: [Wheel; 4],
    /// Zoomrichtung des Rads umkehren.
    pub flip: bool,
    /// Tempo von Zoom und Drehung in Prozent.
    pub zoom: u16,
    pub turn: u16,
    /// Klick mit rechts, Mitte und den Seitentasten.
    pub taps: [Tap; 4],
}
impl Default for Mouse {
    fn default() -> Self {
        Self::preset(0)
    }
}

impl Mouse {
    pub const PRESETS: usize = 5;
    pub fn preset_name(i: usize) -> &'static str {
        match i {
            0 => t("Standard: links dreht", "Default: left rotates"),
            1 => t("Mittlere Taste dreht", "Middle button rotates"),
            2 => t("Mittlere Taste verschiebt", "Middle button pans"),
            3 => t("Rechte Taste dreht", "Right button rotates"),
            4 => t("Trackpad: zwei Finger verschieben", "Trackpad: two fingers pan"),
            _ => t("Eigene Belegung", "Custom"),
        }
    }
    pub fn preset(i: usize) -> Self {
        use Btn::*;
        use Job::*;
        let g = Grip::new;
        let model: &[(Job, Grip)] = match i {
            1 => &[(Turn, g(Middle, 0)), (Turn, g(Left, ALT)), (Pan, g(Middle, SHIFT)), (Pan, g(Right, 0)), (Pan, g(Left, SPACE)), (Zoom, g(Middle, CMD)), (Box, g(Left, 0))],
            2 => &[(Turn, g(Middle, SHIFT)), (Turn, g(Left, ALT)), (Pan, g(Middle, 0)), (Pan, g(Left, SPACE)), (Zoom, g(Middle, CMD)), (Box, g(Left, 0))],
            3 => &[(Turn, g(Right, 0)), (Turn, g(Left, ALT)), (Pan, g(Middle, 0)), (Pan, g(Right, SHIFT)), (Pan, g(Left, SPACE)), (Zoom, g(Right, CMD)), (Box, g(Left, 0))],
            _ => &[(Turn, g(Left, 0)), (Turn, g(Left, ALT)), (Pan, g(Right, 0)), (Pan, g(Left, SPACE)), (Pan, g(Left, SHIFT)), (Box, g(Left, CMD))],
        };
        let mut binds: Vec<_> = model.iter().map(|(j, g)| (Place::Model, *j, *g)).collect();
        binds.extend([(Middle, 0), (Left, SPACE)].map(|(b, m)| (Place::Image, Pan, g(b, m))));
        binds.extend([Left, Right, Middle].map(|b| (Place::Photos, Pan, g(b, 0))));
        binds.extend([(Left, 0), (Right, 0), (Middle, 0), (Left, SPACE)].map(|(b, m)| (Place::Sheet, Pan, g(b, m))));
        let z = if i == 4 { Wheel::Pan } else { Wheel::Zoom };
        Self { binds, wheel: [z, Wheel::Pan, z, z], flip: false, zoom: 100, turn: 100, taps: [Tap::None; 4] }
    }
    /// Passende Vorlage, sonst `PRESETS`. Tempo und Klicks zählen nicht dazu.
    pub fn which(&self) -> usize {
        let key = |m: &Mouse| {
            let mut v: Vec<_> = m.binds.iter().map(|b| (b.0 as u8, b.1 as u8, b.2.btn as u8, b.2.mods)).collect();
            v.sort_unstable();
            (v, m.wheel)
        };
        (0..Self::PRESETS).find(|i| key(&Self::preset(*i)) == key(self)).unwrap_or(Self::PRESETS)
    }
    pub fn use_preset(&mut self, i: usize) {
        *self = Self { flip: self.flip, zoom: self.zoom, turn: self.turn, taps: self.taps, ..Self::preset(i) };
    }
    pub fn clean(&mut self) {
        (self.zoom, self.turn) = (self.zoom.clamp(20, 400), self.turn.clamp(20, 400));
        self.binds.retain(|b| b.0.jobs().contains(&b.1) && reserved(b.0, b.2).is_none());
    }
    pub fn grips(&self, p: Place, j: Job) -> impl Iterator<Item = Grip> + '_ {
        self.binds.iter().filter(move |b| b.0 == p && b.1 == j).map(|b| b.2)
    }
    /// Belegt neu. Gehörte die Kombination einer anderen Aufgabe dieses Bereichs, gibt diese sie ab.
    pub fn assign(&mut self, p: Place, j: Job, g: Grip) -> Option<Job> {
        let old = self.binds.iter().find(|b| b.0 == p && b.2 == g).map(|b| b.1);
        self.binds.retain(|b| b.0 != p || b.2 != g);
        self.binds.push((p, j, g));
        old.filter(|o| *o != j)
    }
    /// Aufgabe einer Taste. `tool`: links ohne Zusatz gehört gerade dem Werkzeug. `skip` bleibt außen vor.
    pub fn job(&self, p: Place, btn: Btn, held: Mods, tool: bool, skip: Option<Job>) -> Option<Job> {
        self.binds
            .iter()
            .filter(|b| b.0 == p && b.2.btn == btn && b.2.mods & !held == 0 && Some(b.1) != skip && !(tool && btn == Btn::Left && b.2.mods & OWN == 0))
            .max_by_key(|b| b.2.mods)
            .map(|b| b.1)
    }
}

/// Grund, warum eine Kombination in diesem Bereich nicht frei ist.
pub fn reserved(p: Place, g: Grip) -> Option<&'static str> {
    (p == Place::Image && g.btn == Btn::Left && g.mods & SPACE == 0).then(|| t("Im Bild gehört die linke Taste den Werkzeugen. Frei ist sie dort nur zusammen mit der Leertaste.", "In images the left button belongs to the tools. It is only free there together with Space."))
}

thread_local! {
    static NOW: RefCell<Rc<Mouse>> = RefCell::new(Rc::new(Mouse::default()));
}
/// Belegung, die gerade gilt.
pub fn now() -> Rc<Mouse> {
    NOW.with(|n| n.borrow().clone())
}
pub fn apply(m: &Mouse) {
    NOW.with(|n| {
        if **n.borrow() != *m {
            *n.borrow_mut() = Rc::new(m.clone());
        }
    });
}

/// Aufgabe des laufenden Ziehens.
pub fn drag(ui: &Ui, x: &Response, p: Place, tool: bool, skip: Option<Job>) -> Option<Job> {
    let held = ui.input(mods);
    let m = now();
    Btn::ALL.into_iter().filter(|b| x.dragged_by(b.egui())).find_map(|b| m.job(p, b, held, tool, skip))
}
/// Bewegt die linke Taste mit den gehaltenen Zusatztasten die Ansicht statt des Werkzeugs?
pub fn taken(ctx: &Context, p: Place) -> bool {
    now().job(p, Btn::Left, ctx.input(mods), true, None).is_some()
}
/// Aufgabe des Klicks, der gerade auf `x` ging.
pub fn tapped(x: &Response) -> Tap {
    let m = now();
    (0..4).find(|i| x.clicked_by(Btn::ALL[i + 1].egui())).map_or(Tap::None, |i| m.taps[i])
}
/// Zoomfaktor beim Ziehen: nach rechts und oben wird es größer.
pub fn pull(d: Vec2) -> f32 {
    ((d.x - d.y) * 0.008 * f32::from(now().zoom) / 100.0).exp()
}
/// Drehwinkel je Punkt Mausweg.
pub fn turn() -> f64 {
    0.008 * f64::from(now().turn) / 100.0
}
/// Zoomfaktor und Weg aus Rad, Trackpad und Zoomgeste.
pub fn wheel(ui: &Ui, p: Place) -> (f32, Vec2) {
    let (scroll, pinch, alt) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers.alt));
    let m = now();
    let pan = m.wheel[p as usize] == Wheel::Pan;
    if pan && !alt {
        return if pinch != 1.0 { (pinch, Vec2::ZERO) } else { (1.0, scroll) };
    }
    let k = if p == Place::Image { 1.0 / 160.0 } else { 0.004 };
    let s = f32::from(m.zoom) / 100.0 * if m.flip { -k } else { k };
    (pinch * (scroll.y * s).exp(), Vec2::ZERO)
}

/// Text einer Aufgabe für Hinweise, höchstens `n` Belegungen.
pub fn how(p: Place, j: Job, n: usize) -> String {
    let v: Vec<String> = now().grips(p, j).take(n).map(Grip::name).collect();
    if v.is_empty() { String::new() } else { t("{} ziehen", "drag {}").replace("{}", &v.join(t(" oder ", " or "))) }
}
/// Rad und zwei Finger als Text.
pub fn wheel_text(p: Place) -> &'static str {
    if now().wheel[p as usize] == Wheel::Zoom { t("Mausrad oder zwei Finger", "mouse wheel or two fingers") } else { t("Alt + Mausrad oder Zoomgeste", "Alt + mouse wheel or pinch") }
}
/// Kurze Erklärung der Mausbedienung, eine Zeile je Aufgabe.
pub fn help(p: Place, box_too: bool) -> String {
    let mut out = vec![];
    for j in p.jobs().iter().filter(|j| **j != Job::Box || box_too) {
        let mut s = how(p, *j, 2);
        if *j == Job::Zoom {
            s = if s.is_empty() { wheel_text(p).into() } else { format!("{}, {s}", wheel_text(p)) };
        }
        if !s.is_empty() {
            out.push(format!("{}: {s}", j.name()));
        }
    }
    out.join("\n")
}

impl crate::app::App {
    /// Klicks mit rechts, Mitte und Seitentasten, die nichts gezogen haben.
    pub fn mouse_taps(&mut self, x: &Response) {
        if self.dialog.is_some() {
            return;
        }
        match tapped(x) {
            Tap::None => return,
            Tap::Fit => self.run(Cmd::Fit),
            // Im Einzelfoto erledigt das die Ansicht selbst, sie kennt die Bildgröße.
            Tap::Full if self.pics.on => {}
            Tap::Full if self.m().is_some() => self.cad_run(crate::cad::cmd::CadCmd::Home),
            Tap::Full => self.run(Cmd::Zoom100),
            Tap::Search => self.run(Cmd::Palette),
            Tap::Undo => self.run(Cmd::Undo),
            Tap::Redo => self.run(Cmd::Redo),
            Tap::Panels => self.run(Cmd::HidePanels),
        }
        x.ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_works_as_before() {
        let m = Mouse::default();
        let j = |b, h, tool| m.job(Place::Model, b, h, tool, None);
        assert_eq!((j(Btn::Left, 0, false), j(Btn::Right, 0, false), j(Btn::Middle, 0, false)), (Some(Job::Turn), Some(Job::Pan), None));
        assert_eq!((j(Btn::Left, SHIFT, false), j(Btn::Left, SPACE, false), j(Btn::Left, CMD, false)), (Some(Job::Pan), Some(Job::Pan), Some(Job::Box)));
        // Mehrere Zusatztasten: Leertaste vor Alt vor Cmd vor Umschalt.
        assert_eq!((j(Btn::Left, CMD | SHIFT, false), j(Btn::Left, ALT | SHIFT, false), j(Btn::Left, SPACE | CMD, false)), (Some(Job::Box), Some(Job::Turn), Some(Job::Pan)));
        // In Skizzen gehört links dem Werkzeug.
        assert_eq!((j(Btn::Left, 0, true), j(Btn::Left, SHIFT, true), j(Btn::Left, ALT, true), j(Btn::Right, 0, true)), (None, None, Some(Job::Turn), Some(Job::Pan)));
        assert_eq!(m.job(Place::Model, Btn::Left, CMD, false, Some(Job::Box)), Some(Job::Turn));
        assert_eq!((m.job(Place::Image, Btn::Middle, SHIFT, true, None), m.job(Place::Image, Btn::Left, 0, true, None)), (Some(Job::Pan), None));
    }
    #[test]
    fn assigning_moves_a_grip_and_presets_are_found() {
        let mut m = Mouse::default();
        assert_eq!(m.which(), 0);
        assert_eq!(m.assign(Place::Model, Job::Zoom, Grip::new(Btn::Right, 0)), Some(Job::Pan));
        assert_eq!(m.job(Place::Model, Btn::Right, 0, false, None), Some(Job::Zoom));
        assert_eq!(m.assign(Place::Model, Job::Zoom, Grip::new(Btn::Right, 0)), None);
        assert_eq!((m.which(), m.binds.len()), (Mouse::PRESETS, Mouse::default().binds.len()));
        for i in 0..Mouse::PRESETS {
            let p = Mouse::preset(i);
            assert_eq!(p.which(), i);
            let mut c = p.clone();
            c.clean();
            assert_eq!(c, p);
            // Keine Kombination darf in einem Bereich doppelt vorkommen.
            for (n, b) in p.binds.iter().enumerate() {
                assert!(p.binds[..n].iter().all(|x| x.0 != b.0 || x.2 != b.2), "{i}: {b:?}");
            }
            assert_eq!(serde_json::from_str::<Mouse>(&serde_json::to_string(&p).unwrap()).unwrap(), p);
        }
        m.binds.push((Place::Image, Job::Pan, Grip::new(Btn::Left, 0)));
        m.clean();
        assert_eq!(m.job(Place::Image, Btn::Left, 0, false, None), None);
    }
}
