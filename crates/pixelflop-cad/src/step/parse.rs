//! Zerlegt eine STEP-Datei in ihre Einträge.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Ref(u32),
    Num(f64),
    Str(String),
    Enum(String),
    List(Vec<Val>),
    /// Wert mit Typangabe, etwa `LENGTH_MEASURE(1.)`.
    Typed(Box<Val>),
    None,
}
impl Val {
    pub fn id(&self) -> Option<u32> {
        if let Val::Ref(i) = self { Some(*i) } else { None }
    }
    pub fn num(&self) -> Option<f64> {
        match self {
            Val::Num(v) => Some(*v),
            Val::Typed(v) => v.num(),
            Val::List(l) if l.len() == 1 => l[0].num(),
            _ => None,
        }
    }
    pub fn list(&self) -> &[Val] {
        match self {
            Val::List(l) => l,
            Val::Typed(v) => v.list(),
            _ => &[],
        }
    }
    pub fn ids(&self) -> Vec<u32> {
        self.list().iter().filter_map(Val::id).collect()
    }
    pub fn nums(&self) -> Vec<f64> {
        self.list().iter().filter_map(Val::num).collect()
    }
    pub fn is(&self, e: &str) -> bool {
        matches!(self, Val::Enum(x) if x == e)
    }
    pub fn text(&self) -> &str {
        if let Val::Str(s) = self { s } else { "" }
    }
}
/// Ein Eintrag; zusammengesetzte haben mehrere Teile.
pub type Entity = Vec<(String, Vec<Val>)>;

