//! Erzeugt `assets/PixelFlop-Coated.icc`, das mitgelieferte CMYK-Profil.
//!
//! Aufruf: `cargo run --release -p pixelflop-core --example coated_profile`
//!
//! Das Profil ist gerechnet, nicht gemessen: ein Yule-Nielsen-Neugebauer-Modell mit Farborten, wie sie für
//! Offsetdruck auf gestrichenem Papier üblich sind. Für verbindliche Druckdaten gehört das Profil der Druckerei
//! ins Dokument.

use rayon::prelude::*;

const N: f32 = 1.6;
const INK_LIMIT: f32 = 3.2;
const D50: [f32; 3] = [0.9642, 1.0, 0.8249];
/// Lab-Werte der 16 Übereinanderdrucke; Bit 0 Cyan, 1 Magenta, 2 Gelb, 3 Schwarz.
const PRIM: [[f32; 3]; 16] = [
    [95.0, 0.0, -2.0],
    [55.0, -37.0, -50.0],
    [48.0, 74.0, -3.0],
    [24.0, 22.0, -46.0],
    [89.0, -5.0, 93.0],
    [50.0, -65.0, 27.0],
    [47.0, 68.0, 48.0],
    [23.0, 0.0, 0.0],
    [16.0, 0.0, 0.0],
    [13.0, -7.0, -9.0],
    [13.0, 10.0, 0.0],
    [10.0, 1.0, -7.0],
    [15.0, -1.0, 6.0],
    [12.0, -8.0, 3.0],
    [13.0, 10.0, 5.0],
    [9.0, 0.0, 0.0],
];

fn lab_to_xyz(l: [f32; 3]) -> [f32; 3] {
    let fy = (l[0] + 16.0) / 116.0;
    [fy + l[1] / 500.0, fy, fy - l[2] / 200.0].map(|f| if f > 6.0 / 29.0 { f * f * f } else { (f - 4.0 / 29.0) * 108.0 / 841.0 })
}
fn xyz_to_lab(x: [f32; 3]) -> [f32; 3] {
    let f = x.map(|v| if v > 216.0 / 24389.0 { v.cbrt() } else { v * 841.0 / 108.0 + 4.0 / 29.0 });
    [116.0 * f[1] - 16.0, 500.0 * (f[0] - f[1]), 200.0 * (f[1] - f[2])]
}

