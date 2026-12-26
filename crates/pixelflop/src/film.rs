//! Videos lesen und schreiben: das eigene AVI im Rechenkern, alles andere über das System.

use pixelflop_core::buffer::PixelBuf;
use pixelflop_core::io::avi;
use pixelflop_sys::video::{self, Codec, Plan};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const EXT: &[&str] = &["mp4", "m4v", "mov", "avi", "mkv", "webm", "mpg", "mpeg", "mts", "m2ts", "3gp", "wmv"];
/// So viele Bilder eines Videos bleiben im Speicher.
const KEEP: usize = 300 << 20;

enum Source {
    Own(avi::Avi),
    System(video::Reader),
}
pub struct Film {
    src: Source,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    pub secs: f64,
    /// Gelesene Bilder mit ihrer Zeit, das jüngste zuletzt
    cache: VecDeque<(f64, Arc<PixelBuf>)>,
    /// Das nächste Bild aus dem Strom
    next: Option<(f64, Arc<PixelBuf>)>,
    end: bool,
}
impl Film {
    pub fn open(p: &Path) -> Result<Self, String> {
        if avi::is(p) {
            if let Ok(a) = avi::Avi::open(p) {
                let (w, h, fps, secs) = (a.w, a.h, a.fps, a.len() as f64 / a.fps);
                return Ok(Self { src: Source::Own(a), w, h, fps, secs, cache: VecDeque::new(), next: None, end: false });
            }
        }
        let r = video::Reader::open(p)?;
        let i = r.info();
        Ok(Self { src: Source::System(r), w: i.w, h: i.h, fps: i.fps, secs: i.secs, cache: VecDeque::new(), next: None, end: false })
    }
    fn keep(&mut self, t: f64, p: Arc<PixelBuf>) {
        let n = (KEEP / (self.w as usize * self.h as usize * 4).max(1)).clamp(3, 250);
        while self.cache.len() >= n {
            self.cache.pop_front();
        }
        self.cache.push_back((t, p));
    }
    /// Das Bild, das zur Zeit `t` zu sehen ist.
    pub fn at(&mut self, t: f64) -> Option<Arc<PixelBuf>> {
        let t = t.max(0.0);
        let eps = 0.02 / self.fps.max(1.0);
        let gap = 1.5 / self.fps.max(1.0);
        // Am Ende bleibt das letzte Bild stehen.
        let last = self.end.then(|| self.cache.back().map(|c| c.0)).flatten();
        if let Some(c) = self.cache.iter().filter(|c| c.0 <= t + eps).max_by(|a, b| a.0.total_cmp(&b.0)).filter(|c| t - c.0 < gap - 0.5 / self.fps.max(1.0) - eps || last == Some(c.0)) {
            return Some(c.1.clone());
        }
        if let Source::Own(a) = &mut self.src {
            let i = ((t * self.fps + 0.02) as usize).min(a.len() - 1);
            let p = Arc::new(a.frame(i).ok()?);
            let at = i as f64 / self.fps;
            self.keep(at, p.clone());
            return Some(p);
        }
        let Source::System(r) = &mut self.src else { return None };
        let here = self.next.as_ref().map(|n| n.0);
        if here.is_none_or(|h| t < h - gap || t > h + 2.0) {
            r.seek((t - 0.25 / self.fps).max(0.0)).ok()?;
            (self.next, self.end) = (None, false);
            self.cache.clear();
        }
        let mut shown = self.cache.back().map(|c| c.1.clone());
        loop {
            if self.next.is_none() {
                let Source::System(r) = &mut self.src else { return None };
                match r.next_frame() {
                    Some((t, px)) => self.next = Some((t, Arc::new(PixelBuf::of(self.w, self.h, px)))),
                    None => {
                        self.end = true;
                        return shown;
                    }
                }
            }
            if shown.is_some() && self.next.as_ref().is_some_and(|n| n.0 > t + eps) {
                return shown;
            }
            if let Some((t, p)) = self.next.take() {
                shown = Some(p.clone());
                self.keep(t, p);
            }
        }
    }
}

