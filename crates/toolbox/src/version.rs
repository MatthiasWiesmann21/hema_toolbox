//! Reading the version of an exe from its version resource, plus
//! version comparison for update decisions. No PowerShell, no shell —
//! the raw Windows API, so it costs microseconds, not seconds.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

/// Reads the numeric file version (`VS_FIXEDFILEINFO`) of an exe as
/// `major.minor.build.patch`. `None` when there is no version resource.
#[cfg(windows)]
pub fn file_version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};

    #[repr(C)]
    #[allow(non_snake_case)]
    struct VsFixedFileInfo {
        dwSignature: u32,
        dwStrucVersion: u32,
        dwFileVersionMS: u32,
        dwFileVersionLS: u32,
        dwProductVersionMS: u32,
        dwProductVersionLS: u32,
        dwFileFlagsMask: u32,
        dwFileFlags: u32,
        dwFileOS: u32,
        dwFileType: u32,
        dwFileSubtype: u32,
        dwFileDateMS: u32,
        dwFileDateLS: u32,
    }

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut handle = 0;
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), &mut handle);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), handle, size, buf.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut block: *mut core::ffi::c_void = core::ptr::null_mut();
        let mut len = 0u32;
        let root: Vec<u16> = "\\\0".encode_utf16().collect();
        if VerQueryValueW(buf.as_ptr().cast(), root.as_ptr(), &mut block, &mut len) == 0 || block.is_null() {
            return None;
        }
        let info = &*(block as *const VsFixedFileInfo);
        if info.dwSignature != 0xFEEF04BD {
            return None;
        }
        let (maj, min) = (info.dwFileVersionMS >> 16, info.dwFileVersionMS & 0xffff);
        let (build, patch) = (info.dwFileVersionLS >> 16, info.dwFileVersionLS & 0xffff);
        Some(format!("{maj}.{min}.{build}.{patch}"))
    }
}

#[cfg(not(windows))]
pub fn file_version(_path: &Path) -> Option<String> {
    None
}

/// Trailing zero groups are dropped for comparison and display:
/// `0.1.0.0` and `0.1.0` are the same version.
pub fn parts(version: &str) -> Vec<u64> {
    let mut v: Vec<u64> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
    while v.len() > 2 && v.last() == Some(&0) {
        v.pop();
    }
    v
}

/// `< 0` when a is older, `0` same, `> 0` when a is newer.
pub fn compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (pa, pb) = (parts(a), parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        match x.cmp(&y) {
            Ordering::Equal => {}
            other => return other,
        }
    }
    Ordering::Equal
}

/// Display form without trailing `.0` groups.
pub fn short(version: &str) -> String {
    parts(version).iter().map(u64::to_string).collect::<Vec<_>>().join(".")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        use std::cmp::Ordering::*;
        assert_eq!(compare("0.1.0", "0.1.0"), Equal);
        assert_eq!(compare("0.1.0.0", "0.1.0"), Equal);
        assert_eq!(compare("0.2.0", "0.1.9"), Greater);
        assert_eq!(compare("0.1.9", "0.2.0"), Less);
        assert_eq!(compare("1.0.0", "0.9.9"), Greater);
        assert_eq!(compare("0.1.1", "0.1.0"), Greater);
    }

    #[test]
    fn short_drops_zero_tail() {
        assert_eq!(short("0.1.0.0"), "0.1");
        assert_eq!(short("0.1.0.5"), "0.1.0.5");
        assert_eq!(short("1.2.3"), "1.2.3");
    }

    #[test]
    #[cfg(windows)]
    fn reads_real_exe_version() {
        // cmd.exe always carries a version resource.
        let v = file_version(std::path::Path::new(r"C:\Windows\System32\cmd.exe"));
        assert!(v.is_some(), "cmd.exe has a version");
        let v = v.unwrap();
        assert!(v.split('.').count() >= 3, "unexpected format: {v}");
    }

    #[test]
    fn missing_file_has_no_version() {
        assert!(file_version(std::path::Path::new(r"C:\definitely\missing.exe")).is_none());
    }
}
