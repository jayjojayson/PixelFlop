use crate::{Home, Item};
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow};
use windows::Win32::UI::ColorSystem::GetICMProfileW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::core::{PCWSTR, PWSTR};

pub fn listen() {}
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
