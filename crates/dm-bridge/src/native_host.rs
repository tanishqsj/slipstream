//! Chrome / Edge / Brave / Chromium Native Messaging host protocol (4-byte LE framing)
//! and current-user registry registration/unregistration.
//!
//! Respects `rustyfiles`'s safety rule: skips touching browser registry keys when
//! `RUSTYFILES_CONFIG_DIR` is set (isolated test copy), and `--uninstall` cleans everything up.

use std::io::{self, Read, Write};
use std::path::Path;

use serde_json::{Value, json};

pub const HOST_NAME: &str = "com.tanishqsj.slipstream";

#[cfg(windows)]
const HOST_KEYS: &[&str] = &[
    r"Software\Google\Chrome\NativeMessagingHosts",
    r"Software\Microsoft\Edge\NativeMessagingHosts",
    r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
    r"Software\Chromium\NativeMessagingHosts",
];

/// Reads a single length-prefixed JSON message from Chrome/Edge native messaging stdin.
pub fn read_native_message<R: Read>(reader: &mut R) -> io::Result<Option<Value>> {
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > 16 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "native messaging payload exceeds 16 MiB limit",
        ));
    }
    let mut payload = vec![0u8; len];
    reader.read_exact(&mut payload)?;
    let val = serde_json::from_slice(&payload).map_err(io::Error::other)?;
    Ok(Some(val))
}

/// Writes a single length-prefixed JSON message to Chrome/Edge native messaging stdout.
pub fn write_native_message<W: Write>(writer: &mut W, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    let len = u32::try_from(bytes.len()).map_err(io::Error::other)?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

/// Writes `native-host.json` in `data_dir` and registers it in HKCU browser host keys.
pub fn register_native_host(exe_path: &Path, data_dir: &Path, allowed_origins: &[String]) -> Result<(), String> {
    if is_isolated_rustyfiles_copy() {
        log::info!("native_host: skipping browser registry writes under RUSTYFILES_CONFIG_DIR");
        return Ok(());
    }
    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let manifest_path = data_dir.join("native-host.json");
    let manifest = json!({
        "name": HOST_NAME,
        "description": "Slipstream download manager native messaging host",
        "path": exe_path,
        "type": "stdio",
        "allowed_origins": allowed_origins,
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(&manifest_path, bytes).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    for parent in HOST_KEYS {
        let key_path = format!(r"{parent}\{HOST_NAME}");
        set_hkcu_default_string(&key_path, &manifest_path.to_string_lossy())?;
    }
    Ok(())
}

/// Removes Slipstream's HKCU browser native messaging host keys (called by `--unregister` / `--uninstall`).
pub fn unregister_native_host(data_dir: Option<&Path>) {
    if is_isolated_rustyfiles_copy() {
        return;
    }
    #[cfg(windows)]
    for parent in HOST_KEYS {
        let key_path = format!(r"{parent}\{HOST_NAME}");
        delete_hkcu_key(&key_path);
    }
    if let Some(dir) = data_dir {
        let _ = std::fs::remove_file(dir.join("native-host.json"));
    }
}

fn is_isolated_rustyfiles_copy() -> bool {
    std::env::var_os("RUSTYFILES_CONFIG_DIR").is_some_and(|v| !v.is_empty())
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn set_hkcu_default_string(subkey: &str, value: &str) -> Result<(), String> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows::core::PCWSTR;

    let sub = to_wide(subkey);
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
        let res = RegSetValueExW(key, PCWSTR::null(), None, REG_SZ, Some(bytes));
        let _ = RegCloseKey(key);
        res.ok().map_err(|e| format!("RegSetValueExW({subkey}) failed: {e}"))
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_length_prefixed_native_message() {
        let msg = json!({ "url": "https://example.com/file.zip", "max_connections": 16 });
        let mut buf = Vec::new();
        write_native_message(&mut buf, &msg).unwrap();
        let mut cursor = io::Cursor::new(buf);
        let decoded = read_native_message(&mut cursor).unwrap().unwrap();
        assert_eq!(decoded, msg);
        assert!(read_native_message(&mut cursor).unwrap().is_none());
    }
}
