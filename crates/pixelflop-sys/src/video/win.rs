//! Media Foundation

use super::{Codec, Info, Plan};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, HSTRING, PCWSTR, Result as Win};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;

fn text(e: windows::core::Error) -> String {
    e.message()
}
/// Einmal je Programmlauf. Alle Fäden gehören danach zur gemeinsamen COM-Umgebung.
fn start() -> Result<(), String> {
    static UP: OnceLock<Result<(), String>> = OnceLock::new();
    // SAFETY: Aufrufe ohne Zeiger; beides bleibt bis zum Programmende bestehen.
    UP.get_or_init(|| unsafe {
        CoIncrementMTAUsage().map_err(text)?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(text)
    })
    .clone()
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
fn pair(v: u64) -> (u32, u32) {
    ((v >> 32) as u32, v as u32)
}
fn join(a: u32, b: u32) -> u64 {
    u64::from(a) << 32 | u64::from(b)
}

pub struct Reader {
    r: IMFSourceReader,
    /// Größe des Puffers, Zeilenlänge (negativ: von unten nach oben) und Lage des sichtbaren Teils
    size: (usize, usize),
    stride: i32,
    from: (usize, usize),
    seen: (usize, usize),
    turn: u32,
    /// Nach einem Sprung schon gelesenes Bild
    keep: Option<(f64, IMFSample)>,
    pub info: Info,
}
// SAFETY: Die Objekte leben in der gemeinsamen COM-Umgebung; `&mut` sorgt dafür, dass nur ein Faden zugreift.
unsafe impl Send for Reader {}

impl Reader {
    pub fn open(p: &Path) -> Result<Self, String> {
        if !p.is_file() {
            return Err("file not found".into());
        }
        start()?;
        // SAFETY: Alle Zeiger zeigen auf lebende Werte; der Pfad endet mit einer Null.
        unsafe { Self::make(p) }.map_err(text)
    }
    unsafe fn make(p: &Path) -> Win<Self> {
        // SAFETY: siehe `open`
        unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a = a.ok_or_else(windows::core::Error::empty)?;
            a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let r = MFCreateSourceReaderFromURL(PCWSTR(wide(p).as_ptr()), &a)?;
            r.SetStreamSelection(ALL, false)?;
            r.SetStreamSelection(VIDEO, true)?;
            let native = r.GetNativeMediaType(VIDEO, 0)?;
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            r.SetCurrentMediaType(VIDEO, None, &t)?;
            let (n, d) = pair(native.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(join(25, 1)));
            let turn = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0) / 90;
            let end = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok().and_then(|v| u64::try_from(&v).ok()).unwrap_or(0);
            let mut s = Self { r, size: (0, 0), stride: 0, from: (0, 0), seen: (0, 0), turn, keep: None, info: Info { w: 0, h: 0, fps: f64::from(n) / f64::from(d.max(1)), secs: end as f64 / 1e7 } };
            s.layout()?;
            Ok(s)
        }
    }
    unsafe fn layout(&mut self) -> Win<()> {
        // SAFETY: Der Puffer für den sichtbaren Bereich hat genau die gemeldete Größe.
        unsafe {
            let t = self.r.GetCurrentMediaType(VIDEO)?;
            let (w, h) = pair(t.GetUINT64(&MF_MT_FRAME_SIZE)?);
            self.size = (w as usize, h as usize);
            self.stride = match t.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                Ok(v) => v as i32,
                Err(_) => MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, w)?,
            };
            let mut area = MFVideoArea::default();
            let raw = std::slice::from_raw_parts_mut((&raw mut area).cast::<u8>(), size_of::<MFVideoArea>());
            (self.from, self.seen) = ((0, 0), self.size);
            if t.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, raw, None).is_ok() {
                let (x, y) = (area.OffsetX.value.max(0) as usize, area.OffsetY.value.max(0) as usize);
                let (cx, cy) = (area.Area.cx.max(0) as usize, area.Area.cy.max(0) as usize);
                if cx > 0 && cy > 0 && x + cx <= self.size.0 && y + cy <= self.size.1 {
                    (self.from, self.seen) = ((x, y), (cx, cy));
                }
            }
            let (w, h) = (self.seen.0 as u32, self.seen.1 as u32);
            (self.info.w, self.info.h) = if self.turn % 2 == 1 { (h, w) } else { (w, h) };
            Ok(())
        }
    }
    pub fn seek(&mut self, t: f64) -> Result<(), String> {
        let pos = PROPVARIANT::from((t * 1e7) as i64);
        // SAFETY: Beide Zeiger zeigen auf lebende Werte.
        unsafe { self.r.SetCurrentPosition(&GUID::zeroed(), &pos) }.map_err(text)?;
        // Gesprungen wird auf ein volles Bild davor; der Rest wird überlesen.
        let half = 0.5 / self.info.fps.max(1.0);
        loop {
            // SAFETY: wie beim Lesen
            let Some((at, s)) = (unsafe { self.sample() }) else { return Ok(()) };
            if at + half >= t {
                self.keep = Some((at, s));
                return Ok(());
            }
        }
    }
    pub fn next_frame(&mut self) -> Option<(f64, Vec<u8>)> {
        // SAFETY: Der Puffer bleibt gesperrt, solange aus ihm gelesen wird; vor jedem Zugriff steht die Prüfung der Länge.
        unsafe {
            let (at, s) = match self.keep.take() {
                Some(k) => k,
                None => self.sample()?,
            };
            let b = s.ConvertToContiguousBuffer().ok()?;
            let (mut p, mut len) = (std::ptr::null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut len)).ok()?;
            let src = std::slice::from_raw_parts(p, len as usize);
            let row = self.stride.unsigned_abs() as usize;
            let (w, h) = self.seen;
            let mut px = vec![255u8; w * h * 4];
            if src.len() >= row * self.size.1 && row >= self.size.0 * 4 {
                for (y, o) in px.chunks_exact_mut(w * 4).enumerate() {
                    let y = y + self.from.1;
                    let y = if self.stride < 0 { self.size.1 - 1 - y } else { y };
                    for (o, s) in o.as_chunks_mut::<4>().0.iter_mut().zip(src[y * row + self.from.0 * 4..].as_chunks::<4>().0) {
                        (o[0], o[1], o[2]) = (s[2], s[1], s[0]);
                    }
                }
            }
            let _ = b.Unlock();
            Some((at, super::quarter(w, h, px, self.turn)))
        }
    }
    unsafe fn sample(&mut self) -> Option<(f64, IMFSample)> {
        loop {
            let (mut flags, mut at, mut s) = (0u32, 0i64, None);
            // SAFETY: Alle Zeiger zeigen auf lebende Werte.
            unsafe { self.r.ReadSample(VIDEO, 0, None, Some(&mut flags), Some(&mut at), Some(&mut s)) }.ok()?;
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                // SAFETY: siehe dort
                unsafe { self.layout() }.ok()?;
            }
            if let Some(s) = s {
                return Some((at as f64 / 1e7, s));
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                return None;
            }
        }
    }
}