struct Press {
    prim: [[f32; 3]; 16],
    /// Schwarzpunkt für die Tiefenkompensation, 0 schaltet sie ab.
    bp: f32,
}
impl Press {
    fn new(bpc: bool) -> Self {
        let paper = lab_to_xyz(PRIM[0]);
        let rel = PRIM.map(|l| {
            let x = lab_to_xyz(l);
            [x[0] / paper[0], x[1] / paper[1], x[2] / paper[2]]
        });
        Self { bp: if bpc { rel[15][1] } else { 0.0 }, prim: rel.map(|x| x.map(|v| v.max(0.0).powf(1.0 / N))) }
    }
    fn lab(&self, c: [f32; 4]) -> [f32; 3] {
        let mut s = [0f32; 3];
        for (i, p) in self.prim.iter().enumerate() {
            let w: f32 = (0..4).map(|k| if i >> k & 1 == 1 { c[k] } else { 1.0 - c[k] }).product();
            (0..3).for_each(|k| s[k] += p[k] * w);
        }
        xyz_to_lab(s.map(|v| (v.powf(N) - self.bp) / (1.0 - self.bp)))
    }
    /// Buntfarben zu einem Lab-Ziel bei festem Schwarz; liefert auch den Restfehler.
    fn solve(&self, t: [f32; 3], k: f32, start: [f32; 3]) -> ([f32; 3], f32) {
        let mut c = start;
        let mut damp = 1e-3f32;
        let err = |c: [f32; 3]| {
            let l = self.lab([c[0], c[1], c[2], k]);
            [t[0] - l[0], t[1] - l[1], t[2] - l[2]]
        };
        let sq = |e: [f32; 3]| e.iter().map(|v| v * v).sum::<f32>();
        let mut e = err(c);
        for _ in 0..40 {
            if sq(e) < 1e-4 {
                break;
            }
            let mut j = [[0f32; 3]; 3];
            for i in 0..3 {
                let h = if c[i] > 0.5 { -0.004 } else { 0.004 };
                let mut d = c;
                d[i] += h;
                let f = err(d);
                (0..3).for_each(|r| j[r][i] = (e[r] - f[r]) / h);
            }
            // Variablen am Anschlag, die weiter hinaus wollen, festhalten.
            let g = [0, 1, 2].map(|i| (0..3).map(|r| j[r][i] * e[r]).sum::<f32>());
            let free = [0, 1, 2].map(|i| !(c[i] <= 0.0 && g[i] < 0.0 || c[i] >= 1.0 && g[i] > 0.0));
            let mut a = [[0f32; 4]; 3];
            for r in 0..3 {
                for q in 0..3 {
                    a[r][q] = if free[r] && free[q] { (0..3).map(|m| j[m][r] * j[m][q]).sum() } else { 0.0 };
                }
                a[r][r] = if free[r] { a[r][r] * (1.0 + damp) + 1e-6 } else { 1.0 };
                a[r][3] = if free[r] { g[r] } else { 0.0 };
            }
            for i in 0..3 {
                let p = a[i][i];
                (0..4).for_each(|q| a[i][q] /= p);
                for r in 0..3 {
                    if r != i {
                        let f = a[r][i];
                        (0..4).for_each(|q| a[r][q] -= f * a[i][q]);
                    }
                }
            }
            let n = [0, 1, 2].map(|i| (c[i] + a[i][3]).clamp(0.0, 1.0));
            let ne = err(n);
            if sq(ne) < sq(e) {
                let small = (0..3).all(|i| (n[i] - c[i]).abs() < 1e-5);
                (c, e) = (n, ne);
                damp = (damp * 0.3).max(1e-6);
                if small {
                    break;
                }
            } else {
                damp *= 8.0;
                if damp > 1e6 {
                    break;
                }
            }
        }
        (c, sq(e).sqrt())
    }
    fn best(&self, t: [f32; 3], k: f32) -> ([f32; 3], f32) {
        [[0.3; 3], [0.8; 3], [0.05; 3]].iter().map(|s| self.solve(t, k, *s)).min_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or(([0.0; 3], 0.0))
    }
    /// Separation: Farbton halten, Sättigung bis in den Druckfarbraum senken, Unbunt mit Schwarz aufbauen.
    fn separate(&self, lab: [f32; 3]) -> [f32; 4] {
        if lab[0] >= 99.99 && lab[1].hypot(lab[2]) < 0.6 {
            return [0.0; 4];
        }
        let dark = self.lab([1.0, 1.0, 1.0, 1.0])[0];
        let l = lab[0].clamp(dark, 100.0);
        // Kräftige helle Farben dürfen dunkler werden, sonst würden helle Töne auswaschen.
        let give = 0.9 * (lab[1].hypot(lab[2]) / 60.0).min(1.0);
        let at = |s: f32| [l + (55.0 - l).min(0.0) * (1.0 - s) * give, lab[1] * s, lab[2] * s];
        // Ohne Schwarz reicht der Farbraum nicht so tief; ein Schwarzanteil passend zur Helligkeit hilft beim Prüfen.
        let floor = |l: f32| ((40.0 - l) / 40.0).clamp(0.0, 1.0);
        let fits = |s: f32| self.best(at(s), 0.0).1 < 1.0 || self.best(at(s), floor(l)).1 < 1.0;
        let mut s = 1.0f32;
        if !fits(1.0) {
            let (mut a, mut b) = (0.0f32, 1.0f32);
            for _ in 0..8 {
                let m = (a + b) / 2.0;
                if fits(m) { a = m } else { b = m }
            }
            s = a;
        }
        let t = at(s);
        let (c0, e0) = self.best(t, 0.0);
        let grey = c0[0].min(c0[1]).min(c0[2]);
        let mut k = 0.95 * ((grey - 0.28) / 0.72).clamp(0.0, 1.0).powf(1.7);
        if e0 > 1.0 {
            k = k.max(floor(l) * 0.98);
        }
        // Schwarz so weit zurücknehmen, dass die Farbe noch erreichbar bleibt; danach das Farblimit einhalten.
        let mut c = self.best(t, k);
        for _ in 0..12 {
            if c.1 < 1.2 || k < 0.02 {
                break;
            }
            k *= 0.85;
            let n = self.best(t, k);
            if n.1 > c.1 {
                break;
            }
            c = n;
        }
        let mut o = [c.0[0], c.0[1], c.0[2], k];
        for _ in 0..30 {
            let sum: f32 = o.iter().sum();
            if sum <= INK_LIMIT {
                break;
            }
            let f = 1.0 - (sum - INK_LIMIT) / (sum - o[3]).max(0.1);
            let nk = (o[3] + 0.02).min(1.0);
            o = [o[0] * f, o[1] * f, o[2] * f, nk];
        }
        o
    }
}

