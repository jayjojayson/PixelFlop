//! Fertige Beispiele für die Hilfe und die Einführung. Sie entstehen aus denselben Aufrufen, die auch Skripte verwenden.

use crate::app::App;
use crate::cad::cmd::CadCmd;
use crate::icons::Icon;
use crate::lang::t;
use crate::mcp;
use crate::remote::Res;
use crate::tools::Tool;
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sample {
    Poster,
    Select,
    Part,
    Vase,
    House,
}
impl Sample {
    pub const ALL: [Sample; 5] = [Sample::Poster, Sample::Select, Sample::Part, Sample::Vase, Sample::House];
    pub fn name(self) -> &'static str {
        match self {
            Sample::Poster => t("Plakat mit Ebenen", "Poster with Layers"),
            Sample::Select => t("Malen in einer Auswahl", "Painting in a Selection"),
            Sample::Part => t("Halterung mit Parametern", "Bracket with Parameters"),
            Sample::Vase => t("Vase mit Oberfläche und Beschriftung", "Vase with Surface and Labels"),
            Sample::House => t("Haus mit zwei Geschossen", "House with Two Storeys"),
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Sample::Poster => t("Formen, Text, ein Pinselstrich und eine Farbkorrektur, jede auf ihrer Ebene", "Shapes, text, a brush stroke and a color correction, each on its own layer"),
            Sample::Select => t("Ein Kreis ist ausgewählt, der Pinsel liegt bereit", "A circle is selected and the brush is ready"),
            Sample::Part => t("Ein Teil zum Drucken, das mit drei Maßen seine Größe ändert", "A part for printing that changes its size with three dimensions"),
            Sample::Vase => t("Ein gedrehter Körper, bereit zum Rendern", "A turned body, ready to render"),
            Sample::House => t("Wände, Decke, Treppe, Möbel und Dach", "Walls, slab, stairs, furniture and a roof"),
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Sample::Poster => Icon::Pages,
            Sample::Select => Icon::Brush,
            Sample::Part => Icon::CadBox,
            Sample::Vase => Icon::CadRevolve,
            Sample::House => Icon::CadRoof,
        }
    }
}

/// Ruft Werkzeuge für ein Dokument auf und reicht dessen Nummer weiter.
struct Maker<'a> {
    app: &'a mut App,
    /// Name und Wert der Angabe, die das Dokument nennt.
    doc: (&'static str, Value),
}
impl<'a> Maker<'a> {
    fn new(app: &'a mut App, name: &str, mut args: Value, key: &'static str) -> Res<Self> {
        args["name"] = json!(title(name));
        mcp::exec(app, if key == "model" { "new_model" } else { "new_image" }, args)?;
        let id = if key == "model" { app.m().map(|d| d.uid) } else { app.d().map(|d| d.uid) };
        Ok(Maker { doc: (key, json!(id.ok_or("")?)), app })
    }
    fn go(&mut self, tool: &str, mut args: Value) -> Res<()> {
        args[self.doc.0] = self.doc.1.clone();
        mcp::exec(self.app, tool, args).map(|_| ())
    }
    /// Benennt die gerade entstandene Ebene.
    fn call(&mut self, name: &str) {
        if let Some(l) = self.app.dm().and_then(|d| d.doc.active_mut()) {
            l.name = name.into();
        }
    }
    /// Legt einen Schritt im Modell an und gibt seine Nummer zurück.
    fn step(&mut self, v: Value) -> Res<u32> {
        if v["shapes"].is_array() { self.go("add_sketch", v)? } else { self.go("add_feature", json!({"feature": v}))? }
        self.app.m().and_then(|d| d.design.model.steps.last()).map(|s| s.id).ok_or_else(String::new)
    }
}
fn title(name: &str) -> String {
    format!("{}: {name}", t("Beispiel", "Example"))
}

