//! Zahlen, die auch Formeln mit Parametern und Einheiten sein dürfen: `breite / 2 - 3 mm`.
//!
//! Gerechnet wird in Millimetern und Grad.

use crate::Error;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Angabe in einem Feld, so wie sie getippt wurde.
#[derive(Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "Raw", into = "String")]
pub struct Num(pub String);

#[derive(Deserialize)]
#[serde(untagged)]
enum Raw {
    Text(String),
    Value(f64),
}
impl From<Raw> for Num {
    fn from(r: Raw) -> Self {
        match r {
            Raw::Text(s) => Num(s),
            Raw::Value(v) => v.into(),
        }
    }
}
impl From<Num> for String {
    fn from(n: Num) -> Self {
        RENAME.with_borrow(|r| r.as_ref().map(|(a, b)| rename(&n.0, a, b))).unwrap_or(n.0)
    }
}
thread_local! {
    /// Während eines Umbenennens gesetzt: So erreicht der Weg über Serde jede Formel im Modell, aber keine Namen und Texte.
    static RENAME: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
}
/// Kopie eines Werts, in deren Formeln ein Parameter anders heißt.
pub fn renamed<T: Serialize + serde::de::DeserializeOwned>(v: &T, from: &str, to: &str) -> Option<T> {
    RENAME.set(Some((from.into(), to.into())));
    let r = serde_json::to_value(v);
    RENAME.set(None);
    serde_json::from_value(r.ok()?).ok()
}
impl From<f64> for Num {
    fn from(v: f64) -> Self {
        Num(show(v))
    }
}
impl From<&str> for Num {
    fn from(v: &str) -> Self {
        Num(v.into())
    }
}
impl Num {
    pub fn get(&self, v: &Vars) -> Result<f64, Error> {
        eval(&self.0, v)
    }
    /// Steht hier nur eine Zahl?
    pub fn plain(&self) -> Option<f64> {
        eval(&self.0, &Vars::default()).ok()
    }
}
/// Kurze Schreibweise ohne überflüssige Nullen.
pub fn show(v: f64) -> String {
    let v = if v.abs() < 5e-7 { 0.0 } else { v };
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub expr: Num,
    #[serde(default)]
    pub note: String,
}

/// Ausgerechnete Parameter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vars(pub HashMap<String, f64>);

impl Vars {
    /// Rechnet alle Parameter aus, auch wenn sie sich aufeinander beziehen. Zu jedem gehört sein Fehler.
    pub fn of(list: &[Param]) -> (Vars, Vec<Option<Error>>) {
        let mut v = Vars::default();
        let mut errs: Vec<Option<Error>> = vec![None; list.len()];
        let mut open: Vec<usize> = (0..list.len()).collect();
        // Jede Runde löst, was nur noch Bekanntes braucht. Ein Kreis bleibt übrig.
        loop {
            let before = open.len();
            open.retain(|i| match list[*i].expr.get(&v) {
                Ok(x) => {
                    v.0.insert(list[*i].name.clone(), x);
                    errs[*i] = None;
                    false
                }
                Err(e) => {
                    errs[*i] = Some(e);
                    true
                }
            });
            if open.len() == before {
                return (v, errs);
            }
        }
    }
}

pub fn valid_name(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && s.chars().all(|c| c.is_alphanumeric() || c == '_') && unit(s).is_none() && !matches!(s, "pi" | "e")
}
fn unit(s: &str) -> Option<f64> {
    Some(match s {
        "mm" | "deg" | "°" => 1.0,
        "cm" => 10.0,
        "m" => 1000.0,
        "um" | "µm" => 0.001,
        "in" | "\"" => 25.4,
        "ft" => 304.8,
        "rad" => 180.0 / std::f64::consts::PI,
        _ => return None,
    })
}

