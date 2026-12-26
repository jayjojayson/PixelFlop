//! Liest PDF-Dateien. Jede Seite wird in der gewünschten Auflösung gezeichnet.

use super::{Error, Result};
use crate::buffer::{IRect, PixelBuf};
use crate::document::{Board, Document, Layer, size_ok};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::vello_cpu::color::palette::css::{TRANSPARENT, WHITE};
use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
use rayon::prelude::*;

/// Größte Seitenlänge eines gezeichneten Blatts.
const MOST: f32 = 30_000.0;

pub struct Book(Pdf);

impl Book {
    pub fn open(data: &[u8]) -> Result<Book> {
        let pdf = Pdf::new(data.to_vec()).map_err(|e| match e {
            hayro::hayro_syntax::LoadPdfError::Decryption(_) => Error::Unsupported("PDF mit Kennwort".into()),
            _ => Error::Damaged("PDF"),
        })?;
        if pdf.pages().is_empty() { Err(Error::Damaged("PDF")) } else { Ok(Book(pdf)) }
    }
    pub fn len(&self) -> usize {
        self.0.pages().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Größe einer Seite in Punkten zu 1/72 Zoll.
    pub fn size(&self, page: usize) -> [f32; 2] {
        self.0.pages().get(page).map_or([0.0; 2], |p| p.render_dimensions().into())
    }
    /// Zeichnet eine Seite. Ohne Papier bleibt der Grund durchsichtig.
    pub fn render(&self, page: usize, dpi: f32, paper: bool) -> Result<PixelBuf> {
        let p = self.0.pages().get(page).ok_or(Error::Damaged("PDF"))?;
        let (w, h) = p.render_dimensions();
        let k = dpi.clamp(1.0, 4800.0) / 72.0;
        if !(w * k >= 1.0 && h * k >= 1.0 && w * k <= MOST && h * k <= MOST) {
            return Err(Error::TooLarge);
        }
        let set = PixmapSettings { x_scale: (w * k).round() / w, y_scale: (h * k).round() / h, bg_color: if paper { WHITE } else { TRANSPARENT } };
        // Ein Fehler im Leser darf nur diese Datei treffen, nicht das Programm.
        let px = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(p, &RenderCache::new(), &InterpreterSettings::default(), &RenderSettings { hinting: false, ..Default::default() }, &set))).map_err(|_| Error::Damaged("PDF"))?;
        let mut out = PixelBuf::new(u32::from(px.width()), u32::from(px.height()));
        out.data.par_chunks_exact_mut(4).zip(px.data_as_u8_slice().par_chunks_exact(4)).for_each(|(o, c)| {
            let a = u32::from(c[3]);
            if a > 0 {
                (0..3).for_each(|i| o[i] = ((u32::from(c[i]) * 255 + a / 2) / a).min(255) as u8);
                o[3] = c[3];
            }
        });
        Ok(out)
    }
}

/// Öffnet Seiten als Dokument: eine einzelne als Bild, mehrere als Seiten nebeneinander.
pub fn document(b: &Book, pages: &[usize], dpi: f32, paper: bool, word: &str) -> Result<Document> {
    let first = *pages.first().ok_or(Error::Damaged("PDF"))?;
    if pages.len() == 1 {
        let p = b.render(first, dpi, paper)?;
        let (w, h) = (p.w, p.h);
        return Ok(Document::from_layers(w, h, dpi, vec![Layer::raster(format!("{word} {}", first + 1), p, 0, 0)]));
    }
    let bufs: Vec<PixelBuf> = pages.par_iter().map(|p| b.render(*p, dpi, paper)).collect::<Result<_>>()?;
    let (w, h) = (bufs[0].w, bufs[0].h);
    let layers = bufs
        .into_iter()
        .zip(pages)
        .map(|(p, n)| {
            let r = IRect::from_size(0, 0, p.w, p.h);
            let mut l = Layer::group(format!("{word} {}", n + 1), vec![Layer::raster(format!("{word} {}", n + 1), p, 0, 0)]);
            l.board = Some(Board { rect: r, color: paper.then_some([255; 4]) });
            l
        })
        .collect();
    let mut d = Document::from_layers(w, h, dpi, layers);
    d.book = Some(Default::default());
    if !d.arrange_pages() || !size_ok(d.width, d.height) {
        return Err(Error::TooLarge);
    }
    Ok(d)
}
/// Liest Angaben wie „1-3, 7“. Ungültiges fällt weg, leer heißt alle.
pub fn range(s: &str, n: usize) -> Vec<usize> {
    if s.trim().is_empty() {
        return (0..n).collect();
    }
    let mut v = vec![];
    for part in s.split([',', ';', ' ']).filter(|p| !p.is_empty()) {
        let (a, b) = part.split_once(['-', '–']).unwrap_or((part, part));
        let (a, b) = (if a.is_empty() { Some(1) } else { a.parse().ok() }, if b.is_empty() { Some(n) } else { b.parse().ok() });
        if let (Some(a), Some(b)) = (a, b) {
            v.extend((a.max(1)..=b.min(n)).map(|i| i - 1).filter(|i| !v.contains(i)).collect::<Vec<_>>());
        }
    }
    v
}
