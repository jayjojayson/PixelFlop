//! Ausgabe eines Blatts als SVG, PDF und DXF.

use super::marks::glyphs;
use super::*;
use std::fmt::Write as _;

/// Text als geschlossene Linienzüge auf dem Papier.
fn letters(at: V2, text: &str, size: f64, angle: f64, align: i8, bold: bool) -> Vec<Vec<V2>> {
    let mut l = glyphs(text, bold);
    let w = l.iter().flatten().map(|p| p[0]).fold(0.0, f64::max);
    let (s, c) = angle.sin_cos();
    for p in l.iter_mut().flatten() {
        let q = [(p[0] - w * (align + 1) as f64 / 2.0) * size, p[1] * size];
        *p = [at[0] + q[0] * c - q[1] * s, at[1] + q[0] * s + q[1] * c];
    }
    l
}
fn clean(s: &str) -> String {
    s.chars().map(|c| match c {
        '&' => "&amp;".into(),
        '<' => "&lt;".into(),
        '>' => "&gt;".into(),
        '"' => "&quot;".into(),
        c if c.is_control() => " ".into(),
        c => c.to_string(),
    }).collect()
}

pub fn svg(s: &Sheet, ink: &[Ink]) -> String {
    let [w, h] = s.setup.paper;
    let t = s.setup.line;
    let mut o = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}mm\" height=\"{h}mm\" viewBox=\"0 0 {w} {h}\">\n<title>{}</title>\n<rect width=\"{w}\" height=\"{h}\" fill=\"#fff\"/>\n", clean(&s.name));
    let d = |l: &[V2], end: &str| {
        let mut o = String::new();
        l.iter().enumerate().for_each(|(i, p)| _ = write!(o, "{}{:.3} {:.3}", if i == 0 { 'M' } else { 'L' }, p[0], h - p[1]));
        o + end
    };
    // Eine Gruppe je Strichart, damit sich die Datei gut weiterbearbeiten lässt
    for pen in Pen::ALL {
        let mut g = String::new();
        for i in ink {
            let Shape::Line(p, q) = &i.shape else { continue };
            if *q != pen {
                continue;
            }
            match p {
                Path::Arc { c, r, .. } if p.full() => _ = writeln!(g, "<circle cx=\"{:.3}\" cy=\"{:.3}\" r=\"{r:.3}\"/>", c[0], h - c[1]),
                Path::Arc { c, r, a, w } => {
                    let (p, q) = (polar(*c, *r, *a), polar(*c, *r, a + w));
                    _ = writeln!(g, "<path d=\"M{:.3} {:.3}A{r:.3} {r:.3} 0 {} {} {:.3} {:.3}\"/>", p[0], h - p[1], u8::from(w.abs() > PI), u8::from(*w < 0.0), q[0], h - q[1]);
                }
                Path::Poly(p) => _ = writeln!(g, "<path d=\"{}\"/>", d(p, "")),
            }
        }
        if g.is_empty() {
            continue;
        }
        let dash = pen.dash(t);
        let dash = if dash.is_empty() { String::new() } else { format!(" stroke-dasharray=\"{}\"", dash.iter().map(|v| format!("{v:.3}")).collect::<Vec<_>>().join(" ")) };
        _ = write!(o, "<g id=\"{}\" fill=\"none\" stroke=\"#000\" stroke-width=\"{:.3}\" stroke-linecap=\"{}\" stroke-linejoin=\"round\"{dash}>\n{g}</g>\n", pen.layer().to_lowercase(), pen.width(t), if dash.is_empty() { "round" } else { "butt" });
    }
    o += "<g id=\"text\" fill=\"#000\" fill-rule=\"evenodd\">\n";
    for i in ink {
        match &i.shape {
            Shape::Fill(p) => _ = writeln!(o, "<path d=\"{}\"/>", d(p, "Z")),
            Shape::Text { at, text, size, angle, align, bold } => {
                let l: String = letters(*at, text, *size, *angle, *align, *bold).iter().map(|l| d(l, "Z")).collect();
                if !l.is_empty() {
                    // Der Text steht dabei, damit man die Datei durchsuchen kann.
                    _ = writeln!(o, "<path aria-label=\"{}\" fill-rule=\"nonzero\" d=\"{l}\"/>", clean(text));
                }
            }
            Shape::Line(..) => {}
        }
    }
    o + "</g>\n</svg>\n"
}

