//! Optional current-user Windows autostart (`HKCU\...\Run`) helper.
//!
//! Off by default per `rustyfiles/docs/addons.md` rule #4, and always removed by `--uninstall`.

#[cfg(windows)]
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const VALUE_NAME: &str = "Slipstream";

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW};
    use windows::core::PCWSTR;
    let sub = to_wide(RUN_KEY);
    let val = to_wide(VALUE_NAME);
    let mut key = HKEY::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut key) };
    if status.is_err() {
        return false;
    }
    let present = unsafe { RegQueryValueExW(key, PCWSTR(val.as_ptr()), None, None, None, None).is_ok() };
    unsafe {
        let _ = RegCloseKey(key);
    }
    present
}

#[cfg(not(windows))]
pub fn is_autostart_enabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_autostart(enabled: bool, exe_path: &std::path::Path) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegDeleteValueW, RegSetValueExW,
    };
    use windows::core::PCWSTR;
    if !enabled {
        remove_autostart();
        return Ok(());
    }
    let sub = to_wide(RUN_KEY);
    let val = to_wide(VALUE_NAME);
    let cmd = format!("\"{}\"", exe_path.display());
    let data = to_wide(&cmd);
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(sub.as_ptr()),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .ok()
        .map_err(|e| format!("RegCreateKeyExW failed: {e}"))?;
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
        let res = RegSetValueExW(key, PCWSTR(val.as_ptr()), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        res.ok().map_err(|e| format!("RegSetValueExW failed: {e}"))
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool, _exe_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn remove_autostart() {
    use windows::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, RegCloseKey, RegDeleteValueW, RegOpenKeyExW};
    use windows::core::PCWSTR;
    let sub = to_wide(RUN_KEY);
    let val = to_wide(VALUE_NAME);
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_SET_VALUE, &mut key) }.is_ok() {
        unsafe {
            let _ = RegDeleteValueW(key, PCWSTR(val.as_ptr()));
            let _ = RegCloseKey(key);
        }
    }
}

#[cfg(not(windows))]
pub fn remove_autostart() {}
