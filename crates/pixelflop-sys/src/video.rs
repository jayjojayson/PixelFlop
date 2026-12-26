//! Videos lesen und schreiben mit dem, was das System mitbringt. PixelFlop liefert selbst keine lizenzpflichtigen
//! Videoformate aus: Auf dem Mac arbeitet AVFoundation, unter Windows Media Foundation, sonst ein installiertes `ffmpeg`.

use std::path::Path;

#[cfg(target_os = "macos")]
#[path = "video/mac.rs"]
mod os;
#[cfg(target_os = "windows")]
#[path = "video/win.rs"]
mod os;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[path = "video/pipe.rs"]
mod os;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Info {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub secs: f64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    /// Hohe Güte zum Weiterverarbeiten, mit Deckkraft
    ProRes,
}
/// Was geschrieben wird. Der Ton hat zwei Kanäle, abwechselnd links und rechts.
pub struct Plan<'a> {
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub codec: Codec,
    /// Bit je Sekunde
    pub rate: u32,
    pub sound: Option<(u32, &'a [i16])>,
}

/// Liest ein Video von vorn nach hinten. Bilder in RGBA mit voller Deckkraft.
pub struct Reader(os::Reader);
impl Reader {
    pub fn open(p: &Path) -> Result<Self, String> {
        os::Reader::open(p).map(Self)
    }
    pub fn info(&self) -> Info {
        self.0.info
    }
    /// Setzt die Stelle, ab der gelesen wird, in Sekunden.
    pub fn seek(&mut self, t: f64) -> Result<(), String> {
        self.0.seek(t.max(0.0))
    }
    /// Nächstes Bild und seine Zeit.
    pub fn next_frame(&mut self) -> Option<(f64, Vec<u8>)> {
        self.0.next_frame()
    }
}

pub struct Writer<'a>(os::Writer<'a>, usize);
impl<'a> Writer<'a> {
    /// Eine vorhandene Datei wird ersetzt. Breite und Höhe müssen gerade sein.
    pub fn create(p: &Path, plan: Plan<'a>) -> Result<Self, String> {
        if plan.w % 2 + plan.h % 2 != 0 || plan.w == 0 || plan.h == 0 {
            return Err("odd size".into());
        }
        let n = plan.w as usize * plan.h as usize * 4;
        let _ = std::fs::remove_file(p);
        os::Writer::create(p, plan).map(|w| Self(w, n))
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() == self.1 { self.0.push(rgba) } else { Err("size".into()) }
    }
    pub fn finish(self) -> Result<(), String> {
        self.0.finish()
    }
}
/// Ob das System diese Art schreiben kann.
pub fn can_write(c: Codec) -> bool {
    os::can_write(c)
}

/// Dreht ein Bild um `n` Viertel im Uhrzeigersinn.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn quarter(w: usize, h: usize, px: Vec<u8>, n: u32) -> Vec<u8> {
    if n % 4 == 0 {
        return px;
    }
    let (ow, oh) = if n % 2 == 1 { (h, w) } else { (w, h) };
    let mut o = Vec::with_capacity(px.len());
    for y in 0..oh {
        for x in 0..ow {
            let (sx, sy) = match n % 4 {
                1 => (y, h - 1 - x),
                2 => (w - 1 - x, h - 1 - y),
                _ => (w - 1 - y, x),
            };
            let i = (sy * w + sx) * 4;
            o.extend_from_slice(&px[i..i + 4]);
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn quarters() {
        let px: Vec<u8> = (0..6u8).flat_map(|v| [v; 4]).collect();
        let first = |v: Vec<u8>| v.chunks(4).map(|c| c[0]).collect::<Vec<_>>();
        assert_eq!(first(quarter(3, 2, px.clone(), 1)), [3, 0, 4, 1, 5, 2]);
        assert_eq!(first(quarter(3, 2, px.clone(), 3)), [2, 5, 1, 4, 0, 3]);
        assert_eq!(first(quarter(3, 2, px, 2)), [5, 4, 3, 2, 1, 0]);
    }
    #[test]
    fn a_film_survives_the_round_trip() {
        let p = std::env::temp_dir().join(format!("pixelflop-film-{}.mp4", std::process::id()));
        let tone: Vec<i16> = (0..48000).flat_map(|i| [((i as f32 * 0.06).sin() * 9000.0) as i16; 2]).collect();
        let plan = Plan { w: 160, h: 96, fps: 25.0, codec: Codec::H264, rate: 2_000_000, sound: Some((48000, &tone)) };
        // Nicht jede Testumgebung kann Videos schreiben.
        let Ok(mut w) = Writer::create(&p, plan) else {
            eprintln!("Hier lassen sich keine Videos schreiben.");
            return;
        };
        for f in 0..25u32 {
            let px: Vec<u8> = (0..96u32).flat_map(|y| (0..160u32).flat_map(move |x| if x < 80 { [f as u8 * 10, 0, 0, 255] } else if y < 48 { [0, 200, 0, 255] } else { [0, 0, 200, 255] })).collect();
            w.push(&px).unwrap();
        }
        w.finish().unwrap();
        let mut r = Reader::open(&p).unwrap();
        let i = r.info();
        assert_eq!((i.w, i.h), (160, 96));
        assert!((i.fps - 25.0).abs() < 0.1 && (i.secs - 1.0).abs() < 0.1, "{i:?}");
        let mut n = 0;
        let mut last = -1.0;
        while let Some((t, px)) = r.next_frame() {
            assert!(t > last && px.len() == 160 * 96 * 4);
            last = t;
            let at = |x: usize, y: usize| <[u8; 4]>::try_from(&px[(y * 160 + x) * 4..][..4]).unwrap();
            assert!((at(40, 40)[0] as i32 - n * 10).abs() < 16, "{n}: {:?}", at(40, 40));
            assert!(at(120, 20)[1] > 150 && at(120, 80)[2] > 150, "{:?} {:?}", at(120, 20), at(120, 80));
            n += 1;
        }
        assert_eq!(n, 25);
        r.seek(0.6).unwrap();
        let (t, px) = r.next_frame().unwrap();
        assert!((t - 0.6).abs() < 0.05 && (px[(40 * 160 + 40) * 4] as i32 - 150).abs() < 20, "{t}");
        assert!(Reader::open(Path::new("/gibt/es/nicht.mp4")).is_err());
        let _ = std::fs::remove_file(p);
    }
}
