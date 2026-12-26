//! AVFoundation

use super::{Codec, Info, Plan};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::*;
use objc2_core_audio_types::{AudioStreamBasicDescription, kAudioFormatFlagIsPacked, kAudioFormatFlagIsSignedInteger, kAudioFormatLinearPCM, kAudioFormatMPEG4AAC};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_media::*;
use objc2_core_video::*;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL, ns_string};
use std::path::Path;
use std::ptr::{NonNull, null, null_mut};
use std::time::Duration;

type Dict = NSDictionary<NSString, AnyObject>;

fn dict(v: &[(&NSString, &AnyObject)]) -> Retained<Dict> {
    let (k, v): (Vec<_>, Vec<_>) = v.iter().copied().unzip();
    NSDictionary::from_slices(&k, &v)
}
fn key(k: &CFString) -> &NSString {
    // SAFETY: Beide Klassen sind austauschbar.
    unsafe { &*(k as *const CFString).cast() }
}
fn num(v: f64) -> Retained<NSNumber> {
    NSNumber::new_f64(v)
}
fn int(v: u32) -> Retained<NSNumber> {
    NSNumber::new_u32(v)
}
fn bgra() -> Retained<Dict> {
    // SAFETY: Der Name ist eine Konstante des Systems.
    dict(&[(key(unsafe { kCVPixelBufferPixelFormatTypeKey }), &int(kCVPixelFormatType_32BGRA))])
}
fn time(s: f64) -> CMTime {
    // SAFETY: reine Rechnung
    unsafe { CMTime::with_seconds(s, 90_000) }
}

pub struct Reader {
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    run: Option<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)>,
    turn: u32,
    pub info: Info,
}
// SAFETY: AVFoundation erlaubt den Gebrauch von jedem Faden aus, solange nur einer zugleich zugreift; dafür sorgt `&mut`.
unsafe impl Send for Reader {}

impl Reader {
    pub fn open(p: &Path) -> Result<Self, String> {
        if !p.is_file() {
            return Err("file not found".into());
        }
        // SAFETY: gewöhnliche Aufrufe mit gültigen Objekten; die Konstanten gibt es seit macOS 10.7.
        #[allow(deprecated)]
        autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
            let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
            let track = asset.tracksWithMediaType(AVMediaTypeVideo.ok_or("video")?).firstObject().ok_or("no video track")?;
            let (size, m) = (track.naturalSize(), track.preferredTransform());
            let turn = (m.b.atan2(m.a).to_degrees() / 90.0).round().rem_euclid(4.0) as u32;
            let (w, h) = (size.width.abs().round() as u32, size.height.abs().round() as u32);
            let fps = f64::from(track.nominalFrameRate());
            let info = Info { w: if turn % 2 == 1 { h } else { w }, h: if turn % 2 == 1 { w } else { h }, fps: if fps > 0.5 { fps } else { 25.0 }, secs: asset.duration().seconds() };
            if w == 0 || h == 0 || !info.secs.is_finite() {
                return Err("empty".into());
            }
            Ok(Self { asset, track, run: None, turn, info })
        })
        .and_then(|mut r| r.seek(0.0).map(|()| r))
    }
    pub fn seek(&mut self, t: f64) -> Result<(), String> {
        // SAFETY: wie oben; der Zeitbereich wird vor dem Start gesetzt.
        autoreleasepool(|_| unsafe {
            if let Some((r, _)) = self.run.take() {
                r.cancelReading();
            }
            let r = AVAssetReader::assetReaderWithAsset_error(&self.asset).map_err(|e| e.localizedDescription().to_string())?;
            let out = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&self.track, Some(&bgra()));
            out.setAlwaysCopiesSampleData(false);
            if !r.canAddOutput(&out) {
                return Err("format".into());
            }
            r.addOutput(&out);
            r.setTimeRange(CMTimeRange::new(time(t), kCMTimePositiveInfinity));
            if !r.startReading() {
                return Err(r.error().map_or("format".into(), |e| e.localizedDescription().to_string()));
            }
            self.run = Some((r, out));
            Ok(())
        })
    }
    pub fn next_frame(&mut self) -> Option<(f64, Vec<u8>)> {
        let (_, out) = self.run.as_ref()?;
        // SAFETY: Der Puffer bleibt gesperrt, solange aus ihm gelesen wird; Maße und Zeilenlänge kommen von ihm selbst.
        autoreleasepool(|_| unsafe {
            loop {
                let s = out.copyNextSampleBuffer()?;
                let Some(b) = s.image_buffer() else { continue };
                let t = s.presentation_time_stamp().seconds();
                if CVPixelBufferLockBaseAddress(&b, CVPixelBufferLockFlags::ReadOnly) != 0 {
                    return None;
                }
                let (w, h, row) = (CVPixelBufferGetWidth(&b), CVPixelBufferGetHeight(&b), CVPixelBufferGetBytesPerRow(&b));
                let base = CVPixelBufferGetBaseAddress(&b).cast::<u8>();
                let mut px = vec![255u8; w * h * 4];
                if !base.is_null() {
                    for (y, o) in px.chunks_exact_mut(w * 4).enumerate() {
                        let src = std::slice::from_raw_parts(base.add(y * row), w * 4);
                        for (o, s) in o.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                            (o[0], o[1], o[2]) = (s[2], s[1], s[0]);
                        }
                    }
                }
                CVPixelBufferUnlockBaseAddress(&b, CVPixelBufferLockFlags::ReadOnly);
                let (iw, ih) = if self.turn % 2 == 1 { (self.info.h, self.info.w) } else { (self.info.w, self.info.h) };
                if (w, h) != (iw as usize, ih as usize) {
                    // Nicht quadratische Pixel: auf die gemeldete Größe bringen
                    px = stretch(&px, w, h, iw as usize, ih as usize);
                }
                return Some((t, super::quarter(iw as usize, ih as usize, px, self.turn)));
            }
        })
    }
}
fn stretch(p: &[u8], w: usize, h: usize, nw: usize, nh: usize) -> Vec<u8> {
    let mut o = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        for x in 0..nw {
            let i = (y * h / nh * w + x * w / nw) * 4;
            o.extend_from_slice(&p[i..i + 4]);
        }
    }
    o
}

