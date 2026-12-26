//! System tray icon bootstrap (keeps Slipstream accessible while minimized to tray).

use tray_icon::menu::{Menu, MenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

pub fn init_tray() -> Option<TrayIcon> {
    let menu = Menu::new();
    let show = MenuItem::new("Open Slipstream", true, None);
    let quit = MenuItem::new("Quit", true, None);
    let _ = menu.append(&show);
    let _ = menu.append(&quit);

    // 16x16 sea-green/graphite glyph matching rustyfiles Graphite accent (#7CC4B8).
    let mut rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let border = x == 0 || y == 0 || x == 15 || y == 15;
            let arrow = (y >= 4 && y <= 10 && (x == 7 || x == 8))
                || (y == 9 && (x == 5 || x == 6 || x == 9 || x == 10))
                || (y == 10 && (x == 6 || x == 9))
                || (y == 12 && (4..=11).contains(&x));
            if arrow {
                rgba.extend_from_slice(&[0x7C, 0xC4, 0xB8, 0xFF]);
            } else if border {
                rgba.extend_from_slice(&[0x35, 0x37, 0x3B, 0xFF]);
            } else {
                rgba.extend_from_slice(&[0x20, 0x22, 0x26, 0xFF]);
            }
        }
    }
    let icon = Icon::from_rgba(rgba, 16, 16).ok()?;
    TrayIconBuilder::new()
        .with_tooltip("Slipstream")
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .build()
        .ok()
}
