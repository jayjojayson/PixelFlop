//! Textebenen: Systemschriften, Formung mit rustybuzz, Umrisse als Pfade.

use crate::buffer::{IRect, PixelBuf, Rgba};
use crate::shape::{SubPath, combined, rasterize_path, rings, subpaths, ts};
use fontdb::{Database, Family, ID, Query, Style, Weight};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tiny_skia::{Path, PathBuilder, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextSpec {
    pub text: String,
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub color: Rgba,
    pub align: Align,
    /// Zeilenabstand als Vielfaches der Größe.
    pub leading: f32,
    /// Laufweite in Tausendstel Geviert.
    pub tracking: f32,
    /// Breite des Absatztextes; ohne Wert läuft jede Zeile frei.
    pub box_width: Option<f32>,
    /// Verkrümmung: 0 aus, 1 Bogen, 2 Flagge, 3 Wulst.
    pub warp: u8,
    pub warp_amount: f32,
    pub matrix: [f32; 6],
    /// Teile mit eigenem Format; alles andere folgt den Angaben oben.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<Span>,
    #[serde(default)]
    pub dir: Dir,
    #[serde(default, skip_serializing_if = "Fine::is_plain")]
    pub fine: Fine,
    #[serde(default, skip_serializing_if = "Indent::is_plain")]
    pub indent: Indent,
    /// Absätze mit eigenem Format, nach Nummer geordnet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pars: Vec<(usize, Par)>,
    /// Text auf einem Pfad oder in einer Form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Flow>,
    /// Platz in einer Kette von Rahmen, durch die ein Text läuft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chain: Option<Chain>,
    /// Vorlage mit `{n}` und `{N}` für Seite und Seitenzahl.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub auto: String,
}

/// Glied einer Kette verbundener Textrahmen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chain {
    pub story: u32,
    pub nr: u32,
    /// Der erste Absatz begann schon im Rahmen davor.
    #[serde(default)]
    pub cont: bool,
    /// Der letzte Absatz geht im nächsten Rahmen weiter.
    #[serde(default)]
    pub more: bool,
}

/// Feinheiten des Zeichenformats.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fine {
    /// Verschiebung der Grundlinie nach oben, in Prozent der Größe.
    pub shift: f32,
    /// Breite und Höhe der Zeichen, 1 ist normal.
    pub wide: f32,
    pub tall: f32,
    /// 1 hochgestellt, -1 tiefgestellt.
    pub script: i8,
    /// Zeichenpaare enger oder weiter setzen, wie die Schrift es vorsieht.
    pub kerning: bool,
    /// OpenType-Merkmale wie `smcp`; ein Minus davor schaltet eines ab.
    pub tags: Vec<String>,
    /// Name des Zeichenformats, dem der Text folgt.
    pub style: Option<String>,
}
impl Default for Fine {
    fn default() -> Self {
        Self { shift: 0.0, wide: 1.0, tall: 1.0, script: 0, kerning: true, tags: vec![], style: None }
    }
}
impl Fine {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// Einzüge und Abstände eines Absatzes in Pixeln.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Indent {
    pub first: f32,
    pub left: f32,
    pub right: f32,
    pub before: f32,
    pub after: f32,
    /// Name des Absatzformats, dem der Absatz folgt.
    pub style: Option<String>,
}
impl Indent {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// Absatzformat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Par {
    pub align: Align,
    pub leading: f32,
    #[serde(default)]
    pub indent: Indent,
}
impl Par {
    fn patch(&mut self, a: &Par, b: &Par) {
        macro_rules! each {
            ($($($f:ident).+),*) => { $(if a.$($f).+ != b.$($f).+ { self.$($f).+ = b.$($f).+.clone(); })* };
        }
        each!(align, leading, indent.first, indent.left, indent.right, indent.before, indent.after, indent.style);
    }
}

/// Wohin der Text läuft, in Textkoordinaten.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Flow {
    /// Auf dem Pfad entlang, ab `at` (0 bis 1); `flip` wechselt Seite und Richtung.
    On { path: Vec<SubPath>, at: f32, flip: bool },
    /// Im Inneren der Fläche, mit Abstand zum Rand.
    In { path: Vec<SubPath>, inset: f32 },
}

/// Gemerktes Format mit Namen. Texte, die ihm folgen, ändern sich mit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub name: String,
    pub of: StyleOf,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StyleOf {
    Look(Look),
    Par(Par),
}

/// Schreibrichtung der Absätze.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dir {
    /// Das erste Zeichen mit eindeutiger Richtung entscheidet.
    #[default]
    Auto,
    Ltr,
    Rtl,
}

/// Zeichenformat.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub family: String,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub color: Rgba,
    pub tracking: f32,
    #[serde(default, skip_serializing_if = "Fine::is_plain")]
    pub fine: Fine,
}
impl Look {
    /// Größe der gezeichneten Zeichen, bei hoch- und tiefgestellten kleiner.
    fn drawn(&self) -> f32 {
        if self.fine.script == 0 { self.size } else { self.size * 0.58 }
    }
    fn lift(&self) -> f32 {
        self.size * (self.fine.shift / 100.0 + match self.fine.script { 0 => 0.0, 1.. => 0.33, _ => -0.14 })
    }
    /// Überträgt nur, was sich zwischen `a` und `b` geändert hat.
    fn patch(&mut self, a: &Look, b: &Look) {
        macro_rules! each {
            ($($($f:ident).+),*) => { $(if a.$($f).+ != b.$($f).+ { self.$($f).+ = b.$($f).+.clone(); })* };
        }
        each!(family, size, bold, italic, underline, strike, caps, color, tracking, fine.shift, fine.wide, fine.tall, fine.script, fine.kerning, fine.tags, fine.style);
    }
}

/// Format eines Abschnitts, gezählt in Zeichen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub look: Look,
}

