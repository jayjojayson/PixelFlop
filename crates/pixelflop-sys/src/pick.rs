//! Farbe irgendwo vom Bildschirm aufnehmen, auch aus anderen Programmen.
//!
//! Der Mac und die Portale unter Linux bringen dafür eine eigene Lupe mit und verlangen keine Freigabe zum Mitschneiden des
//! Bildschirms. Windows kennt so etwas nicht, dort liest ein eigener Faden mit, bis geklickt wird.

use std::sync::Mutex;

/// Womit eine Aufnahme geendet hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picked {
    Color([u8; 3]),
    Cancelled,
    /// Das System bietet es nicht an.
    Missing,
}
/// Quadratischer Ausschnitt um den Zeiger, zeilenweise.
#[derive(Clone, Debug, PartialEq)]
pub struct Around {
    pub side: usize,
    pub px: Vec<[u8; 3]>,
}

struct State {
    on: bool,
    around: Option<Around>,
    done: Option<Picked>,
}
static STATE: Mutex<State> = Mutex::new(State { on: false, around: None, done: None });

/// Beginnt die Aufnahme. Nur vom Hauptfaden aus.
pub fn start() {
    if let Ok(mut s) = STATE.lock() {
        if s.on {
            return;
        }
        (s.on, s.around, s.done) = (true, None, None);
    }
    os::start();
}
pub fn active() -> bool {
    STATE.lock().is_ok_and(|s| s.on)
}
/// Was gerade unter dem Zeiger liegt, falls das System keine eigene Lupe zeigt.
pub fn around() -> Option<Around> {
    STATE.lock().ok().and_then(|s| s.around.clone())
}
/// Ergebnis einer beendeten Aufnahme, genau einmal.
pub fn take() -> Option<Picked> {
    STATE.lock().ok().and_then(|mut s| s.done.take())
}
fn finish(p: Picked) {
    if let Ok(mut s) = STATE.lock() {
        (s.on, s.around, s.done) = (false, None, Some(p));
    }
    crate::wake();
}
#[cfg(any(target_os = "macos", all(unix, not(target_os = "macos"))))]
fn byte(v: f64) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(target_os = "macos")]
mod os {
    use super::{Picked, byte, finish};
    use block2::RcBlock;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSColor, NSColorSampler, NSColorSpace};

    pub fn start() {
        if MainThreadMarker::new().is_none() {
            return finish(Picked::Missing);
        }
        let done = RcBlock::new(|c: *mut NSColor| {
            // SAFETY: Das System übergibt eine gültige Farbe oder null, wenn abgebrochen wurde.
            let c = unsafe { c.as_ref() }.and_then(|c| c.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()));
            finish(c.map_or(Picked::Cancelled, |c| Picked::Color([c.redComponent(), c.greenComponent(), c.blueComponent()].map(byte))));
        });
        // SAFETY: Hauptfaden, und der Block hat die verlangte Form. Das System hält beide, bis die Aufnahme endet.
        unsafe { NSColorSampler::new().showSamplerWithSelectionHandler(&done) };
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os {
    use super::{Picked, byte, finish};
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

    const BUS: &str = "org.freedesktop.portal.Desktop";

    pub fn start() {
        std::thread::spawn(|| finish(ask().unwrap_or(Picked::Missing)));
    }
    fn ask() -> zbus::Result<Picked> {
        let c = Connection::session()?;
        let name = c.unique_name().map(|n| n.trim_start_matches(':').replace('.', "_")).unwrap_or_default();
        // Die Antwort kann schneller sein als der Rückgabewert, deshalb zuerst zuhören.
        let req = Proxy::new(&c, BUS, format!("/org/freedesktop/portal/desktop/request/{name}/pixelflop"), "org.freedesktop.portal.Request")?;
        let mut answers = req.receive_signal("Response")?;
        let portal = Proxy::new(&c, BUS, "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Screenshot")?;
        let _: OwnedObjectPath = portal.call("PickColor", &("", HashMap::from([("handle_token", Value::from("pixelflop"))])))?;
        let Some(m) = answers.next() else { return Ok(Picked::Missing) };
        let (code, v): (u32, HashMap<String, OwnedValue>) = m.body().deserialize()?;
        if code == 1 {
            return Ok(Picked::Cancelled);
        }
        let rgb: Vec<u8> = match v.get("color").map(|v| &**v) {
            Some(Value::Structure(s)) => s.fields().iter().filter_map(|v| if let Value::F64(v) = v { Some(byte(*v)) } else { None }).collect(),
            _ => vec![],
        };
        Ok(<[u8; 3]>::try_from(rgb).map_or(Picked::Missing, Picked::Color))
    }
}

