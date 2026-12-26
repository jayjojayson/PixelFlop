//! QR- und Strichcodes als Felder und als scharfe Formen.

use crate::shape::{Anchor, SubPath};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Qr,
    Code128,
    Code39,
    Ean13,
    Ean8,
    Upc,
}
impl Code {
    pub const ALL: [Code; 6] = [Code::Qr, Code::Code128, Code::Code39, Code::Ean13, Code::Ean8, Code::Upc];
    pub fn name(self) -> &'static str {
        ["QR-Code", "Code 128", "Code 39", "EAN-13", "EAN-8", "UPC-A"][self as usize]
    }
}
/// Fehlerkorrektur: 7, 15, 25 oder 30 Prozent dürfen unlesbar sein.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Safety {
    Low,
    #[default]
    Medium,
    High,
    Best,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Empty,
    TooLong,
    /// Zeichen, die dieser Code nicht kennt.
    Letters,
    /// Falsche Anzahl Ziffern, erwartet wird diese.
    Digits(usize),
    /// Prüfziffer falsch, richtig wäre diese.
    Check(u8),
}
/// Ein fertiger Code: Felder zeilenweise, ohne Ruhezone.
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub on: Vec<bool>,
    /// Freier Rand in Feldern, den Lesegeräte brauchen.
    pub quiet: usize,
    /// Klartext unter dem Strichcode, samt Prüfziffer.
    pub text: String,
}
impl Grid {
    fn at(&self, x: usize, y: usize) -> bool {
        self.on[y * self.w + x]
    }
    /// Umrisse im Maß `size` je Feld. Strichcodes werden `tall` Felder hoch.
    pub fn path(&self, size: f32, tall: f32) -> Vec<SubPath> {
        let mut v = vec![];
        let mut slab = |x: usize, y: f32, n: usize, h: f32| {
            let (a, b, c, d) = (x as f32 * size, y * size, (x + n) as f32 * size, (y + h) * size);
            v.push(SubPath { anchors: [[a, b], [c, b], [c, d], [a, d]].map(Anchor::corner).to_vec(), closed: true, op: None });
        };
        if self.h == 1 {
            runs(self, 0).into_iter().for_each(|(x, n)| slab(x, 0.0, n, tall));
            return v;
        }
        // Gleiche Läufe in Folgezeilen werden ein Rechteck, damit beim Rastern keine Fugen bleiben.
        let mut open: Vec<(usize, usize, usize)> = vec![];
        for y in 0..=self.h {
            let now = if y < self.h { runs(self, y) } else { vec![] };
            open.retain(|&(x, n, from)| {
                let on = now.contains(&(x, n));
                if !on {
                    slab(x, from as f32, n, (y - from) as f32);
                }
                on
            });
            for (x, n) in now {
                if !open.iter().any(|o| (o.0, o.1) == (x, n)) {
                    open.push((x, n, y));
                }
            }
        }
        v
    }
}
fn runs(g: &Grid, y: usize) -> Vec<(usize, usize)> {
    let (mut v, mut x) = (vec![], 0);
    while x < g.w {
        let n = (x..g.w).take_while(|x| g.at(*x, y)).count();
        if n > 0 {
            v.push((x, n));
        }
        x += n.max(1);
    }
    v
}

pub fn make(code: Code, text: &str, safety: Safety) -> Result<Grid, Fault> {
    let text = if code == Code::Qr { text } else { text.trim() };
    if text.is_empty() {
        return Err(Fault::Empty);
    }
    match code {
        Code::Qr => qr(text, safety),
        Code::Code128 => code128(text),
        Code::Code39 => code39(text),
        Code::Ean13 => ean(text, 13),
        Code::Ean8 => ean(text, 8),
        Code::Upc => ean(text, 12),
    }
}

// ---- Strichcodes ----

