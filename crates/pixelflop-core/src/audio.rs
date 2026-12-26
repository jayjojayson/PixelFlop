//! Ton lesen, mischen und schreiben. Alles läuft in 48 kHz mit zwei Kanälen.

use crate::motion::Sound;
use rayon::prelude::*;
use std::fs::File;
use std::path::Path;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::{Time, TimeBase};

pub const RATE: u32 = 48_000;
pub const OPEN_EXT: &[&str] = &["mp3", "wav", "m4a", "aac", "flac", "ogg", "oga", "aif", "aiff", "mp4", "m4v", "mov", "mkv", "webm", "avi"];

struct Source {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    base: Option<TimeBase>,
}
impl Source {
    fn open(p: &Path) -> Option<Self> {
        let s = MediaSourceStream::new(Box::new(File::open(p).ok()?), Default::default());
        let mut hint = Hint::new();
        if let Some(e) = p.extension().and_then(|e| e.to_str()) {
            hint.with_extension(e);
        }
        let format = symphonia::default::get_probe().probe(&hint, s, Default::default(), Default::default()).ok()?;
        let t = format.default_track(TrackType::Audio)?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(t.codec_params.as_ref()?.audio()?, &AudioDecoderOptions::default()).ok()?;
        let (track, base) = (t.id, t.time_base);
        Some(Self { format, decoder, track, base })
    }
    /// Nächstes Stück: Beginn in Sekunden, Abtastrate und Werte für links und rechts.
    fn next(&mut self) -> Option<(f64, u32, Vec<[f32; 2]>)> {
        loop {
            let p = match self.format.next_packet() {
                Ok(p) => p?,
                Err(_) => return None,
            };
            if p.track_id != self.track {
                continue;
            }
            let at = self.base.and_then(|b| b.calc_time(p.pts)).map_or(0.0, |t| t.as_secs_f64());
            match self.decoder.decode(&p) {
                Ok(b) => {
                    let mut v: Vec<f32> = vec![];
                    b.copy_to_vec_interleaved(&mut v);
                    let n = b.spec().channels().count().max(1);
                    let v = v.chunks_exact(n).map(|c| if n == 1 { [c[0]; 2] } else if n >= 6 {
                        // Raumklang: Mitte und hintere Kanäle leiser auf beide Seiten
                        [c[0] + 0.7 * (c[2] + c[4]), c[1] + 0.7 * (c[2] + c[5])]
                    } else { [c[0], c[1]] });
                    return Some((at, b.spec().rate(), v.collect()));
                }
                Err(Error::DecodeError(_) | Error::IoError(_)) => {}
                Err(_) => return None,
            }
        }
    }
}

