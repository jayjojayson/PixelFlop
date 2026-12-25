//! Bausteine als Skript: Ein kleines Programm in Rhai baut aus Maßen einen Körper.
//!
//! Der Kopf der Datei beschreibt in Zeilen mit `//@`, was es gibt und welche Angaben dazugehören.
//! Skripte rechnen nur. Sie sehen weder Dateien noch Netz noch Uhr und haben feste Grenzen,
//! denn sie stecken auch in Modellen von anderen und laufen dort schon beim Öffnen.

use crate::Error;
use crate::expr::{Num, Vars, show};
use crate::gears::{Gear, GearKind};
use crate::make::{Loop, Prim, Region, Wire, coil, primitive, prism, revolve, thread_rod};
use crate::math::*;
use crate::solid::{Name, Op, Solid, boolean, hull_mesh, unite};
use rhai::{AST, Array, Dynamic, Engine, EvalAltResult, FLOAT, Map as Table, Position, Scope};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Größer darf ein Skript nicht sein.
pub const LIMIT: usize = 256 << 10;
const TRIS: usize = 400_000;
const PARTS: u32 = 3000;
const TIME: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Vorgabe, kleinster und größter Wert, Einheit; `whole` erlaubt nur ganze Zahlen.
    Number { v: f64, min: f64, max: f64, unit: String, whole: bool },
    Switch(bool),
    Choice(Vec<String>),
    Text(String),
    Color([u8; 3]),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub key: String,
    pub name: String,
    pub input: Input,
}
/// Ein Befehl für Bilder oder ein Baustein für den 3D-Bereich.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Name der Funktion im Skript.
    pub key: String,
    pub name: String,
    pub brick: bool,
    pub fields: Vec<Field>,
}
/// Kopf einer Erweiterung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    pub name: String,
    pub version: String,
    pub author: String,
    pub about: String,
    /// Möchte Dateien öffnen und speichern; gefragt wird trotzdem jedes Mal.
    pub files: bool,
    pub entries: Vec<Entry>,
}

fn script(line: usize, what: &str) -> Error {
    Error::Script(if line > 0 { format!("{line}: {what}") } else { what.into() })
}
fn word(s: &str) -> bool {
    s.len() <= 40 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
/// Anzeigetexte ohne Steuerzeichen und nicht endlos.
fn tidy(s: &str, n: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(n).collect()
}
impl Input {
    fn read(p: &[&str]) -> Option<Input> {
        let v = *p.first()?;
        if v == "true" || v == "false" {
            return Some(Input::Switch(v == "true"));
        }
        if let Some(t) = v.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
            return Some(Input::Text(tidy(t, 500)));
        }
        if let Some(h) = v.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii()) {
            let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
            return Some(Input::Color([c(0)?, c(2)?, c(4)?]));
        }
        if let Ok(n) = v.parse::<f64>() {
            let (a, b) = p.get(1).and_then(|r| r.split_once("..")).map_or(Some((-1e6, 1e6)), |(a, b)| Some((a.trim().parse().ok()?, b.trim().parse().ok()?)))?;
            // Eine ganze Vorgabe ohne Einheit ist eine Anzahl.
            let unit = tidy(p.get(2).copied().unwrap_or_default(), 8);
            return (a <= n && n <= b && [a, b, n].iter().all(|x| x.is_finite())).then(|| Input::Number { v: n, min: a, max: b, whole: unit.is_empty() && !v.contains('.'), unit });
        }
        let l: Vec<String> = v.split('/').map(|x| tidy(x, 40)).filter(|x| !x.is_empty()).collect();
        (l.len() > 1).then_some(Input::Choice(l))
    }
    /// Vorgabe als Zahl, wie sie in einem Schritt steht.
    pub fn num(&self) -> Num {
        match self {
            Input::Number { v, .. } => show(*v).as_str().into(),
            Input::Switch(b) => u8::from(*b).to_string().as_str().into(),
            _ => "0".into(),
        }
    }
}
impl Head {
    /// Liest die Zeilen, die mit `//@` beginnen.
    pub fn read(code: &str) -> Result<Head, Error> {
        if code.len() > LIMIT {
            return Err(Error::ScriptLimit);
        }
        let mut h = Head::default();
        for (i, l) in code.lines().enumerate() {
            let Some(l) = l.trim_start().strip_prefix("//@") else { continue };
            let bad = || script(i + 1, l.trim());
            let (k, v) = l.split_once(':').ok_or_else(bad)?;
            let p: Vec<&str> = v.split('|').map(str::trim).collect();
            let label = |i: usize| tidy(p.get(i).filter(|s| !s.is_empty()).unwrap_or(&p[0]), 60);
            match k.trim() {
                "name" => h.name = tidy(v, 60),
                "version" => h.version = tidy(v, 20),
                "author" => h.author = tidy(v, 60),
                "about" => h.about = tidy(&format!("{} {}", h.about, v), 600),
                "files" => h.files = v.trim() == "ask",
                k @ ("command" | "brick") if word(p[0]) && h.entries.len() < 60 && h.entries.iter().all(|e| e.key != p[0]) => {
                    h.entries.push(Entry { key: p[0].into(), name: label(1), brick: k == "brick", fields: vec![] });
                }
                "param" if word(p[0]) => {
                    let e = h.entries.last_mut().ok_or_else(bad)?;
                    let input = Input::read(p.get(2..).unwrap_or_default()).ok_or_else(bad)?;
                    let fits = !e.brick || matches!(input, Input::Number { .. } | Input::Switch(_) | Input::Choice(_));
                    if !fits || e.fields.len() >= 60 || e.fields.iter().any(|f| f.key == p[0]) {
                        return Err(bad());
                    }
                    e.fields.push(Field { key: p[0].into(), name: label(1), input });
                }
                _ => return Err(bad()),
            }
        }
        if h.name.is_empty() || h.entries.is_empty() {
            return Err(Error::ScriptHead);
        }
        Ok(h)
    }
    pub fn brick(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.brick && e.key == key)
    }
}