struct Sound<'a> {
    input: Retained<AVAssetWriterInput>,
    format: CFRetained<CMFormatDescription>,
    rate: u32,
    data: &'a [i16],
    /// Schon übergebene Werte je Kanal
    done: usize,
}
pub struct Writer<'a> {
    w: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    sound: Option<Sound<'a>>,
    size: (usize, usize),
    fps: f64,
    n: u32,
    alpha: bool,
}
// SAFETY: wie beim Leser
unsafe impl Send for Writer<'_> {}

pub fn can_write(_: Codec) -> bool {
    true
}
impl<'a> Writer<'a> {
    pub fn create(p: &Path, plan: Plan<'a>) -> Result<Self, String> {
        // SAFETY: gewöhnliche Aufrufe mit gültigen Objekten; Einstellungen bestehen aus den Schlüsseln, die das System nennt.
        autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()));
            let mov = plan.codec == Codec::ProRes;
            let kind = if mov { AVFileTypeQuickTimeMovie } else { AVFileTypeMPEG4 }.ok_or("type")?;
            let w = AVAssetWriter::assetWriterWithURL_fileType_error(&url, kind).map_err(|e| e.localizedDescription().to_string())?;
            let codec = match plan.codec {
                Codec::H264 => AVVideoCodecTypeH264,
                Codec::Hevc => AVVideoCodecTypeHEVC,
                Codec::ProRes => AVVideoCodecTypeAppleProRes4444,
            }
            .ok_or("codec")?;
            let (vw, vh, rate) = (int(plan.w), int(plan.h), int(plan.rate));
            let props = dict(&[(AVVideoAverageBitRateKey.ok_or("key")?, &rate)]);
            // Farben gehen ungewandelt hinein und tragen die übliche Kennung für HD.
            let color = dict(&[
                (AVVideoColorPrimariesKey.ok_or("key")?, AVVideoColorPrimaries_ITU_R_709_2.ok_or("key")?),
                (AVVideoTransferFunctionKey.ok_or("key")?, AVVideoTransferFunction_ITU_R_709_2.ok_or("key")?),
                (AVVideoYCbCrMatrixKey.ok_or("key")?, AVVideoYCbCrMatrix_ITU_R_709_2.ok_or("key")?),
            ]);
            let mut set: Vec<(&NSString, &AnyObject)> = vec![(AVVideoColorPropertiesKey.ok_or("key")?, &color), (AVVideoCodecKey.ok_or("key")?, codec), (AVVideoWidthKey.ok_or("key")?, &vw), (AVVideoHeightKey.ok_or("key")?, &vh)];
            if !mov {
                set.push((AVVideoCompressionPropertiesKey.ok_or("key")?, &props));
            }
            let set = dict(&set);
            let video = AVMediaTypeVideo.ok_or("video")?;
            if !w.canApplyOutputSettings_forMediaType(Some(&set), video) {
                return Err("settings".into());
            }
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(video, Some(&set));
            input.setExpectsMediaDataInRealTime(false);
            let buf = dict(&[(key(kCVPixelBufferPixelFormatTypeKey), &int(kCVPixelFormatType_32BGRA)), (key(kCVPixelBufferWidthKey), &vw), (key(kCVPixelBufferHeightKey), &vh)]);
            let adaptor = AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(&input, Some(&buf));
            if !w.canAddInput(&input) {
                return Err("input".into());
            }
            w.addInput(&input);
            let sound = match plan.sound.filter(|s| !s.1.is_empty()) {
                None => None,
                Some((rate, data)) => {
                    let set = dict(&[(ns_string!("AVFormatIDKey"), &int(kAudioFormatMPEG4AAC)), (ns_string!("AVSampleRateKey"), &num(f64::from(rate))), (ns_string!("AVNumberOfChannelsKey"), &int(2)), (ns_string!("AVEncoderBitRateKey"), &int(192_000))]);
                    let audio = AVMediaTypeAudio.ok_or("audio")?;
                    if !w.canApplyOutputSettings_forMediaType(Some(&set), audio) {
                        return Err("audio".into());
                    }
                    let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(audio, Some(&set));
                    input.setExpectsMediaDataInRealTime(false);
                    w.addInput(&input);
                    let d = AudioStreamBasicDescription { mSampleRate: f64::from(rate), mFormatID: kAudioFormatLinearPCM, mFormatFlags: kAudioFormatFlagIsSignedInteger | kAudioFormatFlagIsPacked, mBytesPerPacket: 4, mFramesPerPacket: 1, mBytesPerFrame: 4, mChannelsPerFrame: 2, mBitsPerChannel: 16, mReserved: 0 };
                    let mut f: *const CMFormatDescription = null();
                    let e = CMAudioFormatDescriptionCreate(None, NonNull::from(&d), 0, null(), 0, null(), None, NonNull::from(&mut f));
                    let f = NonNull::new(f.cast_mut()).filter(|_| e == 0).ok_or("audio")?;
                    Some(Sound { input, format: CFRetained::from_raw(f), rate, data, done: 0 })
                }
            };
            if !w.startWriting() {
                return Err(why(&w));
            }
            w.startSessionAtSourceTime(time(0.0));
            Ok(Self { w, input, adaptor, sound, size: (plan.w as usize, plan.h as usize), fps: plan.fps, n: 0, alpha: mov })
        })
    }
    /// Gibt Ton weiter, soweit er gerade angenommen wird, höchstens bis zur Zeit `to`.
    fn feed(&mut self, to: f64) -> Result<bool, String> {
        let Some(s) = &mut self.sound else { return Ok(true) };
        let total = s.data.len() / 2;
        let end = ((to * f64::from(s.rate)) as usize).min(total);
        // SAFETY: Der Block legt seinen Speicher selbst an und bekommt genau so viele Byte, wie er fasst.
        unsafe {
            while s.done < end && s.input.isReadyForMoreMediaData() {
                let n = (end - s.done).min(8192);
                let part = &s.data[s.done * 2..(s.done + n) * 2];
                let mut b: *mut CMBlockBuffer = null_mut();
                let e = CMBlockBuffer::create_with_memory_block(None, null_mut(), n * 4, None, null(), 0, n * 4, kCMBlockBufferAssureMemoryNowFlag, NonNull::from(&mut b));
                let b = CFRetained::from_raw(NonNull::new(b).filter(|_| e == 0).ok_or("audio")?);
                if CMBlockBuffer::replace_data_bytes(NonNull::from(part).cast(), &b, 0, n * 4) != 0 {
                    return Err("audio".into());
                }
                let mut sample: *mut CMSampleBuffer = null_mut();
                let e = CMAudioSampleBufferCreateReadyWithPacketDescriptions(None, &b, &s.format, n as isize, CMTime::new(s.done as i64, s.rate as i32), null(), NonNull::from(&mut sample));
                let sample = CFRetained::from_raw(NonNull::new(sample).filter(|_| e == 0).ok_or("audio")?);
                if !s.input.appendSampleBuffer(&sample) {
                    return Err(why(&self.w));
                }
                s.done += n;
            }
        }
        Ok(s.done >= end)
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        autoreleasepool(|_| {
            let t = f64::from(self.n) / self.fps;
            // SAFETY: Abfragen am eigenen Objekt
            while !unsafe { self.input.isReadyForMoreMediaData() } {
                self.feed(t + 1.0)?;
                if unsafe { self.w.status() } == AVAssetWriterStatus::Failed {
                    return Err(why(&self.w));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            self.feed(t + 0.5)?;
            // SAFETY: Der Puffer kommt aus dem Vorrat des Schreibers und bleibt gesperrt, solange er gefüllt wird.
            unsafe {
                let pool = self.adaptor.pixelBufferPool().ok_or("pool")?;
                let mut b: *mut CVPixelBuffer = null_mut();
                let e = CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut b));
                let b = CFRetained::from_raw(NonNull::new(b).filter(|_| e == 0).ok_or("buffer")?);
                if CVPixelBufferLockBaseAddress(&b, CVPixelBufferLockFlags(0)) != 0 {
                    return Err("buffer".into());
                }
                let (row, base) = (CVPixelBufferGetBytesPerRow(&b), CVPixelBufferGetBaseAddress(&b).cast::<u8>());
                for (y, src) in rgba.chunks_exact(self.size.0 * 4).enumerate() {
                    let o = std::slice::from_raw_parts_mut(base.add(y * row), self.size.0 * 4);
                    for (o, s) in o.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
                        // Farben liegen hier mit der Deckkraft verrechnet vor.
                        let a = u32::from(s[3]);
                        let m = |v: u8| ((u32::from(v) * a + 127) / 255) as u8;
                        o.copy_from_slice(&[m(s[2]), m(s[1]), m(s[0]), if self.alpha { s[3] } else { 255 }]);
                    }
                }
                CVPixelBufferUnlockBaseAddress(&b, CVPixelBufferLockFlags(0));
                for (k, v) in [(kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_709_2), (kCVImageBufferTransferFunctionKey, kCVImageBufferTransferFunction_ITU_R_709_2)] {
                    b.set_attachment(k, v, CVAttachmentMode::ShouldPropagate);
                }
                if !self.adaptor.appendPixelBuffer_withPresentationTime(&b, time(t)) {
                    return Err(why(&self.w));
                }
            }
            self.n += 1;
            Ok(())
        })
    }
    pub fn finish(mut self) -> Result<(), String> {
        let end = f64::from(self.n) / self.fps;
        // SAFETY: Abschluss in der vorgesehenen Reihenfolge
        #[allow(deprecated)]
        autoreleasepool(|_| unsafe {
            self.input.markAsFinished();
            while !self.feed(end)? {
                if self.w.status() == AVAssetWriterStatus::Failed {
                    return Err(why(&self.w));
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if let Some(s) = &self.sound {
                s.input.markAsFinished();
            }
            self.w.endSessionAtSourceTime(time(end));
            if self.w.finishWriting() { Ok(()) } else { Err(why(&self.w)) }
        })
    }
}
fn why(w: &AVAssetWriter) -> String {
    // SAFETY: Abfrage am gültigen Objekt
    unsafe { w.error() }.map_or("write".into(), |e| e.localizedDescription().to_string())
}
