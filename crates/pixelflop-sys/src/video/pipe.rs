//! Ein installiertes `ffmpeg`, angesprochen über seine Befehlszeile

use super::{Codec, Info, Plan};
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

const MISSING: &str = "ffmpeg is not installed";

fn encoders() -> &'static str {
    static ALL: OnceLock<String> = OnceLock::new();
    ALL.get_or_init(|| Command::new("ffmpeg").args(["-v", "error", "-encoders"]).stdin(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default())
}
fn encoder(c: Codec) -> Option<&'static str> {
    let names: &[&str] = match c {
        Codec::H264 => &["libx264", "libopenh264"],
        Codec::Hevc => &["libx265"],
        Codec::ProRes => &["prores_ks"],
    };
    names.iter().copied().find(|n| encoders().split_whitespace().any(|w| w == *n))
}
pub fn can_write(c: Codec) -> bool {
    encoder(c).is_some()
}

pub struct Reader {
    path: PathBuf,
    run: Option<Child>,
    start: f64,
    n: u32,
    pub info: Info,
}
impl Reader {
    pub fn open(p: &Path) -> Result<Self, String> {
        if !p.is_file() {
            return Err("file not found".into());
        }
        let o = Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height,avg_frame_rate:stream_side_data=rotation:format=duration", "-of", "default=nw=1"])
            .arg(p)
            .stdin(Stdio::null())
            .output()
            .map_err(|_| MISSING)?;
        let text = String::from_utf8_lossy(&o.stdout).into_owned();
        let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).map(str::to_owned);
        let n = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok());
        let (w, h) = (n("width").unwrap_or(0.0) as u32, n("height").unwrap_or(0.0) as u32);
        if w == 0 || h == 0 {
            return Err("no video track".into());
        }
        let fps = get("avg_frame_rate").and_then(|v| v.split_once('/').and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?))).filter(|f| (0.5..1000.0).contains(f)).unwrap_or(25.0);
        let (w, h) = if (n("rotation").unwrap_or(0.0).abs() / 90.0).round() as i32 % 2 == 1 { (h, w) } else { (w, h) };
        let mut r = Self { path: p.into(), run: None, start: 0.0, n: 0, info: Info { w, h, fps, secs: n("duration").unwrap_or(0.0) } };
        r.seek(0.0)?;
        Ok(r)
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.run.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    pub fn seek(&mut self, t: f64) -> Result<(), String> {
        self.stop();
        // Eigene, gleichmäßige Zeiten: Das Bild `n` gehört zu `start + n / fps`.
        let c = Command::new("ffmpeg")
            .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.4}"), "-i"])
            .arg(&self.path)
            .args(["-an", "-sn", "-vf", &format!("fps={},scale={}:{}", self.info.fps, self.info.w, self.info.h), "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| MISSING)?;
        (self.run, self.start, self.n) = (Some(c), t, 0);
        Ok(())
    }
    pub fn next_frame(&mut self) -> Option<(f64, Vec<u8>)> {
        let out = self.run.as_mut()?.stdout.as_mut()?;
        let mut b = vec![0; self.info.w as usize * self.info.h as usize * 4];
        out.read_exact(&mut b).ok()?;
        self.n += 1;
        Some((self.start + f64::from(self.n - 1) / self.info.fps, b))
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        self.stop();
    }
}

pub struct Writer<'a> {
    run: Child,
    tone: Option<PathBuf>,
    _plan: std::marker::PhantomData<&'a [i16]>,
}
impl<'a> Writer<'a> {
    pub fn create(p: &Path, plan: Plan<'a>) -> Result<Self, String> {
        if encoders().is_empty() {
            return Err(MISSING.into());
        }
        let enc = encoder(plan.codec).ok_or("codec")?;
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-nostdin", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{}x{}", plan.w, plan.h), "-r", &plan.fps.to_string(), "-i", "-"]);
        let mut tone = None;
        if let Some((rate, data)) = plan.sound.filter(|s| !s.1.is_empty()) {
            let f = p.with_extension("pixelflop-tone");
            let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(&f, bytes).map_err(|e| e.to_string())?;
            c.args(["-f", "s16le", "-ar", &rate.to_string(), "-ac", "2", "-i"]).arg(&f).args(["-c:a", if plan.codec == Codec::ProRes { "pcm_s16le" } else { "aac" }, "-shortest"]);
            tone = Some(f);
        }
        c.args(["-c:v", enc]);
        match plan.codec {
            Codec::ProRes => c.args(["-profile:v", "4444", "-pix_fmt", "yuva444p10le"]),
            _ => c.args(["-b:v", &plan.rate.to_string(), "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-pix_fmt", "yuv420p", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-movflags", "+faststart"]),
        };
        if plan.codec == Codec::Hevc {
            c.args(["-tag:v", "hvc1"]);
        }
        c.args(["-f", if plan.codec == Codec::ProRes { "mov" } else { "mp4" }]).arg(p);
        let run = c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|_| MISSING)?;
        Ok(Self { run, tone, _plan: std::marker::PhantomData })
    }
    pub fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        self.run.stdin.as_mut().ok_or("pipe")?.write_all(rgba).map_err(|e| e.to_string())
    }
    pub fn finish(mut self) -> Result<(), String> {
        drop(self.run.stdin.take());
        let ok = self.run.wait().is_ok_and(|s| s.success());
        if ok { Ok(()) } else { Err("ffmpeg".into()) }
    }
}
impl Drop for Writer<'_> {
    fn drop(&mut self) {
        // Nach `finish` ist der Vorgang schon beendet, sonst bricht er hier ab.
        let _ = self.run.kill();
        let _ = self.run.wait();
        if let Some(t) = self.tone.take() {
            let _ = std::fs::remove_file(t);
        }
    }
}