/// Was Bausteine und Befehle gemeinsam dürfen: rechnen, mehr nicht.
pub fn fence(e: &mut Engine) {
    e.set_module_resolver(rhai::module_resolvers::DummyModuleResolver::new());
    e.disable_symbol("eval");
    e.set_max_expr_depths(128, 64);
    e.set_max_call_levels(48);
    e.set_max_string_size(1 << 20);
    e.set_max_array_size(100_000);
    e.set_max_map_size(10_000);
    e.set_max_variables(2000);
    e.set_max_functions(500);
}
/// Übersetzt das Skript und prüft, ob es jede angekündigte Funktion gibt.
pub fn compile(e: &Engine, code: &str, head: &Head) -> Result<AST, Error> {
    let ast = e.compile(code).map_err(|e| script(0, &e.to_string()))?;
    match head.entries.iter().find(|x| !ast.iter_functions().any(|f| f.name == x.key && f.params.len() == 1)) {
        Some(x) => Err(script(0, &format!("fn {}(p)", x.key))),
        None => Ok(ast),
    }
}

type Out<T> = Result<T, Box<EvalAltResult>>;
/// Körper im Skript.
#[derive(Clone)]
struct Body(Arc<Solid>);

fn halt() -> Box<EvalAltResult> {
    EvalAltResult::ErrorTerminated(Dynamic::UNIT, Position::NONE).into()
}
fn num(d: &Dynamic) -> Out<f64> {
    let v = d.as_float().or_else(|_| d.as_int().map(|i| i as f64)).map_err(|t| format!("number expected, not {t}"))?;
    if v.is_finite() && v.abs() < 1e6 { Ok(v) } else { Err("number out of range".into()) }
}
fn point(d: &Dynamic) -> Out<V2> {
    let a = d.as_array_ref().map_err(|_| "point [x, y] expected")?;
    match &a[..] {
        [x, y] => Ok([num(x)?, num(y)?]),
        _ => Err("point [x, y] expected".into()),
    }
}
fn outline(a: &Array) -> Out<Loop> {
    let mut p: Vec<V2> = a.iter().map(point).collect::<Out<_>>()?;
    p.dedup_by(|a, b| dist2(*a, *b) < 1e-6);
    while p.len() > 1 && dist2(p[0], p[p.len() - 1]) < 1e-6 {
        p.pop();
    }
    if p.len() < 3 || area2(&p).abs() < 1e-6 || p.len() > 5000 || crosses(&p) { Err("this outline encloses no area or crosses itself".into()) } else { Ok(Loop::polygon(p)) }
}
use crate::make::area2;
fn crosses(p: &[V2]) -> bool {
    let n = p.len();
    let side = |a: V2, b: V2, c: V2| cross2(sub2(b, a), sub2(c, a));
    n <= 1500 && (0..n).any(|i| {
        let (a, b) = (p[i], p[(i + 1) % n]);
        (i + 2..n).filter(|j| (j + 1) % n != i).any(|j| {
            let (c, d) = (p[j], p[(j + 1) % n]);
            side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
        })
    })
}