struct P<'a> {
    s: Vec<char>,
    i: usize,
    v: &'a Vars,
    deep: usize,
}
pub fn eval(s: &str, v: &Vars) -> Result<f64, Error> {
    let mut p = P { s: s.chars().collect(), i: 0, v, deep: 0 };
    let r = p.sum()?;
    p.skip();
    if p.i < p.s.len() || !r.is_finite() {
        return Err(Error::Formula(s.trim().into()));
    }
    Ok(r)
}
impl P<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: char) -> bool {
        self.skip();
        let hit = self.s.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }
    fn bad(&self) -> Error {
        Error::Formula(self.s.iter().collect::<String>().trim().into())
    }
    fn sum(&mut self) -> Result<f64, Error> {
        self.deep += 1;
        if self.deep > 64 {
            return Err(self.bad());
        }
        let mut a = self.product()?;
        loop {
            if self.eat('+') {
                a += self.product()?;
            } else if self.eat('-') || self.eat('−') {
                a -= self.product()?;
            } else {
                self.deep -= 1;
                return Ok(a);
            }
        }
    }
    fn product(&mut self) -> Result<f64, Error> {
        let mut a = self.sign()?;
        loop {
            if self.eat('*') || self.eat('×') {
                a *= self.sign()?;
            } else if self.eat('/') {
                a /= self.sign()?;
            } else if self.eat('%') {
                a = a.rem_euclid(self.sign()?);
            } else {
                return Ok(a);
            }
        }
    }
    fn sign(&mut self) -> Result<f64, Error> {
        let mut k = 1.0;
        while self.eat('-') || self.eat('−') {
            k = -k;
        }
        let a = self.atom()?;
        let a = if self.eat('^') { a.powf(self.sign()?) } else { a };
        Ok(a * k)
    }
    fn word(&mut self) -> String {
        let a = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            self.i += 1;
        }
        self.s[a..self.i].iter().collect()
    }
    fn atom(&mut self) -> Result<f64, Error> {
        self.skip();
        let Some(&c) = self.s.get(self.i) else { return Err(self.bad()) };
        if self.eat('(') {
            let a = self.sum()?;
            return if self.eat(')') { Ok(a) } else { Err(self.bad()) };
        }
        if c.is_ascii_digit() || c == '.' || c == ',' {
            let a = self.i;
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
                self.i += 1;
            }
            // Deutsches Komma gilt wie ein Punkt. In Funktionen trennt das Semikolon.
            let t: String = self.s[a..self.i].iter().map(|c| if *c == ',' { '.' } else { *c }).collect();
            let n: f64 = t.parse().map_err(|_| self.bad())?;
            self.skip();
            if let Some(q) = self.s.get(self.i).filter(|c| matches!(c, '°' | '"')) {
                let k = unit(&q.to_string()).unwrap_or(1.0);
                self.i += 1;
                return Ok(n * k);
            }
            let back = self.i;
            let w = self.word();
            return match unit(&w) {
                Some(k) => Ok(n * k),
                None => {
                    self.i = back;
                    if w.is_empty() { Ok(n) } else { Err(self.bad()) }
                }
            };
        }
        let w = self.word();
        if w.is_empty() {
            return Err(self.bad());
        }
        if self.eat('(') {
            let mut a = vec![self.sum()?];
            while self.eat(';') {
                a.push(self.sum()?);
            }
            if !self.eat(')') {
                return Err(self.bad());
            }
            return Ok(match (w.as_str(), a.as_slice()) {
                ("sqrt", [x]) => x.sqrt(),
                ("abs", [x]) => x.abs(),
                ("sin", [x]) => x.to_radians().sin(),
                ("cos", [x]) => x.to_radians().cos(),
                ("tan", [x]) => x.to_radians().tan(),
                ("asin", [x]) => x.asin().to_degrees(),
                ("acos", [x]) => x.acos().to_degrees(),
                ("atan", [x]) => x.atan().to_degrees(),
                ("atan2", [y, x]) => y.atan2(*x).to_degrees(),
                ("round", [x]) => x.round(),
                ("floor", [x]) => x.floor(),
                ("ceil", [x]) => x.ceil(),
                ("min", [x, r @ ..]) => r.iter().fold(*x, |a, b| a.min(*b)),
                ("max", [x, r @ ..]) => r.iter().fold(*x, |a, b| a.max(*b)),
                _ => return Err(self.bad()),
            });
        }
        if let Some(x) = self.v.0.get(&w) {
            return Ok(*x);
        }
        match w.as_str() {
            "pi" => Ok(std::f64::consts::PI),
            "e" => Ok(std::f64::consts::E),
            _ => Err(Error::Unknown(w)),
        }
    }
}

/// Ersetzt einen Parameternamen in einer Formel.
pub fn rename(s: &str, from: &str, to: &str) -> String {
    let (mut o, mut w) = (String::new(), String::new());
    let mut digit = false;
    for c in s.chars().chain(['\0']) {
        if c.is_alphanumeric() || c == '_' {
            if w.is_empty() {
                digit = c.is_ascii_digit();
            }
            w.push(c);
            continue;
        }
        o.push_str(if w == from && !digit { to } else { &w });
        w.clear();
        if c != '\0' {
            o.push(c);
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas() {
        let p = |n: &str, e: &str| Param { name: n.into(), expr: e.into(), note: String::new() };
        let (v, e) = Vars::of(&[p("b", "a * 2"), p("a", "1 cm + 2,5"), p("x", "y"), p("y", "x + 1")]);
        assert!(e[0].is_none() && e[1].is_none() && e[2].is_some() && e[3].is_some());
        for (s, want) in [("b", 25.0), ("-2^2", -4.0), ("2 * (3 + 4) / 7", 2.0), ("1 in", 25.4), ("sin(30)", 0.5), ("max(1; 5; 3)", 5.0), ("90°", 90.0), ("a/2-1mm", 5.25), ("pi rad", f64::NAN), ("7 % 4", 3.0)] {
            match eval(s, &v) {
                Ok(x) => assert!((x - want).abs() < 1e-9, "{s} = {x}"),
                Err(_) => assert!(want.is_nan(), "{s}"),
            }
        }
        for s in ["", "1 +", "foo", "1/0", "(1", "1 2", "3 apples"] {
            assert!(eval(s, &v).is_err(), "{s}");
        }
        assert_eq!(rename("a + ab * a - 2a", "a", "len"), "len + ab * len - 2a");
        assert_eq!(show(12.5), "12.5");
        assert_eq!(show(-0.0000001), "0");
        assert!(valid_name("breite_2") && !valid_name("2x") && !valid_name("mm"));
        assert_eq!(serde_json::from_str::<Num>("4.5").unwrap(), Num("4.5".into()));
    }
}