impl TextSpec {
    pub fn look(&self) -> Look {
        Look {
            family: self.family.clone(),
            size: self.size,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
            caps: self.caps,
            color: self.color,
            tracking: self.tracking,
            fine: self.fine.clone(),
        }
    }
    pub fn set_look(&mut self, l: Look) {
        (self.family, self.size, self.bold, self.italic, self.underline) = (l.family, l.size, l.bold, l.italic, l.underline);
        (self.strike, self.caps, self.color, self.tracking, self.fine) = (l.strike, l.caps, l.color, l.tracking, l.fine);
    }
    /// Der ganze Text, lückenlos in Abschnitte gleichen Formats geteilt. Nie leer.
    pub fn segments(&self) -> Vec<Span> {
        let n = self.text.chars().count();
        let base = self.look();
        let mut v = vec![];
        let mut at = 0;
        for s in &self.spans {
            let (a, b) = (s.from.clamp(at, n), s.to.min(n));
            if b <= a {
                continue;
            }
            if a > at {
                v.push(Span { from: at, to: a, look: base.clone() });
            }
            v.push(Span { from: a, to: b, look: s.look.clone() });
            at = b;
        }
        if at < n || v.is_empty() {
            v.push(Span { from: at, to: n, look: base });
        }
        v
    }
    /// Format an einer Stelle.
    pub fn look_at(&self, i: usize) -> Look {
        self.segments().into_iter().find(|s| i < s.to).map_or_else(|| self.look(), |s| s.look)
    }
    /// Ändert das Format im Bereich, ohne Bereich im ganzen Text.
    pub fn restyle(&mut self, range: Option<(usize, usize)>, old: &Look, new: &Look) {
        self.change(range, &|l| l.patch(old, new));
    }
    /// Setzt das Format im Bereich, gleich was dort vorher galt.
    pub fn set_range(&mut self, range: Option<(usize, usize)>, new: &Look) {
        self.change(range, &|l| *l = new.clone());
    }
    fn change(&mut self, range: Option<(usize, usize)>, f: &dyn Fn(&mut Look)) {
        let mut segs = self.segments();
        let Some((a, b)) = range.filter(|r| r.0 < r.1) else {
            let mut l = self.look();
            f(&mut l);
            self.set_look(l);
            segs.iter_mut().for_each(|s| f(&mut s.look));
            self.set_segments(segs);
            return;
        };
        let mut out = vec![];
        for s in segs {
            let (x, y) = (a.clamp(s.from, s.to), b.clamp(s.from, s.to));
            let mut mid = s.look.clone();
            f(&mut mid);
            for (from, to, look) in [(s.from, x, s.look.clone()), (x, y, mid), (y, s.to, s.look)] {
                if from < to {
                    out.push(Span { from, to, look });
                }
            }
        }
        self.set_segments(out);
    }
    fn set_segments(&mut self, v: Vec<Span>) {
        let base = self.look();
        self.spans.clear();
        for s in v.into_iter().filter(|s| s.from < s.to && s.look != base) {
            match self.spans.last_mut() {
                Some(l) if l.to == s.from && l.look == s.look => l.to = s.to,
                _ => self.spans.push(s),
            }
        }
    }
    // ---- Absätze ----

    pub fn par(&self) -> Par {
        Par { align: self.align, leading: self.leading, indent: self.indent.clone() }
    }
    pub fn set_par(&mut self, p: Par) {
        (self.align, self.leading, self.indent) = (p.align, p.leading, p.indent);
    }
    /// Format des Absatzes mit dieser Nummer.
    pub fn par_at(&self, i: usize) -> Par {
        self.pars.iter().find(|p| p.0 == i).map_or_else(|| self.par(), |p| p.1.clone())
    }
    /// Nummer des Absatzes, in dem ein Zeichen steht.
    pub fn par_of(&self, at: usize) -> usize {
        self.text.chars().take(at).filter(|c| *c == '\n').count()
    }
    /// Ändert die Absätze im Bereich, ohne Bereich alle.
    pub fn restyle_pars(&mut self, range: Option<(usize, usize)>, old: &Par, new: &Par) {
        self.change_pars(range, &|p| p.patch(old, new));
    }
    pub fn set_pars(&mut self, range: Option<(usize, usize)>, new: &Par) {
        self.change_pars(range, &|p| *p = new.clone());
    }
    fn change_pars(&mut self, range: Option<(usize, usize)>, f: &dyn Fn(&mut Par)) {
        let n = self.par_of(usize::MAX) + 1;
        let (a, b) = range.map_or((0, n), |r| (self.par_of(r.0), self.par_of(r.1.max(r.0 + 1) - 1) + 1));
        let mut all: Vec<Par> = (0..n).map(|i| self.par_at(i)).collect();
        all[a.min(n)..b.min(n)].iter_mut().for_each(f);
        if a == 0 && b >= n {
            let mut p = self.par();
            f(&mut p);
            self.set_par(p);
        }
        let base = self.par();
        self.pars = all.into_iter().enumerate().filter(|p| p.1 != base).collect();
    }

    // ---- Text ändern ----

    /// Ersetzt den Text. Formate bleiben an ihren Zeichen, Neues folgt dem Zeichen davor.
    pub fn retype(&mut self, text: String) {
        let (old, new): (Vec<char>, Vec<char>) = (self.text.chars().collect(), text.chars().collect());
        let a = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let most = old.len().min(new.len()) - a;
        let e = old.iter().rev().zip(new.iter().rev()).take(most).take_while(|(a, b)| a == b).count();
        self.splice(a, old.len() - e, &new[a..new.len() - e]);
    }
    /// Tauscht die Zeichen von `a` bis `b` aus.
    pub fn splice(&mut self, a: usize, b: usize, with: &[char]) {
        let mut chars: Vec<char> = self.text.chars().collect();
        let b = b.min(chars.len());
        let a = a.min(b);
        if !self.spans.is_empty() {
            // Ersetztes gibt sein Format weiter, sonst das Zeichen davor.
            let donor = if b > a { a } else { a.saturating_sub(1) };
            let look = self.segments();
            let mut ids: Vec<usize> = look.iter().enumerate().flat_map(|(i, s)| std::iter::repeat_n(i, s.to - s.from)).collect();
            let id = ids.get(donor).copied().unwrap_or(0);
            ids.splice(a..b, std::iter::repeat_n(id, with.len()));
            let segs = ids.iter().enumerate().map(|(i, k)| Span { from: i, to: i + 1, look: look[*k].look.clone() }).collect();
            self.set_segments(segs);
        }
        if !self.pars.is_empty() {
            let count = |v: &[char]| v.iter().filter(|c| **c == '\n').count();
            let (at, gone, new) = (count(&chars[..a]), count(&chars[a..b]), count(with));
            let own = self.pars.iter().find(|p| p.0 == at).cloned();
            self.pars.retain(|p| p.0 <= at || p.0 > at + gone);
            self.pars.iter_mut().filter(|p| p.0 > at).for_each(|p| p.0 = p.0 + new - gone);
            // Wer einen Absatz teilt, bekommt zwei gleiche.
            self.pars.extend(own.into_iter().flat_map(|p| (1..=new).map(move |i| (at + i, p.1.clone()))));
            self.pars.sort_by_key(|p| p.0);
        }
        chars.splice(a..b, with.iter().copied());
        self.text = chars.into_iter().collect();
        if self.text.is_empty() {
            self.spans.clear();
            self.pars.clear();
        }
    }
    /// Fundstellen in Zeichen.
    pub fn find(&self, what: &str, case: bool, word: bool) -> Vec<(usize, usize)> {
        let fold = |c: char| if case { c } else { c.to_lowercase().next().unwrap_or(c) };
        let text: Vec<char> = self.text.chars().map(fold).collect();
        let w: Vec<char> = what.chars().map(fold).collect();
        let (mut v, mut i) = (vec![], 0);
        while !w.is_empty() && i + w.len() <= text.len() {
            let e = i + w.len();
            let edge = |a: Option<&char>| !a.is_some_and(|c| c.is_alphanumeric());
            if text[i..e] == w[..] && (!word || edge(i.checked_sub(1).and_then(|k| text.get(k))) && edge(text.get(e))) {
                v.push((i, e));
                i = e;
            } else {
                i += 1;
            }
        }
        v
    }
    /// Ersetzt alle Fundstellen und nennt ihre Zahl.
    pub fn replace(&mut self, what: &str, with: &str, case: bool, word: bool) -> usize {
        let (v, with): (_, Vec<char>) = (self.find(what, case, word), with.chars().collect());
        v.iter().rev().for_each(|(a, b)| self.splice(*a, *b, &with));
        v.len()
    }