/// Zählt mit, wie viel schon gebaut wurde, und gibt jeder Fläche einen eigenen, wiederkehrenden Namen.
struct Shop {
    feat: u32,
    count: Cell<u32>,
    end: Instant,
}
impl Shop {
    fn put(&self, r: Result<Solid, Error>) -> Out<Body> {
        let n = self.count.get() + 1;
        self.count.set(n);
        let mut s = r.map_err(|e| e.message(false))?;
        if n > PARTS || s.tris.len() > TRIS || Instant::now() > self.end {
            return Err(halt());
        }
        if s.is_empty() {
            return Err("nothing is left of the body".into());
        }
        s.faces.iter_mut().filter(|f| f.name.copy == 0).for_each(|f| f.name.copy = n);
        Ok(Body(Arc::new(s)))
    }
    /// Verschobene Kopien bekommen neue Namen, damit sie sich von der Vorlage unterscheiden.
    fn map(&self, b: &Body, m: &Map) -> Out<Body> {
        let n = self.count.get() + 1;
        self.put(Ok(b.0.mapped(m, |x: Name| Name { copy: x.copy.wrapping_mul(8191).wrapping_add(n).max(1), ..x })))
    }
}

macro_rules! numbers {
    ($e:ident, $shop:ident, $($name:literal ($($a:ident),+) = |$f:ident| $make:expr;)*) => {
        $({
            let s = $shop.clone();
            $e.register_fn($name, move |$($a: Dynamic),+| -> Out<Body> {
                $(let $a = num(&$a)?;)+
                let $f = s.feat;
                s.put($make)
            });
        })*
    };
}