/// Alle Blätter in einer PDF-Datei. Schrift ist gezeichnet und liegt zusätzlich unsichtbar darüber, damit man suchen und kopieren kann.
pub fn pdf(sheets: &[(&Sheet, Vec<Ink>)]) -> Result<Vec<u8>, Error> {
    const PT: f64 = 72.0 / 25.4;
    let n = sheets.len();
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Kids [{}] /Count {n} >>", (0..n).map(|i| format!("{} 0 R", 4 + i * 2)).collect::<Vec<_>>().join(" ")).into_bytes(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec(),
    ];
    for (i, (s, ink)) in sheets.iter().enumerate() {
        let t = s.setup.line;
        let mut o = format!("{PT:.6} 0 0 {PT:.6} 0 0 cm 1 J 1 j 0 G 0 g\n");
        let line = |o: &mut String, l: &[V2]| l.iter().enumerate().for_each(|(i, p)| _ = write!(o, "{:.3} {:.3} {} ", p[0], p[1], if i == 0 { 'm' } else { 'l' }));
        for pen in Pen::ALL {
            let mut any = false;
            for x in ink {
                let Shape::Line(p, q) = &x.shape else { continue };
                if *q != pen {
                    continue;
                }
                if !any {
                    let dash: Vec<String> = pen.dash(t).iter().map(|v| format!("{v:.3}")).collect();
                    _ = writeln!(o, "{:.3} w {} J [{}] 0 d", pen.width(t), u8::from(dash.is_empty()), dash.join(" "));
                    any = true;
                }
                match p {
                    Path::Poly(p) => line(&mut o, p),
                    Path::Arc { c, r, a, w } => {
                        // Höchstens Viertelkreise als Bézierkurven
                        let n = (w.abs() / (PI / 2.0) - 1e-9).ceil().max(1.0);
                        let d = w / n;
                        let h = 4.0 / 3.0 * (d / 4.0).tan() * r;
                        let p = polar(*c, *r, *a);
                        _ = write!(o, "{:.3} {:.3} m ", p[0], p[1]);
                        for i in 0..n as usize {
                            let (u, v) = (a + d * i as f64, a + d * (i + 1) as f64);
                            let (p, q) = (polar(*c, *r, u), polar(*c, *r, v));
                            let (x, y) = (add2(p, polar([0.0; 2], h, u + PI / 2.0)), sub2(q, polar([0.0; 2], h, v + PI / 2.0)));
                            _ = write!(o, "{:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c ", x[0], x[1], y[0], y[1], q[0], q[1]);
                        }
                    }
                }
                o += "S\n";
            }
        }
        for x in ink {
            match &x.shape {
                Shape::Fill(p) => {
                    line(&mut o, p);
                    o += "h f\n";
                }
                Shape::Text { at, text, size, angle, align, bold } => {
                    let l = letters(*at, text, *size, *angle, *align, *bold);
                    if l.is_empty() {
                        continue;
                    }
                    for l in &l {
                        line(&mut o, l);
                        o += "h ";
                    }
                    o += "f\n";
                    let w = super::marks::wide(text) * size;
                    let (sn, c) = angle.sin_cos();
                    let p = sub2(*at, mul2([c, sn], w * (align + 1) as f64 / 2.0));
                    let code: String = text.chars().map(|c| match c {
                        '⌀' => 0xd8,
                        '−' | '–' => 0x96,
                        c if (c as u32) < 256 && !c.is_control() => c as u32,
                        _ => b'?' as u32,
                    }).map(|b| format!("{b:02x}")).collect();
                    _ = writeln!(o, "BT 3 Tr /F1 {:.3} Tf {c:.5} {sn:.5} {:.5} {c:.5} {:.3} {:.3} Tm <{code}> Tj ET", size / 0.718, -sn, p[0], p[1]);
                }
                Shape::Line(..) => {}
            }
        }
        let [w, h] = s.setup.paper.map(|v| v * PT);
        objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w:.3} {h:.3}] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>", 5 + i * 2).into_bytes());
        let data = pixelflop_core::io::pdf::packed(o.as_bytes()).map_err(|e| Error::File(e.message(false)))?;
        objs.push([format!("<< /Filter /FlateDecode /Length {} >>\nstream\n", data.len()).into_bytes(), data, b"\nendstream".to_vec()].concat());
    }
    Ok(pixelflop_core::io::pdf::file(&objs))
}