    // ---- Schriften ----

    fn looks_mut(&mut self, f: &mut dyn FnMut(&mut Look)) {
        let mut l = self.look();
        f(&mut l);
        self.set_look(l);
        self.spans.iter_mut().for_each(|s| f(&mut s.look));
    }
    /// Verwendete Schriften.
    pub fn families(&self) -> Vec<String> {
        let mut v: Vec<String> = self.segments().into_iter().map(|s| s.look.family).collect();
        v.sort();
        v.dedup();
        v
    }
    /// Verwendete Schriften, die auf diesem Rechner fehlen.
    pub fn missing(&self) -> Vec<String> {
        self.families().into_iter().filter(|f| !installed(f)).collect()
    }
    pub fn swap_family(&mut self, from: &str, to: &str) {
        self.looks_mut(&mut |l| {
            if l.family == from {
                l.family = to.into();
            }
        });
    }
    /// Zieht ein geändertes Format nach; `None` löst nur die Verbindung.
    pub fn follow(&mut self, name: &str, old: &StyleOf, new: Option<&TextStyle>) -> bool {
        let was = self.clone();
        match (old, new.map(|n| (&n.of, &n.name))) {
            (StyleOf::Look(_), None) => self.looks_mut(&mut |l| _ = l.fine.style.take_if(|s| s == name)),
            (StyleOf::Look(a), Some((StyleOf::Look(b), n))) => self.looks_mut(&mut |l| {
                if l.fine.style.as_deref() == Some(name) {
                    l.patch(a, b);
                    l.fine.style = Some(n.clone());
                }
            }),
            (StyleOf::Par(a), n) => {
                let f = |p: &mut Par| {
                    if p.indent.style.as_deref() == Some(name) {
                        if let Some((StyleOf::Par(b), _)) = n {
                            p.patch(a, b);
                        }
                        p.indent.style = n.map(|n| n.1.clone());
                    }
                };
                let mut p = self.par();
                f(&mut p);
                self.set_par(p);
                self.pars.iter_mut().for_each(|p| f(&mut p.1));
            }
            _ => {}
        }
        *self != was
    }

    // ---- Punkt- und Absatztext ----

    /// Macht aus Absatztext Punkttext; die Zeilen bleiben, wie sie umbrochen waren.
    pub fn to_point(&mut self) -> bool {
        if self.box_width.is_none() && !matches!(self.flow, Some(Flow::In { .. })) {
            return false;
        }
        let l = layout(self);
        let chars: Vec<char> = self.text.chars().collect();
        let w = self.box_width.unwrap_or(0.0);
        for line in l.lines.iter().rev().filter(|l| l.soft) {
            // Das Leerzeichen am Zeilenende wird zum Umbruch.
            let a = line.from;
            let sp = a > 0 && chars.get(a - 1).is_some_and(|c| c.is_whitespace() && *c != '\n');
            self.splice(a - usize::from(sp), a, &['\n']);
        }
        if let Some(f) = l.lines.first().filter(|_| self.flow.is_some()) {
            self.nudge(f.x + match self.align { Align::Center => f.width / 2.0, Align::Right => f.width, _ => 0.0 }, f.y);
        } else {
            self.nudge(match self.align { Align::Center => w / 2.0, Align::Right => w, _ => 0.0 }, 0.0);
        }
        (self.box_width, self.flow) = (None, None);
        true
    }
    /// Macht aus Punkttext Absatztext, in den die längste Zeile gerade passt.
    pub fn to_box(&mut self) -> bool {
        if self.box_width.is_some() || self.flow.is_some() || self.text.is_empty() {
            return false;
        }
        let w = layout(self).lines.iter().map(|l| l.width).fold(self.size, f32::max).ceil() + 1.0;
        self.nudge(match self.align { Align::Center => -w / 2.0, Align::Right => -w, _ => 0.0 }, 0.0);
        self.box_width = Some(w);
        true
    }
    /// Skaliert Schriftgrößen und Abstände, nicht die Abbildung.
    pub fn scale_type(&mut self, k: f32) {
        if (k - 1.0).abs() < 1e-3 || k <= 0.0 {
            return;
        }
        self.looks_mut(&mut |l| l.size *= k);
        for i in self.pars.iter_mut().map(|p| &mut p.1.indent).chain([&mut self.indent]) {
            [&mut i.first, &mut i.left, &mut i.right, &mut i.before, &mut i.after].into_iter().for_each(|v| *v *= k);
        }
    }
    /// Verschiebt den Ursprung in Textkoordinaten.
    fn nudge(&mut self, x: f32, y: f32) {
        let m = &mut self.matrix;
        m[4] += m[0] * x + m[2] * y;
        m[5] += m[1] * x + m[3] * y;
    }
    /// Passt nicht der ganze Text in seine Form?
    pub fn overflows(&self) -> bool {
        self.stop().is_some()
    }
    /// Erstes Zeichen, das nicht mehr in die Form passt.
    pub fn stop(&self) -> Option<usize> {
        if matches!(self.flow, Some(Flow::In { .. })) { layout(self).cut } else { None }
    }
    /// Trennt den Text; zurück kommt der Teil ab `at` mit allen Formaten.
    pub fn split_off(&mut self, at: usize) -> TextSpec {
        let k = self.par_of(at);
        let mut rest = self.clone();
        let pars = std::mem::take(&mut rest.pars);
        rest.splice(0, at, &[]);
        rest.pars = pars.iter().filter(|p| p.0 >= k && !rest.text.is_empty()).map(|p| (p.0 - k, p.1.clone())).collect();
        self.pars.clear();
        self.splice(at, usize::MAX, &[]);
        self.pars = pars.into_iter().filter(|p| p.0 <= k && !self.text.is_empty()).collect();
        rest
    }
    /// Hängt einen Text samt Formaten an.
    pub fn append(&mut self, o: &TextSpec) {
        let (n, k) = (self.text.chars().count(), self.par_of(usize::MAX));
        let mut segs = if n > 0 { self.segments() } else { vec![] };
        segs.extend(o.segments().into_iter().map(|s| Span { from: s.from + n, to: s.to + n, look: s.look }));
        let fresh = n == 0 || self.text.ends_with('\n');
        let mut pars: Vec<(usize, Par)> = (0..=k).filter(|i| *i < k || !fresh).map(|i| (i, self.par_at(i))).collect();
        pars.extend((0..=o.par_of(usize::MAX)).filter(|i| *i > 0 || fresh).map(|i| (k + i, o.par_at(i))));
        self.text += &o.text;
        self.set_segments(segs);
        let base = self.par();
        self.pars = pars.into_iter().filter(|p| p.1 != base).collect();
    }
    pub fn map_colors(&mut self, f: &dyn Fn(Rgba) -> Rgba) {
        self.color = f(self.color);
        self.spans.iter_mut().for_each(|s| s.look.color = f(s.look.color));
    }
}
impl Default for TextSpec {
    fn default() -> Self {
        Self {
            text: String::new(),
            family: default_family(),
            size: 48.0,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            caps: false,
            color: [79, 140, 255, 255],
            align: Align::Left,
            leading: 1.2,
            tracking: 0.0,
            box_width: None,
            warp: 0,
            warp_amount: 0.3,
            matrix: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            spans: vec![],
            dir: Dir::Auto,
            fine: Fine::default(),
            indent: Indent::default(),
            pars: vec![],
            flow: None,
            chain: None,
            auto: String::new(),
        }
    }
}

