//! Datei-Informationen: Titel, Urheber, Stichwörter und Aufnahmedaten in EXIF, IPTC und XMP.

use crate::area::{Area, Recipe};
use crate::anim::{chunk, riff};
use crate::io::flat::Format;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FileInfo {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub caption: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub copyright: String,
    /// Internetadresse zu den Rechten
    #[serde(skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// 0 bis 5 Sterne
    #[serde(skip_serializing_if = "zero")]
    pub rating: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shot: Option<Box<Shot>>,
}
fn zero(v: &u8) -> bool {
    *v == 0
}
/// Was die Kamera zur Aufnahme notiert hat.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shot {
    pub make: String,
    pub model: String,
    pub lens: String,
    /// JJJJ:MM:TT hh:mm:ss
    pub taken: String,
    /// Belichtungszeit in Sekunden
    pub time: f64,
    pub aperture: f64,
    pub iso: u32,
    pub focal: f64,
    /// Breite und Länge in Grad
    pub place: Option<[f64; 2]>,
}
impl FileInfo {
    /// Übernimmt alle Angaben aus `o`, die nicht leer sind.
    pub fn overwrite(&mut self, o: &FileInfo) {
        for (a, b) in [(&mut self.title, &o.title), (&mut self.author, &o.author), (&mut self.caption, &o.caption), (&mut self.copyright, &o.copyright), (&mut self.url, &o.url)] {
            if !b.is_empty() {
                a.clone_from(b);
            }
        }
        if !o.keywords.is_empty() {
            self.keywords.clone_from(&o.keywords);
        }
        if o.rating > 0 {
            self.rating = o.rating;
        }
    }
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    fn plain(&self) -> bool {
        *self == Self { shot: self.shot.clone(), ..Default::default() }
    }
    /// Ergänzt, was hier noch fehlt.
    pub fn fill(&mut self, o: FileInfo) {
        let put = |a: &mut String, b: String| if a.is_empty() { *a = b };
        put(&mut self.title, o.title);
        put(&mut self.author, o.author);
        put(&mut self.caption, o.caption);
        put(&mut self.copyright, o.copyright);
        put(&mut self.url, o.url);
        if self.keywords.is_empty() {
            self.keywords = o.keywords;
        }
        self.rating = self.rating.max(o.rating);
        self.shot = self.shot.take().or(o.shot);
    }
}

// Feste Kennungen der Formate. Sie stehen so in jeder Datei, die diese Angaben trägt.
const XAP: &[u8] = concat!("http://ns.", "ado", "be.com/xap/1.0/\0").as_bytes();
const IRB: &[u8] = concat!("Photo", "shop 3.0\0").as_bytes();
const PNG_XMP: &[u8] = concat!("XML:com.", "ado", "be.xmp").as_bytes();
const NS_XMP: &str = concat!("http://ns.", "ado", "be.com/xap/1.0/");
const NS_META: &str = concat!("ado", "be:ns:meta/");
const EXIF: &[u8] = b"Exif\0\0";
const NS_RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const NS_DC: &str = "http://purl.org/dc/elements/1.1/";

// ---- TIFF-Verzeichnisse, wie sie auch in EXIF stehen ----