type Films = Mutex<HashMap<PathBuf, Option<Arc<Mutex<Film>>>>>;
fn films() -> &'static Films {
    static ALL: OnceLock<Films> = OnceLock::new();
    ALL.get_or_init(Default::default)
}
/// Vergisst alle geöffneten Videos, etwa nachdem eine Datei ersetzt wurde.
pub fn forget() {
    films().lock().unwrap_or_else(|e| e.into_inner()).clear();
}
/// Ab jetzt findet der Rechenkern die Bilder der Videoebenen.
pub fn start() {
    pixelflop_core::motion::set_reader(Box::new(|p, t| {
        let f = {
            let mut all = films().lock().unwrap_or_else(|e| e.into_inner());
            all.entry(p.to_path_buf()).or_insert_with(|| Film::open(p).ok().map(|f| Arc::new(Mutex::new(f)))).clone()
        }?;
        f.lock().unwrap_or_else(|e| e.into_inner()).at(t)
    }));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    H264,
    Hevc,
    ProRes,
    Avi,
}
impl Kind {
    pub const ALL: [Kind; 4] = [Kind::H264, Kind::Hevc, Kind::ProRes, Kind::Avi];
    pub fn ext(self) -> &'static str {
        match self {
            Kind::H264 | Kind::Hevc => "mp4",
            Kind::ProRes => "mov",
            Kind::Avi => "avi",
        }
    }
    fn codec(self) -> Option<Codec> {
        Some(match self {
            Kind::H264 => Codec::H264,
            Kind::Hevc => Codec::Hevc,
            Kind::ProRes => Codec::ProRes,
            Kind::Avi => return None,
        })
    }
    pub fn works(self) -> bool {
        self.codec().is_none_or(video::can_write)
    }
}
pub enum Writer<'a> {
    Own(avi::Writer<'a>),
    System(video::Writer<'a>),
}
impl<'a> Writer<'a> {
    /// `quality` von 0 bis 1. Der Ton hat 48 kHz und zwei Kanäle.
    pub fn create(p: &Path, kind: Kind, w: u32, h: u32, fps: f64, quality: f32, sound: Option<&'a [i16]>) -> Result<Self, String> {
        let Some(codec) = kind.codec() else {
            return avi::Writer::create(p, w, h, fps, (50.0 + quality * 48.0) as u8, sound).map(Writer::Own).map_err(|e| e.message(crate::lang::de()));
        };
        // Bit je Bildpunkt: von sparsam bis kaum sichtbar verlustbehaftet
        let bits = 0.03 * 12f64.powf(f64::from(quality)) * if kind == Kind::Hevc { 0.65 } else { 1.0 };
        let rate = (f64::from(w) * f64::from(h) * fps * bits).clamp(200_000.0, 250_000_000.0) as u32;
        video::Writer::create(p, Plan { w, h, fps, codec, rate, sound: sound.map(|s| (pixelflop_core::audio::RATE, s)) }).map(Writer::System)
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        match self {
            Writer::Own(w) => w.push(rgba).map_err(|e| e.message(crate::lang::de())),
            Writer::System(w) => w.push(rgba),
        }
    }
    pub fn finish(self) -> Result<(), String> {
        match self {
            Writer::Own(w) => w.finish().map_err(|e| e.message(crate::lang::de())),
            Writer::System(w) => w.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Jedes Bild trägt seine Nummer als Rotwert.
    fn film(kind: Kind, n: u8) -> PathBuf {
        let p = std::env::temp_dir().join(format!("pixelflop-film-{}-{kind:?}.{}", std::process::id(), kind.ext()));
        let mut w = Writer::create(&p, kind, 64, 64, 20.0, 0.9, None).unwrap();
        for i in 0..n {
            w.push(&[i * 5, 40, 40, 255].repeat(64 * 64)).unwrap();
        }
        w.finish().unwrap();
        p
    }
    #[test]
    fn any_moment_shows_the_right_picture() {
        for kind in Kind::ALL.into_iter().filter(|k| *k == Kind::Avi || cfg!(target_os = "macos")) {
            let p = film(kind, 40);
            let mut f = Film::open(&p).unwrap();
            assert_eq!((f.w, f.h), (64, 64));
            for i in [0, 1, 2, 3, 10, 9, 8, 30, 31, 5, 39, 20] {
                let v = f.at(f64::from(i) / 20.0 + 0.01).unwrap().get(30, 30)[0] as i32;
                assert!((v - i * 5).abs() <= 7, "{kind:?} {i}: {v}");
            }
            assert!((f.at(9.0).unwrap().get(30, 30)[0] as i32 - 195).abs() <= 7);
            let _ = std::fs::remove_file(p);
        }
    }
}