fn db() -> &'static Database {
    static DB: OnceLock<Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut d = Database::new();
        d.load_system_fonts();
        d
    })
}

/// Alle installierten Schriftfamilien, alphabetisch.
pub fn families() -> &'static [String] {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| {
        let mut v: Vec<String> =
            db().faces().filter_map(|f| f.families.first().map(|n| n.0.clone())).filter(|n| !n.starts_with('.')).collect();
        v.sort_by_key(|s| s.to_lowercase());
        v.dedup();
        v
    })
}

pub fn installed(name: &str) -> bool {
    families().iter().any(|f| f == name)
}
/// Alle Zeichen, die eine Schrift enthält, nach Unicode geordnet.
pub fn chars_of(family: &str, bold: bool, italic: bool) -> Vec<char> {
    let mut v = vec![];
    if let Some(id) = query(family, bold, italic) {
        db().with_face_data(id, |d, i| {
            let Some(f) = rustybuzz::Face::from_slice(d, i) else { return };
            for t in f.tables().cmap.iter().flat_map(|c| c.subtables).filter(|t| t.is_unicode()) {
                t.codepoints(|c| v.extend(char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace() && f.glyph_index(*c).is_some_and(|g| g.0 > 0))));
            }
        });
    }
    v.sort_unstable();
    v.dedup();
    v
}
/// OpenType-Merkmale zum Ersetzen von Zeichen, die eine Schrift anbietet.
pub fn tags_of(family: &str, bold: bool, italic: bool) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    if let Some(id) = query(family, bold, italic) {
        db().with_face_data(id, |d, i| {
            let Some(f) = rustybuzz::Face::from_slice(d, i) else { return };
            v.extend(f.tables().gsub.iter().flat_map(|g| g.features.into_iter()).map(|f| f.tag.to_string()));
        });
    }
    v.sort();
    v.dedup();
    v
}

/// Familien, in denen sich lateinische Schrift lesen lässt, also ohne Symbolschriften.
pub fn readable_families() -> &'static [String] {
    static F: OnceLock<Vec<String>> = OnceLock::new();
    F.get_or_init(|| {
        let known = |n: &String| db().query(&Query { families: &[Family::Name(n)], ..Default::default() });
        families().iter().filter(|n| known(n).is_some_and(|id| "aZ4äßéñ".chars().all(|c| has_char(id, c)))).cloned().collect()
    })
}
/// Daten und Nummer einer installierten Familie.
pub fn font_data(name: &str, bold: bool) -> Option<(Vec<u8>, u32)> {
    let id = db().query(&Query { families: &[Family::Name(name)], weight: if bold { Weight::SEMIBOLD } else { Weight::NORMAL }, ..Default::default() })?;
    db().with_face_data(id, |d, i| (d.to_vec(), i))
}

pub fn default_family() -> String {
    let f = families();
    ["Helvetica Neue", "Arial", "Segoe UI", "Noto Sans", "DejaVu Sans", "Liberation Sans"]
        .iter()
        .find(|n| f.iter().any(|x| x == *n))
        .map(|s| s.to_string())
        .or_else(|| f.first().cloned())
        .unwrap_or_default()
}

fn query(name: &str, bold: bool, italic: bool) -> Option<ID> {
    // „SansSerif“ steht für Arial, das unter Linux oft fehlt.
    static BASE: OnceLock<String> = OnceLock::new();
    db().query(&Query {
        families: &[Family::Name(name), Family::SansSerif, Family::Name(BASE.get_or_init(default_family))],
        weight: if bold { Weight::BOLD } else { Weight::NORMAL },
        style: if italic { Style::Italic } else { Style::Normal },
        ..Default::default()
    })
}