/// Ob die Datei Ton enthält, den PixelFlop lesen kann, und wie lang er ist.
pub fn length(p: &Path) -> Option<f32> {
    if crate::io::avi::is(p) {
        return crate::io::avi::Avi::open(p).ok()?.sound().map(|s| (s.1.len() as f64 / f64::from(s.0)) as f32);
    }
    let mut s = Source::open(p)?;
    let t = s.format.tracks().iter().find(|t| t.id == s.track)?;
    if let Some(d) = t.duration.zip(t.time_base).and_then(|(d, b)| b.calc_duration(d)) {
        return Some(d.as_secs_f64() as f32);
    }
    let mut end = 0.0f64;
    while let Some((at, r, v)) = s.next() {
        end = end.max(at + v.len() as f64 / f64::from(r));
    }
    (end > 0.0).then_some(end as f32)
}
/// Liest `len` Sekunden ab `from` in 48 kHz; mit `speed` läuft der Ton schneller und höher.
pub fn read(p: &Path, from: f64, len: f64, speed: f64) -> Option<Vec<[f32; 2]>> {
    let need = len * speed;
    let (rate, start, src) = if crate::io::avi::is(p) {
        let (r, v) = crate::io::avi::Avi::open(p).ok()?.sound()?;
        let f = f64::from(r);
        let (a, b) = (((from * f) as usize).min(v.len()), (((from + need) * f).ceil() as usize + 2).min(v.len()));
        (f, a as f64 / f, v[a..b].to_vec())
    } else {
        let mut s = Source::open(p)?;
        if from > 0.5 {
            let to = SeekTo::Time { time: Time::try_from_secs_f64(from - 0.2)?, track_id: Some(s.track) };
            if s.format.seek(SeekMode::Accurate, to).is_ok() {
                s.decoder.reset();
            } else {
                s = Source::open(p)?;
            }
        }
        let (mut rate, mut first, mut out) = (0.0, None, vec![]);
        while let Some((at, r, v)) = s.next() {
            rate = f64::from(r);
            if at + v.len() as f64 / rate < from {
                continue;
            }
            let t0 = *first.get_or_insert(at);
            out.extend(v);
            if t0 + out.len() as f64 / rate > from + need + 0.01 {
                break;
            }
        }
        (rate, first?, out)
    };
    let n = (len * f64::from(RATE)).round() as usize;
    let step = speed * rate / f64::from(RATE);
    let at = (from - start) * rate;
    let get = |i: i64| usize::try_from(i).ok().and_then(|i| src.get(i)).copied().unwrap_or_default();
    Some(
        (0..n)
            .into_par_iter()
            .map(|i| {
                let x = at + i as f64 * step;
                let (b, t) = (x.floor(), (x - x.floor()) as f32);
                if t == 0.0 {
                    return get(b as i64);
                }
                // Glatte Kurve durch vier Werte
                let v = [-1, 0, 1, 2].map(|d| get(b as i64 + d));
                std::array::from_fn(|c| {
                    let [p, q, r, s] = v.map(|v| v[c]);
                    q + 0.5 * t * (r - p + t * (2.0 * p - 5.0 * q + 4.0 * r - s + t * (3.0 * (q - r) + s - p)))
                })
            })
            .collect(),
    )
}
/// Mischt alle Spuren zu einem Ton von `len` Sekunden ab `from`. `None`, wenn nichts klingt.
pub fn mix(list: &[(Sound, f32)], from: f64, len: f64) -> Option<Vec<i16>> {
    let parts: Vec<(usize, Vec<[f32; 2]>)> = list
        .par_iter()
        .filter_map(|(s, speed)| {
            let (a, b) = (f64::from(s.at).max(from), f64::from(s.at + s.len).min(from + len));
            if b <= a {
                return None;
            }
            let skip = a - f64::from(s.at);
            let mut v = read(&s.path, f64::from(s.from) + skip * f64::from(*speed), b - a, f64::from(*speed))?;
            let rate = RATE as f32;
            for (i, v) in v.iter_mut().enumerate() {
                let t = skip as f32 + i as f32 / rate;
                let mut g = s.gain;
                if s.fade[0] > 0.0 {
                    g *= (t / s.fade[0]).min(1.0);
                }
                if s.fade[1] > 0.0 {
                    g *= ((s.len - t) / s.fade[1]).clamp(0.0, 1.0);
                }
                *v = v.map(|v| v * g);
            }
            Some((((a - from) * f64::from(RATE)).round() as usize, v))
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    let mut out = vec![[0f32; 2]; (len * f64::from(RATE)).round() as usize];
    for (at, v) in parts {
        out.iter_mut().skip(at).zip(v).for_each(|(o, v)| (0..2).for_each(|c| o[c] += v[c]));
    }
    // Weiche Grenze statt hartem Abschneiden
    let soft = |v: f32| if v.abs() <= 0.9 { v } else { v.signum() * (0.9 + 0.1 * ((v.abs() - 0.9) / 0.1).tanh()) };
    Some(out.into_iter().flatten().map(|v| (soft(v) * 32767.0) as i16).collect())
}
/// Größter Ausschlag je Abschnitt von einer Fünfzigstelsekunde, 0 bis 255.
pub fn peaks(p: &Path) -> Option<Vec<u8>> {
    let mut out: Vec<f32> = vec![];
    let mut add = |at: f64, r: u32, v: &[[f32; 2]]| {
        for (i, v) in v.iter().enumerate() {
            let k = ((at + i as f64 / f64::from(r)) * 50.0) as usize;
            if k >= out.len() && k < 10_000_000 {
                out.resize(k + 1, 0.0);
            }
            if let Some(o) = out.get_mut(k) {
                *o = o.max(v[0].abs().max(v[1].abs()));
            }
        }
    };
    if crate::io::avi::is(p) {
        let (r, v) = crate::io::avi::Avi::open(p).ok()?.sound()?;
        add(0.0, r, &v);
    } else {
        let mut s = Source::open(p)?;
        while let Some((at, r, v)) = s.next() {
            add(at, r, &v);
        }
    }
    (!out.is_empty()).then(|| out.into_iter().map(|v| (v.min(1.0) * 255.0) as u8).collect())
}
/// Eine WAV-Datei mit zwei Kanälen und 16 Bit.
pub fn wav(v: &[i16]) -> Vec<u8> {
    let n = v.len() as u32 * 2;
    let mut o = Vec::with_capacity(44 + n as usize);
    o.extend(b"RIFF");
    o.extend((36 + n).to_le_bytes());
    o.extend(b"WAVEfmt ");
    o.extend(16u32.to_le_bytes());
    o.extend(pcm_format());
    o.extend(b"data");
    o.extend(n.to_le_bytes());
    v.iter().for_each(|v| o.extend(v.to_le_bytes()));
    o
}
pub(crate) fn pcm_format() -> Vec<u8> {
    let mut o = vec![1, 0, 2, 0];
    o.extend(RATE.to_le_bytes());
    o.extend((RATE * 4).to_le_bytes());
    o.extend([4, 0, 16, 0]);
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sounds_are_placed_mixed_and_faded() {
        let p = std::env::temp_dir().join(format!("pixelflop-ton-{}.wav", std::process::id()));
        let v: Vec<i16> = (0..RATE as usize * 3).flat_map(|i| [if i < RATE as usize { 0 } else { 16384 }, 8192]).collect();
        std::fs::write(&p, wav(&v)).unwrap();
        assert!((length(&p).unwrap() - 3.0).abs() < 0.01);
        let k = peaks(&p).unwrap();
        assert_eq!((k.len(), k[10], k[100]), (150, 63, 127));
        let s = |at: f32, from: f32, gain: f32| Sound { name: String::new(), path: p.clone(), at, from, len: 1.0, gain, fade: [0.0, 0.5], mute: false };
        let m = mix(&[(s(0.5, 1.5, 1.0), 1.0), (s(0.5, 0.0, 1.0), 1.0)], 0.0, 2.0).unwrap();
        let at = |t: f32| [0, 1].map(|c| m[(t * RATE as f32) as usize * 2 + c]);
        assert_eq!(at(0.4), [0, 0]);
        assert!((at(0.7)[0] - 16384).abs() < 50 && (at(0.7)[1] - 16384).abs() < 50, "{:?}", at(0.7));
        assert!((at(1.25)[0] - 8192).abs() < 60, "{:?}", at(1.25));
        assert_eq!(at(1.8), [0, 0]);
        assert!(mix(&[(s(5.0, 0.0, 1.0), 1.0)], 0.0, 2.0).is_none());
        // Doppelte Geschwindigkeit: Nach einer halben Sekunde kommt schon der laute Teil.
        let f = read(&p, 0.0, 1.0, 2.0).unwrap();
        assert!(f[20_000][0].abs() < 0.01 && f[30_000][0] > 0.45);
        let _ = std::fs::remove_file(p);
    }
}
