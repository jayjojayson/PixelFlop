//! Findet doppelte und fast gleiche Fotos allein aus dem Bildinhalt.

use crate::buffer::PixelBuf;
use crate::shelf::{self, Photo};
use crate::transform::{Resample, resample};
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Mittlere Farben eines Fotos in vier mal vier Feldern.
type Tones = [[u8; 3]; 16];

/// Was für den Vergleich von einem Foto bleibt.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub size: u64,
    pub changed: u64,
    /// 0, solange sich das Bild nicht lesen ließ
    pub w: u32,
    pub h: u32,
    pub when: i64,
    /// Aufnahmezeit aus dem Foto selbst
    taken: Option<i64>,
    /// Bewertet, beschriftet, entwickelt oder mit Ebenen daneben
    pub marked: bool,
    raw: bool,
    print: u64,
    tones: Tones,
    /// Fotos mit derselben Zahl haben Byte für Byte denselben Inhalt.
    same: Option<usize>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Near {
    /// Byte für Byte gleich
    Same,
    /// Dasselbe Bild in anderer Größe, anderem Format oder leicht verändert
    #[default]
    Alike,
    /// Auch kurz nacheinander aufgenommene
    Similar,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Twin {
    /// Plätze in der Liste; vorn steht das Foto, das sich zu behalten lohnt.
    pub items: Vec<usize>,
    /// Alle Dateien sind genau gleich.
    pub exact: bool,
}

impl Item {
    /// `small` ist das kleine Bild aus der Vorschau.
    pub fn new(p: &Photo, small: Option<&PixelBuf>) -> Item {
        let m = p.marks();
        let (w, h, print) = p.facts.as_ref().map_or((0, 0, 0), |f| (f.w, f.h, f.print));
        let mut tones = Tones::default();
        if let Some(b) = small.filter(|b| b.w > 0 && b.h > 0) {
            let s = resample(b, 4, 4, Resample::Bilinear);
            (0..16).for_each(|i| {
                let c = s.get(i % 4, i / 4);
                tones[i as usize] = [c[0], c[1], c[2]];
            });
        }
        Item {
            path: p.path.clone(),
            size: p.size,
            changed: p.changed,
            w: if small.is_some() { w } else { 0 },
            h,
            when: p.when(),
            taken: p.shot().and_then(|s| shelf::seconds(&s.taken)),
            marked: !shelf::belongings(&p.path).is_empty() || p.side.as_ref().is_some_and(|s| s.own) || m.info.rating > 0 || m.label > 0,
            raw: shelf::is_raw(&p.path),
            print,
            tones,
            same: None,
        }
    }
    /// Leere oder einfarbige Bilder sehen alle gleich aus; für sie zählt nur der Inhalt der Datei.
    fn plain(&self) -> bool {
        let v = |c: usize| (self.tones.iter().map(|t| t[c]).min(), self.tones.iter().map(|t| t[c]).max());
        self.w == 0 || (0..3).all(|c| matches!(v(c), (Some(a), Some(b)) if b - a < 10))
    }
    fn near(&self, o: &Item, most: Near) -> bool {
        let (bits, tone) = match most {
            Near::Same => return false,
            Near::Alike => (6, 9.0),
            Near::Similar => (13, 18.0),
        };
        // RAW und das JPEG daraus gehören zusammen und sind keine Doppel.
        if self.raw != o.raw || (self.print ^ o.print).count_ones() > bits || self.plain() || o.plain() {
            return false;
        }
        // Zu verschiedenen Zeiten aufgenommen heißt: zwei Fotos, auch wenn sie sich gleichen.
        if most == Near::Alike && self.taken.zip(o.taken).is_some_and(|(a, b)| a != b) {
            return false;
        }
        let (a, b) = (self.w as f32 / self.h.max(1) as f32, o.w as f32 / o.h.max(1) as f32);
        let d: u32 = self.tones.iter().flatten().zip(o.tones.iter().flatten()).map(|(a, b)| a.abs_diff(*b) as u32).sum();
        (a / b).ln().abs() < 0.03 && d as f32 / 48.0 <= tone
    }
}

fn hash(p: &Path) -> std::io::Result<u64> {
    let (mut f, mut h, mut b) = (std::fs::File::open(p)?, DefaultHasher::new(), vec![0; 1 << 18]);
    loop {
        match f.read(&mut b)? {
            0 => return Ok(h.finish()),
            n => h.write(&b[..n]),
        }
    }
}
/// Vergleicht zwei Dateien Byte für Byte.
pub fn equal(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut f, mut g) = (std::fs::File::open(a)?, std::fs::File::open(b)?);
    if f.metadata()?.len() != g.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0; 1 << 18], vec![0; 1 << 18]);
    loop {
        let n = f.read(&mut x)?;
        if n == 0 {
            return Ok(g.read(&mut y)? == 0);
        }
        if let Err(e) = g.read_exact(&mut y[..n]) {
            return if e.kind() == std::io::ErrorKind::UnexpectedEof { Ok(false) } else { Err(e) };
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}
/// Sucht Dateien mit genau gleichem Inhalt. Gelesen wird nur, was gleich groß ist.
pub fn same(v: &mut [Item], stop: impl Fn() -> bool + Sync) {
    let mut by: HashMap<u64, Vec<usize>> = HashMap::new();
    v.iter().enumerate().filter(|i| i.1.size > 0).for_each(|(i, p)| by.entry(p.size).or_default().push(i));
    let list: Vec<usize> = by.into_values().filter(|l| l.len() > 1).flatten().collect();
    let sums: Vec<(usize, u64)> = list.into_par_iter().filter(|_| !stop()).filter_map(|i| Some((i, hash(&v[i].path).ok()?))).collect();
    let mut by: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
    sums.into_iter().for_each(|(i, h)| by.entry((v[i].size, h)).or_default().push(i));
    for l in by.into_values().filter(|l| l.len() > 1) {
        let mut heads: Vec<usize> = vec![];
        for i in l {
            // Die Zahl allein genügt nicht, wenn danach etwas in den Papierkorb soll.
            let head = heads.iter().copied().find(|h| equal(&v[*h].path, &v[i].path).unwrap_or(false)).unwrap_or_else(|| {
                heads.push(i);
                i
            });
            v[i].same = Some(head);
        }
    }
}
/// Ordnet Doppel zu Gruppen. Vorn steht das größte Bild, bei gleichen Dateien das bewertete und dann das älteste.
pub fn find(v: &[Item], most: Near) -> Vec<Twin> {
    // „Foto (1)“ oder „Foto Kopie“ sind länger als das Original daneben.
    let rank = |a: &usize, b: &usize| {
        let (a, b) = (&v[*a], &v[*b]);
        let area = |i: &Item| i.w as u64 * i.h as u64;
        area(b).cmp(&area(a)).then(b.marked.cmp(&a.marked)).then(b.size.cmp(&a.size)).then(a.changed.cmp(&b.changed)).then(a.path.as_os_str().len().cmp(&b.path.as_os_str().len())).then(a.path.cmp(&b.path))
    };
    let mut order: Vec<usize> = (0..v.len()).collect();
    order.sort_by(rank);
    let mut left = vec![true; v.len()];
    let mut out = vec![];
    for (n, i) in order.iter().copied().enumerate() {
        if !left[i] {
            continue;
        }
        let a = &v[i];
        // Eine geänderte Fassung ist kein Doppel ihres Originals.
        let kin = |b: &Item| shelf::origin(&b.path).as_ref() == Some(&a.path) || shelf::origin(&a.path).as_ref() == Some(&b.path);
        let hit = |j: &usize| left[*j] && (a.same.is_some() && a.same == v[*j].same || a.near(&v[*j], most) && !kin(&v[*j]));
        let rest = &order[n + 1..];
        let more: Vec<usize> = if rest.len() > 4000 { rest.par_iter().copied().filter(hit).collect() } else { rest.iter().copied().filter(hit).collect() };
        if more.is_empty() {
            continue;
        }
        let exact = a.same.is_some() && more.iter().all(|j| v[*j].same == a.same);
        let items: Vec<usize> = std::iter::once(i).chain(more).collect();
        items.iter().for_each(|i| left[*i] = false);
        out.push(Twin { items, exact });
    }
    // Sichere Treffer zuerst, darin nach Aufnahmezeit.
    out.sort_by_key(|t| (!t.exact, v[t.items[0]].when, t.items[0]));
    out
}
impl Item {
    /// Ist dieses Foto neben dem anderen sicher überflüssig? Zwei volle Aufnahmen aus derselben Sekunde
    /// können aus einer Serie stammen, darüber entscheidet besser ein Mensch.
    pub fn spare(&self, best: &Item) -> bool {
        self.same.is_some() && self.same == best.same || self.near(best, Near::Alike) && !(self.taken.is_some() && best.taken.is_some() && (self.w, self.h) == (best.w, best.h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::flat::{self, ExportOptions, Format};

    fn scene(seed: u32, w: u32, h: u32) -> PixelBuf {
        let r = |n: u32| (seed.wrapping_mul(2_654_435_761).wrapping_add(n.wrapping_mul(40_503)) >> 7 & 255) as f32 / 255.0;
        let mut b = PixelBuf::new(w, h);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
                let k = |n: u32| ((u * (3.0 + 6.0 * r(n)) + v * (2.0 + 5.0 * r(n + 9)) + r(n + 20) * 6.0).sin() * 0.5 + 0.5) * 220.0 + 20.0;
                b.set(x, y, [k(1) as u8, k(2) as u8, k(3) as u8, 255]);
            }
        }
        b
    }
    fn jpg(b: &PixelBuf, q: u8) -> Vec<u8> {
        flat::encode(b, &Default::default(), &ExportOptions { format: Format::Jpeg, quality: q, ..Default::default() }).unwrap()
    }
    fn items(dir: &Path) -> Vec<Item> {
        let mut v: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        v.sort();
        let mut v: Vec<Item> = v
            .into_iter()
            .map(|p| {
                let mut q = Photo::new(p);
                let (f, b) = shelf::look(&q.path, 448).unwrap();
                q.facts = Some(f);
                Item::new(&q, Some(&b))
            })
            .collect();
        same(&mut v, || false);
        v
    }

    #[test]
    fn copies_and_variants_are_found() {
        let d = std::env::temp_dir().join(format!("pixelflop-twins-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let put = |n: &str, b: Vec<u8>| std::fs::write(d.join(n), b).unwrap();
        for i in 0..12 {
            put(&format!("s{i:02}.jpg"), jpg(&scene(i, 900, 600), 92));
        }
        put("s03 Kopie.jpg", std::fs::read(d.join("s03.jpg")).unwrap());
        put("s05 klein.jpg", jpg(&resample(&scene(5, 900, 600), 450, 300, Resample::Bicubic), 60));
        let mut lit = scene(7, 900, 600);
        lit.data.chunks_exact_mut(4).for_each(|p| (0..3).for_each(|c| p[c] = (p[c] as f32 * 1.04) as u8));
        put("s07 heller.png", flat::encode(&lit, &Default::default(), &ExportOptions { format: Format::Png, ..Default::default() }).unwrap());
        // Die eigene Fassung eines Fotos und leere Blätter sind keine Doppel.
        put("s09_changed_copy.jpg", jpg(&scene(9, 900, 600), 80));
        for (n, c) in [("weiss.jpg", 255), ("grau.jpg", 250)] {
            let mut b = PixelBuf::new(900, 600);
            b.data.fill(c);
            put(n, jpg(&b, 90));
        }
        let v = items(&d);
        let names = |t: &[Twin]| {
            let mut n: Vec<Vec<String>> = t.iter().map(|t| t.items.iter().map(|i| v[*i].path.file_stem().unwrap().to_string_lossy().into_owned()).collect()).collect();
            n.sort();
            n
        };
        let t = find(&v, Near::Same);
        assert!(t.len() == 1 && t[0].exact);
        assert_eq!(names(&t), [["s03", "s03 Kopie"]]);
        let t = find(&v, Near::Alike);
        assert!(t[0].exact && !t[1].exact);
        let n = names(&t);
        assert_eq!(n.len(), 3, "{n:?}");
        assert!(n[0] == ["s03", "s03 Kopie"] && n[1] == ["s05", "s05 klein"] && n[2].len() == 2, "{n:?}");
        assert_eq!(names(&find(&v, Near::Similar)).len(), 3);
        // Gleich große, aber verschiedene Dateien bleiben verschieden.
        put("a.jpg", vec![1; 5000]);
        put("b.jpg", [vec![1; 4999], vec![2]].concat());
        assert!(!equal(&d.join("a.jpg"), &d.join("b.jpg")).unwrap() && equal(&d.join("a.jpg"), &d.join("a.jpg")).unwrap());
        std::fs::remove_dir_all(&d).unwrap();
    }
}
