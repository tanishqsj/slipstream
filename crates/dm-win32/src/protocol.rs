//! Opt-in current-user `.torrent` file and `magnet:` protocol registration (`HKCU\Software\Classes`).
//!
//! Strictly opt-in (off by default per `rustyfiles/docs/addons.md`), skips registry writes under
//! `RUSTYFILES_CONFIG_DIR`, and is cleanly reversed by `--unregister` / `--unregister-torrents` / `--uninstall`.

#[cfg(windows)]
const PROG_ID: &str = "Slipstream.Torrent";
#[cfg(windows)]
const TORRENT_EXT_KEY: &str = r"Software\Classes\.torrent";
#[cfg(windows)]
const PROG_ID_KEY: &str = r"Software\Classes\Slipstream.Torrent";
#[cfg(windows)]
const PROG_ID_CMD_KEY: &str = r"Software\Classes\Slipstream.Torrent\shell\open\command";
#[cfg(windows)]
const PROG_ID_OPEN_KEY: &str = r"Software\Classes\Slipstream.Torrent\shell\open";
#[cfg(windows)]
const PROG_ID_SHELL_KEY: &str = r"Software\Classes\Slipstream.Torrent\shell";
#[cfg(windows)]
const MAGNET_KEY: &str = r"Software\Classes\magnet";
#[cfg(windows)]
const MAGNET_CMD_KEY: &str = r"Software\Classes\magnet\shell\open\command";
#[cfg(windows)]
const MAGNET_OPEN_KEY: &str = r"Software\Classes\magnet\shell\open";
#[cfg(windows)]
const MAGNET_SHELL_KEY: &str = r"Software\Classes\magnet\shell";

fn is_isolated_rustyfiles_copy() -> bool {
    std::env::var_os("RUSTYFILES_CONFIG_DIR").is_some_and(|v| !v.is_empty())
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn set_hkcu_string(subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let sub = to_wide(subkey);
    let val_name = name.map(to_wide);
    let data = to_wide(value);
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
        .map_err(|e| format!("RegCreateKeyExW({subkey}) failed: {e}"))?;
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2);
        let name_ptr = val_name
            .as_ref()
            .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));
        let res = RegSetValueExW(key, name_ptr, None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        res.ok()
            .map_err(|e| format!("RegSetValueExW({subkey}) failed: {e}"))
    }
}

#[cfg(windows)]
fn read_hkcu_default_string(subkey: &str) -> Option<String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_VALUE_TYPE, RegCloseKey, RegOpenKeyExW,
        RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    let sub = to_wide(subkey);
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), None, KEY_READ, &mut key) }
        .is_err()
    {
        return None;
    }
    let mut buf = vec![0u16; 512];
    let mut byte_len = (buf.len() * 2) as u32;
    let mut kind = REG_VALUE_TYPE(0);
    let ok = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR::null(),
            None,
            Some(&mut kind),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&mut byte_len),
        )
        .is_ok()
    };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if !ok {
        return None;
    }
    let chars = (byte_len as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    Some(s.trim_end_matches('\0').to_string())
}

#[cfg(windows)]
fn delete_hkcu_key(subkey: &str) {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW};
    use windows::core::PCWSTR;
    let sub = to_wide(subkey);
    unsafe {
        let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()));
    }
}

#[cfg(windows)]
pub fn are_torrent_handlers_registered() -> bool {
    let torrent_ok = read_hkcu_default_string(TORRENT_EXT_KEY).as_deref() == Some(PROG_ID);
    let magnet_ok = read_hkcu_default_string(MAGNET_CMD_KEY)
        .is_some_and(|cmd| cmd.to_ascii_lowercase().contains("slipstream"));
    torrent_ok && magnet_ok
}

#[cfg(not(windows))]
pub fn are_torrent_handlers_registered() -> bool {
    false
}

#[cfg(windows)]
pub fn register_torrent_handlers(exe_path: &std::path::Path) -> Result<(), String> {
    if is_isolated_rustyfiles_copy() {
        log::info!("protocol: skipping .torrent/magnet registry writes under RUSTYFILES_CONFIG_DIR");
        return Ok(());
    }
    let exe = exe_path.display().to_string();
    let torrent_cmd = format!("\"{exe}\" \"%1\"");
    let magnet_cmd = format!("\"{exe}\" --add \"%1\"");

    set_hkcu_string(PROG_ID_KEY, None, "Slipstream Torrent File")?;
    set_hkcu_string(PROG_ID_CMD_KEY, None, &torrent_cmd)?;
    set_hkcu_string(TORRENT_EXT_KEY, None, PROG_ID)?;

    set_hkcu_string(MAGNET_KEY, None, "URL:Magnet Protocol")?;
    set_hkcu_string(MAGNET_KEY, Some("URL Protocol"), "")?;
    set_hkcu_string(MAGNET_CMD_KEY, None, &magnet_cmd)?;
    Ok(())
}

#[cfg(not(windows))]
pub fn register_torrent_handlers(_exe_path: &std::path::Path) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn unregister_torrent_handlers() {
    if is_isolated_rustyfiles_copy() {
        return;
    }
    if read_hkcu_default_string(TORRENT_EXT_KEY).as_deref() == Some(PROG_ID) {
        delete_hkcu_key(TORRENT_EXT_KEY);
    }
    delete_hkcu_key(PROG_ID_CMD_KEY);
    delete_hkcu_key(PROG_ID_OPEN_KEY);
    delete_hkcu_key(PROG_ID_SHELL_KEY);
    delete_hkcu_key(PROG_ID_KEY);

    if read_hkcu_default_string(MAGNET_CMD_KEY)
        .is_some_and(|cmd| cmd.to_ascii_lowercase().contains("slipstream"))
    {
        delete_hkcu_key(MAGNET_CMD_KEY);
        delete_hkcu_key(MAGNET_OPEN_KEY);
        delete_hkcu_key(MAGNET_SHELL_KEY);
        delete_hkcu_key(MAGNET_KEY);
    }
}

#[cfg(not(windows))]
pub fn unregister_torrent_handlers() {}
