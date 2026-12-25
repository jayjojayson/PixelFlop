//! Eine Ebene als CSS oder SVG.

use crate::blend::BlendMode;
use crate::compose::Compositor;
use crate::document::{Document, FillSpec, GradientKind, Layer, LayerKind, Overlay, StrokePos};
use crate::shape::{Path, PathSegment, ShapeKind, ts};
use crate::text::{Align, outlines};
use std::fmt::Write;

fn n(v: f32) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}
fn css_color(c: [u8; 4]) -> String {
    if c[3] == 255 { format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]) } else { format!("rgba({}, {}, {}, {})", c[0], c[1], c[2], n(c[3] as f32 / 255.0)) }
}
fn faded(c: [u8; 3], a: f32) -> String {
    css_color([c[0], c[1], c[2], (a.clamp(0.0, 1.0) * 255.0).round() as u8])
}
fn css_blend(b: BlendMode) -> Option<&'static str> {
    use BlendMode::*;
    Some(match b {
        Multiply => "multiply",
        Screen => "screen",
        Overlay => "overlay",
        Darken => "darken",
        Lighten => "lighten",
        ColorDodge => "color-dodge",
        ColorBurn => "color-burn",
        HardLight => "hard-light",
        SoftLight => "soft-light",
        Difference => "difference",
        Exclusion => "exclusion",
        Hue => "hue",
        Saturation => "saturation",
        Color => "color",
        Luminosity => "luminosity",
        _ => return None,
    })
}
fn css_fill(f: &FillSpec) -> String {
    match f {
        FillSpec::Solid(c) => css_color(*c),
        FillSpec::Gradient { gradient, angle, scale } => {
            let mut s = gradient.stops.clone();
            if gradient.reverse {
                s.iter_mut().for_each(|s| s.pos = 1.0 - s.pos);
            }
            s.sort_by(|a, b| a.pos.total_cmp(&b.pos));
            let line = gradient.kind == GradientKind::Linear;
            let k = scale / 100.0;
            let at = |p: f32| if line { 50.0 + (p - 0.5) * 100.0 * k } else { p * 100.0 * k };
            let stops = s.iter().map(|s| format!("{} {}%", css_color(s.color), n(at(s.pos)))).collect::<Vec<_>>().join(", ");
            if line { format!("linear-gradient({}deg, {stops})", n((90.0 - angle).rem_euclid(360.0))) } else { format!("radial-gradient(closest-side, {stops})") }
        }
        FillSpec::Pattern { a, b, size, .. } => format!("repeating-conic-gradient({} 0% 25%, {} 0% 50%) 0 0 / {}px {2}px", css_color(*a), css_color(*b), n(*size)),
        FillSpec::Tile { image, scale } => {
            let o = crate::io::flat::ExportOptions { format: crate::io::flat::Format::Png, ..Default::default() };
            let png = crate::io::flat::encode(&image.to_pixels(), &Default::default(), &o).unwrap_or_default();
            format!("url(data:image/png;base64,{}) 0 0 / {}px", crate::tile::to_base64(&png), n(image.w as f32 * scale / 100.0))
        }
    }
}
/// Klassenname aus dem Namen der Ebene.
fn class(name: &str) -> String {
    let s: String = name.to_lowercase().chars().map(|c| match c { 'ä' => 'a', 'ö' => 'o', 'ü' => 'u', c if c.is_ascii_alphanumeric() => c, _ => '-' }).collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    if s.starts_with(|c: char| c.is_ascii_alphabetic()) { s } else { format!("ebene-{s}").trim_end_matches('-').into() }
}
fn overlay(l: &Layer) -> Option<&Overlay> {
    let s = l.style.as_ref().filter(|s| s.visible)?;
    [&s.color, &s.gradient].into_iter().find(|o| o.on)
}