fn engine(feat: u32) -> Engine {
    let mut e = Engine::new();
    fence(&mut e);
    e.set_max_operations(20_000_000);
    let end = Instant::now() + TIME;
    e.on_progress(move |n| (n % 4096 == 0 && Instant::now() > end).then_some(Dynamic::UNIT));
    // Ausgaben hätten hier keinen Platz, und eine Uhr machte das Ergebnis vom Zufall abhängig.
    e.on_print(|_| {});
    e.on_debug(|_, _, _| {});
    e.disable_symbol("timestamp");
    e.register_type_with_name::<Body>("Body");
    let shop = Rc::new(Shop { feat, count: Cell::new(0), end });
    let flat = |p, v| move |f| primitive(p, v, &Frame::XY, f);
    numbers! { e, shop,
        "box" (x, y, z) = |f| flat(Prim::Box, [x, y, z])(f);
        "cylinder" (d, h) = |f| flat(Prim::Cylinder, [d, h, 0.0])(f);
        "cone" (d, top, h) = |f| flat(Prim::Cone, [d, top, h])(f);
        "sphere" (d) = |f| flat(Prim::Sphere, [d, 0.0, 0.0])(f);
        "torus" (d, thick) = |f| flat(Prim::Torus, [d, thick, 0.0])(f);
        "prism" (n, wide, h) = |f| flat(Prim::Prism, [n, wide, h])(f);
        "wedge" (x, y, z) = |f| flat(Prim::Wedge, [x, y, z])(f);
        "tube" (d, inner, h) = |f| flat(Prim::Tube, [d, inner, h])(f);
        "coil" (d, pitch, turns, wire) = |f| if turns > 300.0 { Err(Error::Count) } else { coil(&Frame::XY, d, pitch, turns, Wire::default(), wire, f) };
        "threaded" (d, pitch, h) = |f| if pitch < 0.1 || h / pitch > 300.0 { Err(Error::Count) } else { thread_rod(&Frame::XY, d, pitch, false, [0.0, h], f) };
        "gear" (m, z, wide) = |f| if z > 400.0 { Err(Error::Count) } else { Gear { kind: GearKind::Spur, m, z: z.max(0.0) as usize, width: wide, angle: 20.0, helix: 0.0, double: false, bore: 0.0, play: 0.0 }.solid(&Frame::XY, f) };
    }
    let s = shop.clone();
    e.register_fn("extrude", move |a: Array, h: Dynamic| -> Out<Body> { s.put(prism(&Region::new(outline(&a)?, vec![]), &Frame::XY, [0.0, num(&h)?], 0.0, s.feat)) });
    let s = shop.clone();
    e.register_fn("extrude", move |a: Array, h: Dynamic, taper: Dynamic| -> Out<Body> { s.put(prism(&Region::new(outline(&a)?, vec![]), &Frame::XY, [0.0, num(&h)?], num(&taper)?, s.feat)) });
    // Der Umriss liegt in der Ebene aus Abstand zur Achse und Höhe.
    let lathe = Frame { o: [0.0; 3], x: [1.0, 0.0, 0.0], y: [0.0, 0.0, 1.0] };
    let s = shop.clone();
    e.register_fn("revolve", move |a: Array| -> Out<Body> { s.put(revolve(&Region::new(outline(&a)?, vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, 360.0, s.feat)) });
    let s = shop.clone();
    e.register_fn("revolve", move |a: Array, w: Dynamic| -> Out<Body> { s.put(revolve(&Region::new(outline(&a)?, vec![]), &lathe, [0.0; 2], [0.0, 1.0], 0.0, num(&w)?, s.feat)) });
    for (n, op) in [("+", Op::Join), ("-", Op::Cut), ("&", Op::Intersect)] {
        let s = shop.clone();
        e.register_fn(n, move |a: Body, b: Body| -> Out<Body> { s.put(boolean(&a.0, &b.0, op)) });
    }
    let s = shop.clone();
    e.register_fn("join", move |a: Array| -> Out<Body> {
        let l: Vec<Arc<Solid>> = a.into_iter().map(|b| b.try_cast::<Body>().map(|b| b.0).ok_or_else(|| "list of bodies expected".into())).collect::<Out<_>>()?;
        s.put(unite(&l))
    });
    let s = shop.clone();
    e.register_fn("hull", move |a: Array| -> Out<Body> {
        let mut p = vec![];
        for b in a {
            p.extend_from_slice(&b.try_cast::<Body>().ok_or("list of bodies expected")?.0.verts);
        }
        let (v, t) = hull_mesh(&p);
        s.put(Solid::from_soup(v, t, s.feat))
    });
    let s = shop.clone();
    e.register_fn("move", move |b: Body, x: Dynamic, y: Dynamic, z: Dynamic| s.map(&b, &Map::shift([num(&x)?, num(&y)?, num(&z)?])));
    for (i, (turn, flip)) in [("rotate_x", "mirror_x"), ("rotate_y", "mirror_y"), ("rotate_z", "mirror_z")].into_iter().enumerate() {
        let mut k = [0.0; 3];
        k[i] = 1.0;
        let s = shop.clone();
        e.register_fn(turn, move |b: Body, a: Dynamic| s.map(&b, &Map::turn([0.0; 3], k, num(&a)?.to_radians())));
        let s = shop.clone();
        e.register_fn(flip, move |b: Body| s.map(&b, &Map::mirror([0.0; 3], k)));
    }
    let s = shop.clone();
    e.register_fn("scale", move |b: Body, x: Dynamic, y: Dynamic, z: Dynamic| {
        let k = [num(&x)?, num(&y)?, num(&z)?];
        if k.iter().any(|k| *k < 1e-4) { Err("scale must be greater than zero".into()) } else { s.map(&b, &Map::scale(k, [0.0; 3])) }
    });
    e.register_get("size", |b: &mut Body| -> Array { b.0.bounds().size().map(Dynamic::from).to_vec() });
    e.register_get("center", |b: &mut Body| -> Array { b.0.bounds().center().map(Dynamic::from).to_vec() });
    e.register_get("volume", |b: &mut Body| b.0.mass().volume as FLOAT);
    e
}

/// Prüft ein Skript, ohne es auszuführen.
pub fn check(code: &str) -> Result<Head, Error> {
    let h = Head::read(code)?;
    let mut e = Engine::new();
    fence(&mut e);
    compile(&e, code, &h)?;
    Ok(h)
}

/// Baut den Körper eines Bausteins, stehend auf dem Nullpunkt.
pub fn build(code: &str, key: &str, values: &BTreeMap<String, Num>, vars: &Vars, feat: u32) -> Result<Solid, Error> {
    let head = Head::read(code)?;
    let entry = head.brick(key).ok_or(Error::ScriptHead)?;
    let mut p = Table::new();
    for f in &entry.fields {
        let v = values.get(&f.key).cloned().unwrap_or_else(|| f.input.num()).get(vars)?;
        let d = match &f.input {
            Input::Number { min, max, whole, .. } => {
                if v < *min - 1e-9 || v > *max + 1e-9 {
                    return Err(script(0, &format!("{}: {} … {}", f.name, show(*min), show(*max))));
                }
                if *whole { Dynamic::from(v.round() as i64) } else { Dynamic::from(v) }
            }
            Input::Switch(_) => Dynamic::from(v != 0.0),
            Input::Choice(l) => l.get(v.max(0.0) as usize).ok_or(Error::Count)?.clone().into(),
            Input::Text(_) | Input::Color(_) => continue,
        };
        p.insert(f.key.as_str().into(), d);
    }
    let e = engine(feat);
    let ast = compile(&e, code, &head)?;
    let r: Dynamic = e.call_fn_with_options(rhai::CallFnOptions::new().eval_ast(false), &mut Scope::new(), &ast, key, (p,)).map_err(|e| match e.unwrap_inner() {
        EvalAltResult::ErrorTerminated(..) | EvalAltResult::ErrorTooManyOperations(..) | EvalAltResult::ErrorDataTooLarge(..) | EvalAltResult::ErrorStackOverflow(..) => Error::ScriptLimit,
        EvalAltResult::ErrorRuntime(v, _) => script(0, &tidy(&v.to_string(), 300)),
        _ => script(0, &tidy(&e.to_string(), 300)),
    })?;
    let b = r.try_cast::<Body>().ok_or_else(|| script(0, &format!("{key}: Body?")))?;
    Ok((*b.0).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Das Beispiel aus der Anleitung muss laufen.
    #[test]
    fn the_guide_is_right() {
        let doc = include_str!("../../../docs/ERWEITERUNGEN.md").replace('\r', "");
        let code = doc.split("```rust\n").nth(1).unwrap().split("```").next().unwrap();
        assert_eq!(check(code).unwrap().entries.len(), 2);
        let s = build(code, "scheibe", &BTreeMap::new(), &Vars::default(), 1).unwrap();
        assert!((s.mass().volume - std::f64::consts::PI * (25.0 - 2.7 * 2.7)).abs() < 0.3, "{}", s.mass().volume);
    }

    const CLIP: &str = r#"
//@ name: Halter
//@ version: 1.2
//@ brick: clip | Kabelhalter
//@ param: d | Kabel | 6.0 | 1..40 | mm
//@ param: n | Anzahl | 3 | 1..20
//@ param: foot | Mit Fuß | true
//@ param: form | Form | rund/eckig
fn one(p) { let b = tube(p.d + 4, p.d, 10); if p.form == "eckig" { b = (box(p.d + 4, p.d + 4, 10) - cylinder(p.d, 20).move(0, 0, -5)); } b }
fn clip(p) {
    let all = [];
    for i in 0..p.n { all.push(one(p).move(i * (p.d + 3), 0, 0)); }
    if p.foot { all.push(box(p.n * (p.d + 3), 3, 10).move((p.n - 1) * (p.d + 3) / 2, -p.d / 2 - 2, 0)); }
    join(all)
}
"#;
    fn with(l: &[(&str, &str)]) -> BTreeMap<String, Num> {
        l.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()
    }

    #[test]
    fn scripts_build_bodies() {
        let h = check(CLIP).unwrap();
        assert_eq!((h.name.as_str(), h.version.as_str(), h.entries.len(), h.entries[0].fields.len()), ("Halter", "1.2", 1, 4));
        assert_eq!(h.entries[0].fields[1].input, Input::Number { v: 3.0, min: 1.0, max: 20.0, unit: String::new(), whole: true });
        let s = build(CLIP, "clip", &with(&[]), &Vars::default(), 7).unwrap();
        s.check().unwrap();
        assert_eq!(s.parts(), 1);
        assert!((s.bounds().size()[0] - 28.0).abs() < 0.1, "{:?}", s.bounds());
        assert!(s.faces.iter().all(|f| f.name.feat == 7));
        // Gleiche Angaben ergeben gleiche Namen, damit spätere Schritte ihre Flächen wiederfinden.
        let names = |s: &Solid| s.faces.iter().map(|f| f.name).collect::<Vec<_>>();
        assert_eq!(names(&s), names(&build(CLIP, "clip", &with(&[]), &Vars::default(), 7).unwrap()));
        let q = build(CLIP, "clip", &with(&[("form", "1"), ("n", "1"), ("foot", "0"), ("d", "4 + 4")]), &Vars::default(), 7).unwrap();
        assert!((q.mass().volume - (12.0 * 12.0 - PI * 16.0) * 10.0).abs() < 5.0, "{}", q.mass().volume);
        assert!(matches!(build(CLIP, "clip", &with(&[("n", "50")]), &Vars::default(), 7), Err(Error::Script(_))));
    }

    #[test]
    fn scripts_stay_in_their_fence() {
        let run = |body: &str| build(&format!("//@ name: x\n//@ brick: a | A\nfn a(p) {{ {body} }}"), "a", &with(&[]), &Vars::default(), 1).map(|_| ());
        assert_eq!(run("loop {}"), Err(Error::ScriptLimit));
        assert_eq!(run("let b = box(1, 1, 1); for i in 0..100000 { b = b.move(1, 0, 0); } b"), Err(Error::ScriptLimit));
        assert_eq!(run("let s = \"x\"; loop { s += s; }"), Err(Error::ScriptLimit));
        for bad in ["eval(\"1\")", "import \"x\" as y; box(1,1,1)", "timestamp()", "open_file(\"x\")", "42", "box(1, 1, -1)", "box(1, 1, 1) - box(3, 3, 3).move(0, 0, -1)", "extrude([[0,0],[2,2],[2,0],[0,2]], 3)", "throw \"zu klein\""] {
            assert!(matches!(run(bad), Err(Error::Script(_))), "{bad}: {:?}", run(bad));
        }
        assert_eq!(run("throw \"zu klein\""), Err(Error::Script("zu klein".into())));
        for bad in ["", "//@ name: x", "//@ name: x\n//@ brick: a b | A", "//@ name: x\n//@ brick: a | A", "//@ name: x\n//@ wish: a", "//@ name: x\n//@ brick: a | A\n//@ param: t | T | \"Text\"\nfn a(p) {}"] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_shape_works() {
        let c = "//@ name: x\n//@ brick: a | A\nfn a(p) { let l = [box(9,8,7), cylinder(5,6), cone(8,2,5), sphere(9), torus(20,4), prism(6,10,4), wedge(5,5,5), tube(9,5,4), coil(20,4,3,2), threaded(8,1.25,10), gear(2,20,6), extrude([[0,0],[9,0],[0,9]],3), extrude([[0,0],[9,0],[9,9],[0,9]],3,5), revolve([[2,0],[5,0],[5,4]]), revolve([[2,0],[5,0],[5,4]],90), hull([sphere(4), sphere(4).move(9,0,0)]), box(4,4,4) & sphere(5), box(3,3,3).rotate_x(30).rotate_y(10).rotate_z(5).mirror_x().scale(1,2,3)];
            let x = 0; let all = []; for b in l { all.push(b.move(x, 0, 0)); x += 60; } if all[0].size[0] != 9.0 || all[0].center[2] != 3.5 || box(2,2,2).volume != 8.0 { throw \"size\"; } join(all) }";
        let s = build(c, "a", &with(&[]), &Vars::default(), 1).unwrap();
        s.check().unwrap();
        assert_eq!(s.parts(), 18);
    }
}
