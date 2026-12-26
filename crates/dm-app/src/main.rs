#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Slipstream entry point (`slipstream.exe`).
//!
//! Supports `rustyfiles`'s add-on contract:
//! - `--theme <system|light|dark|black>`
//! - `--lang <code>`
//! - `--settings`
//! - `--add <url>`
//! - `--watch <gid> <file>`
//! - `RUSTYFILES_LOOK` (fallback: `<exe_dir>/../../look.json`)
//! - `--uninstall` (unregisters browser host, removes optional autostart)
//! - `serve --data <dir> --downloads <dir>` (HyperDownload-compatible headless RPC daemon)
//! - Unknown arguments are silently ignored.

mod engine;
mod headless;
mod state;
mod stream;
mod theme;
mod tray;
mod ui;

use std::path::PathBuf;

use dm_core::look::{ENV_RUSTYFILES_LOOK, LaunchArgs, ThemeMode, ThemeSetting, discover_look_path, load_look_file};
use dm_core::LookConfig;
use gpui::{App, AppContext, Bounds, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowOptions, TitlebarOptions, point, px, size};

use crate::engine::EngineHandle;
use crate::state::AppState;
use crate::theme::window_background_for;
use crate::ui::SlipstreamWindow;

fn app_config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("slipstream")
}

fn app_local_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("slipstream")
}

fn default_downloads_dir() -> PathBuf {
    dirs::download_dir()
        .unwrap_or_else(app_local_data_dir)
        .join(dm_core::SLIPSTREAM_DOWNLOADS_FOLDER)
}