/// Lage, Farbe, Schrift und Effekte einer Ebene als CSS-Regel.
pub fn css(l: &Layer) -> String {
    let mut o = format!(".{} {{\n", class(&l.name));
    let mut p = |k: &str, v: String| _ = writeln!(o, "  {k}: {v};");
    let r = l.content_bounds();
    let (mut x, mut y, mut w, mut h) = (r.x0 as f32, r.y0 as f32, r.w() as f32, r.h() as f32);
    let mut turn = 0.0;
    if let LayerKind::Shape(s) = &l.kind {
        if !matches!(s.kind, ShapeKind::Path(_)) {
            // Fertige Formen kennen ihr Maß auch gedreht.
            let m = s.matrix;
            let (kx, ky) = (m[0].hypot(m[1]), m[2].hypot(m[3]));
            let c = [m[0] * s.w / 2.0 + m[2] * s.h / 2.0 + m[4], m[1] * s.w / 2.0 + m[3] * s.h / 2.0 + m[5]];
            (w, h, turn) = (s.w.abs() * kx, s.h.abs() * ky, m[1].atan2(m[0]).to_degrees());
            (x, y) = (c[0] - w / 2.0, c[1] - h / 2.0);
        }
    }
    p("position", "absolute".into());
    p("left", n(x) + "px");
    p("top", n(y) + "px");
    p("width", n(w) + "px");
    p("height", n(h) + "px");
    if turn.abs() > 0.01 {
        p("transform", format!("rotate({}deg)", n(turn)));
    }
    let is_text = matches!(l.kind, LayerKind::Text(_));
    let over = overlay(l).map(|o| css_fill(&o.fill));
    match &l.kind {
        LayerKind::Text(s) => {
            let c = s.look_at(0);
            let k = s.matrix[2].hypot(s.matrix[3]);
            let px = c.size * k;
            p("font-family", format!("\"{}\"", c.family.replace('"', "")));
            p("font-size", n(px) + "px");
            p("line-height", n(s.leading));
            match over {
                Some(f) if f.contains("gradient") => {
                    p("background", f);
                    p("background-clip", "text".into());
                    p("color", "transparent".into());
                }
                Some(f) => p("color", f),
                None => p("color", css_color(c.color)),
            }
            if c.bold {
                p("font-weight", "bold".into());
            }
            if c.italic {
                p("font-style", "italic".into());
            }
            let deco: Vec<&str> = [(c.underline, "underline"), (c.strike, "line-through")].into_iter().filter(|d| d.0).map(|d| d.1).collect();
            if !deco.is_empty() {
                p("text-decoration", deco.join(" "));
            }
            if c.caps {
                p("text-transform", "uppercase".into());
            }
            if c.tracking != 0.0 {
                p("letter-spacing", n(c.tracking / 1000.0) + "em");
            }
            if !c.fine.kerning {
                p("font-kerning", "none".into());
            }
            if !c.fine.tags.is_empty() {
                p("font-feature-settings", c.fine.tags.iter().map(|t| t.strip_prefix('-').map_or_else(|| format!("\"{t}\""), |t| format!("\"{t}\" 0"))).collect::<Vec<_>>().join(", "));
            }
            if s.indent.first != 0.0 {
                p("text-indent", n(s.indent.first * k) + "px");
            }
            let a = match s.align { Align::Left => None, Align::Center => Some("center"), Align::Right => Some("right"), Align::Justify => Some("justify") };
            if let Some(a) = a {
                p("text-align", a.into());
            }
        }
        LayerKind::Shape(s) => {
            if let Some(f) = over.or_else(|| s.fill.as_ref().map(css_fill)) {
                p("background", f);
            }
            match s.kind {
                ShapeKind::Rect { radius } if radius > 0.0 => p("border-radius", n(radius * s.matrix[0].hypot(s.matrix[1])) + "px"),
                ShapeKind::Ellipse => p("border-radius", "50%".into()),
                ShapeKind::Rect { .. } => {}
                _ => {
                    if let Some(d) = s.doc_path() {
                        let t = tiny_skia::Transform::from_translate(-x, -y);
                        p("clip-path", format!("path(\"{}\")", d.transform(t).map_or(String::new(), |d| data(&d))));
                    }
                }
            }
            if let Some(c) = s.stroke.filter(|_| s.stroke_width > 0.0) {
                p("border", format!("{}px {} {}", n(s.stroke_width), if s.dash > 0.0 { "dashed" } else { "solid" }, css_color(c)));
                p("box-sizing", if s.stroke_pos == StrokePos::Outside { "content-box" } else { "border-box" }.into());
            }
        }
        LayerKind::Fill(f) => p("background", over.unwrap_or_else(|| css_fill(f))),
        _ => {
            if let Some(f) = over {
                p("background", f);
            }
        }
    }
    if let Some(s) = l.style.as_ref().filter(|s| s.visible) {
        let mut v = vec![];
        for (f, inset) in [(&s.drop_shadow, false), (&s.inner_shadow, true)] {
            if f.on && !(inset && is_text) {
                let a = f.angle.to_radians();
                // Der Winkel nennt die Richtung, aus der das Licht kommt.
                let spread = if is_text { String::new() } else { format!(" {}px", n(f.size * f.spread / 100.0)) };
                v.push(format!("{}{}px {}px {}px{spread} {}", if inset { "inset " } else { "" }, n(-a.cos() * f.distance), n(a.sin() * f.distance), n(f.size), faded(f.color, f.opacity)));
            }
        }
        for (g, inset) in [(&s.outer_glow, ""), (&s.inner_glow, "inset ")] {
            if g.on && !(is_text && !inset.is_empty()) {
                v.push(format!("{inset}0 0 {}px {}", n(g.size), faded(g.color, g.opacity)));
            }
        }
        if !v.is_empty() {
            p(if is_text { "text-shadow" } else { "box-shadow" }, v.join(", "));
        }
        if s.stroke.on {
            p(if is_text { "-webkit-text-stroke" } else { "outline" }, format!("{}px {}{}", n(s.stroke.size), if is_text { "" } else { "solid " }, faded(s.stroke.color, s.stroke.opacity)));
        }
    }
    if l.opacity < 1.0 {
        p("opacity", n(l.opacity));
    }
    if let Some(b) = css_blend(l.blend) {
        p("mix-blend-mode", b.into());
    }
    o.push_str("}\n");
    o
}