/// DXF mit Ebenen je Strichart, echten Kreisen und Bögen und lesbarem Text.
pub fn dxf(s: &Sheet, ink: &[Ink]) -> String {
    let t = s.setup.line;
    let [w, h] = s.setup.paper;
    let mut o = String::new();
    let mut put = |c: i32, v: &dyn std::fmt::Display| _ = write!(o, "{c}\n{v}\n");
    let n = |v: f64| format!("{v:.6}");
    // Fassung R12: Sie braucht keine Verweise zwischen den Teilen und lässt sich überall lesen.
    for (c, v) in [(0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1009"), (9, "$DWGCODEPAGE"), (3, "ANSI_1252")] {
        put(c, &v);
    }
    for (name, p) in [("$EXTMIN", [0.0, 0.0]), ("$EXTMAX", [w, h]), ("$LIMMIN", [0.0, 0.0]), ("$LIMMAX", [w, h])] {
        put(9, &name);
        put(10, &n(p[0]));
        put(20, &n(p[1]));
        if name.starts_with("$EXT") {
            put(30, &0);
        }
    }
    put(9, &"$LTSCALE");
    put(40, &1);
    for (c, v) in [(0, "ENDSEC"), (0, "SECTION"), (2, "TABLES"), (0, "TABLE"), (2, "LTYPE")] {
        put(c, &v);
    }
    put(70, &3);
    for (name, text, pen) in [("CONTINUOUS", "Solid line", Pen::Seen), ("HIDDEN", "Hidden __ __ __", Pen::Hidden), ("CENTER", "Center ____ _ ____", Pen::Center)] {
        let d = pen.dash(t);
        put(0, &"LTYPE");
        put(2, &name);
        put(70, &0);
        put(3, &text);
        put(72, &65);
        put(73, &d.len());
        put(40, &n(d.iter().sum()));
        d.iter().enumerate().for_each(|(i, v)| put(49, &n(if i % 2 == 0 { *v } else { -v })));
    }
    for (c, v) in [(0, "ENDTAB"), (0, "TABLE"), (2, "LAYER")] {
        put(c, &v);
    }
    put(70, &(Pen::ALL.len() + 1));
    for (name, kind, color) in Pen::ALL.iter().map(|p| (p.layer(), if p.dash(t).is_empty() { "CONTINUOUS" } else { p.layer() }, [7, 8, 9, 1, 8, 3, 1, 7][*p as usize])).chain([("TEXT", "CONTINUOUS", 3)]) {
        put(0, &"LAYER");
        put(2, &name);
        put(70, &0);
        put(62, &color);
        put(6, &kind);
    }
    for (c, v) in [(0, "ENDTAB"), (0, "TABLE"), (2, "STYLE")] {
        put(c, &v);
    }
    put(70, &1);
    for (c, v) in [(0, "STYLE"), (2, "STANDARD"), (70, "0"), (40, "0"), (41, "1"), (50, "0"), (71, "0"), (42, "3.5"), (3, "arial.ttf"), (4, ""), (0, "ENDTAB"), (0, "ENDSEC"), (0, "SECTION"), (2, "ENTITIES")] {
        put(c, &v);
    }
    for i in ink {
        match &i.shape {
            Shape::Line(p, pen) => {
                let layer = pen.layer();
                match p {
                    Path::Arc { c, r, a, w } => {
                        put(0, &if p.full() { "CIRCLE" } else { "ARC" });
                        put(8, &layer);
                        put(10, &n(c[0]));
                        put(20, &n(c[1]));
                        put(40, &n(*r));
                        if !p.full() {
                            let (from, to) = if *w > 0.0 { (*a, a + w) } else { (a + w, *a) };
                            put(50, &n(from.to_degrees().rem_euclid(360.0)));
                            put(51, &n(to.to_degrees().rem_euclid(360.0)));
                        }
                    }
                    Path::Poly(p) if p.len() == 2 => {
                        put(0, &"LINE");
                        put(8, &layer);
                        for (c, v) in [(10, p[0][0]), (20, p[0][1]), (11, p[1][0]), (21, p[1][1])] {
                            put(c, &n(v));
                        }
                    }
                    Path::Poly(p) => {
                        let closed = p.len() > 3 && dist2(p[0], p[p.len() - 1]) < 1e-9;
                        put(0, &"POLYLINE");
                        put(8, &layer);
                        put(66, &1);
                        put(70, &u8::from(closed));
                        for q in &p[..p.len() - usize::from(closed)] {
                            put(0, &"VERTEX");
                            put(8, &layer);
                            put(10, &n(q[0]));
                            put(20, &n(q[1]));
                        }
                        put(0, &"SEQEND");
                    }
                }
            }
            Shape::Fill(p) => {
                // Gefüllte Vierecke; Punkte und Pfeile werden aufgefächert.
                for i in (1..p.len().max(2) - 1).step_by(2) {
                    let q = [p[0], p[i], p[(i + 2).min(p.len() - 1)], p[i + 1]];
                    put(0, &"SOLID");
                    put(8, &"DIMENSION");
                    for (k, q) in q.iter().enumerate() {
                        put(10 + k as i32, &n(q[0]));
                        put(20 + k as i32, &n(q[1]));
                    }
                }
            }
            Shape::Text { at, text, size, angle, align, .. } => {
                let text: String = text.chars().map(|c| match c {
                    '⌀' => "%%c".into(),
                    '°' => "%%d".into(),
                    '±' => "%%p".into(),
                    '−' | '–' => "-".into(),
                    '%' => "%%%".into(),
                    c if c.is_control() => " ".into(),
                    c if (c as u32) < 128 => c.to_string(),
                    c => format!("\\U+{:04X}", c as u32),
                }).collect();
                put(0, &"TEXT");
                put(8, &"TEXT");
                put(10, &n(at[0]));
                put(20, &n(at[1]));
                put(40, &n(*size));
                put(1, &text);
                put(50, &n(angle.to_degrees()));
                if *align >= 0 {
                    put(72, &(align + 1));
                    put(11, &n(at[0]));
                    put(21, &n(at[1]));
                }
            }
        }
    }
    for (c, v) in [(0, "ENDSEC"), (0, "EOF")] {
        put(c, &v);
    }
    o
}