fn poster(app: &mut App, name: &str) -> Res<()> {
    let mut m = Maker::new(app, name, json!({"width": 1200, "height": 800, "background": "#f6c28b"}), "document")?;
    let shape = |s: &str, r: [i32; 4], c: &str| json!({"shape": s, "rect": r, "fill": c});
    for (n, v) in [
        (t("Morgenrot", "Dawn"), shape("rectangle", [0, 0, 1200, 300], "#f29e7a")),
        (t("Sonne", "Sun"), shape("ellipse", [740, 150, 260, 260], "#fff1cf")),
        (t("Berg hinten", "Far Mountain"), shape("triangle", [380, 220, 900, 420], "#8a5a83")),
        (t("Berg vorne", "Near Mountain"), shape("triangle", [-160, 290, 900, 350], "#5b4a7d")),
        (t("See", "Lake"), shape("rectangle", [0, 600, 1200, 200], "#2f3561")),
    ] {
        m.go("add_shape", v)?;
        m.call(n);
    }
    m.go("run_command", json!({"command": "NewLayer"}))?;
    m.call(t("Pinselstriche", "Brush Strokes"));
    for (i, y) in [660, 700, 745].into_iter().enumerate() {
        let x = 700 + 40 * i as i32;
        m.go("paint", json!({"points": [[x, y], [x + 90, y - 8], [x + 190, y + 6], [x + 290, y]], "color": "#fff1cf", "size": 9, "hardness": 0.4, "opacity": 0.55}))?;
    }
    m.go("add_text", json!({"text": t("Guten Morgen", "Good Morning"), "x": 70, "y": 70, "size": 104, "color": "#3a2b52", "bold": true}))?;
    m.go("add_adjustment", json!({"adjustment": "vibrance", "values": {"vibrance": 25}}))?;
    m.call(t("Dynamik", "Vibrance"));
    Ok(())
}
fn select(app: &mut App, name: &str) -> Res<()> {
    let mut m = Maker::new(app, name, json!({"width": 1000, "height": 700, "background": "#ffffff"}), "document")?;
    m.go("run_command", json!({"command": "NewLayer"}))?;
    m.go("select", json!({"shape": "ellipse", "rect": [250, 100, 500, 500]}))?;
    for (y, c) in [(190, "#ffd166"), (270, "#f78c6b"), (350, "#ef476f")] {
        m.go("paint", json!({"points": [[150, y], [850, y]], "color": c, "size": 82, "hardness": 1}))?;
    }
    app.tool = Tool::Brush;
    Ok(())
}
fn part(app: &mut App, name: &str) -> Res<()> {
    let mut m = Maker::new(app, name, json!({}), "model")?;
    let (w, d, s) = (t("breite", "width"), t("tiefe", "depth"), t("dicke", "thickness"));
    for (n, v) in [(w, "80"), (d, "50"), (s, "6")] {
        m.go("set_parameter", json!({"name": n, "value": v}))?;
    }
    let base = m.step(json!({"shapes": [{"type": "rectangle", "center": [0, 0], "width": w, "height": d, "radius": 6}]}))?;
    m.step(json!({"type": "extrude", "sketch": base, "extent": {"dist": s}, "op": "new"}))?;
    // Die Rückwand steht auf der hinteren Kante.
    let back = m.step(json!({"shapes": [{"type": "rectangle", "corner": [format!("-{w} / 2 + 6"), format!("{d} / 2 - {s}")], "width": format!("{w} - 12"), "height": s}]}))?;
    m.step(json!({"type": "extrude", "sketch": back, "extent": {"dist": "45"}, "op": "join"}))?;
    let holes = m.step(json!({"shapes": [
        {"type": "circle", "center": [format!("-{w} / 2 + 14"), format!("-{d} / 2 + 14")], "diameter": 5.5},
        {"type": "circle", "center": [format!("{w} / 2 - 14"), format!("-{d} / 2 + 14")], "diameter": 5.5}]}))?;
    m.step(json!({"type": "extrude", "sketch": holes, "extent": "through", "op": "cut"}))?;
    let big = m.step(json!({"plane": "xz", "shapes": [{"type": "circle", "center": [0, 27], "diameter": 20}]}))?;
    m.step(json!({"type": "extrude", "sketch": big, "extent": {"symmetric": "200"}, "op": "cut"})).map(|_| ())
}
fn vase(app: &mut App, name: &str) -> Res<()> {
    let mut m = Maker::new(app, name, json!({}), "model")?;
    let side = m.step(json!({"plane": "xz", "shapes": [
        {"type": "path", "points": [[0, 0], [26, 0]], "closed": false},
        {"type": "curve", "points": [[26, 0], [40, 34], [22, 84], [28, 110]], "closed": false, "style": "through"},
        {"type": "path", "points": [[28, 110], [25, 110]], "closed": false},
        {"type": "curve", "points": [[25, 110], [19, 84], [37, 34], [23, 4]], "closed": false, "style": "through"},
        {"type": "path", "points": [[23, 4], [0, 4], [0, 0]], "closed": false}]}))?;
    let turn = m.step(json!({"type": "revolve", "sketch": side, "axis": "z", "angle": 360}))?;
    m.go("set_body", json!({"body": [turn, 0], "surface": "Polished brass"}))?;
    m.go("add_label", json!({"kind": "text", "at": [40, 0, 34], "text": t("Wand 3 mm", "3 mm wall")}))?;
    m.go("add_label", json!({"kind": "size", "at": [28, 0, 110], "to": [26, 0, 0]}))
}
fn house(app: &mut App, name: &str) -> Res<()> {
    let mut m = Maker::new(app, name, json!({}), "model")?;
    let plan = m.step(json!({"shapes": [
        {"type": "rectangle", "corner": [0, 0], "width": 7000, "height": 5000},
        {"type": "path", "points": [[4000, 0], [4000, 5000]], "closed": false}]}))?;
    m.step(json!({"type": "wall", "sketch": plan, "t": 240, "h": 2500}))?;
    // Öffnungen in der Vorderwand und in der Rückwand, `x` ist ihre Mitte.
    let hole = |x: f64, z: f64, front: bool, fit: &str, w: f64| {
        let (y, x1, h) = if front { (-120.0, 1.0, if fit == "door" { 2010.0 } else { 1200.0 }) } else { (5120.0, -1.0, 1200.0) };
        json!({"type": "opening", "spots": {"on": {"plane": {"free": {"o": [x, y, z + 1000.0], "x": [x1, 0, 0], "y": [0, 0, 1]}}, "at": [[0, 0]]}}, "fit": fit, "w": w, "h": h, "sill": 900, "panes": 2})
    };
    for v in [hole(1000.0, 0.0, true, "door", 1010.0), hole(2700.0, 0.0, true, "window", 1200.0), hole(5500.0, 0.0, true, "window", 1800.0), hole(5500.0, 0.0, false, "window", 1800.0)] {
        m.step(v)?;
    }
    m.go("set_building", json!({"add_storey": true, "rooms": [
        {"at": [1500, 2500, 100], "name": t("Wohnen", "Living")},
        {"at": [5500, 2500, 100], "name": t("Kochen", "Cooking")}]}))?;
    m.step(json!({"type": "stairs", "on": "xy", "at": [300, 4300, 0], "plan": "straight", "rise": 2700, "width": 900, "going": 240, "rail": "both", "cut": true}))?;
    for x in [1400.0, 5500.0] {
        m.step(hole(x, 2700.0, true, "window", 1500.0))?;
    }
    for (p, at, turn, size) in [("sofa", [2700, 140], 180, [2100, 950, 820]), ("coffee_table", [2700, 1500], 180, [1100, 600, 420]), ("table", [5500, 2900], 0, [1600, 900, 750])] {
        m.step(json!({"type": "furnish", "piece": p, "on": "xy", "at": [at[0], at[1], 0], "turn": turn, "size": size}))?;
    }
    m.step(json!({"type": "roof", "shape": "gable", "pitch": 38, "over": 500, "t": 220})).map(|_| ())
}

impl App {
    /// Öffnet ein Beispiel als neues Dokument.
    pub fn sample(&mut self, s: Sample) {
        let ink = (self.fg, self.bg);
        let make = match s {
            Sample::Poster => poster,
            Sample::Select => select,
            Sample::Part => part,
            Sample::Vase => vase,
            Sample::House => house,
        };
        let r = make(self, s.name());
        (self.fg, self.bg) = ink;
        match r {
            Err(e) => self.error(e),
            Ok(()) if self.m().is_some() => {
                self.cad_run(CadCmd::Home);
                if s == Sample::House {
                    self.cad_run(CadCmd::Storeys);
                }
            }
            Ok(()) => {}
        }
        self.ctx.request_repaint();
    }
}