/// Pfadangaben für das Attribut `d`.
pub fn data(p: &Path) -> String {
    let mut o = String::new();
    for s in p.segments() {
        let (c, v): (char, Vec<tiny_skia::Point>) = match s {
            PathSegment::MoveTo(p) => ('M', vec![p]),
            PathSegment::LineTo(p) => ('L', vec![p]),
            PathSegment::QuadTo(a, p) => ('Q', vec![a, p]),
            PathSegment::CubicTo(a, b, p) => ('C', vec![a, b, p]),
            PathSegment::Close => ('Z', vec![]),
        };
        o.push(c);
        o.push_str(&v.iter().map(|p| format!("{} {}", n(p.x), n(p.y))).collect::<Vec<_>>().join(" "));
    }
    o
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
/// Farbe und Deckkraft als Attribute.
fn paint(what: &str, c: [u8; 4]) -> String {
    let a = if c[3] < 255 { format!(" {what}-opacity=\"{}\"", n(c[3] as f32 / 255.0)) } else { String::new() };
    format!("{what}=\"#{:02x}{:02x}{:02x}\"{a}", c[0], c[1], c[2])
}

/// Eine Ebene als eigenständige SVG-Datei. Formen und Texte bleiben Pfade, alles andere wird als Bild eingebettet.
pub fn svg(doc: &Document, l: &Layer) -> crate::io::Result<String> {
    let mut body = String::new();
    let mut defs = String::new();
    let fx = l.style.as_ref().is_some_and(|s| s.visible && (overlay(l).is_some() || s.stroke.on || s.drop_shadow.on || s.inner_shadow.on || s.outer_glow.on || s.inner_glow.on || s.bevel.on || s.satin.on || s.pattern.on));
    let plain = !fx && l.mask.is_none() && l.vector.is_none();
    let r = l.content_bounds();
    let mut frame = [r.x0 as f32, r.y0 as f32, r.w() as f32, r.h() as f32];
    match &l.kind {
        LayerKind::Text(s) if plain => {
            for (c, p) in outlines(s) {
                if let Some(p) = p.transform(ts(s.matrix)) {
                    _ = writeln!(body, "  <path d=\"{}\" {}/>", data(&p), paint("fill", c));
                }
            }
        }
        LayerKind::Shape(s) if plain && !matches!(s.fill, Some(FillSpec::Pattern { .. } | FillSpec::Tile { .. })) && (s.stroke.is_none() || s.stroke_pos == StrokePos::Center) => {
            let Some(p) = s.doc_path() else { return Err(crate::io::Error::Unsupported("SVG".into())) };
            let fill = match &s.fill {
                Some(FillSpec::Solid(c)) if !s.is_line() => paint("fill", *c),
                Some(FillSpec::Gradient { gradient: g, angle, scale }) if !s.is_line() => {
                    let b = p.bounds();
                    let (c, a) = ([(b.left() + b.right()) / 2.0, (b.top() + b.bottom()) / 2.0], angle.to_radians());
                    let (dx, dy) = (a.cos(), -a.sin());
                    let half = (dx.abs() * b.width() + dy.abs() * b.height()) / 2.0 * scale / 100.0;
                    let tag = if g.kind == GradientKind::Linear { "linearGradient" } else { "radialGradient" };
                    let at = if g.kind == GradientKind::Linear {
                        format!("x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\"", n(c[0] - dx * half), n(c[1] - dy * half), n(c[0] + dx * half), n(c[1] + dy * half))
                    } else {
                        format!("cx=\"{}\" cy=\"{}\" r=\"{}\"", n(c[0]), n(c[1]), n(half))
                    };
                    _ = writeln!(defs, "  <defs><{tag} id=\"g\" gradientUnits=\"userSpaceOnUse\" {at}>");
                    let mut v = g.stops.clone();
                    if g.reverse {
                        v.iter_mut().for_each(|s| s.pos = 1.0 - s.pos);
                    }
                    v.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                    for s in v {
                        _ = writeln!(defs, "    <stop offset=\"{}\" {}/>", n(s.pos), paint("stop-color", s.color).replace("stop-color-opacity", "stop-opacity"));
                    }
                    _ = writeln!(defs, "  </{tag}></defs>");
                    "fill=\"url(#g)\"".into()
                }
                _ => "fill=\"none\"".into(),
            };
            let line = match &s.fill { Some(FillSpec::Solid(c)) if s.is_line() => Some(*c), _ => None };
            let stroke = s.stroke.filter(|_| s.stroke_width > 0.0).or(line).map_or(String::new(), |c| {
                let dash = if s.dash > 0.0 { format!(" stroke-dasharray=\"{} {}\"", n(s.dash), n(s.dash + s.stroke_width)) } else { String::new() };
                format!(" {} stroke-width=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash}", paint("stroke", c), n(s.stroke_width.max(1.0)))
            });
            _ = writeln!(body, "  <path d=\"{}\" {fill}{stroke}/>", data(&p));
        }
        _ => {
            // Mit Effekten und Masken, aber ohne Deckkraft und Modus: Die stehen am Bild.
            let mut d = doc.clone();
            let mut one = l.clone();
            (one.opacity, one.blend, one.visible, one.clip) = (1.0, BlendMode::Normal, true, false);
            (d.layers, d.active, d.selection) = (vec![one], l.id, None);
            d.selected = vec![l.id];
            d.channels.retain(|c| c.spot.is_none());
            let (p, setup) = Compositor::default().output(&d);
            let b = p.content_bounds();
            if b.is_empty() {
                return Err(crate::io::Error::Unsupported("SVG".into()));
            }
            let png = crate::io::flat::encode(&p.crop(b), &setup, &Default::default())?;
            frame = [b.x0 as f32, b.y0 as f32, b.w() as f32, b.h() as f32];
            _ = writeln!(body, "  <image x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" href=\"data:image/png;base64,{}\"/>", b.x0, b.y0, b.w(), b.h(), crate::tile::to_base64(&png));
        }
    }
    let look = match (l.opacity < 1.0, css_blend(l.blend)) {
        (false, None) => String::new(),
        (o, b) => format!(" style=\"{}{}\"", if o { format!("opacity:{};", n(l.opacity)) } else { String::new() }, b.map_or(String::new(), |b| format!("mix-blend-mode:{b}"))),
    };
    let [x, y, w, h] = frame.map(n);
    Ok(format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"{x} {y} {w} {h}\"{look}>\n  <title>{}</title>\n{defs}{body}</svg>\n", escape(&l.name)))
}
