//! Lesen und Schreiben einfacher ZIP-Archive, der Hülle von OpenRaster- und Krita-Dateien.

use super::{Error, Result};
use flate2::{Compression, Crc, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

/// Mehr entpackt kein einzelner Eintrag; schützt vor Dateien, die sich endlos aufblähen.
const MAX: u64 = 4 << 30;

pub struct Archive<'a> {
    data: &'a [u8],
    /// Name, Verfahren, gepackte Größe, Größe, Stelle
    list: Vec<(String, u16, usize, usize, usize)>,
}

fn u16_at(d: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn u32_at(d: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize)
}

impl<'a> Archive<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self> {
        Self::parse(data).ok_or(Error::Damaged("ZIP"))
    }
    fn parse(data: &'a [u8]) -> Option<Self> {
        // Das Verzeichnis steht am Ende, dahinter höchstens ein Kommentar.
        let low = data.len().saturating_sub(65557);
        let end = (low..data.len().saturating_sub(21)).rev().find(|i| data[*i..].starts_with(b"PK\x05\x06"))?;
        let mut at = u32_at(data, end + 16)?;
        let mut list = vec![];
        for _ in 0..u16_at(data, end + 10)? {
            if !data.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (n, extra, note) = (u16_at(data, at + 28)?, u16_at(data, at + 30)?, u16_at(data, at + 32)?);
            let name = String::from_utf8_lossy(data.get(at + 46..at + 46 + n)?).into_owned();
            list.push((name, u16_at(data, at + 10)? as u16, u32_at(data, at + 20)?, u32_at(data, at + 24)?, u32_at(data, at + 42)?));
            at += 46 + n + extra + note;
        }
        Some(Self { data, list })
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.list.iter().map(|e| e.0.as_str())
    }
    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.list.iter().find(|e| e.0 == name)?;
        let h = e.4;
        if !self.data.get(h..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let from = h + 30 + u16_at(self.data, h + 26)? + u16_at(self.data, h + 28)?;
        let raw = self.data.get(from..from.checked_add(e.2)?)?;
        match e.1 {
            0 => Some(raw.to_vec()),
            8 => {
                let mut out = Vec::with_capacity(e.3.min(raw.len().saturating_mul(8)));
                DeflateDecoder::new(raw).take(MAX).read_to_end(&mut out).ok()?;
                (out.len() == e.3).then_some(out)
            }
            _ => None,
        }
    }
    pub fn need(&self, name: &str) -> Result<Vec<u8>> {
        self.get(name).ok_or(Error::Damaged("ZIP-Eintrag"))
    }
}

/// Baut ein Archiv; bei `true` wird der Eintrag gepackt.
pub fn write(files: &[(String, Vec<u8>, bool)]) -> Result<Vec<u8>> {
    aligned(files, 1)
}
/// Wie `write`, der Inhalt jedes Eintrags beginnt aber an einem Vielfachen von `step`.
pub fn aligned(files: &[(String, Vec<u8>, bool)], step: usize) -> Result<Vec<u8>> {
    let (mut out, mut dir) = (vec![], vec![]);
    for (name, data, pack) in files {
        let mut crc = Crc::new();
        crc.update(data);
        let body = if *pack {
            let mut e = DeflateEncoder::new(vec![], Compression::fast());
            e.write_all(data)?;
            e.finish()?
        } else {
            data.clone()
        };
        let size = |n: usize| u32::try_from(n).map_err(|_| Error::TooLarge);
        let at = size(out.len())?;
        let mut head = vec![];
        head.extend(20u16.to_le_bytes());
        head.extend(0x800u16.to_le_bytes());
        head.extend(if *pack { 8u16 } else { 0 }.to_le_bytes());
        // Fester Zeitstempel (1.1.1980): gleiche Bilder ergeben gleiche Dateien.
        head.extend([0, 0, 0x21, 0]);
        head.extend(crc.sum().to_le_bytes());
        head.extend(size(body.len())?.to_le_bytes());
        head.extend(size(data.len())?.to_le_bytes());
        head.extend((name.len() as u16).to_le_bytes());
        // Ein Zusatzfeld ohne Bedeutung füllt auf; schon sein Kopf braucht vier Byte.
        let from = out.len() + 30 + name.len();
        let mut fill = from.next_multiple_of(step) - from;
        if fill > 0 && fill < 4 {
            fill += step.max(4);
        }
        out.extend(b"PK\x03\x04");
        out.extend(&head);
        out.extend((fill as u16).to_le_bytes());
        out.extend(name.as_bytes());
        if fill > 0 {
            out.extend([0x86, 0x19]);
            out.extend((fill as u16 - 4).to_le_bytes());
            out.resize(out.len() + fill - 4, 0);
        }
        head.extend([0, 0]);
        out.extend(body);
        dir.extend(b"PK\x01\x02");
        dir.extend(20u16.to_le_bytes());
        dir.extend(&head);
        dir.extend([0; 10]);
        dir.extend(at.to_le_bytes());
        dir.extend(name.as_bytes());
    }
    let (at, n) = (u32::try_from(out.len()).map_err(|_| Error::TooLarge)?, u16::try_from(files.len()).map_err(|_| Error::TooLarge)?);
    out.extend(&dir);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(n.to_le_bytes());
    out.extend(n.to_le_bytes());
    out.extend((dir.len() as u32).to_le_bytes());
    out.extend(at.to_le_bytes());
    out.extend([0, 0]);
    Ok(out)
}

/// Text für XML-Attribute.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if c.is_control() => o.push(' '),
            c => o.push(c),
        }
    }
    o
}