struct Outline<'a> {
    b: &'a mut PathBuilder,
    x: f32,
    y: f32,
    k: [f32; 2],
    slant: f32,
    /// Dreht das Zeichen an seinen Platz auf dem Pfad.
    turn: Option<Transform>,
}
impl Outline<'_> {
    fn t(&self, x: f32, y: f32) -> (f32, f32) {
        let mut p = tiny_skia::Point::from_xy(self.x + (x + y * self.slant) * self.k[0], self.y - y * self.k[1]);
        if let Some(t) = &self.turn {
            t.map_point(&mut p);
        }
        (p.x, p.y)
    }
}
impl rustybuzz::ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.t(x, y);
        self.b.move_to(p.0, p.1);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.t(x, y);
        self.b.line_to(p.0, p.1);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, p) = (self.t(x1, y1), self.t(x, y));
        self.b.quad_to(a.0, a.1, p.0, p.1);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, c, p) = (self.t(x1, y1), self.t(x2, y2), self.t(x, y));
        self.b.cubic_to(a.0, a.1, c.0, c.1, p.0, p.1);
    }
    fn close(&mut self) {
        self.b.close();
    }
}

fn has_char(id: ID, c: char) -> bool {
    db().with_face_data(id, |d, i| rustybuzz::Face::from_slice(d, i).is_some_and(|f| f.glyph_index(c).is_some())).unwrap_or(false)
}

fn fallback(c: char, bold: bool, italic: bool) -> Option<ID> {
    type Key = (char, bool, bool);
    static SEEN: OnceLock<Mutex<HashMap<Key, Option<ID>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(Default::default);
    if let Some(v) = seen.lock().ok().and_then(|m| m.get(&(c, bold, italic)).copied()) {
        return v;
    }
    const FIRST: [&str; 14] = [
        "Arial", "Geeza Pro", "Arial Hebrew", "Arial Unicode MS", "Segoe UI", "Segoe UI Symbol", "Noto Sans", "Noto Sans Arabic", "Noto Sans Hebrew", "Noto Sans CJK SC",
        "Hiragino Sans", "PingFang SC", "Microsoft YaHei", "DejaVu Sans",
    ];
    let v = FIRST.iter().filter_map(|n| query(n, bold, italic)).find(|id| has_char(*id, c)).or_else(|| db().faces().map(|f| f.id).find(|id| has_char(*id, c)));
    if let Ok(mut m) = seen.lock() {
        m.insert((c, bold, italic), v);
    }
    v
}

/// Daten und Nummer einer installierten Schrift, die das Zeichen enthält.
pub fn font_for(c: char) -> Option<(Vec<u8>, u32)> {
    db().with_face_data(fallback(c, false, false)?, |d, i| (d.to_vec(), i))
}

struct Glyph {
    font: ID,
    id: u16,
    adv: f32,
    dx: f32,
    dy: f32,
    space: bool,
    /// Zugehöriges Format und Schreibrichtung (ungerade: von rechts nach links).
    look: usize,
    level: u8,
    /// Stelle im Text.
    at: usize,
}

/// Formt einen Absatz; die Zeichen kommen in Lesereihenfolge zurück.
/// Fehlende Zeichen kommen aus Ersatzschriften.
fn shape_par(looks: &[Look], par: &[(char, usize, usize)], base: Option<unicode_bidi::Level>) -> (Vec<Glyph>, bool) {
    let text: String = par.iter().map(|c| c.0).collect();
    let info = unicode_bidi::BidiInfo::new(&text, base);
    let right = info.paragraphs.first().map_or(base.is_some_and(|l| l.is_rtl()), |p| p.level.is_rtl());
    // Abschnitte mit gleicher Schrift, Richtung und gleichem Format.
    let mut runs: Vec<(ID, usize, u8, String, Vec<usize>)> = vec![];
    let mut at = 0;
    for &(c, k, place) in par {
        let level = info.levels[at].number();
        at += c.len_utf8();
        let l = &looks[k];
        let Some(font) = query(&l.family, l.bold, l.italic) else { continue };
        let same = runs.last().filter(|r| r.1 == k && r.2 == level).map(|r| r.0);
        let id = match same {
            Some(f) if c.is_whitespace() || (f == font && has_char(f, c)) => f,
            _ if c.is_whitespace() || has_char(font, c) => font,
            _ => fallback(c, l.bold, l.italic).unwrap_or(font),
        };
        match runs.last_mut() {
            Some(r) if (r.0, r.1, r.2) == (id, k, level) => {
                r.3.push(c);
                r.4.extend(std::iter::repeat_n(place, c.len_utf8()));
            }
            _ => runs.push((id, k, level, c.to_string(), vec![place; c.len_utf8()])),
        }
    }
    let mut out = vec![];
    for (id, look, level, t, places) in runs {
        let l = &looks[look];
        let mut tags: Vec<rustybuzz::Feature> = vec![];
        for n in l.fine.tags.iter().map(String::as_str).chain((!l.fine.kerning).then_some("-kern")) {
            let (n, on) = n.strip_prefix('-').map_or((n, 1), |n| (n, 0));
            if let Ok(b) = <&[u8; 4]>::try_from(n.as_bytes()) {
                tags.push(rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(b), on, ..));
            }
        }
        db().with_face_data(id, |data, idx| {
            let Some(face) = rustybuzz::Face::from_slice(data, idx) else { return };
            let k = l.drawn() / face.units_per_em() as f32;
            let mut buf = rustybuzz::UnicodeBuffer::new();
            buf.push_str(&t);
            let rtl = level % 2 == 1;
            buf.set_direction(if rtl { rustybuzz::Direction::RightToLeft } else { rustybuzz::Direction::LeftToRight });
            let g = rustybuzz::shape(&face, &tags, buf);
            let from = out.len();
            for (i, p) in g.glyph_infos().iter().zip(g.glyph_positions()) {
                // Laufweite trennt keine Zeichen, die übereinander stehen.
                let track = if p.x_advance == 0 { 0.0 } else { l.tracking / 1000.0 * l.size };
                out.push(Glyph {
                    font: id,
                    id: i.glyph_id as u16,
                    adv: (p.x_advance as f32 * k + track) * l.fine.wide,
                    dx: p.x_offset as f32 * k * l.fine.wide,
                    dy: p.y_offset as f32 * k * l.fine.tall + l.lift(),
                    space: t[i.cluster as usize..].starts_with(char::is_whitespace),
                    look,
                    level,
                    at: places[i.cluster as usize],
                });
            }
            if rtl {
                out[from..].reverse();
            }
        });
    }
    (out, right)
}

fn width(g: &[Glyph]) -> f32 {
    let end = g.iter().rposition(|g| !g.space).map_or(0, |i| i + 1);
    g[..end].iter().map(|g| g.adv).sum()
}