pub struct Writer<'a> {
    w: IMFSinkWriter,
    video: u32,
    sound: Option<(u32, u32, &'a [i16], usize)>,
    size: (usize, usize),
    fps: f64,
    n: u32,
}
// SAFETY: wie beim Leser
unsafe impl Send for Writer<'_> {}

pub fn can_write(c: Codec) -> bool {
    c != Codec::ProRes
}
impl<'a> Writer<'a> {
    pub fn create(p: &Path, plan: Plan<'a>) -> Result<Self, String> {
        if !can_write(plan.codec) {
            return Err("codec".into());
        }
        start()?;
        // SAFETY: Alle Zeiger zeigen auf lebende Werte; der Pfad endet mit einer Null.
        unsafe { Self::make(p, plan) }.map_err(text)
    }
    unsafe fn make(p: &Path, plan: Plan<'a>) -> Win<Self> {
        // SAFETY: siehe `create`
        unsafe {
            let mut a = None;
            MFCreateAttributes(&mut a, 2)?;
            let a = a.ok_or_else(windows::core::Error::empty)?;
            a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            a.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let w = MFCreateSinkWriterFromURL(&HSTRING::from(p.as_os_str()), None, &a)?;
            let rate = join((plan.fps * 1000.0).round() as u32, 1000);
            let film = |sub: &GUID| -> Win<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                t.SetUINT64(&MF_MT_FRAME_SIZE, join(plan.w, plan.h))?;
                t.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, join(1, 1))?;
                Ok(t)
            };
            let out = film(if plan.codec == Codec::Hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 })?;
            out.SetUINT32(&MF_MT_AVG_BITRATE, plan.rate)?;
            out.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
            out.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
            let video = w.AddStream(&out)?;
            let input = film(&MFVideoFormat_RGB32)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, plan.w * 4)?;
            w.SetInputMediaType(video, &input, None)?;
            let mut sound = None;
            if let Some((rate, data)) = plan.sound.filter(|s| !s.1.is_empty()) {
                let tone = |sub: &GUID, bytes: u32| -> Win<IMFMediaType> {
                    let t = MFCreateMediaType()?;
                    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
                    t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
                    Ok(t)
                };
                let id = w.AddStream(&tone(&MFAudioFormat_AAC, 24_000)?)?;
                let pcm = tone(&MFAudioFormat_PCM, rate * 4)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                w.SetInputMediaType(id, &pcm, None)?;
                sound = Some((id, rate, data, 0));
            }
            w.BeginWriting()?;
            Ok(Self { w, video, sound, size: (plan.w as usize, plan.h as usize), fps: plan.fps, n: 0 })
        }
    }
    unsafe fn send(&self, id: u32, at: f64, len: f64, n: usize, fill: impl FnOnce(&mut [u8])) -> Win<()> {
        // SAFETY: Der Puffer fasst genau `n` Byte und bleibt beim Füllen gesperrt.
        unsafe {
            let b = MFCreateMemoryBuffer(n as u32)?;
            let mut p = std::ptr::null_mut();
            b.Lock(&mut p, None, None)?;
            fill(std::slice::from_raw_parts_mut(p, n));
            b.Unlock()?;
            b.SetCurrentLength(n as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?;
            s.SetSampleTime((at * 1e7).round() as i64)?;
            s.SetSampleDuration((len * 1e7).round() as i64)?;
            self.w.WriteSample(id, &s)
        }
    }
    fn feed(&mut self, to: f64) -> Win<()> {
        let Some((id, rate, data, mut done)) = self.sound else { return Ok(()) };
        let end = ((to * f64::from(rate)) as usize).min(data.len() / 2);
        while done < end {
            let n = (end - done).min(4800);
            let part = &data[done * 2..(done + n) * 2];
            // SAFETY: siehe `send`
            unsafe {
                self.send(id, done as f64 / f64::from(rate), n as f64 / f64::from(rate), n * 4, |o| {
                    for (o, v) in o.as_chunks_mut::<2>().0.iter_mut().zip(part) {
                        o.copy_from_slice(&v.to_le_bytes());
                    }
                })?;
            }
            done += n;
        }
        self.sound = Some((id, rate, data, done));
        Ok(())
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        let at = f64::from(self.n) / self.fps;
        // SAFETY: siehe `send`
        unsafe {
            self.send(self.video, at, 1.0 / self.fps, self.size.0 * self.size.1 * 4, |o| {
                for (o, s) in o.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
                    let m = |v: u8| ((u32::from(v) * u32::from(s[3]) + 127) / 255) as u8;
                    o.copy_from_slice(&[m(s[2]), m(s[1]), m(s[0]), 255]);
                }
            })
        }
        .and_then(|()| self.feed(at + 0.5))
        .map_err(text)?;
        self.n += 1;
        Ok(())
    }
    pub fn finish(mut self) -> Result<(), String> {
        self.feed(f64::from(self.n) / self.fps).map_err(text)?;
        // SAFETY: Aufruf ohne Zeiger
        unsafe { self.w.Finalize() }.map_err(text)
    }
}
