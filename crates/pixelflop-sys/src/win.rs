use crate::{Home, Item, Pen, set_pen};
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow};
use windows::Win32::UI::ColorSystem::GetICMProfileW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::Pointer::{GetPointerPenInfo, GetPointerType, POINTER_PEN_INFO};
use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, MSG, POINTER_INPUT_TYPE, PT_PEN, SetWindowsHookExW, WH_GETMESSAGE, WM_POINTERDOWN, WM_POINTERUP, WM_POINTERUPDATE};
use windows::core::{PCWSTR, PWSTR};

/// Liest Druck und Lage des Stifts mit, bevor das Fenster die Nachricht bekommt. Die Fensterbibliothek kennt nur den Druck.
unsafe extern "system" fn watch(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Bei HC_ACTION zeigt `l` auf eine gültige Nachricht; sie wird nur gelesen.
    unsafe {
        if code == HC_ACTION as i32 && let Some(m) = (l.0 as *const MSG).as_ref() {
            if matches!(m.message, WM_POINTERDOWN | WM_POINTERUPDATE) {
                let id = (m.wParam.0 & 0xffff) as u32;
                let mut kind = POINTER_INPUT_TYPE::default();
                let mut info = POINTER_PEN_INFO::default();
                if GetPointerType(id, &mut kind).is_ok() && kind == PT_PEN && GetPointerPenInfo(id, &mut info).is_ok() {
                    let lean = |v: i32| (v as f32 / 90.0).clamp(-1.0, 1.0);
                    set_pen(Some(Pen { pressure: (info.pressure as f32 / 1024.0).clamp(0.0, 1.0), tilt: [lean(info.tiltX), lean(info.tiltY)], turn: (info.rotation as f32).to_radians() }));
                }
            } else if m.message == WM_POINTERUP {
                set_pen(None);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}
pub fn listen() {
    // SAFETY: Der Haken gilt nur für diesen Faden und bis zum Ende des Programms.
    unsafe {
        let _ = SetWindowsHookExW(WH_GETMESSAGE, Some(watch), None, GetCurrentThreadId());
    }
}
pub fn set_menu(_: &Home, _: &[Item]) {}

pub fn screen_profile() -> Option<Vec<u8>> {
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    // SAFETY: Alle Zeiger zeigen auf lebende lokale Puffer, deren Größe mitgegeben wird; der Gerätekontext wird freigegeben.
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let monitor = MonitorFromWindow(GetActiveWindow(), MONITOR_DEFAULTTOPRIMARY);
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return None;
        }
        let name = PCWSTR(info.szDevice.as_ptr());
        let dc = CreateDCW(name, name, PCWSTR::null(), None);
        if dc.is_invalid() {
            return None;
        }
        let ok = GetICMProfileW(dc, &mut n, Some(PWSTR(path.as_mut_ptr()))).as_bool();
        let _ = DeleteDC(dc);
        if !ok {
            return None;
        }
    }
    let end = path.iter().position(|c| *c == 0)?;
    std::fs::read(String::from_utf16(&path[..end]).ok()?).ok()
}
