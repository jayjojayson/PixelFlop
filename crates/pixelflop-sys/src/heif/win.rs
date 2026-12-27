//! Windows Imaging Component. Die Verfahren selbst bringen „HEIF-Bilderweiterungen“ und „HEVC-Videoerweiterungen“ mit.

use super::{Fail, Got, Px};
use std::sync::OnceLock;
use windows::Win32::Foundation::{WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_UNKNOWNIMAGEFORMAT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoIncrementMTAUsage};
use windows::core::{Interface, Result as Win, w};

fn start() -> bool {
    static UP: OnceLock<bool> = OnceLock::new();
    // SAFETY: Aufruf ohne Zeiger; die gemeinsame COM-Umgebung bleibt bis zum Programmende bestehen.
    *UP.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok())
}
pub fn read(d: &[u8]) -> Result<Got, Fail> {
    if !start() {
        return Err(Fail::Missing);
    }
    // SAFETY: Alle Objekte leben in der gemeinsamen COM-Umgebung; `d` überdauert den Aufruf.
    unsafe { decode(d) }.map_err(|e| {
        // Fehlt nur das zweite Paket, scheitert erst das Entpacken.
        let missing = [WINCODEC_ERR_COMPONENTNOTFOUND, WINCODEC_ERR_COMPONENTINITIALIZEFAILURE, WINCODEC_ERR_UNKNOWNIMAGEFORMAT];
        if missing.contains(&e.code()) || e.code().0 as u32 == 0xC00D_5212 { Fail::Missing } else { Fail::Damaged }
    })
}
unsafe fn decode(d: &[u8]) -> Win<Got> {
    // SAFETY: siehe `read`
    unsafe {
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromMemory(d)?;
        let dec = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = dec.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 1 << 29 {
            return Err(WINCODEC_ERR_UNKNOWNIMAGEFORMAT.into());
        }
        let form = frame.GetPixelFormat()?;
        let deep = f.CreateComponentInfo(&form).and_then(|i| i.cast::<IWICPixelFormatInfo>()).and_then(|i| Ok(i.GetBitsPerPixel()? / i.GetChannelCount()?.max(1) > 8)).unwrap_or(false);
        let c = f.CreateFormatConverter()?;
        c.Initialize(&frame, if deep { &GUID_WICPixelFormat64bppRGBA } else { &GUID_WICPixelFormat32bppRGBA }, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let n = w as usize * h as usize * 4;
        let px = if deep {
            let mut v = vec![0u8; n * 2];
            c.CopyPixels(std::ptr::null(), w * 8, &mut v)?;
            Px::Sixteen(v.as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes(*b)).collect())
        } else {
            let mut v = vec![0u8; n];
            c.CopyPixels(std::ptr::null(), w * 4, &mut v)?;
            Px::Eight(v)
        };
        // Meldet Windows eine Lage, ist das Bild noch nicht gedreht.
        let turn = frame.GetMetadataQueryReader().ok().and_then(|q| {
            let mut v = Default::default();
            q.GetMetadataByName(w!("/heifProps/Orientation"), &mut v).ok()?;
            u32::try_from(&v).ok()
        });
        Ok(Got::Pixels { w, h, px, icc: None, upright: turn.unwrap_or(1) <= 1 })
    }
}
pub fn can_write() -> bool {
    false
}
pub fn write(_: u32, _: u32, _: &[u8], _: Option<&[u8]>, _: f64, _: &[u8], _: u8) -> Result<Vec<u8>, Fail> {
    Err(Fail::Missing)
}