struct Scan<'a> {
    d: &'a [u8],
    i: usize,
}
impl Scan<'_> {
    fn skip(&mut self) {
        loop {
            while self.d.get(self.i).is_some_and(u8::is_ascii_whitespace) {
                self.i += 1;
            }
            if !self.d[self.i.min(self.d.len())..].starts_with(b"/*") {
                return;
            }
            self.i = self.d[self.i..].windows(2).position(|w| w == b"*/").map_or(self.d.len(), |k| self.i + k + 2);
        }
    }
    fn peek(&mut self) -> u8 {
        self.skip();
        self.d.get(self.i).copied().unwrap_or(0)
    }
    fn eat(&mut self, c: u8) -> bool {
        let hit = self.peek() == c;
        self.i += usize::from(hit);
        hit
    }
    fn word(&mut self, ok: impl Fn(u8) -> bool) -> String {
        self.skip();
        let s = self.i;
        while self.d.get(self.i).is_some_and(|c| ok(*c)) {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.d[s..self.i]).into_owned()
    }
    fn name(&mut self) -> String {
        self.word(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'!').to_ascii_uppercase()
    }
    fn string(&mut self) -> String {
        let mut raw = vec![];
        self.i += 1;
        while let Some(c) = self.d.get(self.i) {
            self.i += 1;
            if *c == b'\'' {
                if self.d.get(self.i) != Some(&b'\'') {
                    break;
                }
                self.i += 1;
            }
            raw.push(*c);
        }
        decode(&String::from_utf8_lossy(&raw))
    }
    /// Werte bis zur schließenden Klammer; die öffnende ist schon gelesen.
    fn args(&mut self, deep: usize) -> Option<Vec<Val>> {
        let mut v = vec![];
        if self.eat(b')') {
            return Some(v);
        }
        loop {
            v.push(self.val(deep)?);
            if self.eat(b')') {
                return Some(v);
            }
            if !self.eat(b',') {
                return None;
            }
        }
    }
    fn val(&mut self, deep: usize) -> Option<Val> {
        if deep > 40 {
            return None;
        }
        Some(match self.peek() {
            b'#' => {
                self.i += 1;
                Val::Ref(self.word(|c| c.is_ascii_digit()).parse().ok()?)
            }
            b'\'' => Val::Str(self.string()),
            b'"' => {
                self.i += 1;
                self.word(|c| c != b'"');
                self.i += 1;
                Val::None
            }
            b'.' => {
                self.i += 1;
                let w = self.word(|c| c != b'.');
                self.i += 1;
                Val::Enum(w)
            }
            b'(' => {
                self.i += 1;
                Val::List(self.args(deep + 1)?)
            }
            b'$' | b'*' => {
                self.i += 1;
                Val::None
            }
            c if c.is_ascii_digit() || c == b'-' || c == b'+' => Val::Num(self.word(|c| c.is_ascii_digit() || b"+-.eE".contains(&c)).parse().ok().filter(|v: &f64| v.is_finite())?),
            c if c.is_ascii_alphabetic() => {
                self.name();
                if !self.eat(b'(') {
                    return None;
                }
                let mut a = self.args(deep + 1)?;
                Val::Typed(Box::new(if a.len() == 1 { a.remove(0) } else { Val::List(a) }))
            }
            _ => return None,
        })
    }
}
fn decode(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        let r = &rest[i..];
        let hex = |w: usize| -> Option<(String, usize)> {
            let end = r.find("\\X0\\")?;
            let h = r.get(4..end)?;
            let u: Vec<u32> = (0..h.len() / w).filter_map(|k| u32::from_str_radix(h.get(k * w..k * w + w)?, 16).ok()).collect();
            let t = if w == 4 { String::from_utf16_lossy(&u.iter().map(|v| *v as u16).collect::<Vec<_>>()) } else { u.iter().filter_map(|v| char::from_u32(*v)).collect() };
            Some((t, end + 4))
        };
        let (t, n) = if r.starts_with("\\X2\\") {
            hex(4).unwrap_or_default()
        } else if r.starts_with("\\X4\\") {
            hex(8).unwrap_or_default()
        } else if r.starts_with("\\X\\") {
            (r.get(3..5).and_then(|h| u8::from_str_radix(h, 16).ok()).map_or(String::new(), |c| char::from(c).to_string()), 5)
        } else if let Some(x) = r.strip_prefix("\\S\\") {
            let c = x.chars().next();
            (c.and_then(|c| u8::try_from(c).ok()).map_or(String::new(), |c| char::from(c | 0x80).to_string()), 3 + c.map_or(0, char::len_utf8))
        } else if r.starts_with("\\\\") {
            ("\\".into(), 2)
        } else {
            (String::new(), 1)
        };
        out.push_str(&t);
        rest = r.get(n.max(1)..).unwrap_or("");
    }
    out.push_str(rest);
    out
}
/// Alle Einträge des Datenteils. Unlesbare werden übersprungen.
pub fn parse(d: &[u8]) -> Option<HashMap<u32, Entity>> {
    let start = d.windows(5).position(|w| w == b"DATA;")? + 5;
    let mut s = Scan { d, i: start };
    let mut out = HashMap::new();
    loop {
        match s.peek() {
            b'#' => {
                let from = s.i;
                s.i += 1;
                let id = s.word(|c| c.is_ascii_digit()).parse::<u32>().ok();
                let mut e: Entity = vec![];
                let ok = s.eat(b'=') && {
                    if s.eat(b'(') {
                        loop {
                            if s.eat(b')') {
                                break true;
                            }
                            let n = s.name();
                            if n.is_empty() || !s.eat(b'(') {
                                break false;
                            }
                            match s.args(0) {
                                Some(a) => e.push((n, a)),
                                None => break false,
                            }
                        }
                    } else {
                        let n = s.name();
                        s.eat(b'(') && s.args(0).map(|a| e.push((n, a))).is_some()
                    }
                } && s.eat(b';');
                match (ok, id) {
                    (true, Some(id)) => _ = out.insert(id, e),
                    _ => {
                        // Bis zum nächsten Strichpunkt außerhalb von Texten.
                        s.i = from;
                        let mut quoted = false;
                        while let Some(c) = d.get(s.i) {
                            s.i += 1;
                            quoted ^= *c == b'\'';
                            if *c == b';' && !quoted {
                                break;
                            }
                        }
                    }
                }
            }
            0 => break,
            _ => {
                // Ende eines Abschnitts; danach kann ein weiterer Datenteil folgen.
                match d[s.i..].windows(5).position(|w| w == b"DATA;") {
                    Some(k) => s.i += k + 5,
                    None => break,
                }
            }
        }
    }
    (!out.is_empty()).then_some(out)
}
