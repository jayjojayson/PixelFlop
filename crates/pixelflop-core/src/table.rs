//! Tabellen. Eine Gruppe trägt die Beschreibung, Flächen, Linien und Texte entstehen daraus.

use crate::buffer::Rgba;
use crate::document::{Document, FillSpec, Layer, LayerId, LayerKind, StrokePos};
use crate::shape::{Anchor, ShapeKind, ShapeSpec, SubPath};
use crate::text::{Align, TextSpec, default_family, size_of};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bold: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgba>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fill: Option<Rgba>,
    /// So viele Felder rechts und darunter gehören mit dazu.
    pub span: [usize; 2],
}
impl Cell {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Default::default() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lines {
    None,
    /// Nur waagerecht
    Rows,
    All,
    /// Rahmen außen und unter dem Kopf
    Frame,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub rows: Vec<Vec<Cell>>,
    /// Anteile der Spaltenbreiten; leer verteilt sie nach dem Inhalt.
    pub cols: Vec<f32>,
    /// Gesamtbreite in Pixeln
    pub width: f32,
    /// Mindesthöhe einer Zeile
    pub row: f32,
    /// Abstand vom Text zum Rand der Zelle
    pub pad: f32,
    pub family: String,
    pub size: f32,
    pub color: Rgba,
    /// Zeilen am Anfang, die als Kopf gesetzt sind
    pub head: usize,
    pub head_fill: Option<Rgba>,
    pub head_color: Rgba,
    /// Farbe jeder zweiten Zeile
    pub zebra: Option<Rgba>,
    pub lines: Lines,
    pub line: Rgba,
    pub line_width: f32,
}
impl Default for Table {
    fn default() -> Self {
        Self {
            rows: vec![],
            cols: vec![],
            width: 600.0,
            row: 0.0,
            pad: 8.0,
            family: default_family(),
            size: 18.0,
            color: [30, 34, 45, 255],
            head: 1,
            head_fill: Some([79, 140, 255, 255]),
            head_color: [255; 4],
            zebra: Some([240, 243, 250, 255]),
            lines: Lines::Rows,
            line: [190, 197, 212, 255],
            line_width: 1.0,
        }
    }
}

fn block(x: f32, y: f32, w: f32, h: f32) -> SubPath {
    SubPath { anchors: [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(Anchor::corner).to_vec(), closed: true, op: None }
}
fn line(a: [f32; 2], b: [f32; 2]) -> SubPath {
    SubPath { anchors: vec![Anchor::corner(a), Anchor::corner(b)], closed: false, op: None }
}

impl Table {
    pub fn empty(rows: usize, cols: usize) -> Self {
        Self { rows: vec![vec![Cell::default(); cols]; rows], ..Default::default() }
    }
    pub fn count(&self) -> (usize, usize) {
        (self.rows.len(), self.rows.iter().map(Vec::len).max().unwrap_or(0))
    }
    /// Liest Text mit Tabulatoren, Semikolons oder Kommas, so wie ihn Tabellenprogramme kopieren.
    pub fn parse(s: &str) -> Vec<Vec<Cell>> {
        let sep = ['\t', ';', ','].into_iter().find(|c| s.contains(*c)).unwrap_or('\t');
        let (mut rows, mut row, mut cur, mut quoted) = (vec![], vec![], String::new(), false);
        let mut it = s.trim_end_matches(['\r', '\n']).chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '"' if quoted && it.peek() == Some(&'"') => {
                    it.next();
                    cur.push('"');
                }
                '"' if quoted || cur.is_empty() => quoted = !quoted,
                '\r' if !quoted => {}
                '\n' if !quoted => {
                    row.push(Cell::new(std::mem::take(&mut cur)));
                    rows.push(std::mem::take(&mut row));
                }
                c if c == sep && !quoted => row.push(Cell::new(std::mem::take(&mut cur))),
                c => cur.push(c),
            }
        }
        row.push(Cell::new(cur));
        rows.push(row);
        let n = rows.iter().map(Vec::len).max().unwrap_or(0);
        rows.iter_mut().for_each(|r| r.resize(n, Cell::default()));
        rows
    }
    pub fn to_text(&self) -> String {
        let cell = |c: &Cell| if c.text.contains(['\t', '\n', '"']) { format!("\"{}\"", c.text.replace('"', "\"\"")) } else { c.text.clone() };
        self.rows.iter().map(|r| r.iter().map(cell).collect::<Vec<_>>().join("\t")).collect::<Vec<_>>().join("\n")
    }
    /// Zellen, die von einer verbundenen verdeckt sind, samt der Größe jeder Zelle in Feldern.
    fn spans(&self) -> Vec<Vec<Option<[usize; 2]>>> {
        let (n, m) = self.count();
        let mut v = vec![vec![Some([1, 1]); m]; n];
        for r in 0..n {
            for c in 0..m {
                let Some(s) = self.rows[r].get(c).map(|c| c.span).filter(|s| *s != [0, 0] && v[r][c].is_some()) else { continue };
                let (w, h) = ((s[0] + 1).min(m - c), (s[1] + 1).min(n - r));
                for row in &mut v[r..r + h] {
                    row[c..c + w].iter_mut().for_each(|c| *c = None);
                }
                v[r][c] = Some([w, h]);
            }
        }
        v
    }
    fn text(&self, r: usize, c: usize, k: f32) -> TextSpec {
        let (cell, head) = (&self.rows[r][c], r < self.head);
        TextSpec {
            text: cell.text.clone(),
            family: self.family.clone(),
            size: self.size * k,
            bold: cell.bold.unwrap_or(head),
            color: cell.color.unwrap_or(if head { self.head_color } else { self.color }),
            align: cell.align.unwrap_or(Align::Left),
            ..Default::default()
        }
    }
    /// Baut die Ebenen; `at` ist die linke obere Ecke, `k` ein Maßstab.
    pub fn layers(&self, at: [f32; 2], k: f32, names: [&str; 2]) -> Vec<Layer> {
        let (n, m) = self.count();
        if n == 0 || m == 0 {
            return vec![];
        }
        let (pad, width) = (self.pad * k, self.width.max(1.0) * k);
        let spans = self.spans();
        let has = |r: usize, c: usize| self.rows[r].get(c).is_some_and(|c| !c.text.trim().is_empty());
        let mut share: Vec<f32> = (0..m).map(|c| self.cols.get(c).copied().unwrap_or(0.0).max(0.0)).collect();
        if self.cols.len() != m || share.iter().sum::<f32>() <= 0.0 {
            // Nach der längsten Zeile, aber keine Spalte wird winzig.
            share = (0..m)
                .map(|c| (0..n).filter(|r| has(*r, c) && spans[*r][c] == Some([1, 1])).map(|r| size_of(&self.text(r, c, 1.0)).0).fold(self.size, f32::max).min(self.size * 24.0) + 2.0 * self.pad)
                .collect();
        }
        let sum: f32 = share.iter().sum();
        let mut x = vec![0.0];
        share.iter().for_each(|s| x.push(x[x.len() - 1] + s / sum * width));
        // Zeilen wachsen mit ihrem Text.
        let mut texts = vec![];
        let mut high = vec![(self.row * k).max(self.size * k * 1.2 + 2.0 * pad); n];
        for pass in [1, 2] {
            for r in 0..n {
                for c in 0..m {
                    let Some([w, h]) = spans[r][c].filter(|_| has(r, c)) else { continue };
                    if (h == 1) != (pass == 1) {
                        continue;
                    }
                    let mut t = self.text(r, c, k);
                    t.box_width = Some((x[c + w] - x[c] - 2.0 * pad).max(t.size * 0.5));
                    let need = size_of(&t).1 + 2.0 * pad;
                    let have: f32 = high[r..r + h].iter().sum();
                    if need > have {
                        high[r + h - 1] += need - have;
                    }
                    texts.push((r, c, h, need, t));
                }
            }
        }
        let mut y = vec![0.0];
        high.iter().for_each(|h| y.push((y[y.len() - 1] + h).round()));
        let shape = |name: &str, path: Vec<SubPath>, fill: Option<Rgba>| {
            Layer::shape(name, ShapeSpec {
                kind: ShapeKind::Path(path),
                w: width,
                h: y[n],
                matrix: [1.0, 0.0, 0.0, 1.0, at[0], at[1]],
                fill: fill.map(FillSpec::Solid),
                stroke: fill.is_none().then_some(self.line),
                stroke_width: self.line_width * k,
                stroke_pos: StrokePos::Center,
                dash: 0.0,
            })
        };
        // Die erste Ebene deckt immer das ganze Feld ab; an ihr hängt die Lage der Tabelle.
        let mut out = vec![shape(names[0], vec![block(0.0, 0.0, width, y[n])], Some([255, 255, 255, 0]))];
        let mut fills: Vec<(Rgba, Vec<SubPath>)> = vec![];
        for r in 0..n {
            for c in 0..m {
                let Some([w, h]) = spans[r][c] else { continue };
                let zebra = self.zebra.filter(|_| r >= self.head && (r - self.head) % 2 == 1);
                let Some(f) = self.rows[r].get(c).and_then(|c| c.fill).or(if r < self.head { self.head_fill } else { zebra }) else { continue };
                let b = block(x[c], y[r], x[c + w] - x[c], y[r + h] - y[r]);
                match fills.iter_mut().find(|o| o.0 == f) {
                    // Benachbarte Zellen einer Zeile werden eine Fläche, sonst blitzt eine Fuge.
                    Some(o) => match o.1.last_mut().filter(|l| l.anchors[1].p == b.anchors[0].p && l.anchors[2].p == b.anchors[3].p) {
                        Some(l) => (l.anchors[1], l.anchors[2]) = (b.anchors[1], b.anchors[2]),
                        None => o.1.push(b),
                    },
                    None => fills.push((f, vec![b])),
                }
            }
        }
        out.extend(fills.into_iter().map(|(c, p)| shape(names[0], p, Some(c))));
        if self.lines != Lines::None && self.line_width > 0.0 {
            let mut p = vec![];
            let inner = |r: usize, c: usize, down: bool| {
                // Liegt diese Kante im Inneren einer verbundenen Zelle?
                (0..n).any(|a| (0..m).any(|b| spans[a][b].is_some_and(|[w, h]| if down { a < r && r < a + h && b <= c && c < b + w } else { b < c && c < b + w && a <= r && r < a + h })))
            };
            let mut run = |from: [f32; 2], to: [f32; 2]| p.push(line(from, to));
            for r in 0..=n {
                let on = match self.lines {
                    Lines::Frame => r == 0 || r == n || r == self.head,
                    Lines::Rows => r > 0,
                    _ => true,
                };
                let mut from = None;
                for c in 0..=m {
                    let show = on && c < m && !(r > 0 && r < n && inner(r, c, true));
                    match (show, from) {
                        (true, None) => from = Some(c),
                        (false, Some(a)) => {
                            run([x[a], y[r]], [x[c], y[r]]);
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
            for c in (0..=m).filter(|c| self.lines == Lines::All || self.lines == Lines::Frame && (*c == 0 || *c == m)) {
                let mut from = None;
                for r in 0..=n {
                    let show = r < n && !(c > 0 && c < m && inner(r, c, false));
                    match (show, from) {
                        (true, None) => from = Some(r),
                        (false, Some(a)) => {
                            run([x[c], y[a]], [x[c], y[r]]);
                            from = None;
                        }
                        _ => {}
                    }
                }
            }
            out.push(shape(names[1], p, None));
        }
        for (r, c, h, need, mut t) in texts {
            // Senkrecht mittig, die Grundlinie der ersten Zeile liegt 0,8 Schriftgrößen tiefer.
            let top = (y[r] + y[r + h] - need) / 2.0 + pad;
            t.matrix = [1.0, 0.0, 0.0, 1.0, at[0] + x[c] + pad, at[1] + top + t.size * 0.9];
            let name: String = t.text.lines().next().unwrap_or("").chars().take(24).collect();
            out.push(Layer::text(name, t));
        }
        out
    }
}

impl Document {
    pub fn table_layer(name: &str, t: Table, at: [f32; 2], names: [&str; 2]) -> Layer {
        let mut l = Layer::group(name, t.layers(at, 1.0, names));
        if let LayerKind::Group { open, .. } = &mut l.kind {
            *open = false;
        }
        l.table = Some(Box::new(t));
        l
    }
    /// Tabelle, zu der die Ebene gehört.
    pub fn table_of(&self, id: LayerId) -> Option<LayerId> {
        self.all_layers().into_iter().filter(|l| l.table.is_some() && l.find(id)).map(|l| l.id).next_back()
    }
    /// Setzt eine geänderte Tabelle an derselben Stelle neu. Was von Hand skaliert wurde, bleibt skaliert.
    pub fn set_table(&mut self, id: LayerId, t: Table, names: [&str; 2]) -> bool {
        let Some(l) = self.layer_mut(id).filter(|l| l.table.is_some()) else { return false };
        let m = l.children().and_then(|c| c.first()).and_then(|l| if let LayerKind::Shape(s) = &l.kind { Some(s.matrix) } else { None }).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let k = m[0].hypot(m[1]).max(0.01);
        if let LayerKind::Group { children, .. } = &mut l.kind {
            *children = t.layers([m[4], m[5]], k, names);
        }
        l.table = Some(Box::new(t));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pasted_rows_become_cells() {
        let r = Table::parse("Name\tPreis\r\n\"Apfel\nrot\"\t1,20 €\nBirne\n");
        assert_eq!(r.len(), 3);
        assert_eq!((r[1][0].text.as_str(), r[1][1].text.as_str(), r[2].len()), ("Apfel\nrot", "1,20 €", 2));
        let t = Table { rows: r.clone(), ..Default::default() };
        assert_eq!(Table::parse(&t.to_text()), r);
        assert_eq!(Table::parse("a;\"b;\"\"c\"\"\"")[0][1].text, "b;\"c\"");
    }
    #[test]
    fn cells_hold_their_text() {
        let mut t = Table { rows: Table::parse("Artikel\tMenge\tPreis\nEin langer Name, der sicher umbricht, weil die Spalte schmal ist\t2\t3,50 €\nKurz\t1\t1,00 €"), width: 300.0, lines: Lines::All, ..Default::default() };
        t.cols = vec![2.0, 1.0, 1.0];
        t.rows[2][1].span = [1, 0];
        let l = t.layers([20.0, 30.0], 1.0, ["Fläche", "Linien"]);
        let area = l[0].rect();
        assert!((area.w() - 300).abs() <= 3, "{area:?}");
        let texts: Vec<_> = l.iter().filter(|l| matches!(l.kind, LayerKind::Text(_))).collect();
        // Die verdeckte Zelle zeigt nichts.
        assert_eq!(texts.len(), 8);
        assert!(texts.iter().all(|t| area.intersect(&t.content_bounds()) == t.content_bounds()), "Text ragt heraus");
        let mut d = Document::new(400, 400, 72.0, None, "");
        let id = d.insert_above_active(Document::table_layer("Tabelle", t.clone(), [20.0, 30.0], ["Fläche", "Linien"]));
        d.layer_mut(id).unwrap().translate(15, 5);
        t.rows.push(vec![Cell::new("neu")]);
        assert!(d.set_table(id, t, ["Fläche", "Linien"]));
        let r = d.layer(id).unwrap().children().unwrap()[0].rect();
        assert!((r.x0 - 35).abs() <= 1 && (r.y0 - 35).abs() <= 1 && r.h() > area.h(), "{r:?}");
    }
}