#[cfg(target_os = "windows")]
mod os {
    use super::{Around, Picked, STATE, finish};
    use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
    use std::time::Duration;
    use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, ReleaseDC, SRCCOPY, SelectObject};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, GetCursorPos, HC_ACTION, MSG, PM_REMOVE, PeekMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP};

    const SIDE: i32 = 15;
    /// 0 läuft, 1 geklickt, 2 abgebrochen.
    static END: AtomicU8 = AtomicU8::new(0);

    /// Fängt den Klick ab, damit das Programm darunter nichts davon merkt.
    unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if code == HC_ACTION as i32 {
            match w.0 as u32 {
                WM_LBUTTONDOWN | WM_RBUTTONDOWN => return LRESULT(1),
                WM_LBUTTONUP => {
                    END.store(1, Relaxed);
                    return LRESULT(1);
                }
                WM_RBUTTONUP => {
                    END.store(2, Relaxed);
                    return LRESULT(1);
                }
                _ => {}
            }
        }
        // SAFETY: Unverändert weitergereicht.
        unsafe { CallNextHookEx(None, code, w, l) }
    }
    fn grab() -> Option<Around> {
        let mut p = POINT::default();
        // SAFETY: Alle Kontexte und Bilder werden hier angelegt und wieder freigegeben.
        unsafe {
            GetCursorPos(&mut p).ok()?;
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, SIDE, SIDE);
            let old = SelectObject(dc, bmp.into());
            let ok = BitBlt(dc, 0, 0, SIDE, SIDE, Some(screen), p.x - SIDE / 2, p.y - SIDE / 2, SRCCOPY).is_ok();
            let px = (0..SIDE * SIDE).map(|i| GetPixel(dc, i % SIDE, i / SIDE).0).map(|v| [v as u8, (v >> 8) as u8, (v >> 16) as u8]).collect();
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(dc);
            ReleaseDC(None, screen);
            ok.then_some(Around { side: SIDE as usize, px })
        }
    }
    pub fn start() {
        END.store(0, Relaxed);
        std::thread::spawn(|| {
            // SAFETY: Der Haken lebt nur in diesem Faden, der seine Nachrichten auch abholt.
            unsafe {
                let Some(h) = GetModuleHandleW(None).ok().and_then(|m| SetWindowsHookExW(WH_MOUSE_LL, Some(hook), Some(m.into()), 0).ok()) else {
                    return finish(Picked::Missing);
                };
                let mut last = None;
                while END.load(Relaxed) == 0 {
                    let mut m = MSG::default();
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {}
                    if GetAsyncKeyState(i32::from(VK_ESCAPE.0)) < 0 {
                        END.store(2, Relaxed);
                    }
                    let new = grab();
                    if new.is_some() && new != last {
                        last.clone_from(&new);
                        if let Ok(mut s) = STATE.lock() {
                            s.around = new;
                        }
                        crate::wake();
                    }
                    std::thread::sleep(Duration::from_millis(12));
                }
                let _ = UnhookWindowsHookEx(h);
                let mid = last.or_else(grab).and_then(|a| a.px.get(a.px.len() / 2).copied());
                finish(match (END.load(Relaxed), mid) {
                    (1, Some(c)) => Picked::Color(c),
                    (1, None) => Picked::Missing,
                    _ => Picked::Cancelled,
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_result_is_handed_out_once() {
        assert!(!active() && take().is_none() && around().is_none());
        finish(Picked::Color([1, 2, 3]));
        assert_eq!(take(), Some(Picked::Color([1, 2, 3])));
        assert!(take().is_none() && !active());
    }
}
