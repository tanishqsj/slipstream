//! Native Windows 11 Action Center toast notifications via WinRT XML (`Data_Xml_Dom` + `UI_Notifications`),
//! mirroring `rustyfiles`'s `rf-win::toast_post` (runs in an MTA thread so UI-thread COM never re-enters).

/// Default AppUserModelID used for Slipstream toasts.
pub const DEFAULT_APP_ID: &str = "Slipstream.DownloadManager";

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Posts a Windows toast notification without blocking the GPUI UI thread.
#[cfg(windows)]
pub fn show_toast(app_id: &str, title: &str, body: &str) -> Result<(), String> {
    let app_id = app_id.to_string();
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape_xml(title),
        escape_xml(body)
    );
    std::thread::Builder::new()
        .name("dm-toast".into())
        .spawn(move || {
            use windows::Data::Xml::Dom::XmlDocument;
            use windows::UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager};
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
            use windows::core::HSTRING;

            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            let Ok(notifier) = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id)) else {
                return;
            };
            if notifier.Setting().ok() != Some(NotificationSetting::Enabled) {
                return;
            }
            let Ok(doc) = XmlDocument::new() else { return };
            if doc.LoadXml(&HSTRING::from(xml)).is_err() {
                return;
            }
            if let Ok(note) = ToastNotification::CreateToastNotification(&doc) {
                let _ = notifier.Show(&note);
            }
        })
        .map(|_| ())
        .map_err(|e| format!("failed to spawn toast thread: {e}"))
}

#[cfg(not(windows))]
pub fn show_toast(_app_id: &str, _title: &str, _body: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::escape_xml;

    #[test]
    fn escapes_xml_special_chars() {
        assert_eq!(escape_xml("a&b<c>\"d'"), "a&amp;b&lt;c&gt;&quot;d&apos;");
    }
}