fn resolve_initial_look(args: &LaunchArgs) -> (LookConfig, Option<PathBuf>) {
    let env_look = std::env::var_os(ENV_RUSTYFILES_LOOK).map(PathBuf::from);
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from));
    let look_path = discover_look_path(env_look.as_deref(), exe_dir.as_deref());

    let mut cfg = look_path
        .as_deref()
        .and_then(|p| load_look_file(p).ok())
        .unwrap_or_else(|| {
            let mode = match args.theme.unwrap_or(ThemeSetting::Dark) {
                ThemeSetting::Light => ThemeMode::Light,
                ThemeSetting::Black => ThemeMode::Black,
                ThemeSetting::Dark | ThemeSetting::System => ThemeMode::Dark,
            };
            LookConfig::fallback(mode)
        });

    if let Some(theme_arg) = args.theme {
        cfg.theme_setting = theme_arg;
        if look_path.is_none() {
            cfg.theme = match theme_arg {
                ThemeSetting::Light => ThemeMode::Light,
                ThemeSetting::Black => ThemeMode::Black,
                ThemeSetting::Dark | ThemeSetting::System => ThemeMode::Dark,
            };
            cfg.colors = dm_core::LookColors::for_mode(cfg.theme);
            cfg.accent = cfg.colors.accent.clone();
        }
    }
    if let Some(lang) = args.lang.as_deref().filter(|s| !s.is_empty() && *s != "system") {
        cfg.language = lang.to_string();
    }
    (cfg, look_path)
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = LaunchArgs::parse(std::env::args().skip(1));
    let config_dir = app_config_dir();
    let data_dir = app_local_data_dir();

    // 1. Clean uninstall (mandatory rustyfiles add-on rule).
    if args.uninstall {
        dm_bridge::unregister_native_host(Some(&data_dir));
        dm_win32::unregister_torrent_handlers();
        dm_win32::remove_autostart();
        // Best-effort shutdown of any headless daemon listening in data_dir/rpc.json.
        let _ = headless::try_shutdown_existing(&data_dir);
        return;
    }

    // 2. Native messaging & optional .torrent / magnet: registration helpers.
    if args.register_host {
        if let Ok(exe) = std::env::current_exe() {
            let _ = dm_bridge::register_native_host(&exe, &data_dir, &[]);
        }
        return;
    }
    if args.unregister_host {
        dm_bridge::unregister_native_host(Some(&data_dir));
        dm_win32::unregister_torrent_handlers();
        return;
    }
    if args.register_torrents {
        if let Ok(exe) = std::env::current_exe() {
            let _ = dm_win32::register_torrent_handlers(&exe);
        }
        return;
    }
    if args.unregister_torrents {
        dm_win32::unregister_torrent_handlers();
        return;
    }

    // 3. Browser Native Messaging stdio trampoline mode.
    if args.native_host {
        run_native_host_mode(&data_dir);
        return;
    }

    // 4. Headless `serve` mode compatible with rustyfiles' hyperdownload contract.
    if args.serve {
        let serve_data = args.data_dir.unwrap_or_else(|| data_dir.clone());
        let serve_downloads = args.downloads_dir.unwrap_or_else(default_downloads_dir);
        if let Err(e) = headless::run_headless(serve_data, serve_downloads) {
            log::error!("slipstream serve failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    // 5. Full native GPUI desktop application.
    let (initial_look, look_path) = resolve_initial_look(&args);
    let fallback_dl = args.downloads_dir.clone().unwrap_or_else(default_downloads_dir);
    let mut initial_settings = engine::load_settings_file(&config_dir, &fallback_dl);
    if let Some(cli_dir) = args.downloads_dir.clone() {
        initial_settings.default_download_dir = cli_dir;
    }
    let open_settings = args.open_settings;
    let initial_add_url = args.add_url.clone();
    let initial_torrent = args.torrent_path.clone();
    let initial_watch = args.watch.clone();

    let (snapshot_tx, snapshot_rx) = crossbeam_channel::bounded(4);
    let (bridge_tx, bridge_rx) = crossbeam_channel::bounded(64);
    let (look_tx, look_rx) = crossbeam_channel::bounded(8);
    let (torrent_tx, torrent_rx) = crossbeam_channel::bounded(8);
    let (torrent_search_tx, torrent_search_rx) = crossbeam_channel::bounded(8);
    let (detail_tx, detail_rx) = crossbeam_channel::bounded(8);
    let (magnet_tx, magnet_rx) = crossbeam_channel::bounded(8);
    let stream_info = std::sync::Arc::new(std::sync::Mutex::new(None));

    let _look_watcher = look_path
        .clone()
        .map(|p| dm_win32::LookWatcher::spawn(p, look_tx));

    let engine = EngineHandle::start(
        data_dir.clone(),
        config_dir.clone(),
        initial_settings.clone(),
        stream_info.clone(),
        snapshot_tx,
        bridge_tx,
        torrent_tx,
        torrent_search_tx,
        detail_tx,
        magnet_tx,
    );

    if let Some(torrent_path) = initial_torrent {
        engine.send(crate::engine::EngineCommand::InspectTorrent(torrent_path));
    }

    let _tray = tray::init_tray();
    let effective_mat = initial_settings
        .material_override
        .unwrap_or_else(|| initial_look.effective_material());
    let initial_bg: WindowBackgroundAppearance = window_background_for(effective_mat);
    let has_look_file = look_path.is_some();

    gpui_platform::application()
        .with_assets(rf_ui::IconAssets)
        .run(move |cx: &mut App| {
            rf_ui::init(cx, rf_ui::Interface::Workspace);

            let state = cx.new(|_| {
                let mut st = AppState::new(
                    initial_look.clone(),
                    has_look_file,
                    initial_settings.clone(),
                    config_dir.clone(),
                    stream_info.clone(),
                    snapshot_rx.clone(),
                    bridge_rx.clone(),
                    look_rx.clone(),
                    torrent_rx.clone(),
                    torrent_search_rx.clone(),
                    detail_rx.clone(),
                    magnet_rx.clone(),
                    engine.clone(),
                );
                if open_settings {
                    st.open_options(crate::state::OptionsTab::General);
                }
                if let Some(url) = initial_add_url.clone() {
                    st.open_add_modal(url);
                }
                if let Some((gid, file_idx)) = initial_watch.clone() {
                    st.watch_download(&gid, file_idx.max(1));
                }
                st
            });

            let init_rf_theme = {
                let st = state.read(cx);
                st.palette.to_rf_ui_theme(st.effective_material())
            };
            cx.set_global(init_rf_theme);

            let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(880.0), px(540.0))),
                window_background: initial_bg,
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(TitlebarOptions {
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.0), px(12.0))),
                    title: None,
                }),
                app_owns_titlebar_drag: true,
                ..Default::default()
            };

            let opened = cx.open_window(options, move |window, cx| {
                window.set_window_title("Slipstream");
                let prefill = initial_add_url.clone();
                cx.new(|cx| SlipstreamWindow::new(state.clone(), prefill, window, cx))
            });

            cx.spawn(async move |cx| {
                if let Err(e) = opened.await {
                    log::error!("failed to open main window: {e:#}");
                    let _ = cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}

fn run_native_host_mode(data_dir: &PathBuf) {
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    let Ok(Some(msg)) = dm_bridge::read_native_message(&mut stdin) else {
        return;
    };
    let reply = if let Ok(text) = std::fs::read_to_string(data_dir.join("bridge.json"))
        && let Ok(meta) = serde_json::from_str::<serde_json::Value>(&text)
        && let (Some(port), Some(token)) = (meta["port"].as_u64(), meta["token"].as_str())
    {
        let client = reqwest::blocking::Client::new();
        let res = client
            .post(format!("http://127.0.0.1:{port}/v1/downloads"))
            .header("X-Slipstream-Token", token)
            .json(&msg)
            .send();
        match res {
            Ok(r) if r.status().is_success() => serde_json::json!({ "ok": true }),
            Ok(r) => serde_json::json!({ "ok": false, "status": r.status().as_u16() }),
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        }
    } else {
        serde_json::json!({ "ok": false, "error": "slipstream is not running" })
    };
    let _ = dm_bridge::write_native_message(&mut stdout, &reply);
}