/// Wie viele Zeichen in eine Zeile passen, getrennt an Wortgrenzen. Ein zu langes erstes Wort ergibt `Err` mit seiner Länge.
fn fit(g: &[Glyph], max: f32) -> Result<usize, usize> {
    let (mut end, mut w, mut i) = (0, 0.0, 0);
    while i < g.len() {
        let n = g[i..].iter().position(|g| g.space).map_or(g.len(), |k| i + k + 1);
        if w + width(&g[i..n]) > max {
            return if end > 0 { Ok(end) } else { Err(n) };
        }
        w += g[i..n].iter().map(|g| g.adv).sum::<f32>();
        (end, i) = (n, n);
    }
    Ok(end)
}

/// Bringt eine Zeile von der Lese- in die Anzeigereihenfolge.
fn reorder(g: &mut [Glyph]) {
    let max = g.iter().map(|g| g.level).max().unwrap_or(0);
    for level in (1..=max).rev() {
        let mut i = 0;
        while i < g.len() {
            let n = g[i..].iter().take_while(|g| g.level >= level).count();
            g[i..i + n].reverse();
            i += n.max(1);
        }
    }
}

/// Eine gesetzte Zeile: Glyphen in Anzeigereihenfolge mit ihrer Lage auf der Grundlinie.
struct Line {
    glyphs: Vec<Glyph>,
    /// Linker Rand der Glyphen, samt Leerraum am Ende bei Schrift von rechts.
    start: f32,
    x: f32,
    y: f32,
    width: f32,
    /// Zusatz je Leerzeichen im Blocksatz.
    extra: f32,
    /// Glyphen ohne den Leerraum am Zeilenende.
    shown: std::ops::Range<usize>,
    /// Erstes Zeichen im Text; `soft`, wenn die Zeile durch Umbruch entstand.
    from: usize,
    soft: bool,
}
struct Layout {
    looks: Vec<Look>,
    lines: Vec<Line>,
    /// Ein Teil des Textes fand keinen Platz, ab diesem Zeichen.
    cut: Option<usize>,
}

/// Breitester freier Bereich einer Fläche zwischen zwei Höhen.
fn room(rings: &[Vec<[f32; 2]>], y0: f32, y1: f32) -> Option<(f32, f32)> {
    let mut free = vec![(f32::MIN, f32::MAX)];
    for k in 0..5 {
        let y = y0 + (y1 - y0) * (k as f32 + 0.01) / 4.02;
        let mut x: Vec<f32> = vec![];
        for r in rings {
            for (i, a) in r.iter().enumerate() {
                let b = r[(i + 1) % r.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    x.push(a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
        }
        x.sort_by(f32::total_cmp);
        free = free.iter().flat_map(|f| x.chunks_exact(2).map(|c| (f.0.max(c[0]), f.1.min(c[1])))).filter(|f| f.0 < f.1).collect();
    }
    free.into_iter().max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)))
}

/// Streckenzug, auf dem Text läuft.
struct Track {
    pts: Vec<[f32; 2]>,
    /// Zurückgelegter Weg an jedem Punkt.
    far: Vec<f32>,
    closed: bool,
}
impl Track {
    fn new(path: &[SubPath], flip: bool) -> Option<Self> {
        let sub = path.iter().find(|s| s.anchors.len() > 1)?;
        let mut pts = rings(std::slice::from_ref(sub), 0.05).pop()?;
        if sub.closed {
            pts.push(pts[0]);
        }
        if flip {
            pts.reverse();
        }
        let mut far = vec![0.0];
        for w in pts.windows(2) {
            far.push(far[far.len() - 1] + (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]));
        }
        (far[far.len() - 1] > 0.0).then_some(Self { pts, far, closed: sub.closed })
    }
    fn len(&self) -> f32 {
        self.far[self.far.len() - 1]
    }
    /// Abbildung, die einen Punkt der Grundlinie bei `x` auf den Pfad dreht. Hinter dem Ende gibt es keine.
    fn turn(&self, x: f32) -> Option<Transform> {
        let len = self.len();
        let s = if self.closed { x.rem_euclid(len) } else { x };
        if !(0.0..=len).contains(&s) {
            return None;
        }
        let at = |s: f32| {
            let i = self.far.partition_point(|f| *f < s).clamp(1, self.pts.len() - 1);
            let (a, b) = (self.pts[i - 1], self.pts[i]);
            let t = (s - self.far[i - 1]) / (self.far[i] - self.far[i - 1]).max(1e-6);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        };
        // Die Richtung über ein kurzes Stück gemittelt, damit Zeichen an Ecken nicht springen.
        let h = (len * 0.002).max(0.5);
        let wrap = |s: f32| if self.closed { s.rem_euclid(len) } else { s.clamp(0.0, len) };
        let (a, b, p) = (at(wrap(s - h)), at(wrap(s + h)), at(s));
        let l = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-6);
        let (c, n) = ((b[0] - a[0]) / l, (b[1] - a[1]) / l);
        Some(Transform::from_row(c, n, -n, c, p[0] - c * x, p[1] - n * x))
    }
}

