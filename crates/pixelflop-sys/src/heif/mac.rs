//! ImageIO

use super::{Fail, Got, Px};
use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use objc2_image_io::*;
use std::ffi::c_void;

fn size(w: usize, h: usize) -> CGRect {
    CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64))
}
/// Teilt die Deckkraft wieder heraus.
fn apart<T: Copy + PartialEq>(v: &mut [T], full: T, f: impl Fn(T, T) -> T) {
    for c in v.as_chunks_mut::<4>().0.iter_mut().filter(|c| c[3] != full) {
        let a = c[3];
        c[..3].iter_mut().for_each(|v| *v = f(*v, a));
    }
}

pub fn read(d: &[u8]) -> Result<Got, Fail> {
    let data = CFData::from_bytes(d);
    // SAFETY: gewöhnliche Aufrufe mit gültigen Objekten
    let i = unsafe { CGImageSource::with_data(&data, None).and_then(|s| s.image_at_index(s.primary_image_index(), None)) }.ok_or(Fail::Damaged)?;
    let i = Some(&*i);
    let (w, h) = (CGImage::width(i), CGImage::height(i));
    if w == 0 || h == 0 || w.saturating_mul(h) > 1 << 30 {
        return Err(Fail::Damaged);
    }
    // Im eigenen Farbraum des Bildes gezeichnet, ändert sich kein Wert. Graustufen und Bilder mit
    // erweitertem Helligkeitsumfang rechnet das System um.
    let own = CGImage::color_space(i).filter(|s| CGColorSpace::model(Some(s)) == CGColorSpaceModel::RGB && !s.uses_itur_2100_tf() && CGColorSpace::icc_data(Some(s)).is_some());
    // SAFETY: Der Name ist eine Konstante des Systems.
    let space = own.or_else(|| CGColorSpace::with_name(Some(unsafe { kCGColorSpaceDisplayP3 }))).ok_or(Fail::Damaged)?;
    let icc = CGColorSpace::icc_data(Some(&space)).map(|d| d.to_vec());
    let deep = CGImage::bits_per_component(i) > 8;
    let paint = |at: *mut c_void, bits: usize, info: u32| {
        // SAFETY: Der Puffer fasst genau w × h Bildpunkte zu je vier Werten und lebt länger als die Zeichenfläche.
        let c = unsafe { CGBitmapContextCreate(at, w, h, bits, w * bits / 2, Some(&space), info) }.ok_or(Fail::Damaged)?;
        CGContext::draw_image(Some(&c), size(w, h), i);
        Ok(())
    };
    let alpha = CGImageAlphaInfo::PremultipliedLast.0;
    let px = if deep {
        let mut v = vec![0u16; w * h * 4];
        paint(v.as_mut_ptr().cast(), 16, alpha | CGImageByteOrderInfo::Order16Little.0)?;
        apart(&mut v, u16::MAX, |v, a| if a == 0 { 0 } else { (u32::from(v) * 65535 / u32::from(a)).min(65535) as u16 });
        Px::Sixteen(v)
    } else {
        let mut v = vec![0u8; w * h * 4];
        paint(v.as_mut_ptr().cast(), 8, alpha)?;
        apart(&mut v, u8::MAX, |v, a| if a == 0 { 0 } else { (u32::from(v) * 255 / u32::from(a)).min(255) as u8 });
        Px::Eight(v)
    };
    Ok(Got::Pixels { w: w as u32, h: h as u32, px, icc, upright: false })
}

fn heic() -> CFRetained<CFString> {
    CFString::from_static_str("public.heic")
}
pub fn can_write() -> bool {
    // SAFETY: Die Liste enthält nur Texte.
    unsafe { CGImageDestination::type_identifiers().cast_unchecked::<CFString>().iter().any(|t| *t == *heic()) }
}
pub fn write(w: u32, h: u32, rgba: &[u8], icc: Option<&[u8]>, quality: f64, like: &[u8], turn: u8) -> Result<Vec<u8>, Fail> {
    let (w, h) = (w as usize, h as usize);
    let space = icc.and_then(|i| {
        let d = CFData::from_bytes(i);
        // SAFETY: Die Daten sind vom verlangten Typ.
        unsafe { CGColorSpace::with_icc_data(Some(&d)) }
    });
    // SAFETY: Die Namen sind Konstanten des Systems.
    let space = space.or_else(|| CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))).ok_or(Fail::Damaged)?;
    let from = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(rgba)));
    // Ein durchgehend deckendes Bild braucht keinen eigenen Teil für die Deckkraft.
    let solid = rgba.as_chunks::<4>().0.iter().all(|c| c[3] == 255);
    let info = CGBitmapInfo(if solid { CGImageAlphaInfo::NoneSkipLast } else { CGImageAlphaInfo::Last }.0);
    // SAFETY: Die Länge des Puffers hat der Aufrufer geprüft; alle Objekte sind gültig.
    unsafe {
        let i = CGImage::new(w, h, 8, 32, w * 4, Some(&space), info, from.as_deref(), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault).ok_or(Fail::Damaged)?;
        let out = CFMutableData::new(None, 0).ok_or(Fail::Damaged)?;
        let dest = CGImageDestination::with_data(&out, &heic(), 1, None).ok_or(Fail::Missing)?;
        let (q, t) = (CFNumber::new_f64(quality), CFNumber::new_i32(i32::from(turn)));
        let more = |v: &[(&CFString, &CFNumber)]| {
            let (k, v): (Vec<&CFString>, Vec<&CFType>) = v.iter().map(|(k, v)| (*k, &***v as &CFType)).unzip();
            CFDictionary::<CFString, CFType>::from_slices(&k, &v)
        };
        let meta = CGImageSource::with_data(&CFData::from_bytes(like), None).filter(|_| !like.is_empty()).and_then(|s| s.metadata_at_index(0, None));
        if meta.is_some() {
            let o = more(&[(kCGImageDestinationLossyCompressionQuality, &q)]);
            dest.add_image_and_metadata(&i, meta.as_deref(), Some(o.as_opaque()));
        } else {
            let o = more(&[(kCGImageDestinationLossyCompressionQuality, &q), (kCGImagePropertyOrientation, &t)]);
            dest.add_image(&i, Some(o.as_opaque()));
        }
        if dest.finalize() { Ok(out.to_vec()) } else { Err(Fail::Damaged) }
    }
}