fn be16(o: &mut Vec<u8>, v: f32) {
    o.extend(((v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16).to_be_bytes());
}
fn mft2(ni: usize, no: usize, grid: usize, input: &[Vec<f32>], clut: &[f32]) -> Vec<u8> {
    let mut o = b"mft2\0\0\0\0".to_vec();
    o.extend([ni as u8, no as u8, grid as u8, 0]);
    for i in 0..9 {
        o.extend((if i % 4 == 0 { 65536i32 } else { 0 }).to_be_bytes());
    }
    o.extend((input[0].len() as u16).to_be_bytes());
    o.extend(2u16.to_be_bytes());
    input.iter().flatten().for_each(|v| be16(&mut o, *v));
    clut.iter().for_each(|v| be16(&mut o, *v));
    for _ in 0..no {
        o.extend([0, 0, 255, 255]);
    }
    o
}
fn enc_lab(l: [f32; 3]) -> [f32; 3] {
    [l[0] / 100.0 * 65280.0 / 65535.0, (l[1] + 128.0) * 256.0 / 65535.0, (l[2] + 128.0) * 256.0 / 65535.0]
}

fn a2b(p: &Press) -> Vec<u8> {
    const G: usize = 9;
    let clut: Vec<f32> = (0..G.pow(4))
        .into_par_iter()
        .flat_map_iter(|i| {
            let v = |d: usize| (i / G.pow(3 - d as u32) % G) as f32 / (G - 1) as f32;
            enc_lab(p.lab([v(0), v(1), v(2), v(3)]))
        })
        .collect();
    mft2(4, 3, G, &vec![vec![0.0, 1.0]; 4], &clut)
}
/// Eingangskurven, die Weiß genau auf die letzte und Neutral genau auf die mittlere Stützstelle legen.
fn lab_input() -> Vec<Vec<f32>> {
    let l = (0..256).map(|i| (i as f32 / 254.0).min(1.0)).collect();
    let ab: Vec<f32> = (0..256).map(|i| i as f32 / 255.0 * 65535.0 / 65536.0).collect();
    vec![l, ab.clone(), ab]
}
fn node(i: usize, g: usize) -> [f32; 3] {
    let v = |d: u32| (i / g.pow(2 - d) % g) as f32 / (g - 1) as f32;
    [v(0) * 100.0, v(1) * 256.0 - 128.0, v(2) * 256.0 - 128.0]
}
fn b2a(p: &Press) -> Vec<u8> {
    const G: usize = 25;
    let clut: Vec<f32> = (0..G.pow(3)).into_par_iter().flat_map_iter(|i| p.separate(node(i, G))).collect();
    mft2(3, 4, G, &lab_input(), &clut)
}
fn gamut(p: &Press) -> Vec<u8> {
    const G: usize = 15;
    let clut: Vec<f32> = (0..G.pow(3))
        .into_par_iter()
        .map(|i| {
            let t = node(i, G);
            let c = p.separate(t);
            let l = p.lab(c);
            if (0..3).map(|k| (l[k] - t[k]).powi(2)).sum::<f32>() > 9.0 { 1.0 } else { 0.0 }
        })
        .collect();
    mft2(3, 1, G, &lab_input(), &clut)
}

fn main() {
    let (col, per) = (Press::new(false), Press::new(true));
    let name = b"PixelFlop Coated CMYK\0";
    let mut desc = b"desc\0\0\0\0".to_vec();
    desc.extend((name.len() as u32).to_be_bytes());
    desc.extend(name);
    desc.extend([0; 78]);
    let mut wt = b"XYZ \0\0\0\0".to_vec();
    let paper = lab_to_xyz(PRIM[0]);
    for i in 0..3 {
        wt.extend(((paper[i] * D50[i] * 65536.0) as i32).to_be_bytes());
    }
    let blocks: Vec<Vec<u8>> = vec![desc, b"text\0\0\0\0Public Domain\0".to_vec(), wt, a2b(&per), a2b(&col), b2a(&per), b2a(&col), gamut(&col)];
    let tags: [(&[u8; 4], usize); 10] =
        [(b"desc", 0), (b"cprt", 1), (b"wtpt", 2), (b"A2B0", 3), (b"A2B1", 4), (b"A2B2", 3), (b"B2A0", 5), (b"B2A1", 6), (b"B2A2", 5), (b"gamt", 7)];
    let mut body = vec![];
    let start = 128 + 4 + tags.len() * 12;
    let at: Vec<(u32, u32)> = blocks
        .iter()
        .map(|b| {
            let p = (start + body.len()) as u32;
            body.extend(b);
            body.resize(body.len().next_multiple_of(4), 0);
            (p, b.len() as u32)
        })
        .collect();
    let mut o = vec![];
    o.extend(((start + body.len()) as u32).to_be_bytes());
    o.extend([0, 0, 0, 0, 2, 0x40, 0, 0]);
    o.extend(b"prtrCMYKLab ");
    for v in [2026u16, 12, 24, 0, 0, 0] {
        o.extend(v.to_be_bytes());
    }
    o.extend(b"acsp");
    o.resize(68, 0);
    for v in D50 {
        o.extend(((v * 65536.0).round() as i32).to_be_bytes());
    }
    o.resize(128, 0);
    o.extend((tags.len() as u32).to_be_bytes());
    for (k, i) in tags {
        o.extend(k);
        o.extend(at[i].0.to_be_bytes());
        o.extend(at[i].1.to_be_bytes());
    }
    o.extend(body);
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/PixelFlop-Coated.icc");
    std::fs::write(path, &o).expect("Profil schreiben");
    println!("{path}: {} Bytes", o.len());
    for l in [[100.0, 0.0, 0.0], [50.0, 0.0, 0.0], [20.0, 0.0, 0.0], [0.0, 0.0, 0.0], [54.0, 80.0, 67.0], [30.0, 68.0, -112.0], [88.0, -79.0, 81.0]] {
        let c = per.separate(l);
        println!("{l:?} -> {:?} = {:.2} -> {:?}", c.map(|v| (v * 100.0).round()), c.iter().sum::<f32>(), per.lab(c).map(f32::round));
    }
}
