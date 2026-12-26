//! Eigenes Lesen und Schreiben von AVI mit einzelnen JPEG-Bildern und unkomprimiertem Ton. Dieses Format ist frei von
//! Lizenzen und geht überall ohne fremde Programme.

use super::{Error, Result};
use crate::buffer::PixelBuf;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub fn is(p: &Path) -> bool {
    let mut b = [0; 12];
    File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[..4] == b"RIFF" && &b[8..] == b"AVI "
}

pub struct Avi {
    f: BufReader<File>,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
    /// Lage und Länge der Bilder
    frames: Vec<(u64, u32)>,
    tone: Vec<(u64, u32)>,
    /// Abtastrate, Kanäle, Bit
    format: Option<(u32, u16, u16)>,
}
impl Avi {
    pub fn open(p: &Path) -> Result<Self> {
        let mut f = BufReader::new(File::open(p)?);
        let end = f.get_ref().metadata()?.len();
        let mut a = Self { f: BufReader::new(File::open(p)?), w: 0, h: 0, fps: 25.0, frames: vec![], tone: vec![], format: None };
        let mut stream = -1i32;
        let (mut film, mut sound, mut jpeg) = (None, None, false);
        let mut at = 12u64;
        f.seek(SeekFrom::Start(at))?;
        while at + 8 <= end {
            let mut head = [0; 8];
            f.read_exact(&mut head)?;
            let (id, len) = (<[u8; 4]>::try_from(&head[..4]).unwrap_or_default(), u32::from_le_bytes(head[4..].try_into().unwrap_or_default()));
            at += 8;
            if &id == b"LIST" || &id == b"RIFF" {
                // Listen werden einfach betreten; ihr Inhalt folgt direkt.
                f.seek_relative(4)?;
                at += 4;
                continue;
            }
            let small = matches!(&id, b"strh" | b"strf");
            if small {
                let mut b = vec![0; len.min(4096) as usize];
                f.read_exact(&mut b)?;
                let u = |i: usize| b.get(i..i + 4).map_or(0, |v| u32::from_le_bytes(v.try_into().unwrap_or_default()));
                if &id == b"strh" {
                    stream += 1;
                    let kind: [u8; 4] = b.get(..4).and_then(|v| v.try_into().ok()).unwrap_or_default();
                    if &kind == b"vids" && film.is_none() {
                        film = Some(stream);
                        a.fps = f64::from(u(24)) / f64::from(u(20).max(1));
                    } else if &kind == b"auds" && sound.is_none() {
                        sound = Some(stream);
                    }
                } else if film == Some(stream) {
                    (a.w, a.h) = (u(4), (u(8) as i32).unsigned_abs());
                    jpeg = b.get(16..20).is_some_and(|c| c.eq_ignore_ascii_case(b"MJPG"));
                } else if sound == Some(stream) && b.get(..2) == Some(&[1, 0]) {
                    a.format = Some((u(4), b[2].into(), (u(12) >> 16) as u16));
                }
                f.seek(SeekFrom::Start(at + u64::from(len)))?;
            } else {
                let n = std::str::from_utf8(&id[..2]).ok().and_then(|s| s.parse::<i32>().ok());
                if n.is_some() && n == film && id[2] == b'd' {
                    a.frames.push((at, len));
                } else if n.is_some() && n == sound && &id[2..] == b"wb" {
                    a.tone.push((at, len));
                }
                f.seek_relative(i64::from(len))?;
            }
            at += u64::from(len);
            if len % 2 == 1 {
                f.seek_relative(1)?;
                at += 1;
            }
        }
        if !jpeg || a.frames.is_empty() || !(0.1..1000.0).contains(&a.fps) {
            return Err(Error::Unsupported("AVI".into()));
        }
        Ok(a)
    }
    pub fn len(&self) -> usize {
        self.frames.len()
    }
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
    pub fn frame(&mut self, i: usize) -> Result<PixelBuf> {
        // Leere Einträge wiederholen das Bild davor.
        let (at, len) = self.frames.get(..=i).and_then(|v| v.iter().rev().find(|f| f.1 > 0)).copied().ok_or(Error::Damaged("Bilddaten"))?;
        let mut b = vec![0; len as usize];
        self.f.seek(SeekFrom::Start(at))?;
        self.f.read_exact(&mut b)?;
        let p = image::load_from_memory_with_format(&b, image::ImageFormat::Jpeg).map_err(|_| Error::Damaged("Bilddaten"))?.into_rgba8();
        Ok(PixelBuf::of(p.width(), p.height(), p.into_raw()))
    }
    pub fn sound(&mut self) -> Option<(u32, Vec<[f32; 2]>)> {
        let (rate, ch, _) = self.format.filter(|f| f.0 > 0 && f.1 > 0 && f.2 == 16)?;
        let mut all = vec![];
        for (at, len) in &self.tone {
            self.f.seek(SeekFrom::Start(*at)).ok()?;
            let n = all.len();
            all.resize(n + *len as usize, 0);
            self.f.read_exact(&mut all[n..]).ok()?;
        }
        let v = |b: &[u8]| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0;
        let out: Vec<[f32; 2]> = all.chunks_exact(usize::from(ch) * 2).map(|c| [v(c), v(if ch > 1 { &c[2..] } else { c })]).collect();
        (!out.is_empty()).then_some((rate, out))
    }
}