struct Dir<'a> {
    d: &'a [u8],
    le: bool,
}
impl<'a> Dir<'a> {
    fn new(d: &'a [u8]) -> Option<(Self, usize)> {
        let le = d.starts_with(b"II");
        if !le && !d.starts_with(b"MM") {
            return None;
        }
        let s = Self { d, le };
        (s.n16(2)? == 42).then_some(())?;
        let at = s.n32(4)? as usize;
        Some((s, at))
    }
    fn n16(&self, i: usize) -> Option<u16> {
        let b = self.d.get(i..i.checked_add(2)?)?.try_into().ok()?;
        Some(if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }
    fn n32(&self, i: usize) -> Option<u32> {
        let b = self.d.get(i..i.checked_add(4)?)?.try_into().ok()?;
        Some(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }
    /// Art, Anzahl und Stelle der Daten eines Felds.
    fn find(&self, dir: usize, tag: u16) -> Option<(u16, usize, usize)> {
        let e = (0..self.n16(dir)? as usize).map(|i| dir + 2 + i * 12).find(|e| self.n16(*e) == Some(tag))?;
        let (kind, n) = (self.n16(e + 2)?, self.n32(e + 4)? as usize);
        let size = n.checked_mul(match kind { 3 | 8 => 2, 4 | 9 | 11 => 4, 5 | 10 | 12 => 8, _ => 1 })?;
        let at = if size <= 4 { e + 8 } else { self.n32(e + 8)? as usize };
        self.d.get(at..at.checked_add(size)?)?;
        Some((kind, n, at))
    }
    fn raw(&self, dir: usize, tag: u16) -> Option<&'a [u8]> {
        let (k, n, at) = self.find(dir, tag)?;
        matches!(k, 1 | 2 | 6 | 7).then(|| &self.d[at..at + n])
    }
    fn text(&self, dir: usize, tag: u16) -> String {
        self.raw(dir, tag).map(words).unwrap_or_default()
    }
    fn num(&self, dir: usize, tag: u16, i: usize) -> Option<f64> {
        let (k, n, at) = self.find(dir, tag)?;
        if i >= n {
            return None;
        }
        Some(match k {
            1 | 7 => self.d[at + i] as f64,
            3 => self.n16(at + i * 2)? as f64,
            4 => self.n32(at + i * 4)? as f64,
            5 => {
                let (a, b) = (self.n32(at + i * 8)?, self.n32(at + i * 8 + 4)?);
                if b == 0 { return None } else { a as f64 / b as f64 }
            }
            10 => {
                let (a, b) = (self.n32(at + i * 8)? as i32, self.n32(at + i * 8 + 4)? as i32);
                if b == 0 { return None } else { a as f64 / b as f64 }
            }
            _ => return None,
        })
    }
}
/// Text ohne Nullbytes; UTF-8 oder, in alten Dateien, Latin-1.
fn words(b: &[u8]) -> String {
    let b = b.split(|c| *c == 0).next().unwrap_or(b);
    let s = std::str::from_utf8(b).map_or_else(|_| b.iter().map(|c| *c as char).collect(), str::to_string);
    s.trim().to_string()
}

fn from_exif(d: &[u8]) -> Option<FileInfo> {
    let (t, at) = Dir::new(d)?;
    let mut o = FileInfo { caption: t.text(at, 270), author: t.text(at, 315), copyright: t.text(at, 33432), ..Default::default() };
    o.rating = t.num(at, 0x4746, 0).map_or(0, |v| v.clamp(0.0, 5.0) as u8);
    let mut s = Shot { make: t.text(at, 271), model: t.text(at, 272), ..Default::default() };
    if let Some(e) = t.num(at, 34665, 0).map(|v| v as usize) {
        s.lens = t.text(e, 42036);
        s.taken = t.text(e, 36867);
        s.time = t.num(e, 33434, 0).unwrap_or(0.0);
        s.aperture = t.num(e, 33437, 0).unwrap_or(0.0);
        s.iso = t.num(e, 34855, 0).unwrap_or(0.0) as u32;
        s.focal = t.num(e, 37386, 0).unwrap_or(0.0);
    }
    if let Some(g) = t.num(at, 34853, 0).map(|v| v as usize) {
        let deg = |tag: u16| Some(t.num(g, tag, 0)? + t.num(g, tag, 1).unwrap_or(0.0) / 60.0 + t.num(g, tag, 2).unwrap_or(0.0) / 3600.0);
        let sign = |tag: u16, minus: &str| if t.text(g, tag).eq_ignore_ascii_case(minus) { -1.0 } else { 1.0 };
        s.place = deg(2).zip(deg(4)).map(|(a, b)| [a * sign(1, "S"), b * sign(3, "W")]);
    }
    o.shot = (s != Shot::default()).then(|| Box::new(s));
    Some(o)
}

struct Field {
    tag: u16,
    kind: u16,
    n: u32,
    data: Vec<u8>,
}
fn ascii(tag: u16, s: &str) -> Option<Field> {
    let data: Vec<u8> = s.bytes().chain([0]).collect();
    (!s.is_empty()).then_some(Field { tag, kind: 2, n: data.len() as u32, data })
}
fn ratio(tag: u16, v: &[f64]) -> Option<Field> {
    let one = |v: f64| {
        // Kurze Zeiten üblich als Bruch mit 1 oben.
        let (a, b) = if v > 0.0 && v < 0.5 { (1.0, (1.0 / v).round()) } else { ((v * 1000.0).round(), 1000.0) };
        [(a as u32).to_be_bytes(), (b as u32).to_be_bytes()].concat()
    };
    v.iter().any(|v| *v > 0.0).then(|| Field { tag, kind: 5, n: v.len() as u32, data: v.iter().flat_map(|v| one(*v)).collect() })
}
fn long(tag: u16, v: u32) -> Field {
    Field { tag, kind: 4, n: 1, data: v.to_be_bytes().to_vec() }
}
/// Schreibt ein Verzeichnis an die Stelle `at` der Datei, Daten gleich dahinter.
fn dir(mut f: Vec<Field>, at: usize) -> Vec<u8> {
    f.sort_by_key(|f| f.tag);
    let mut o = (f.len() as u16).to_be_bytes().to_vec();
    let mut tail = vec![];
    let end = at + 2 + f.len() * 12 + 4;
    for f in f {
        o.extend(f.tag.to_be_bytes());
        o.extend(f.kind.to_be_bytes());
        o.extend(f.n.to_be_bytes());
        if f.data.len() <= 4 {
            let mut d = f.data;
            d.resize(4, 0);
            o.extend(d);
        } else {
            o.extend(((end + tail.len()) as u32).to_be_bytes());
            tail.extend(f.data);
            tail.resize(tail.len().next_multiple_of(2), 0);
        }
    }
    o.extend([0; 4]);
    o.extend(tail);
    o
}
/// Felder für das Hauptverzeichnis; Unterverzeichnisse landen hinter `out`.
fn fields(i: &FileInfo, out: &mut Vec<u8>) -> Vec<Field> {
    let mut v: Vec<Field> = [(270, &i.caption), (315, &i.author), (33432, &i.copyright)].into_iter().filter_map(|(t, s)| ascii(t, s)).collect();
    v.extend(ascii(305, "PixelFlop"));
    if i.rating > 0 {
        v.push(Field { tag: 0x4746, kind: 3, n: 1, data: (i.rating as u16).to_be_bytes().to_vec() });
    }
    if let Some(s) = &i.shot {
        v.extend(ascii(271, &s.make));
        v.extend(ascii(272, &s.model));
        let mut e = vec![Field { tag: 36864, kind: 7, n: 4, data: b"0232".to_vec() }];
        e.extend(ascii(42036, &s.lens));
        e.extend(ascii(36867, &s.taken));
        e.extend(ratio(33434, &[s.time]));
        e.extend(ratio(33437, &[s.aperture]));
        e.extend(ratio(37386, &[s.focal]));
        if s.iso > 0 {
            e.push(Field { tag: 34855, kind: 3, n: 1, data: (s.iso.min(65535) as u16).to_be_bytes().to_vec() });
        }
        out.resize(out.len().next_multiple_of(2), 0);
        v.push(long(34665, out.len() as u32));
        out.extend(dir(e, out.len()));
        if let Some(p) = s.place {
            let dms = |v: f64| {
                let v = v.abs();
                let m = v.fract() * 60.0;
                [v.trunc(), m.trunc(), m.fract() * 60.0]
            };
            let exact = |tag: u16, v: f64| {
                let data = dms(v).iter().flat_map(|v| [((v * 10000.0).round() as u32).to_be_bytes(), 10000u32.to_be_bytes()].concat()).collect();
                Field { tag, kind: 5, n: 3, data }
            };
            let mut g = vec![Field { tag: 0, kind: 1, n: 4, data: vec![2, 3, 0, 0] }, exact(2, p[0]), exact(4, p[1])];
            g.extend(ascii(1, if p[0] < 0.0 { "S" } else { "N" }));
            g.extend(ascii(3, if p[1] < 0.0 { "W" } else { "E" }));
            v.push(long(34853, out.len() as u32));
            out.extend(dir(g, out.len()));
        }
    }
    v
}
fn to_exif(i: &FileInfo) -> Vec<u8> {
    let mut o = b"MM\0\x2a\0\0\0\0".to_vec();
    let f = fields(i, &mut o);
    let at = o.len();
    o[4..8].copy_from_slice(&(at as u32).to_be_bytes());
    o.extend(dir(f, at));
    o
}

// ---- IPTC ----

fn from_iptc(mut d: &[u8]) -> FileInfo {
    let mut o = FileInfo::default();
    while d.len() >= 5 && d[0] == 0x1c {
        let n = u16::from_be_bytes([d[3], d[4]]) as usize;
        let Some(v) = d.get(5..5 + n) else { break };
        if d[1] == 2 {
            let s = words(v);
            match d[2] {
                5 => o.title = s,
                25 => o.keywords.push(s),
                80 => o.author = s,
                116 => o.copyright = s,
                120 => o.caption = s,
                _ => {}
            }
        }
        d = &d[5 + n..];
    }
    o
}
fn to_iptc(i: &FileInfo) -> Vec<u8> {
    // Kennung für UTF-8
    let mut o = b"\x1c\x01\x5a\0\x03\x1b%G\x1c\x02\0\0\x02\0\x04".to_vec();
    let mut put = |tag: u8, s: &str, most: usize| {
        if !s.is_empty() {
            let mut n = s.len().min(most);
            while !s.is_char_boundary(n) {
                n -= 1;
            }
            o.extend([0x1c, 2, tag]);
            o.extend((n as u16).to_be_bytes());
            o.extend(&s.as_bytes()[..n]);
        }
    };
    put(5, &i.title, 256);
    i.keywords.iter().for_each(|k| put(25, k, 256));
    put(80, &i.author, 256);
    put(116, &i.copyright, 512);
    put(120, &i.caption, 2000);
    o
}
/// Sucht in Bildressourcen nach IPTC, EXIF und XMP.
pub fn from_resources(mut d: &[u8]) -> FileInfo {
    let mut o = FileInfo::default();
    let mut parts = vec![];
    while d.len() > 12 && d.starts_with(b"8BIM") {
        let id = u16::from_be_bytes([d[4], d[5]]);
        let name = (d[6] as usize + 1).next_multiple_of(2);
        let Some(n) = d.get(6 + name..10 + name).and_then(|b| b.try_into().ok()).map(|b| u32::from_be_bytes(b) as usize) else { break };
        let from = 10 + name;
        let Some(v) = from.checked_add(n).and_then(|e| d.get(from..e)) else { break };
        parts.push((id, v));
        d = d.get((from + n).next_multiple_of(2)..).unwrap_or(&[]);
    }
    let get = |id: u16| parts.iter().find(|p| p.0 == id).map(|p| p.1);
    if let Some(i) = get(0x0424).and_then(from_xmp) {
        o.fill(i);
    }
    if let Some(v) = get(0x0404) {
        o.fill(from_iptc(v));
    }
    if let Some(i) = get(0x0422).and_then(from_exif) {
        o.fill(i);
    }
    o
}
/// Nummer und Inhalt der Bildressourcen für PSD-Dateien.
pub fn to_resources(i: &FileInfo) -> Vec<(u16, Vec<u8>)> {
    if i.is_empty() {
        return vec![];
    }
    vec![(0x0404, to_iptc(i)), (0x0422, to_exif(i)), (0x0424, to_xmp(i).into_bytes())]
}

// ---- XMP ----

fn from_xmp(d: &[u8]) -> Option<FileInfo> {
    side(d).map(|s| s.info)
}
/// Eigener Namensraum für Werte, die es in den üblichen Angaben nicht gibt.
const NS_OWN: &str = "https://github.com/jayjojayson/PixelFlop/ns/1.0/";
/// Namen der Farbmarken, wie sie in den Dateien stehen. Null heißt keine.
pub const LABELS: [&str; 6] = ["", "Red", "Yellow", "Green", "Blue", "Purple"];

/// Begleitdatei neben einem Foto: Angaben, Marken und Entwicklung.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side {
    pub info: FileInfo,
    /// Platz in `LABELS`
    pub label: u8,
    /// Aussortiert
    pub reject: bool,
    /// Regler der Entwicklung
    pub develop: Option<Recipe>,
    /// Von uns geschrieben?
    #[serde(skip)]
    pub own: bool,
}
impl Side {
    pub fn to_xmp(&self) -> String {
        let mut more = format!(" xmlns:pf=\"{NS_OWN}\" pf:Version=\"1\"");
        if let Some(l) = LABELS.get(self.label as usize).filter(|l| !l.is_empty()) {
            more += &format!(" xmp:Label=\"{l}\"");
        }
        if self.reject {
            more += " xmp:Rating=\"-1\"";
            if self.info.rating > 0 {
                more += &format!(" pf:Rating=\"{}\"", self.info.rating);
            }
        }
        if let Some(r) = &self.develop {
            more += &format!(" pf:Develop=\"{}\"", r.v.iter().map(f32::to_string).collect::<Vec<_>>().join(" "));
            if let (false, Ok(a)) = (r.areas.is_empty(), serde_json::to_string(&r.areas)) {
                more += &format!(" pf:Areas=\"{}\"", escape(&a));
            }
        }
        let mut i = self.info.clone();
        if self.reject {
            i.rating = 0;
        }
        xmp_with(&i, &more)
    }
}
/// Liest eine Begleitdatei oder einen eingebetteten XMP-Block.
pub fn side(d: &[u8]) -> Option<Side> {
    let s = std::str::from_utf8(d).ok()?.trim_matches(['\0', '\u{feff}', ' ', '\n', '\r']);
    let x = roxmltree::Document::parse_with_options(s, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }).ok()?;
    let mut o = FileInfo::default();
    let get = |ns: &str, n: &str| -> Vec<String> {
        for e in x.descendants().filter(roxmltree::Node::is_element) {
            // Einfache Werte stehen oft als Attribut an der Beschreibung.
            if let Some(v) = e.attribute((ns, n)) {
                return vec![v.trim().to_string()];
            }
            if e.has_tag_name((ns, n)) {
                let li: Vec<String> = e.descendants().filter(|c| c.has_tag_name((NS_RDF, "li"))).filter_map(|c| c.text()).map(|t| t.trim().to_string()).collect();
                return if li.is_empty() { e.text().map(|t| t.trim().to_string()).into_iter().collect() } else { li };
            }
        }
        vec![]
    };
    let one = |ns: &str, n: &str| get(ns, n).into_iter().next().unwrap_or_default();
    o.title = one(NS_DC, "title");
    o.author = get(NS_DC, "creator").join(", ");
    o.caption = one(NS_DC, "description");
    o.copyright = one(NS_DC, "rights");
    o.keywords = get(NS_DC, "subject");
    o.url = one(&format!("{NS_XMP}rights/"), "WebStatement");
    let r = one(NS_XMP, "Rating").parse::<f32>().unwrap_or(0.0);
    let mut o = Side { reject: r < 0.0, own: !one(NS_OWN, "Version").is_empty(), info: o, ..Default::default() };
    o.info.rating = if o.reject { one(NS_OWN, "Rating").parse().unwrap_or(0).min(5) } else { r.clamp(0.0, 5.0) as u8 };
    let l = one(NS_XMP, "Label");
    o.label = LABELS.iter().skip(1).position(|n| n.eq_ignore_ascii_case(&l)).map_or(0, |i| i as u8 + 1);
    let v: Vec<f32> = one(NS_OWN, "Develop").split_whitespace().map_while(|v| v.parse().ok()).filter(|v: &f32| v.is_finite()).collect();
    let areas = serde_json::from_str::<Vec<Area>>(&one(NS_OWN, "Areas")).unwrap_or_default().into_iter().map(Area::tidy).collect();
    o.develop = (v.len() == crate::photo::COUNT).then_some(Recipe { v, areas });
    Some(o)
}
fn to_xmp(i: &FileInfo) -> String {
    xmp_with(i, "")
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn xmp_with(i: &FileInfo, more: &str) -> String {
    let esc = escape;
    let mut s = format!("<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n<x:xmpmeta xmlns:x=\"{NS_META}\">\n <rdf:RDF xmlns:rdf=\"{NS_RDF}\">\n  <rdf:Description rdf:about=\"\" xmlns:dc=\"{NS_DC}\" xmlns:xmp=\"{NS_XMP}\" xmlns:xmpRights=\"{NS_XMP}rights/\"");
    s += " xmp:CreatorTool=\"PixelFlop\"";
    s += more;
    if i.rating > 0 {
        s += &format!(" xmp:Rating=\"{}\"", i.rating);
    }
    if !i.url.is_empty() {
        s += &format!(" xmpRights:WebStatement=\"{}\"", esc(&i.url));
    }
    if !i.copyright.is_empty() {
        s += " xmpRights:Marked=\"True\"";
    }
    s += ">\n";
    for (n, v) in [("title", &i.title), ("description", &i.caption), ("rights", &i.copyright)] {
        if !v.is_empty() {
            s += &format!("   <dc:{n}><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:{n}>\n", esc(v));
        }
    }
    if !i.author.is_empty() {
        s += &format!("   <dc:creator><rdf:Seq><rdf:li>{}</rdf:li></rdf:Seq></dc:creator>\n", esc(&i.author));
    }
    if !i.keywords.is_empty() {
        let li: String = i.keywords.iter().map(|k| format!("<rdf:li>{}</rdf:li>", esc(k))).collect();
        s += &format!("   <dc:subject><rdf:Bag>{li}</rdf:Bag></dc:subject>\n");
    }
    s + "  </rdf:Description>\n </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>"
}

// ---- Dateien ----

/// Abschnitte einer JPEG-Datei bis zu den Bilddaten: Kennung, Anfang, Ende.
fn segments(d: &[u8]) -> Vec<(u8, usize, usize)> {
    let (mut v, mut at) = (vec![], 2);
    while let Some(&[0xff, m, a, b]) = d.get(at..at + 4) {
        if m == 0xda || m == 0xd9 {
            break;
        }
        let end = at + 2 + u16::from_be_bytes([a, b]) as usize;
        if end > d.len() || end < at + 4 {
            break;
        }
        v.push((m, at + 4, end));
        at = end;
    }
    v
}
fn png_chunks(d: &[u8]) -> Vec<(&[u8], &[u8])> {
    let (mut v, mut at) = (vec![], 8);
    while let Some(n) = d.get(at..at + 4).and_then(|b| b.try_into().ok()).map(|b| u32::from_be_bytes(b) as usize) {
        let Some(c) = (at + 8).checked_add(n).and_then(|e| d.get(at + 4..e)) else { break };
        v.push(c.split_at(4));
        at += n + 12;
    }
    v
}

/// Liest die Angaben aus einer Bilddatei. Bei Widersprüchen gilt XMP vor IPTC vor EXIF.
pub fn read(d: &[u8]) -> FileInfo {
    let mut o = FileInfo::default();
    let (mut exif, mut iptc, mut xmp) = (None, None, None);
    if d.starts_with(&[0xff, 0xd8]) {
        for (m, a, e) in segments(d) {
            let b = &d[a..e];
            if m == 0xe1 && b.starts_with(EXIF) {
                exif = from_exif(&b[6..]);
            } else if m == 0xe1 && b.starts_with(XAP) {
                xmp = from_xmp(&b[XAP.len()..]);
            } else if m == 0xed && b.starts_with(IRB) {
                iptc = Some(from_resources(&b[IRB.len()..]));
            }
        }
    } else if d.starts_with(b"\x89PNG") {
        for (id, b) in png_chunks(d) {
            match id {
                b"eXIf" => exif = from_exif(b),
                b"iTXt" | b"tEXt" => {
                    let Some(n) = b.iter().position(|c| *c == 0) else { continue };
                    let (key, rest) = (&b[..n], &b[n + 1..]);
                    let text = if id == b"tEXt" {
                        rest
                    } else {
                        // Gepackte Texte sind hier unüblich und werden übergangen.
                        let mut p = rest.get(2..).unwrap_or(&[]).splitn(3, |c| *c == 0);
                        match (rest.first(), p.nth(2)) {
                            (Some(0), Some(t)) => t,
                            _ => continue,
                        }
                    };
                    let i = iptc.get_or_insert_with(FileInfo::default);
                    match key {
                        PNG_XMP => xmp = from_xmp(text),
                        b"Title" => i.title = words(text),
                        b"Author" => i.author = words(text),
                        b"Description" => i.caption = words(text),
                        b"Copyright" => i.copyright = words(text),
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    } else if d.starts_with(b"RIFF") {
        for (id, b) in riff(d) {
            match &id {
                b"EXIF" => exif = from_exif(b.strip_prefix(EXIF).unwrap_or(b)),
                b"XMP " => xmp = from_xmp(b),
                _ => {}
            }
        }
    } else if crate::io::heif::is(d) {
        let h = crate::io::heif::head(d);
        exif = h.exif.and_then(from_exif);
        xmp = h.xmp.and_then(from_xmp);
    } else if let Some((t, at)) = Dir::new(d) {
        exif = from_exif(d);
        xmp = t.raw(at, 700).and_then(from_xmp);
        iptc = t.raw(at, 33723).map(from_iptc);
    }
    [xmp, iptc, exif].into_iter().flatten().for_each(|i| o.fill(i));
    o
}

/// Kann das Format solche Angaben aufnehmen?
pub fn holds(f: Format) -> bool {
    matches!(f, Format::Jpeg | Format::Png | Format::WebP | Format::Tiff | Format::Heic)
}

/// Schreibt die Angaben in eine fertige Bilddatei. Andere Formate bleiben, wie sie sind.
pub fn write(d: Vec<u8>, i: &FileInfo) -> Vec<u8> {
    if i.is_empty() {
        return d;
    }
    let exif = to_exif(i);
    let xmp = to_xmp(i).into_bytes();
    if d.starts_with(&[0xff, 0xd8]) {
        let mut add = vec![];
        let mut seg = |m: u8, head: &[u8], b: &[u8]| {
            // Mehr als 64 KB passen nicht in einen Abschnitt.
            if let Ok(n) = u16::try_from(head.len() + b.len() + 2) {
                add.extend([0xff, m]);
                add.extend(n.to_be_bytes());
                add.extend(head);
                add.extend(b);
            }
        };
        seg(0xe1, EXIF, &exif);
        if !i.plain() {
            seg(0xe1, XAP, &xmp);
            let v = to_iptc(i);
            let mut r = b"8BIM\x04\x04\0\0".to_vec();
            r.extend((v.len() as u32).to_be_bytes());
            r.extend(&v);
            r.resize(r.len().next_multiple_of(2), 0);
            seg(0xed, IRB, &r);
        }
        // Hinter dem ersten Abschnitt, der die Auflösung nennt.
        let at = segments(&d).first().filter(|s| s.0 == 0xe0).map_or(2, |s| s.2);
        let mut d = d;
        d.splice(at..at, add);
        return d;
    }
    if d.starts_with(b"\x89PNG") && d.len() > 33 {
        let mut add = vec![];
        let mut put = |id: &[u8], b: &[u8]| {
            add.extend((b.len() as u32).to_be_bytes());
            let body = [id, b].concat();
            let mut c = flate2::Crc::new();
            c.update(&body);
            add.extend(body);
            add.extend(c.sum().to_be_bytes());
        };
        put(b"eXIf", &exif);
        if !i.plain() {
            put(b"iTXt", &[PNG_XMP, b"\0\0\0\0\0", &xmp].concat());
            for (k, v) in [("Title", &i.title), ("Author", &i.author), ("Description", &i.caption), ("Copyright", &i.copyright)] {
                if !v.is_empty() {
                    put(b"iTXt", &[k.as_bytes(), b"\0\0\0\0\0", v.as_bytes()].concat());
                }
            }
        }
        let mut d = d;
        d.splice(33..33, add);
        return d;
    }
    if d.starts_with(b"RIFF") {
        return webp(&d, &exif, &xmp);
    }
    if d.starts_with(b"MM\0\x2a") {
        return tiff(d, i, &xmp);
    }
    d
}

fn webp(d: &[u8], exif: &[u8], xmp: &[u8]) -> Vec<u8> {
    let parts: Vec<_> = riff(d).collect();
    let mut head = match parts.iter().find(|p| &p.0 == b"VP8X") {
        Some(p) => p.1.to_vec(),
        None => {
            // Größe und Deckkraft stehen im Kopf des verlustfreien Bildes.
            let Some(b) = parts.iter().find(|p| &p.0 == b"VP8L").and_then(|p| p.1.get(1..5)) else { return d.to_vec() };
            let v = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let (w, h) = (v & 0x3fff, v >> 14 & 0x3fff);
            vec![if v >> 28 & 1 == 1 { 0x10 } else { 0 }, 0, 0, 0, w as u8, (w >> 8) as u8, 0, h as u8, (h >> 8) as u8, 0]
        }
    };
    head[0] |= 0x0c;
    let mut body = b"WEBP".to_vec();
    chunk(&mut body, *b"VP8X", &head);
    parts.iter().filter(|p| !matches!(&p.0, b"VP8X" | b"EXIF" | b"XMP ")).for_each(|p| chunk(&mut body, p.0, p.1));
    chunk(&mut body, *b"EXIF", exif);
    chunk(&mut body, *b"XMP ", xmp);
    [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body].concat()
}

/// Hängt ein neues Hauptverzeichnis an, das zusätzlich zu den alten Feldern die Angaben enthält.
fn tiff(d: Vec<u8>, i: &FileInfo, xmp: &[u8]) -> Vec<u8> {
    let old: Option<Vec<Field>> = Dir::new(&d).and_then(|(t, at)| {
        (0..t.n16(at)? as usize)
            .map(|k| {
                let e = at + 2 + k * 12;
                let tag = t.n16(e)?;
                let (kind, n, _) = t.find(at, tag)?;
                // Verweise auf lange Daten bleiben unverändert, deshalb zählen hier nur die vier Bytes.
                Some(Field { tag, kind, n: n as u32, data: t.d.get(e + 8..e + 12)?.to_vec() })
            })
            .collect()
    });
    let Some(mut all) = old else { return d };
    if d.len() + xmp.len() + 100_000 > u32::MAX as usize {
        return d;
    }
    let mut out = d;
    let mut new = fields(i, &mut out);
    new.push(Field { tag: 700, kind: 1, n: xmp.len() as u32, data: xmp.to_vec() });
    let iptc = to_iptc(i);
    new.push(Field { tag: 33723, kind: 7, n: iptc.len() as u32, data: iptc });
    for f in &mut new {
        if f.data.len() > 4 {
            out.resize(out.len().next_multiple_of(2), 0);
            let at = out.len() as u32;
            out.extend(&f.data);
            f.data = at.to_be_bytes().to_vec();
        }
    }
    all.retain(|f| !new.iter().any(|n| n.tag == f.tag));
    all.extend(new);
    out.resize(out.len().next_multiple_of(2), 0);
    let at = out.len();
    out[4..8].copy_from_slice(&(at as u32).to_be_bytes());
    out.extend(dir(all, at));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::PixelBuf;
    use crate::color::ColorSetup;
    use crate::io::flat::{self, ExportOptions};

    fn info() -> FileInfo {
        FileInfo {
            title: "Blaue Stunde".into(),
            author: "Müller & Söhne".into(),
            caption: "Berge <im> Abendlicht".into(),
            keywords: vec!["Berge".into(), "Abend \"rot\"".into()],
            copyright: "© 2026 Müller".into(),
            url: "https://example.org/a?b=1&c=2".into(),
            rating: 4,
            shot: Some(Box::new(Shot { make: "Kamera".into(), model: "X 1".into(), lens: "35 mm".into(), taken: "2026:05:01 10:20:30".into(), time: 0.004, aperture: 2.8, iso: 400, focal: 35.0, place: Some([48.137, -11.575]) })),
        }
    }
    #[test]
    fn every_format_returns_what_was_written() {
        let p = PixelBuf::filled(7, 5, [10, 200, 30, 255]);
        for format in [Format::Jpeg, Format::Png, Format::WebP, Format::Tiff] {
            let v = flat::encode(&p, &ColorSetup::default(), &ExportOptions { format, dpi: 300.0, info: info(), ..Default::default() }).unwrap();
            let o = read(&v);
            let (a, b) = (info().shot.unwrap(), o.shot.clone().unwrap());
            assert!((a.time - b.time).abs() < 1e-6 && (a.place.unwrap()[1] - b.place.unwrap()[1]).abs() < 1e-5, "{format:?}");
            assert_eq!(FileInfo { shot: None, ..o.clone() }, FileInfo { shot: None, ..info() }, "{format:?}");
            assert_eq!((b.model, b.iso, b.aperture, b.taken), (a.model, a.iso, a.aperture, a.taken));
            // Das Bild selbst bleibt lesbar.
            let d = crate::io::open_bytes(&v, format.ext(), "x").unwrap().doc;
            assert_eq!((d.width, d.height, d.info.title.as_str()), (7, 5, "Blaue Stunde"), "{format:?}");
            if format != Format::WebP {
                assert_eq!(d.dpi, 300.0);
            }
        }
    }
    #[test]
    fn broken_files_do_no_harm() {
        let p = PixelBuf::filled(7, 5, [10, 200, 30, 255]);
        for format in [Format::Jpeg, Format::Png, Format::WebP, Format::Tiff] {
            let v = flat::encode(&p, &ColorSetup::default(), &ExportOptions { format, info: info(), ..Default::default() }).unwrap();
            for n in (0..v.len()).step_by(3) {
                read(&v[..n]);
                let mut w = v.clone();
                w[n] ^= 0xff;
                read(&w);
            }
        }
    }
}
