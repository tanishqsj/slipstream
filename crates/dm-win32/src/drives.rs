//! Drive enumeration and free-space queries using `GetDiskFreeSpaceExW`.

use std::path::Path;

use dm_core::DriveInfo;

/// Queries total and free bytes available to the current user at `path`.
#[cfg(windows)]
pub fn free_space_bytes(path: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free_avail = 0u64;
    let mut total = 0u64;
    let mut total_free = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(wide.as_ptr()),
            Some(&mut free_avail),
            Some(&mut total),
            Some(&mut total_free),
        )
    };
    ok.ok().map(|_| (free_avail, total))
}

#[cfg(not(windows))]
pub fn free_space_bytes(_path: &Path) -> Option<(u64, u64)> {
    None
}

/// Lists all mounted logical drive roots (`C:\`, `D:\`, ...) with capacity/free space.
#[cfg(windows)]
pub fn list_drives() -> Vec<DriveInfo> {
    use windows::Win32::Storage::FileSystem::GetLogicalDrives;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        if let Some((free_bytes, total_bytes)) = free_space_bytes(Path::new(&root)) {
            out.push(DriveInfo {
                root: format!("{letter}:"),
                total_bytes,
                free_bytes,
            });
        }
    }
    out
}

#[cfg(not(windows))]
pub fn list_drives() -> Vec<DriveInfo> {
    Vec::new()
}
