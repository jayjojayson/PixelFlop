//! Ortszeit.

/// Abstand der Ortszeit zur Weltzeit in Sekunden, so wie er zu diesem Zeitpunkt galt.
#[cfg(unix)]
pub fn offset(sec: i64) -> i64 {
    let at = sec as libc::time_t;
    // SAFETY: Beide Zeiger sind gültig, die Funktion füllt nur `t`.
    unsafe {
        let mut t: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&at, &mut t).is_null() { 0 } else { t.tm_gmtoff as i64 }
    }
}
#[cfg(windows)]
pub fn offset(sec: i64) -> i64 {
    use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime};
    const START: i64 = 11_644_473_600;
    let ticks = ((sec + START).max(0) as u64) * 10_000_000;
    let f = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut a, mut b, mut o) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: Alle Zeiger zeigen auf lebende Werte.
    let ok = unsafe { FileTimeToSystemTime(&f, &mut a).and_then(|()| SystemTimeToTzSpecificLocalTime(None, &a, &mut b)).and_then(|()| SystemTimeToFileTime(&b, &mut o)).is_ok() };
    let there = ((o.dwHighDateTime as u64) << 32 | o.dwLowDateTime as u64) / 10_000_000;
    if ok { there as i64 - START - sec } else { 0 }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stays_within_a_day() {
        for s in [0, 1_700_000_000, 1_720_000_000] {
            let o = super::offset(s);
            assert!(o.abs() <= 14 * 3600 && o % 900 == 0, "{o}");
        }
    }
}
