//! Variablen und Datensätze: Eine Vorlage, viele Bilder mit anderem Text, anderem Motiv oder anderen Ebenen.

use crate::buffer::{IRect, PixelBuf};
use crate::document::{Document, Layer, LayerId, LayerKind};
use crate::transform::{Resample, resample};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VarKind {
    Text,
    Image,
    Visible,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Var {
    pub name: String,
    pub layer: LayerId,
    pub kind: VarKind,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DataSet {
    pub name: String,
    /// Ein Wert je Variable; leer lässt die Vorlage unverändert.
    pub values: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Variables {
    pub vars: Vec<Var>,
    pub sets: Vec<DataSet>,
}
impl Variables {
    pub fn is_empty(&self) -> bool {
        self.vars.is_empty() && self.sets.is_empty()
    }
}

/// Zerlegt eine Tabelle in Zeilen. Das Trennzeichen ergibt sich aus der ersten Zeile.
pub fn rows(text: &str) -> Vec<Vec<String>> {
    let text = text.trim_start_matches('\u{feff}');
    let head = text.lines().next().unwrap_or("");
    let sep = [';', '\t', ','].into_iter().max_by_key(|c| head.matches(*c).count()).unwrap_or(',');
    let (mut out, mut row, mut cell, mut quoted) = (vec![], vec![], String::new(), false);
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                cell.push('"');
                it.next();
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            c if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                out.push(std::mem::take(&mut row));
            }
            c if c == sep => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        out.push(row);
    }
    out.retain(|r: &Vec<String>| r.iter().any(|c| !c.trim().is_empty()));
    out
}
pub fn table(v: &Variables, name: &str) -> String {
    let q = |s: &str| if s.contains([';', '"', '\n', ',', '\t']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() };
    let line = |first: &str, rest: &mut dyn Iterator<Item = &str>| std::iter::once(q(first)).chain(rest.map(q)).collect::<Vec<_>>().join(";") + "\n";
    let mut s = line(name, &mut v.vars.iter().map(|v| v.name.as_str()));
    v.sets.iter().for_each(|d| s += &line(&d.name, &mut d.values.iter().map(String::as_str)));
    s
}
fn truthy(s: &str) -> bool {
    !matches!(s.trim().to_lowercase().as_str(), "0" | "false" | "falsch" | "no" | "nein" | "non" | "off" | "aus")
}

impl Document {
    /// Übernimmt Datensätze aus einer Tabelle mit Kopfzeile. Spalten heißen wie die Variablen; gibt es noch keine,
    /// entstehen sie aus Ebenen gleichen Namens. Liefert die Zahl der Datensätze.
    pub fn import_sets(&mut self, text: &str) -> usize {
        let t = rows(text);
        let Some((head, body)) = t.split_first() else { return 0 };
        for h in head.iter().map(|h| h.trim()) {
            if self.variables.vars.iter().any(|v| v.name.eq_ignore_ascii_case(h)) {
                continue;
            }
            let found = self.all_layers().into_iter().find(|l| l.name.eq_ignore_ascii_case(h)).map(|l| (l.id, kind_for(l)));
            if let Some((layer, kind)) = found {
                self.variables.vars.push(Var { name: h.into(), layer, kind });
            }
        }
        let col = |n: &str| head.iter().position(|h| h.trim().eq_ignore_ascii_case(n));
        let cols: Vec<Option<usize>> = self.variables.vars.iter().map(|v| col(&v.name)).collect();
        if cols.iter().all(Option::is_none) {
            return 0;
        }
        // Eine Spalte, die keine Variable ist, benennt die Datensätze.
        let title = (0..head.len()).find(|i| !cols.contains(&Some(*i)));
        self.variables.sets = body
            .iter()
            .enumerate()
            .map(|(i, r)| DataSet {
                name: title.and_then(|t| r.get(t)).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("{}", i + 1)),
                values: cols.iter().map(|c| c.and_then(|c| r.get(c)).cloned().unwrap_or_default()).collect(),
            })
            .collect();
        self.variables.sets.len()
    }
    /// Setzt die Werte eines Datensatzes ein. `load` holt Bilder; was fehlt, steht im Ergebnis.
    pub fn apply_set(&mut self, i: usize, load: &dyn Fn(&str) -> Option<PixelBuf>) -> Vec<String> {
        let v = self.variables.clone();
        let mut missing = vec![];
        let Some(set) = v.sets.get(i) else { return missing };
        for (var, value) in v.vars.iter().zip(&set.values) {
            if value.is_empty() {
                continue;
            }
            let img = (var.kind == VarKind::Image).then(|| load(value.trim()));
            if matches!(img, Some(None)) {
                missing.push(value.clone());
                continue;
            }
            let Some(l) = self.layer_mut(var.layer) else { continue };
            match (var.kind, img) {
                (VarKind::Visible, _) => l.visible = truthy(value),
                (VarKind::Text, _) => {
                    if let LayerKind::Text(t) = &mut l.kind {
                        t.retype(value.replace("\\n", "\n"));
                        l.rerender();
                    }
                }
                (VarKind::Image, Some(Some(p))) => swap_image(l, &p),
                _ => {}
            }
        }
        missing
    }
}
pub fn kind_for(l: &Layer) -> VarKind {
    match l.kind {
        LayerKind::Text(_) => VarKind::Text,
        LayerKind::Raster | LayerKind::Smart(_) => VarKind::Image,
        _ => VarKind::Visible,
    }
}
/// Setzt ein anderes Bild an die Stelle des alten: ganz sichtbar, mittig, im selben Rahmen.
fn swap_image(l: &mut Layer, p: &PixelBuf) {
    let r = l.content_bounds();
    if r.is_empty() || p.w == 0 {
        return;
    }
    let k = (r.w() as f32 / p.w as f32).min(r.h() as f32 / p.h as f32);
    let (w, h) = (((p.w as f32 * k).round() as u32).max(1), ((p.h as f32 * k).round() as u32).max(1));
    let at = IRect::from_size(r.x0 + (r.w() - w as i32) / 2, r.y0 + (r.h() - h as i32) / 2, w, h);
    l.kind = LayerKind::Raster;
    l.pixels = Arc::new(resample(p, w, h, if k < 1.0 { Resample::Lanczos } else { Resample::Bicubic }));
    (l.x, l.y) = (at.x0, at.y0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::TextSpec;
    #[test]
    fn tables_fill_the_template() {
        let mut d = Document::from_layers(100, 100, 72.0, vec![Layer::raster("Foto", PixelBuf::filled(40, 20, [9, 9, 9, 255]), 10, 10), Layer::text("Name", TextSpec { text: "Muster".into(), ..Default::default() }), Layer::raster("Stern", PixelBuf::filled(2, 2, [1; 4]), 0, 0)]);
        d.variables.vars.push(Var { name: "Stern".into(), layer: d.layers[2].id, kind: VarKind::Visible });
        let n = d.import_sets("\u{feff}Datei;Name;Foto;Stern\r\na;\"Anna; \"\"B\"\"\";x.png;nein\r\nb;Bob;fehlt.png;ja\r\n");
        assert_eq!((n, d.variables.vars.len()), (2, 3));
        assert_eq!(d.variables.sets[0].name, "a");
        let load = |s: &str| (s == "x.png").then(|| PixelBuf::filled(100, 100, [200, 0, 0, 255]));
        assert!(d.apply_set(0, &load).is_empty());
        assert!(matches!(&d.layers[1].kind, LayerKind::Text(t) if t.text == "Anna; \"B\""));
        assert_eq!(d.layers[0].rect(), IRect::new(20, 10, 40, 30));
        assert!(!d.layers[2].visible);
        assert_eq!(d.apply_set(1, &load), ["fehlt.png"]);
        let t = table(&d.variables, "Datei");
        assert_eq!(rows(&t)[1][1], "x.png".replace("x.png", &d.variables.sets[0].values[0]));
    }
}