pub struct Writer<'a> {
    f: BufWriter<File>,
    at: u64,
    index: Vec<([u8; 4], u32, u32)>,
    size: (u32, u32),
    fps: f64,
    quality: u8,
    sound: Option<&'a [i16]>,
    n: u32,
    movi: u64,
}
fn u4(o: &mut Vec<u8>, v: &[u32]) {
    v.iter().for_each(|v| o.extend(v.to_le_bytes()));
}
impl<'a> Writer<'a> {
    /// Der Ton hat 48 kHz und zwei Kanäle.
    pub fn create(p: &Path, w: u32, h: u32, fps: f64, quality: u8, sound: Option<&'a [i16]>) -> Result<Self> {
        let mut s = Self { f: BufWriter::new(File::create(p)?), at: 0, index: vec![], size: (w, h), fps, quality, sound, n: 0, movi: 0 };
        let head = s.head(0);
        s.f.write_all(&head)?;
        s.at = head.len() as u64;
        s.movi = s.at - 4;
        Ok(s)
    }
    fn head(&self, total: u32) -> Vec<u8> {
        let (w, h) = self.size;
        let (scale, rate) = (1000u32, (self.fps * 1000.0).round() as u32);
        let chunk = |id: &[u8; 4], b: &[u8]| {
            let mut o = id.to_vec();
            u4(&mut o, &[b.len() as u32]);
            o.extend(b);
            o
        };
        let list = |id: &[u8; 4], b: &[u8]| chunk(b"LIST", &[&id[..], b].concat());
        let mut main = vec![];
        u4(&mut main, &[(1e6 / self.fps) as u32, 0, 0, 0x10, self.n, 0, 1 + u32::from(self.sound.is_some()), 0, w, h, 0, 0, 0, 0]);
        let mut v = b"vidsMJPG".to_vec();
        u4(&mut v, &[0, 0, 0, scale, rate, 0, self.n, 0, u32::MAX, 0, 0, w | h << 16]);
        let mut fmt = vec![];
        u4(&mut fmt, &[40, w, h, 1 | 24 << 16]);
        fmt.extend(b"MJPG");
        u4(&mut fmt, &[w * h * 3, 0, 0, 0, 0]);
        let mut hdr = chunk(b"avih", &main);
        hdr.extend(list(b"strl", &[chunk(b"strh", &v), chunk(b"strf", &fmt)].concat()));
        if let Some(s) = self.sound {
            let mut a = b"auds".to_vec();
            u4(&mut a, &[0, 0, 0, 0, 4, crate::audio::RATE * 4, 0, s.len() as u32 / 2, 0, u32::MAX, 4, 0, 0]);
            hdr.extend(list(b"strl", &[chunk(b"strh", &a), chunk(b"strf", &crate::audio::pcm_format())].concat()));
        }
        let mut o = b"RIFF".to_vec();
        u4(&mut o, &[total.saturating_sub(8)]);
        o.extend(b"AVI ");
        o.extend(list(b"hdrl", &hdr));
        o.extend(b"LIST");
        // Länge der Bilddaten: alles bis zum Verzeichnis
        let before = o.len() as u32 + 4 + 8 + self.index.len() as u32 * 16;
        u4(&mut o, &[total.saturating_sub(before)]);
        o.extend(b"movi");
        o
    }
    fn put(&mut self, id: [u8; 4], b: &[u8]) -> Result<()> {
        if self.at + b.len() as u64 + (self.index.len() as u64 + 2) * 16 > u64::from(u32::MAX) - 64 {
            return Err(Error::Unsupported("AVI über 4 GB".into()));
        }
        self.index.push((id, (self.at - self.movi) as u32, b.len() as u32));
        self.f.write_all(&id)?;
        self.f.write_all(&(b.len() as u32).to_le_bytes())?;
        self.f.write_all(b)?;
        self.at += 8 + b.len() as u64;
        if b.len() % 2 == 1 {
            self.f.write_all(&[0])?;
            self.at += 1;
        }
        Ok(())
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<()> {
        let mut b = vec![];
        let mut e = jpeg_encoder::Encoder::new(&mut b, self.quality);
        e.set_sampling_factor(if self.quality >= 92 { jpeg_encoder::SamplingFactor::F_1_1 } else { jpeg_encoder::SamplingFactor::F_2_2 });
        e.encode(rgba, self.size.0 as u16, self.size.1 as u16, jpeg_encoder::ColorType::Rgba).map_err(|e| Error::Io(std::io::Error::other(e.to_string())))?;
        self.put(*b"00dc", &b)?;
        if let Some(s) = self.sound {
            let to = |n: u32| ((f64::from(n) / self.fps * f64::from(crate::audio::RATE)).round() as usize * 2).min(s.len());
            let b: Vec<u8> = s[to(self.n)..to(self.n + 1)].iter().flat_map(|v| v.to_le_bytes()).collect();
            if !b.is_empty() {
                self.put(*b"01wb", &b)?;
            }
        }
        self.n += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        let mut b = b"idx1".to_vec();
        u4(&mut b, &[self.index.len() as u32 * 16]);
        for (id, at, len) in &self.index {
            b.extend(id);
            u4(&mut b, &[0x10, *at, *len]);
        }
        self.f.write_all(&b)?;
        let head = self.head((self.at + b.len() as u64) as u32);
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&head)?;
        self.f.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn films_come_back() {
        let p = std::env::temp_dir().join(format!("pixelflop-{}.avi", std::process::id()));
        let tone: Vec<i16> = (0..48000).flat_map(|i| [if i < 24000 { 0 } else { 8000 }, 4000]).collect();
        let mut w = Writer::create(&p, 64, 48, 10.0, 95, Some(&tone)).unwrap();
        for i in 0..10u8 {
            w.push(&[i * 20, 0, 255 - i * 20, 255].repeat(64 * 48)).unwrap();
        }
        w.finish().unwrap();
        assert!(is(&p));
        let mut a = Avi::open(&p).unwrap();
        assert_eq!((a.w, a.h, a.fps, a.len()), (64, 48, 10.0, 10));
        assert!((i32::from(a.frame(5).unwrap().get(30, 20)[0]) - 100).abs() < 5);
        let (r, v) = a.sound().unwrap();
        assert_eq!((r, v.len()), (48000, 48000));
        assert!(v[30000][0] > 0.2 && v[1000][0] == 0.0);
        // Die Längen im Kopf stimmen mit der Datei überein.
        let b = std::fs::read(&p).unwrap();
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize, b.len() - 8);
        let at = b.windows(4).position(|w| w == b"movi").unwrap();
        let n = u32::from_le_bytes(b[at - 4..at].try_into().unwrap()) as usize;
        assert_eq!(&b[at + n..at + n + 4], b"idx1");
        assert!((crate::audio::length(&p).unwrap() - 1.0).abs() < 0.01);
        let _ = std::fs::remove_file(p);
    }
}