fn bars(on: Vec<bool>, quiet: usize, text: String) -> Grid {
    Grid { w: on.len(), h: 1, on, quiet, text }
}
/// Breiten von Strich und Lücke im Wechsel, beginnend mit einem Strich.
fn widths(v: &mut Vec<bool>, w: &str) {
    for (i, c) in w.bytes().enumerate() {
        v.extend(std::iter::repeat_n(i % 2 == 0, usize::from(c - b'0')));
    }
}
const C128: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141", "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];
fn code128(s: &str) -> Result<Grid, Fault> {
    let b = s.as_bytes();
    if b.len() > 80 {
        return Err(Fault::TooLong);
    }
    if b.iter().any(|c| !(32..127).contains(c)) {
        return Err(Fault::Letters);
    }
    let digits = |i: usize| b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    // Satz C fasst je zwei Ziffern zusammen; er lohnt sich ab vier, mitten im Text ab sechs.
    let mut pairs = digits(0) >= 4 || b.len() == 2 && digits(0) == 2;
    let mut v = vec![if pairs { 105 } else { 104 }];
    let mut i = 0;
    while i < b.len() {
        let n = digits(i);
        if pairs && n < 2 {
            pairs = false;
            v.push(100);
        } else if !pairs && n % 2 == 0 && (n >= 6 || n >= 4 && i + n == b.len()) {
            pairs = true;
            v.push(99);
        }
        if pairs {
            v.push(usize::from(b[i] - b'0') * 10 + usize::from(b[i + 1] - b'0'));
            i += 2;
        } else {
            v.push(usize::from(b[i] - 32));
            i += 1;
        }
    }
    v.push((v[0] + v.iter().enumerate().map(|(i, x)| i * x).sum::<usize>()) % 103);
    v.push(106);
    let mut on = vec![];
    v.iter().for_each(|x| widths(&mut on, C128[*x]));
    Ok(bars(on, 10, s.into()))
}
const C39: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ-. $/+%*";
/// Neun Teile je Zeichen, gesetzte Bits sind breit.
const W39: [u16; 44] = [
    0x034, 0x121, 0x061, 0x160, 0x031, 0x130, 0x070, 0x025, 0x124, 0x064, 0x109, 0x049, 0x148, 0x019, 0x118, 0x058, 0x00D, 0x10C, 0x04C, 0x01C, 0x103, 0x043, 0x142, 0x013, 0x112, 0x052, 0x007, 0x106, 0x046, 0x016, 0x181, 0x0C1, 0x1C0, 0x091, 0x190, 0x0D0, 0x085, 0x184, 0x0C4, 0x0A8, 0x0A2, 0x08A, 0x02A, 0x094,
];
fn code39(s: &str) -> Result<Grid, Fault> {
    let s = s.to_uppercase();
    if s.len() > 60 {
        return Err(Fault::TooLong);
    }
    if s.contains('*') || s.chars().any(|c| !C39.contains(c)) {
        return Err(Fault::Letters);
    }
    let mut on = vec![];
    for c in format!("*{s}*").chars() {
        // Reihenfolge der Tabelle: … Z - . Leerzeichen $ / + % *
        let w = W39[C39.find(c).unwrap_or(0)];
        if !on.is_empty() {
            on.push(false);
        }
        for i in 0..9 {
            on.extend(std::iter::repeat_n(i % 2 == 0, if w >> (8 - i) & 1 == 1 { 3 } else { 1 }));
        }
    }
    Ok(bars(on, 10, s))
}
const LEFT: [u8; 10] = [0x0D, 0x19, 0x13, 0x3D, 0x23, 0x31, 0x2F, 0x3B, 0x37, 0x0B];
/// Welche der linken Ziffern gespiegelt stehen, je nach erster Ziffer.
const PARITY: [u8; 10] = [0, 0x0B, 0x0D, 0x0E, 0x13, 0x19, 0x1C, 0x15, 0x16, 0x1A];
fn ean(s: &str, n: usize) -> Result<Grid, Fault> {
    let s: String = s.chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    if !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Fault::Letters);
    }
    let mut d: Vec<u8> = s.bytes().map(|c| c - b'0').collect();
    if d.len() != n && d.len() != n - 1 {
        return Err(Fault::Digits(n));
    }
    let sum: u32 = d[..n - 1].iter().rev().enumerate().map(|(i, x)| u32::from(*x) * if i % 2 == 0 { 3 } else { 1 }).sum();
    let check = ((10 - sum % 10) % 10) as u8;
    match d.get(n - 1) {
        Some(c) if *c != check => return Err(Fault::Check(check)),
        Some(_) => {}
        None => d.push(check),
    }
    let text: String = d.iter().map(|x| char::from(b'0' + x)).collect();
    let (first, d) = match n {
        13 => (d[0], &d[1..]),
        _ => (0, &d[..]),
    };
    let half = d.len() / 2;
    let mut on = vec![true, false, true];
    let mut put = |b: u8| on.extend((0..7).rev().map(|i| b >> i & 1 == 1));
    for (i, x) in d.iter().enumerate() {
        let l = LEFT[usize::from(*x)];
        if i == half {
            // Trennzeichen in der Mitte, fünf Felder; das Feld davor und danach trägt `put` nicht.
            break;
        }
        let turned = n == 13 && PARITY[usize::from(first)] >> (5 - i) & 1 == 1;
        put(if turned { (!l & 0x7F).reverse_bits() >> 1 } else { l });
    }
    on.extend([false, true, false, true, false]);
    let mut put = |b: u8| on.extend((0..7).rev().map(|i| b >> i & 1 == 1));
    d[half..].iter().for_each(|x| put(!LEFT[usize::from(*x)] & 0x7F));
    on.extend([true, false, true]);
    Ok(bars(on, 11, text))
}

