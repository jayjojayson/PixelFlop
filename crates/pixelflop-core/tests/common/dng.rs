// Kameradatei für Tests, von Hand gebaut.

/// Kleinste mögliche DNG-Datei mit Bayer-Muster.
pub fn dng(w: u32, h: u32, turn: u16, at: impl Fn(u32, u32) -> [f32; 3]) -> Vec<u8> {
    let neutral = [0.5, 1.0, 0.8];
    let mut px = vec![];
    for y in 0..h {
        for x in 0..w {
            let c = [0, 1, 1, 2][((y % 2) * 2 + x % 2) as usize];
            let v = (at(x, y)[c] * neutral[c]).min(1.0) * 15000.0 + 512.0;
            px.extend((v as u16).to_le_bytes());
        }
    }
    let s = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let l = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let text = |t: &str| [t.as_bytes(), &[0]].concat();
    let rat = |v: &[f32]| v.iter().flat_map(|v| [((v * 10000.0) as i32).to_le_bytes(), 10000i32.to_le_bytes()].concat()).collect::<Vec<u8>>();
    // XYZ nach sRGB als Farbmatrix: Die Kamera sieht dann genau in sRGB.
    let m = [3.2406, -1.5372, -0.4986, -0.9689, 1.8758, 0.0415, 0.0557, -0.2040, 1.0570];
    let mut tags: Vec<(u16, u16, Vec<u8>)> = vec![
        (254, 4, l(&[0])),
        (256, 4, l(&[w])),
        (257, 4, l(&[h])),
        (258, 3, s(&[16])),
        (259, 3, s(&[1])),
        (262, 3, s(&[32803])),
        (271, 2, text("PixelFlop")),
        (272, 2, text("Test")),
        (273, 4, l(&[8])),
        (274, 3, s(&[turn])),
        (277, 3, s(&[1])),
        (278, 4, l(&[h])),
        (279, 4, l(&[px.len() as u32])),
        (284, 3, s(&[1])),
        (33421, 3, s(&[2, 2])),
        (33422, 1, vec![0, 1, 1, 2]),
        (50706, 1, vec![1, 4, 0, 0]),
        (50708, 2, text("PixelFlop Test")),
        (50714, 3, s(&[512])),
        (50717, 4, l(&[15512])),
        (50721, 10, rat(&m)),
        (50728, 5, rat(&neutral)),
        (50778, 3, s(&[21])),
    ];
    tags.sort_by_key(|t| t.0);
    let ifd = 8 + px.len() as u32;
    let mut out = [b"II*\0".to_vec(), ifd.to_le_bytes().to_vec(), px].concat();
    let mut extra = vec![];
    let base = ifd + 2 + tags.len() as u32 * 12 + 4;
    out.extend((tags.len() as u16).to_le_bytes());
    for (tag, kind, v) in tags {
        let one = [0, 1, 1, 2, 4, 8, 0, 0, 0, 0, 8][kind as usize];
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend((v.len() as u32 / one).to_le_bytes());
        if v.len() <= 4 {
            out.extend([v, vec![0; 4]].concat()[..4].iter());
        } else {
            out.extend((base + extra.len() as u32).to_le_bytes());
            extra.extend(v);
            extra.resize(extra.len().next_multiple_of(4), 0);
        }
    }
    out.extend([0; 4]);
    out.extend(extra);
    out
}
