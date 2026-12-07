//! Local date/time via the Windows API — no date crate needed.

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Local {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

/// Converts unix seconds to local time (Windows time zone rules).
pub fn local(unix_secs: u64) -> Option<Local> {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime {
            year: u16,
            month: u16,
            dow: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            ms: u16,
        }
        unsafe extern "system" {
            fn FileTimeToSystemTime(ft: *const u64, st: *mut SystemTime) -> i32;
            fn SystemTimeToTzSpecificLocalTime(tz: *const u8, utc: *const SystemTime, local: *mut SystemTime) -> i32;
        }
        // FILETIME: 100 ns ticks since 1601-01-01.
        let ft: u64 = (unix_secs + 11_644_473_600) * 10_000_000;
        let mut utc = SystemTime::default();
        let mut l = SystemTime::default();
        // SAFETY: plain out-pointers to stack structs with the documented layout.
        let ok = unsafe {
            FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut l) != 0
        };
        if ok {
            return Some(Local { year: l.year, month: l.month, day: l.day, hour: l.hour, minute: l.minute, second: l.second });
        }
    }
    let _ = unix_secs;
    None
}

/// "30.11.2026 14:05"
pub fn format_local(unix_secs: u64) -> String {
    match local(unix_secs) {
        Some(l) => format!("{:02}.{:02}.{} {:02}:{:02}", l.day, l.month, l.year, l.hour, l.minute),
        None => format!("@{unix_secs}"),
    }
}

/// "2026-11-30_1405" — sortable, file-name safe.
pub fn file_stamp(unix_secs: u64) -> String {
    match local(unix_secs) {
        Some(l) => format!("{}-{:02}-{:02}_{:02}{:02}", l.year, l.month, l.day, l.hour, l.minute),
        None => unix_secs.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let s = format_local(1_796_000_000);
        assert!(s.contains(".2026 "), "{s}");
        assert!(file_stamp(1_796_000_000).starts_with("2026-"));
    }
}