// ---- QR ----

const ECC: [[u8; 40]; 4] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
const BLOCKS: [[u8; 40]; 4] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];
/// Lage der kleinen Ausrichtungsmuster.
fn aligned(v: usize) -> Vec<usize> {
    if v == 1 {
        return vec![];
    }
    let n = v / 7 + 2;
    let step = (v * 8 + n * 3 + 5) / (n * 4 - 4) * 2;
    let mut p: Vec<usize> = (0..n - 1).map(|i| v * 4 + 10 - i * step).collect();
    p.push(6);
    p.reverse();
    p
}
fn raw_bits(v: usize) -> usize {
    let mut r = (16 * v + 128) * v + 64;
    if v >= 2 {
        let n = v / 7 + 2;
        r -= (25 * n - 10) * n - 55;
        if v >= 7 {
            r -= 36;
        }
    }
    r
}
fn gf(mut x: u8, y: u8) -> u8 {
    let mut z = 0;
    for i in 0..8 {
        if y >> i & 1 == 1 {
            z ^= x;
        }
        x = x << 1 ^ if x & 0x80 != 0 { 0x1D } else { 0 };
    }
    z
}
/// Prüfbytes nach Reed-Solomon.
fn ecc(data: &[u8], n: usize) -> Vec<u8> {
    let mut g = vec![0u8; n];
    g[n - 1] = 1;
    let mut root = 1;
    for _ in 0..n {
        for j in 0..n {
            g[j] = gf(g[j], root) ^ if j + 1 < n { g[j + 1] } else { 0 };
        }
        root = gf(root, 2);
    }
    let mut r = vec![0u8; n];
    for b in data {
        let f = b ^ r[0];
        r.rotate_left(1);
        r[n - 1] = 0;
        r.iter_mut().zip(&g).for_each(|(r, g)| *r ^= gf(*g, f));
    }
    r
}
const ALNUM: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
fn qr(text: &str, safety: Safety) -> Result<Grid, Fault> {
    let b = text.as_bytes();
    let mode = if b.iter().all(u8::is_ascii_digit) { 0 } else if text.chars().all(|c| ALNUM.contains(c)) { 1 } else { 2 };
    let s = safety as usize;
    let count_bits = |v: usize| [[10, 12, 14], [9, 11, 13], [8, 16, 16]][mode][if v < 10 { 0 } else if v < 27 { 1 } else { 2 }];
    let len = [b.len() / 3 * 10 + [0, 4, 7][b.len() % 3], b.len() / 2 * 11 + b.len() % 2 * 6, b.len() * 8][mode];
    let room = |v: usize| raw_bits(v) / 8 - usize::from(ECC[s][v - 1]) * usize::from(BLOCKS[s][v - 1]);
    let v = (1..=40).find(|v| 4 + count_bits(*v) + len <= room(*v) * 8).ok_or(Fault::TooLong)?;
    // Bits: Art, Länge, Inhalt, Ende, Füllung
    let mut bits: Vec<bool> = vec![];
    let mut put = |x: usize, n: usize| bits.extend((0..n).rev().map(|i| x >> i & 1 == 1));
    put([1, 2, 4][mode], 4);
    put(b.len(), count_bits(v));
    let alnum = |c: u8| ALNUM.bytes().position(|x| x == c).unwrap_or(0);
    match mode {
        0 => b.chunks(3).for_each(|c| put(c.iter().fold(0, |s, d| s * 10 + usize::from(d - b'0')), [0, 4, 7, 10][c.len()])),
        1 => b.chunks(2).for_each(|c| if c.len() == 2 { put(alnum(c[0]) * 45 + alnum(c[1]), 11) } else { put(alnum(c[0]), 6) }),
        _ => b.iter().for_each(|c| put(usize::from(*c), 8)),
    }
    let cap = room(v) * 8;
    bits.extend(std::iter::repeat_n(false, 4.min(cap - bits.len())));
    bits.resize(bits.len().next_multiple_of(8), false);
    let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |s, b| s << 1 | u8::from(*b))).collect();
    for i in 0.. {
        if data.len() >= room(v) {
            break;
        }
        data.push(if i % 2 == 0 { 0xEC } else { 0x11 });
    }
    // Blöcke mit Prüfbytes, verschränkt
    let (nb, ne, all) = (usize::from(BLOCKS[s][v - 1]), usize::from(ECC[s][v - 1]), raw_bits(v) / 8);
    let (short, len) = (nb - all % nb, all / nb - ne);
    let mut at = 0;
    let parts: Vec<(&[u8], Vec<u8>)> = (0..nb)
        .map(|i| {
            let n = len + usize::from(i >= short);
            let d = &data[at..at + n];
            at += n;
            (d, ecc(d, ne))
        })
        .collect();
    let mut out: Vec<u8> = (0..=len).flat_map(|i| parts.iter().filter_map(move |p| p.0.get(i).copied())).collect();
    out.extend((0..ne).flat_map(|i| parts.iter().map(move |p| p.1[i])));

    let n = v * 4 + 17;
    let (mut on, mut fixed) = (vec![false; n * n], vec![false; n * n]);
    let mut set = |x: usize, y: usize, b: bool| (on[y * n + x], fixed[y * n + x]) = (b, true);
    for i in 0..n {
        set(6, i, i % 2 == 0);
        set(i, 6, i % 2 == 0);
    }
    for (cx, cy) in [(3i32, 3i32), (n as i32 - 4, 3), (3, n as i32 - 4)] {
        for dy in -4..=4i32 {
            for dx in -4..=4i32 {
                let (x, y, d) = (cx + dx, cy + dy, dx.abs().max(dy.abs()));
                if (0..n as i32).contains(&x) && (0..n as i32).contains(&y) {
                    set(x as usize, y as usize, d != 2 && d != 4);
                }
            }
        }
    }
    let al = aligned(v);
    for (i, cy) in al.iter().enumerate() {
        for (j, cx) in al.iter().enumerate() {
            let last = al.len() - 1;
            if matches!((i, j), (0, 0)) || (i, j) == (0, last) || (i, j) == (last, 0) {
                continue;
            }
            for dy in 0..5usize {
                for dx in 0..5usize {
                    set(cx + dx - 2, cy + dy - 2, dx.abs_diff(2).max(dy.abs_diff(2)) != 1);
                }
            }
        }
    }
    if v >= 7 {
        let rem = (0..12).fold(v, |r, _| (r << 1) ^ ((r >> 11) * 0x1F25));
        let bits = v << 12 | rem;
        for i in 0..18 {
            let (a, b) = (n - 11 + i % 3, i / 3);
            set(a, b, bits >> i & 1 == 1);
            set(b, a, bits >> i & 1 == 1);
        }
    }
    let format = |mask: usize| {
        let d = [1, 0, 3, 2][s] << 3 | mask;
        let rem = (0..10).fold(d, |r, _| (r << 1) ^ ((r >> 9) * 0x537));
        (d << 10 | rem) ^ 0x5412
    };
    let mark = |mask: usize, set: &mut dyn FnMut(usize, usize, bool)| {
        let f = format(mask);
        let bit = |i: usize| f >> i & 1 == 1;
        (0..6).for_each(|i| set(8, i, bit(i)));
        set(8, 7, bit(6));
        set(8, 8, bit(7));
        set(7, 8, bit(8));
        (9..15).for_each(|i| set(14 - i, 8, bit(i)));
        (0..8).for_each(|i| set(n - 1 - i, 8, bit(i)));
        (8..15).for_each(|i| set(8, n - 15 + i, bit(i)));
        set(8, n - 8, true);
    };
    mark(0, &mut set);
    // Daten im Zickzack von rechts unten
    let mut i = 0;
    for k in 0..(n - 1) / 2 {
        let r = n - 1 - 2 * k;
        let r = if r <= 6 { r - 1 } else { r };
        for step in 0..n {
            for x in [r, r - 1] {
                let y = if (r + 1) & 2 == 0 { n - 1 - step } else { step };
                if !fixed[y * n + x] && i < out.len() * 8 {
                    on[y * n + x] = out[i / 8] >> (7 - i % 8) & 1 == 1;
                    i += 1;
                }
            }
        }
    }
    // Die Maske mit den wenigsten störenden Mustern gewinnt.
    let best = (0..8)
        .map(|m| {
            let mut g = on.clone();
            for y in 0..n {
                for x in 0..n {
                    let flip = match m {
                        0 => (x + y) % 2 == 0,
                        1 => y % 2 == 0,
                        2 => x % 3 == 0,
                        3 => (x + y) % 3 == 0,
                        4 => (x / 3 + y / 2) % 2 == 0,
                        5 => x * y % 2 + x * y % 3 == 0,
                        6 => (x * y % 2 + x * y % 3) % 2 == 0,
                        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                    };
                    g[y * n + x] ^= flip && !fixed[y * n + x];
                }
            }
            mark(m, &mut |x, y, b| g[y * n + x] = b);
            (penalty(&g, n), g)
        })
        .min_by_key(|g| g.0);
    let on = best.map(|b| b.1).unwrap_or_default();
    Ok(Grid { w: n, h: n, on, quiet: 4, text: text.into() })
}
fn penalty(g: &[bool], n: usize) -> usize {
    let mut p = 0;
    for turn in [false, true] {
        let at = |a: usize, b: usize| if turn { g[b * n + a] } else { g[a * n + b] };
        for a in 0..n {
            let line: Vec<bool> = (0..n).map(|b| at(a, b)).collect();
            p += line.chunk_by(|a, b| a == b).filter(|c| c.len() >= 5).map(|c| c.len() - 2).sum::<usize>();
            const F: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
            p += line.windows(11).filter(|w| **w == F || w.iter().rev().eq(F.iter())).count() * 40;
        }
    }
    for y in 0..n - 1 {
        for x in 0..n - 1 {
            let c = g[y * n + x];
            if c == g[y * n + x + 1] && c == g[(y + 1) * n + x] && c == g[(y + 1) * n + x + 1] {
                p += 3;
            }
        }
    }
    let dark = g.iter().filter(|b| **b).count();
    p + (dark * 20).abs_diff(n * n * 10) / (n * n) * 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_digits() {
        assert_eq!(make(Code::Ean13, "400638133393", Safety::Low).unwrap().text, "4006381333931");
        assert_eq!(make(Code::Ean13, "4006381333930", Safety::Low), Err(Fault::Check(1)));
        assert_eq!(make(Code::Ean8, "9638507", Safety::Low).unwrap().text, "96385074");
        assert_eq!(make(Code::Upc, "03600029145", Safety::Low).unwrap().text, "036000291452");
        assert_eq!(make(Code::Ean8, "123", Safety::Low), Err(Fault::Digits(8)));
        assert_eq!(make(Code::Code39, "ä", Safety::Low), Err(Fault::Letters));
        assert_eq!(make(Code::Qr, "", Safety::Low), Err(Fault::Empty));
        assert_eq!(make(Code::Qr, &"x".repeat(3000), Safety::Low), Err(Fault::TooLong));
    }
    #[test]
    fn sizes_follow_the_standard() {
        for (t, s, w) in [("HELLO WORLD", Safety::High, 21), (&"1".repeat(7089), Safety::Low, 177), (&"x".repeat(2953), Safety::Low, 177), (&"x".repeat(1273), Safety::Best, 177), (&"x".repeat(271), Safety::Low, 57)] {
            assert_eq!(make(Code::Qr, t, s).unwrap().w, w, "{}", t.len());
        }
        for (c, t, w) in [(Code::Ean13, "4006381333931", 95), (Code::Ean8, "96385074", 67), (Code::Upc, "036000291452", 95)] {
            assert_eq!(make(c, t, Safety::Low).unwrap().w, w);
        }
        // Codewort des Standards: Prüfbytes zu „HELLO WORLD“, Version 1 M
        assert_eq!(ecc(&[32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17], 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }
    #[test]
    fn outline_covers_the_same_fields() {
        let g = make(Code::Qr, "https://example.org/größe", Safety::Medium).unwrap();
        let area: f32 = g.path(2.0, 1.0).iter().map(|s| (s.anchors[2].p[0] - s.anchors[0].p[0]) * (s.anchors[2].p[1] - s.anchors[0].p[1])).sum();
        assert_eq!(area as usize, g.on.iter().filter(|b| **b).count() * 4);
    }
    /// Mit `PIXELFLOP_CODES=<Ordner>` entstehen Bilder zum Gegenprüfen mit einem fremden Leser.
    #[test]
    fn samples_for_other_readers() {
        let Some(dir) = std::env::var_os("PIXELFLOP_CODES") else { return };
        let dir = std::path::Path::new(&dir);
        let mut list = vec![];
        let long = "Lange Texte brauchen mehr Felder. ".repeat(60);
        for (i, s) in [Safety::Low, Safety::Medium, Safety::High, Safety::Best].into_iter().enumerate() {
            for (k, t) in ["0123456789012345", "PIXEL FLOP 42", "https://example.org/?q=größe", &long[..180], &long[..600], &long[..1200]].into_iter().enumerate() {
                list.push((format!("qr-{i}-{k}"), Code::Qr, t.to_string(), s));
            }
        }
        for (i, (c, t)) in [(Code::Code128, "PixelFlop 12345678"), (Code::Code128, "20261226"), (Code::Code128, "ab123"), (Code::Code39, "PIXEL-42 $/+%."), (Code::Ean13, "4006381333931"), (Code::Ean13, "9783161484100"), (Code::Ean8, "96385074"), (Code::Upc, "036000291452")].into_iter().enumerate() {
            list.push((format!("bar-{i}"), c, t.into(), Safety::Low));
        }
        let mut index = String::new();
        for (name, c, t, s) in list {
            let g = make(c, &t, s).unwrap();
            let (k, tall) = (4, if g.h == 1 { 40 } else { g.h });
            let (w, h) = ((g.w + 2 * g.quiet) * k, (tall + 2 * g.quiet) * k);
            let px: Vec<u8> = (0..w * h).map(|i| {
                let (x, y) = ((i % w / k).wrapping_sub(g.quiet), (i / w / k).wrapping_sub(g.quiet));
                if x < g.w && y < tall && g.at(x, if g.h == 1 { 0 } else { y }) { 0 } else { 255 }
            }).collect();
            image::GrayImage::from_raw(w as u32, h as u32, px).unwrap().save(dir.join(format!("{name}.png"))).unwrap();
            index += &format!("{name}.png\t{}\n", g.text);
        }
        std::fs::write(dir.join("index.txt"), index).unwrap();
    }
}