/// Nächste Stelle auf einem Pfad: Abstand und fertige Angabe für Text, der dort beginnt.
pub fn nearest(path: &[SubPath], p: [f32; 2]) -> Option<(f32, Flow)> {
    path.iter()
        .filter_map(|s| {
            let one = vec![s.clone()];
            let t = Track::new(&one, false)?;
            let mut best = (f32::MAX, 0.0);
            for (i, w) in t.pts.windows(2).enumerate() {
                let d = [w[1][0] - w[0][0], w[1][1] - w[0][1]];
                let l = d[0] * d[0] + d[1] * d[1];
                let k = if l > 0.0 { (((p[0] - w[0][0]) * d[0] + (p[1] - w[0][1]) * d[1]) / l).clamp(0.0, 1.0) } else { 0.0 };
                let far = (w[0][0] + d[0] * k - p[0]).hypot(w[0][1] + d[1] * k - p[1]);
                if far < best.0 {
                    best = (far, t.far[i] + l.sqrt() * k);
                }
            }
            Some((best.0, Flow::On { path: one, at: best.1 / t.len(), flip: false }))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
}

fn layout(s: &TextSpec) -> Layout {
    let segs = s.segments();
    let looks: Vec<Look> = segs.iter().map(|s| s.look.clone()).collect();
    let mut pars: Vec<(Vec<(char, usize, usize)>, usize, usize)> = vec![];
    let (mut cur, mut k, mut from) = (vec![], 0, 0);
    for (i, c) in s.text.chars().enumerate() {
        while segs[k].to <= i {
            k += 1;
        }
        if c == '\n' {
            pars.push((std::mem::take(&mut cur), k, from));
            from = i + 1;
        } else if looks[k].caps {
            cur.extend(c.to_uppercase().map(|c| (c, k, i)));
        } else {
            cur.push((c, k, i));
        }
    }
    pars.push((cur, k, from));
    let base = match s.dir {
        Dir::Auto => None,
        Dir::Ltr => Some(unicode_bidi::Level::ltr()),
        Dir::Rtl => Some(unicode_bidi::Level::rtl()),
    };
    let area = match &s.flow {
        Some(Flow::In { path, inset }) => {
            let flat: Vec<Vec<[f32; 2]>> = combined(path).map_or(vec![], |p| rings(&subpaths(&p), 0.05));
            let ys = || flat.iter().flatten().map(|p| p[1]);
            Some((ys().fold(f32::MAX, f32::min) + inset, ys().fold(f32::MIN, f32::max) - inset, *inset, flat))
        }
        _ => None,
    };
    let track = match &s.flow {
        Some(Flow::On { path, flip, .. }) => Track::new(path, *flip).map(|t| t.len()),
        _ => None,
    };
    let (cont, more) = s.chain.map_or((false, false), |c| (c.cont, c.more));
    let mut out = Layout { looks, lines: vec![], cut: None };
    let looks = &out.looks;
    let mut y = area.as_ref().map_or(0.0, |a| a.0);
    let mut gap = 0.0;
    'all: for (n, (par, k, start)) in pars.iter().enumerate() {
        let (mut g, right) = shape_par(looks, par, base);
        let p = s.par_at(n);
        let size = |g: &[Glyph]| g.iter().map(|g| looks[g.look].size).reduce(f32::max).unwrap_or(looks[*k].size);
        if n > 0 {
            y += gap + p.indent.before;
        }
        gap = p.indent.after;
        let mut first = n > 0 || !cont;
        loop {
            let ind = p.indent.left + if first { p.indent.first } else { 0.0 };
            // Linker Rand, Breite und Zahl der Zeichen dieser Zeile
            let (x0, bw, free, end);
            if let Some((_, bottom, inset, flat)) = &area {
                let h = size(&g);
                loop {
                    if y + h > *bottom {
                        out.cut = Some(g.first().map_or(*start, |g| g.at));
                        break 'all;
                    }
                    let r = room(flat, y - inset, y + h + inset).map(|r| (r.0 + inset + ind, r.1 - inset - p.indent.right)).filter(|r| r.1 > r.0);
                    if let Some((a, b, n)) = r.and_then(|r| fit(&g, r.1 - r.0).ok().map(|n| (r.0, r.1, n))) {
                        (x0, bw, free, end) = (a, b - a, true, n);
                        break;
                    }
                    y += h * 0.2;
                }
            } else {
                let w = track.or(s.box_width).unwrap_or(0.0);
                free = track.is_some() || s.box_width.is_some();
                (x0, bw) = (ind, if free { w - ind - p.indent.right } else { 0.0 });
                end = if track.is_none() && s.box_width.is_some_and(|w| w > 0.0) { fit(&g, bw.max(1.0)).unwrap_or_else(|n| n) } else { g.len() };
            }
            let rest = g.split_off(end);
            let last = rest.is_empty();
            let high = size(&g);
            let base = if area.is_some() {
                y += high * p.leading;
                y - high * (p.leading - 0.8)
            } else {
                if !out.lines.is_empty() {
                    y += high * p.leading;
                }
                y
            };
            let from = g.first().map_or(*start, |g| g.at);
            let w = width(&g);
            let solid = g.iter().rposition(|g| !g.space).map_or(0, |i| i + 1);
            let gaps = g[..solid].iter().filter(|g| g.space).count();
            let full = p.align == Align::Justify && free && (!last || more && n + 1 == pars.len()) && gaps > 0;
            let x = x0 + match p.align {
                Align::Center => (bw - w) / 2.0,
                Align::Right => bw - w,
                Align::Justify if right && !full => bw - w,
                _ => 0.0,
            };
            // Leerraum am Zeilenende steht in Leserichtung hinter der Zeile.
            g[solid..].iter_mut().for_each(|g| g.level = right as u8);
            let lead = if right { g[solid..].iter().map(|g| g.adv).sum::<f32>() } else { 0.0 };
            let tail = g.len() - solid;
            reorder(&mut g);
            let shown = if right { tail..g.len() } else { 0..solid };
            out.lines.push(Line { start: x - lead, x, y: base, width: w, extra: if full { (bw - w) / gaps as f32 } else { 0.0 }, shown, from, soft: !first, glyphs: g });
            first = false;
            if last {
                break;
            }
            g = rest;
        }
    }
    out
}

/// Breite der längsten Zeile und Höhe des ganzen Textes.
pub fn size_of(s: &TextSpec) -> (f32, f32) {
    let l = layout(s);
    let w = l.lines.iter().map(|l| l.width).fold(0.0, f32::max);
    (w, l.lines.last().map_or(0.0, |l| l.y) + s.size * 1.2)
}

/// Umrisse des Textes in Textkoordinaten, einer je Farbe; die erste Grundlinie liegt bei y = 0.
pub fn outlines(s: &TextSpec) -> Vec<(Rgba, Path)> {
    let Layout { looks, lines, .. } = layout(s);
    let track = match &s.flow {
        Some(Flow::On { path, at, flip }) => Track::new(path, *flip).map(|t| (at * t.len(), t)),
        _ => None,
    };
    let mut out: Vec<(Rgba, PathBuilder)> = vec![];
    for l in lines {
        let (mut x, y) = (l.start, l.y);
        let mut bars: Vec<(usize, f32, f32, Option<Transform>)> = vec![];
        for (i, gl) in l.glyphs.iter().enumerate() {
            let look = &looks[gl.look];
            let inner = l.shown.contains(&i);
            let x1 = x + gl.adv + if gl.space && inner { l.extra } else { 0.0 };
            let turn = match &track {
                // Ein Zeichen dreht sich um seine Mitte; `at` verschiebt den Anfang.
                Some((from, t)) => match t.turn((x + x1) / 2.0 + from) {
                    Some(t) => Some(t.pre_translate(*from, 0.0)),
                    None => {
                        x = x1;
                        continue;
                    }
                },
                None => None,
            };
            let b = match out.iter().position(|o| o.0 == look.color) {
                Some(i) => &mut out[i].1,
                None => {
                    out.push((look.color, PathBuilder::new()));
                    &mut out.last_mut().expect("eben angelegt").1
                }
            };
            // Schräg stellen, wenn die Familie keinen kursiven Schnitt hat.
            let slant = if look.italic && db().face(gl.font).is_some_and(|f| f.style == Style::Normal) { 0.21 } else { 0.0 };
            db().with_face_data(gl.font, |d, i| {
                if let Some(f) = rustybuzz::Face::from_slice(d, i) {
                    let k = look.drawn() / f.units_per_em() as f32;
                    let mut o = Outline { b, x: x + gl.dx, y: y - gl.dy, k: [k * look.fine.wide, k * look.fine.tall], slant, turn };
                    f.outline_glyph(rustybuzz::ttf_parser::GlyphId(gl.id), &mut o);
                }
            });
            if inner {
                match bars.last_mut() {
                    Some(b) if b.0 == gl.look && turn.is_none() => b.2 = x1,
                    _ => bars.push((gl.look, x, x1, turn)),
                }
            }
            x = x1;
        }
        for (k, a, e, turn) in bars {
            let l = &looks[k];
            let Some(b) = out.iter_mut().find(|o| o.0 == l.color) else { continue };
            for (on, top) in [(l.underline, y + l.size * 0.12), (l.strike, y - l.size * 0.3)] {
                if let (true, Some(r)) = (on, tiny_skia::Rect::from_xywh(a, top, (e - a).max(0.0), (l.size * 0.06).max(1.0))) {
                    match turn {
                        Some(t) => _ = PathBuilder::from_rect(r).transform(t).map(|p| b.1.push_path(&p)),
                        None => b.1.push_rect(r),
                    }
                }
            }
        }
    }
    let v: Vec<(Rgba, Path)> = out.into_iter().filter_map(|(c, b)| Some((c, b.finish()?))).collect();
    if s.warp == 0 {
        return v;
    }
    let Some(r) = v.iter().map(|p| p.1.bounds()).reduce(|a, b| {
        tiny_skia::Rect::from_ltrb(a.left().min(b.left()), a.top().min(b.top()), a.right().max(b.right()), a.bottom().max(b.bottom())).unwrap_or(a)
    }) else {
        return v;
    };
    v.into_iter().filter_map(|(c, p)| Some((c, warp_path(&p, r, s.warp, s.warp_amount)?))).collect()
}

/// Verkrümmt einen Umriss. Lange Strecken werden vorher unterteilt.
fn warp_path(p: &Path, r: tiny_skia::Rect, kind: u8, amount: f32) -> Option<Path> {
    use tiny_skia::PathSegment::*;
    let (w, h) = (r.width().max(1.0), r.height().max(1.0));
    let f = |x: f32, y: f32| -> (f32, f32) {
        let u = (x - r.left()) / w;
        let v = (y - r.top()) / h;
        match kind {
            1 => {
                // Bogen: Text liegt auf einem Kreisabschnitt.
                let a = amount * std::f32::consts::PI;
                if a.abs() < 1e-3 {
                    return (x, y);
                }
                let rad = w / a;
                let t = (u - 0.5) * a;
                let q = rad + (r.bottom() - y);
                (r.left() + w / 2.0 + q * t.sin(), r.bottom() + rad - q * t.cos())
            }
            2 => (x, y - (u * std::f32::consts::TAU).sin() * amount * h * 0.6),
            _ => {
                let k = 1.0 + (u * std::f32::consts::PI).sin() * amount * 1.4;
                (x, r.top() + h / 2.0 + (v - 0.5) * h * k)
            }
        }
    };
    let mut b = PathBuilder::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut start = cur;
    let line = |b: &mut PathBuilder, a: (f32, f32), e: (f32, f32)| {
        let n = (((e.0 - a.0).hypot(e.1 - a.1) / (h * 0.06).max(1.0)).ceil() as usize).clamp(1, 64);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let q = f(a.0 + (e.0 - a.0) * t, a.1 + (e.1 - a.1) * t);
            b.line_to(q.0, q.1);
        }
    };
    for s in p.segments() {
        match s {
            MoveTo(q) => {
                let t = f(q.x, q.y);
                b.move_to(t.0, t.1);
                cur = (q.x, q.y);
                start = cur;
            }
            LineTo(q) => {
                line(&mut b, cur, (q.x, q.y));
                cur = (q.x, q.y);
            }
            QuadTo(c, q) => {
                let (c, t) = (f(c.x, c.y), f(q.x, q.y));
                b.quad_to(c.0, c.1, t.0, t.1);
                cur = (q.x, q.y);
            }
            CubicTo(c, d, q) => {
                let (c, d, t) = (f(c.x, c.y), f(d.x, d.y), f(q.x, q.y));
                b.cubic_to(c.0, c.1, d.0, d.1, t.0, t.1);
                cur = (q.x, q.y);
            }
            Close => {
                line(&mut b, cur, start);
                b.close();
                cur = start;
            }
        }
    }
    b.finish()
}

pub fn render(s: &TextSpec) -> (PixelBuf, i32, i32) {
    let empty = (PixelBuf::default(), s.matrix[4] as i32, s.matrix[5] as i32);
    let t: Transform = ts(s.matrix);
    let parts: Vec<_> = outlines(s).into_iter().filter_map(|(c, p)| Some((c, rasterize_path(&p.transform(t)?)?))).collect();
    let Some(r) = parts.iter().map(|(_, (m, x, y))| IRect::from_size(*x, *y, m.w, m.h)).reduce(|a, b| a.union(&b)) else { return empty };
    let mut out = PixelBuf::new(r.w() as u32, r.h() as u32);
    for (c, (m, x, y)) in &parts {
        for (i, a) in m.data.iter().enumerate().filter(|a| *a.1 > 0) {
            let (px, py) = (x - r.x0 + (i as u32 % m.w) as i32, y - r.y0 + (i as u32 / m.w) as i32);
            let (a, o) = ((*a as u32 * c[3] as u32 / 255) as f32 / 255.0, out.get(px, py));
            let b = o[3] as f32 / 255.0 * (1.0 - a);
            // Wo sich Farben berühren, mischen sie sich nach ihrer Deckung.
            let mix = |i: usize| ((c[i] as f32 * a + o[i] as f32 * b) / (a + b).max(1e-6) + 0.5) as u8;
            out.set(px, py, [mix(0), mix(1), mix(2), ((a + b) * 255.0 + 0.5) as u8]);
        }
    }
    (out, r.x0, r.y0)
}
