//! Main GPUI window built on **`rustyfiles`'s own `rf-ui` crate** (`TitleBar`, Lucide `Icon`s,
//! `Input`/`InputState` fields, Fluent tooltips) with an **IDM-style Menu Bar, Action Toolbar,
//! and 5-tab Options Dialog**, plus molten multi-segment bars, global speed skyline, and 64-bucket heatmap.

pub mod inspector_tabs;
pub mod menus;
pub mod modals;
pub mod motion_ui;
pub mod torrent_search;
pub mod torrent_tree;
pub mod widgets;

use std::time::{Duration, Instant};

use dm_bridge::BridgeCommand;
use dm_core::{
    AppSettings, DownloadStatus, EngineHealth, FileCategory, MotionPreset, PieceOrder, QueueFilter,
    Spring, format_bytes, format_speed, short_source_label,
};
use dm_win32::{ActiveMaterial, BackdropController, TaskbarState, set_taskbar_progress};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt, AnyElement, AppContext, Context, Entity, FocusHandle, Focusable,
    FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, Window, div, px, rgb, uniform_list,
};
use rf_ui::input::{InputEvent, InputState};
use rf_ui::title_bar::{Labels as TitleLabels, Surface as TitleSurface, TitleBar};
use rf_ui::{Icon, IconName};

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState, InspectorTab, MagnetEvent, MenuId, OptionsTab};
use crate::theme::ThemePalette;
use crate::ui::inspector_tabs::{
    render_files_tab, render_inspector_tab_strip, render_peers_tab, render_trackers_tab,
};
use crate::ui::menus::{
    menu_button_rect, render_menu_bar, render_menu_dropdown, render_row_context_menu,
};
use crate::ui::modals::{TorrentSearchSnapshot, render_modal};
use crate::ui::motion_ui::MotionUi;
use crate::ui::widgets::{
    badge, button, chunk_heatmap, glass_lens_probe, h_flex, key_chip, metric_col,
    molten_segment_bar, piece_map_bar, progress_bar, row_icon_btn, searching_bar, selection_pill,
    skyline_chart, speed_sparkline, switch_row, toolbar_btn, v_flex,
};

const SLOT_SIDEBAR_LENS: u8 = 0;
const SLOT_ROW_LENS: u8 = 1;

fn key_u64(label: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    label.hash(&mut h);
    h.finish()
}

fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

pub fn clipboard_text(cx: &gpui::App) -> String {
    cx.read_from_clipboard()
        .and_then(|c| c.text())
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

pub fn clipboard_url(cx: &gpui::App) -> String {
    let t = clipboard_text(cx);
    if dm_core::is_supported_url(&t) {
        t
    } else {
        String::new()
    }
}

/// Shared bundle of real `rf_ui::input::InputState` handles kept alive on `SlipstreamWindow`.
#[derive(Clone)]
pub struct InputBundle {
    pub pal: Entity<InputState>,
    pub add_url: Entity<InputState>,
    pub add_name: Entity<InputState>,
    pub add_sha: Entity<InputState>,
    pub swap_url: Entity<InputState>,
    pub opt_dir: Entity<InputState>,
    pub opt_ua: Entity<InputState>,
    pub opt_proxy: Entity<InputState>,
    pub tor_query: Entity<InputState>,
    pub opt_torznab_url: Entity<InputState>,
    pub opt_torznab_key: Entity<InputState>,
    pub opt_bt_port: Entity<InputState>,
    pub opt_bt_trackers: Entity<InputState>,
    pub insp_tracker: Entity<InputState>,
}

impl InputBundle {
    pub fn focus_palette(&self, window: &mut Window, cx: &mut gpui::App) {
        self.pal.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn focus_add_url(&self, window: &mut Window, cx: &mut gpui::App) {
        self.add_url.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn focus_swap(&self, window: &mut Window, cx: &mut gpui::App) {
        self.swap_url.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn focus_tor_query(&self, window: &mut Window, cx: &mut gpui::App) {
        self.tor_query.read(cx).focus_handle(cx).focus(window, cx);
    }

    pub fn sync_from_settings(&self, cfg: &AppSettings, window: &mut Window, cx: &mut gpui::App) {
        let dir = cfg.default_download_dir.display().to_string();
        let ua = cfg.user_agent.clone();
        let proxy = cfg.proxy_url.clone();
        let tz_url = cfg.torznab_url.clone();
        let tz_key = cfg.torznab_api_key.clone();
        let bt_port = cfg.bt_listen_port.clone();
        let bt_trk = cfg.bt_extra_trackers.clone();
        self.opt_dir.update(cx, |inp, cx| inp.set_value(dir, window, cx));
        self.opt_ua.update(cx, |inp, cx| inp.set_value(ua, window, cx));
        self.opt_proxy.update(cx, |inp, cx| inp.set_value(proxy, window, cx));
        self.opt_torznab_url.update(cx, |inp, cx| inp.set_value(tz_url, window, cx));
        self.opt_torznab_key.update(cx, |inp, cx| inp.set_value(tz_key, window, cx));
        self.opt_bt_port.update(cx, |inp, cx| inp.set_value(bt_port, window, cx));
        self.opt_bt_trackers.update(cx, |inp, cx| inp.set_value(bt_trk, window, cx));
    }
}

pub struct SlipstreamWindow {
    state: Entity<AppState>,
    inputs: InputBundle,
    hwnd: isize,
    backdrop: BackdropController,
    active_material: ActiveMaterial,
    applied_look_key: String,
    inspector_spring: Spring,
    motion_ui: MotionUi,
    last_modal_kind: u8,
    last_queue_key: usize,
    menu_pill_x_spring: Spring,
    menu_pill_w_spring: Spring,
    menu_drop_x_spring: Spring,
    last_open_menu: Option<MenuId>,
    menu_switched: bool,
    resizing_inspector: bool,
    drag_start_x: f32,
    drag_start_w: f32,
    last_frame: Instant,
    fps_ema: f32,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
    _pump: Task<()>,
}

impl SlipstreamWindow {
    pub fn new(
        state: Entity<AppState>,
        initial_add_url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let hwnd = hwnd_of(window);

        let inputs = InputBundle {
            pal: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Paste https://, magnet:?, or .torrent path — or type to search…")
            }),
            add_url: cx.new(|cx| {
                InputState::new(window, cx).placeholder("https://example.com/file.zip, magnet:?…, or C:\\path\\file.torrent")
            }),
            add_name: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Leave empty to auto-detect from URL")
            }),
            add_sha: cx.new(|cx| {
                InputState::new(window, cx).placeholder("64-character SHA-256 hex digest")
            }),
            swap_url: cx.new(|cx| {
                InputState::new(window, cx).placeholder("https://fresh-signed-cdn-url…")
            }),
            opt_dir: cx.new(|cx| InputState::new(window, cx).placeholder("C:\\Downloads")),
            opt_ua: cx.new(|cx| InputState::new(window, cx).placeholder("Default aria2c User-Agent")),
            opt_proxy: cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1:7890 or socks5://…")),
            tor_query: cx.new(|cx| InputState::new(window, cx).placeholder("Search audio, video, ebooks, software, games…")),
            opt_torznab_url: cx.new(|cx| InputState::new(window, cx).placeholder("http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab")),
            opt_torznab_key: cx.new(|cx| InputState::new(window, cx).placeholder("Torznab API key (optional)")),
            opt_bt_port: cx.new(|cx| InputState::new(window, cx).placeholder("6881-6999")),
            opt_bt_trackers: cx.new(|cx| InputState::new(window, cx).placeholder("udp://tracker.example:6969/announce,…")),
            insp_tracker: cx.new(|cx| InputState::new(window, cx).placeholder("udp://tracker.example:6969/announce")),
        };

        if let Some(url) = initial_add_url.filter(|u| !u.is_empty()) {
            inputs.add_url.update(cx, |inp, cx| inp.set_value(url, window, cx));
        }

        let mut subs = Vec::new();
        // Live search filtering from `Ctrl+K` palette + Enter-to-download.
        subs.push(cx.subscribe_in(&inputs.pal, window, |this, entity, ev: &InputEvent, window, cx| {
            let val = entity.read(cx).value().to_string();
            match ev {
                InputEvent::Change => {
                    this.state.update(cx, |st, cx| {
                        st.search_query = val;
                        cx.notify();
                    });
                }
                InputEvent::PressEnter { .. } => {
                    let trimmed = val.trim().trim_matches('"').to_string();
                    let mut submitted = false;
                    this.state.update(cx, |st, cx| {
                        if dm_core::is_torrent_file_path(&trimmed) {
                            submitted = st.submit_add_url(trimmed, String::new(), String::new(), false, false);
                            st.search_query.clear();
                        } else if dm_core::is_supported_url(&trimmed) {
                            submitted = st.submit_add_url(
                                trimmed,
                                String::new(),
                                String::new(),
                                st.settings.default_shrink_in_place,
                                st.settings.default_verify_sha256,
                            );
                            if submitted {
                                st.search_query.clear();
                            }
                        } else if !trimmed.is_empty() {
                            st.modal = ActiveModal::CommandPalette {
                                error: Some("Paste a full http://, https://, magnet:? URL, or .torrent path.".into()),
                            };
                        }
                        cx.notify();
                    });
                    if submitted {
                        entity.update(cx, |inp, cx| inp.set_value("", window, cx));
                    }
                }
                _ => {}
            }
        }));

        // Enter inside Add Download URL submits cleanly.
        subs.push(cx.subscribe_in(&inputs.add_url, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let url = this.inputs.add_url.read(cx).value().to_string();
                let name = this.inputs.add_name.read(cx).value().to_string();
                let sha = this.inputs.add_sha.read(cx).value().to_string();
                let mut ok = false;
                this.state.update(cx, |st, cx| {
                    let (sip, vsha) = match st.modal {
                        ActiveModal::AddUrl { shrink_in_place, verify_sha256, .. } => (shrink_in_place, verify_sha256),
                        _ => (false, false),
                    };
                    ok = st.submit_add_url(url, name, sha, sip, vsha);
                    cx.notify();
                });
                if ok {
                    this.inputs.add_url.update(cx, |inp, cx| inp.set_value("", window, cx));
                    this.inputs.add_name.update(cx, |inp, cx| inp.set_value("", window, cx));
                    this.inputs.add_sha.update(cx, |inp, cx| inp.set_value("", window, cx));
                }
            }
        }));

        // Enter inside Torrent Search triggers search immediately.
        subs.push(cx.subscribe_in(&inputs.tor_query, window, |this, entity, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let q = entity.read(cx).value().to_string();
                this.state.update(cx, |st, cx| {
                    st.trigger_torrent_search(q);
                    cx.notify();
                });
            }
        }));

        // Enter inside Hot-Swap URL submits cleanly.
        subs.push(cx.subscribe_in(&inputs.swap_url, window, |this, entity, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let fresh = entity.read(cx).value().to_string();
                let mut ok = false;
                this.state.update(cx, |st, cx| {
                    if let ActiveModal::HotSwap { id, .. } = st.modal.clone() {
                        ok = st.submit_hot_swap(id, fresh);
                    }
                    cx.notify();
                });
                if ok {
                    entity.update(cx, |inp, cx| inp.set_value("", window, cx));
                }
            }
        }));

        let mut backdrop = BackdropController::new();
        let (eff_look, eff_mat, shutdown_engine) = {
            let st = state.read(cx);
            (st.effective_look(), st.effective_material(), st.engine.clone())
        };
        let active_material = backdrop.apply(hwnd, eff_mat, eff_look.theme.is_dark(), eff_look.glass);
        let applied_look_key = look_key(&eff_look, eff_mat);

        cx.on_app_quit(move |_, _| {
            shutdown_engine.send(EngineCommand::Shutdown);
            std::future::ready(())
        })
        .detach();

        let st_for_pump = state.clone();
        let pump = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                if this.upgrade().is_none() {
                    break;
                }
                let mut changed = false;
                let mut look_updated = false;
                let mut taskbar_state = TaskbarState::None;

                st_for_pump.update(cx, |st, _| {
                    while let Ok(snap) = st.snapshot_rx.try_recv() {
                        taskbar_state = match snap.aggregate_progress() {
                            Some(p) => TaskbarState::Normal(p),
                            None => TaskbarState::None,
                        };
                        st.snapshot = snap;
                        changed = true;
                    }
                    while let Ok(cmd) = st.bridge_rx.try_recv() {
                        match cmd {
                            BridgeCommand::Add(req) => st.engine.send(EngineCommand::AddDownload(req)),
                            BridgeCommand::HotSwap(req) => {
                                if let Some(item) = st.snapshot.items.iter().find(|i| i.id == req.id).cloned() {
                                    st.engine.send(EngineCommand::HotSwap { item, req });
                                }
                            }
                        }
                        changed = true;
                    }
                    while let Ok(next_look) = st.look_rx.try_recv() {
                        st.apply_look(next_look);
                        look_updated = true;
                        changed = true;
                    }
                    while let Ok(preview) = st.torrent_rx.try_recv() {
                        if let Some(err) = preview.error {
                            st.modal = ActiveModal::AddUrl {
                                shrink_in_place: st.settings.default_shrink_in_place,
                                verify_sha256: st.settings.default_verify_sha256,
                                error: Some(err),
                            };
                        } else {
                            let ih_lower = preview.info_hash.to_ascii_lowercase();
                            let duplicate = st.snapshot.items.iter().any(|it| {
                                (!ih_lower.is_empty()
                                    && it.url.to_ascii_lowercase().contains(&ih_lower))
                                    || (it.is_torrent && it.name.eq_ignore_ascii_case(&preview.name))
                            });
                            st.open_menu = None;
                            st.modal = ActiveModal::TorrentPicker {
                                name: preview.name,
                                info_hash: preview.info_hash,
                                magnet_uri: preview.magnet_uri,
                                duplicate,
                                base64: preview.base64,
                                tree: preview.tree,
                                piece_order: st.settings.default_piece_order,
                                error: None,
                            };
                        }
                        changed = true;
                    }
                    while let Ok(outcome) = st.torrent_search_rx.try_recv() {
                        st.apply_search_outcome(outcome);
                        changed = true;
                    }
                    while let Ok(detail) = st.detail_rx.try_recv() {
                        st.detail = Some(detail);
                        changed = true;
                    }
                    while let Ok(ev) = st.magnet_rx.try_recv() {
                        match ev {
                            MagnetEvent::Started { gid } => {
                                if let ActiveModal::FetchingMagnet { gid: slot, .. } = &mut st.modal {
                                    *slot = Some(gid);
                                }
                            }
                            MagnetEvent::Failed { reason } => {
                                st.modal = ActiveModal::AddUrl {
                                    shrink_in_place: st.settings.default_shrink_in_place,
                                    verify_sha256: st.settings.default_verify_sha256,
                                    error: Some(reason),
                                };
                            }
                        }
                        changed = true;
                    }
                    if st.status_toast.as_ref().is_some_and(|(_, until)| Instant::now() >= *until) {
                        st.status_toast = None;
                        changed = true;
                    }
                });

                if changed
                    && this
                        .update(cx, |win, cx| {
                            if look_updated {
                                let (eff, mat, rf_theme) = {
                                    let st = win.state.read(cx);
                                    let mat = st.effective_material();
                                    (st.effective_look(), mat, st.palette.to_rf_ui_theme(mat))
                                };
                                cx.set_global(rf_theme);
                                win.active_material = win.backdrop.apply(win.hwnd, mat, eff.theme.is_dark(), eff.glass);
                                win.applied_look_key = look_key(&eff, mat);
                            }
                            set_taskbar_progress(win.hwnd, taskbar_state);
                            cx.notify();
                        })
                        .is_err()
                {
                    break;
                }
            }
        });

        let init_motion = state.read(cx).settings.motion_preset;
        let init_insp_pref = state.read(cx).settings.inspector_width_px.clamp(260, 440) as f32;
        let init_insp_w = if state.read(cx).inspector_open { init_insp_pref } else { 0.0 };
        Self {
            state,
            inputs,
            hwnd,
            backdrop,
            active_material,
            applied_look_key,
            inspector_spring: Spring::at(init_insp_w, init_motion),
            motion_ui: MotionUi::new(init_motion),
            last_modal_kind: 0,
            last_queue_key: 0,
            menu_pill_x_spring: Spring::at(6.0, init_motion),
            menu_pill_w_spring: Spring::at(54.0, init_motion),
            menu_drop_x_spring: Spring::at(6.0, init_motion),
            last_open_menu: None,
            menu_switched: false,
            resizing_inspector: false,
            drag_start_x: 0.0,
            drag_start_w: init_insp_pref,
            last_frame: Instant::now(),
            fps_ema: 60.0,
            focus,
            _subs: subs,
            _pump: pump,
        }
    }

    fn handle_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        let alt = ev.keystroke.modifiers.alt;

        if key == "escape" {
            self.state.update(cx, |st, cx| {
                st.open_menu = None;
                st.row_menu = None;
                st.modal = ActiveModal::None;
                cx.notify();
            });
            self.focus.focus(window, cx);
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("k") {
            let clip = clipboard_url(cx);
            if !clip.is_empty() {
                self.inputs.pal.update(cx, |inp, cx| inp.set_value(clip, window, cx));
            }
            self.state.update(cx, |st, cx| {
                st.open_command_palette();
                cx.notify();
            });
            self.inputs.focus_palette(window, cx);
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("n") {
            let clip = clipboard_url(cx);
            if !clip.is_empty() {
                self.inputs.add_url.update(cx, |inp, cx| inp.set_value(clip, window, cx));
            }
            self.state.update(cx, |st, cx| {
                st.open_add_modal(String::new());
                cx.notify();
            });
            self.inputs.focus_add_url(window, cx);
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("o") {
            let inp = self.inputs.clone();
            self.state.update(cx, |st, cx| {
                inp.sync_from_settings(&st.settings, window, cx);
                st.open_options(OptionsTab::General);
                cx.notify();
            });
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("f") {
            self.state.update(cx, |st, cx| {
                st.open_torrent_search();
                cx.notify();
            });
            self.inputs.focus_tor_query(window, cx);
            cx.stop_propagation();
            return;
        }

        // Do not hijack Space/Delete while typing inside a modal input.
        if !matches!(self.state.read(cx).modal, ActiveModal::None) {
            return;
        }

        if key == "space" && !ctrl && !alt {
            self.state.update(cx, |st, cx| {
                st.inspector_open = !st.inspector_open;
                st.sync_inspect_gid();
                cx.notify();
            });
            cx.stop_propagation();
            return;
        }

        if key == "delete" && !ctrl && !alt {
            self.state.update(cx, |st, cx| {
                if let Some(id) = st.selected_id.clone() {
                    let gid = st.snapshot.items.iter().find(|i| i.id == id).and_then(|i| i.gid.clone());
                    st.engine.send(EngineCommand::Remove { id, gid });
                    st.selected_id = None;
                    cx.notify();
                }
            });
            cx.stop_propagation();
        }
    }
}

fn look_key(look: &dm_core::LookConfig, mat: dm_core::WindowMaterial) -> String {
    format!("{:?}:{:?}:{}:{}:{}", look.theme, mat, look.accent, look.font, look.text_percent)
}

impl Render for SlipstreamWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hwnd = hwnd_of(window);
        if hwnd != 0 {
            self.hwnd = hwnd;
            if self.state.read(cx).window_hwnd != hwnd {
                self.state.update(cx, |st, _| st.window_hwnd = hwnd);
            }
        }

        let (eff_look, eff_mat, rf_theme) = {
            let st = self.state.read(cx);
            let mat = st.effective_material();
            (st.effective_look(), mat, st.palette.to_rf_ui_theme(mat))
        };
        let key_now = look_key(&eff_look, eff_mat);
        if key_now != self.applied_look_key && hwnd != 0 {
            cx.set_global(rf_theme);
            self.active_material = self.backdrop.apply(hwnd, eff_mat, eff_look.theme.is_dark(), eff_look.glass);
            self.applied_look_key = key_now;
        }

        let st = self.state.read(cx);
        let p = st.palette.clone();
        let s = st.strings;
        let cfg = st.settings.clone();
        let snapshot = st.snapshot.clone();
        let (all_n, active_n, paused_n, done_n, failed_n) = snapshot.counts();
        let (arc_n, med_n, sof_n) = snapshot.category_counts();
        let inspector_open = st.inspector_open;
        let inspector_tab = st.inspector_tab;
        let detail_snap = st.detail.clone();
        let queue_filter = st.queue_filter;
        let category_filter = st.category_filter;
        let linked = st.linked_to_rustyfiles;
        let open_menu = st.open_menu;
        let row_menu = st.row_menu.clone();
        let status_toast = st
            .status_toast
            .as_ref()
            .and_then(|(msg, until)| (Instant::now() < *until).then(|| msg.clone()));
        let modal = st.modal.clone();
        let selected_id = st.selected_id.clone();
        let selected_item = st.selected_item().cloned();
        let row_menu_item = row_menu
            .as_ref()
            .and_then(|(id, _, _)| snapshot.items.iter().find(|i| &i.id == id).cloned());
        let tor_snapshot = TorrentSearchSnapshot {
            results: st.tor_results.clone(),
            category: st.tor_category,
            sort: st.tor_sort,
            loading: st.tor_loading,
            loading_more: st.tor_loading_more,
            has_more: st.tor_has_more,
            error: st.tor_error.clone(),
            has_torznab: !cfg.torznab_url.trim().is_empty(),
        };
        let config_dir_display = st.config_dir.display().to_string();
        let filtered: Vec<_> = st.filtered_items().into_iter().cloned().collect();
        let state_for_list = self.state.clone();
        let active_mat = self.active_material;
        let font_family = SharedString::from(p.font_family.clone());
        let has_sel = selected_item.is_some();
        let sel_paused = selected_item.as_ref().is_some_and(|i| i.status == DownloadStatus::Paused);
        let sel_expired = selected_item.as_ref().is_some_and(|i| i.status == DownloadStatus::LinkExpired);
        let row_height = if cfg.compact_rows { 52.0 } else { 68.0 };
        let glass_on = active_mat == ActiveMaterial::Glass;
        let sys_anim = dm_win32::system_animations_enabled();
        let eff_motion = if sys_anim { cfg.motion_preset } else { MotionPreset::Off };
        let anim_on = eff_motion.is_enabled();

        // Closed-form spring step for the Inspector drawer (on-demand frames only: 0% CPU at rest).
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().clamp(0.0, 0.05);
        self.last_frame = now;
        if dt > 0.001 && dt < 0.1 {
            let inst_fps = (1.0 / dt).clamp(1.0, 500.0);
            self.fps_ema = self.fps_ema * 0.85 + inst_fps * 0.15;
        }
        let insp_pref = cfg.inspector_width_px.clamp(260, 440) as f32;
        let insp_target = if inspector_open { insp_pref } else { 0.0 };
        if self.resizing_inspector {
            self.inspector_spring = Spring::at(insp_target, eff_motion);
        } else {
            if (self.inspector_spring.target - insp_target).abs() > 0.1 {
                self.inspector_spring.set_target(insp_target, eff_motion);
            }
            self.inspector_spring.step(dt);
        }
        let insp_w = self.inspector_spring.pos.clamp(0.0, 440.0);
        if !self.inspector_spring.settled() {
            window.request_animation_frame();
        }
        let vp = window.viewport_size();
        let max_drop_x = (f32::from(vp.width) - 260.0).max(6.0);
        let (menu_pill_x, menu_pill_w, menu_drop_x) = if let Some(mid) = open_menu {
            let (mx, mw) = menu_button_rect(mid);
            let target_dx = mx.clamp(6.0, max_drop_x);
            if self.last_open_menu.is_none() {
                self.menu_switched = false;
                self.menu_pill_x_spring.snap(mx);
                self.menu_pill_w_spring.snap(mw);
                self.menu_drop_x_spring.snap(target_dx);
            } else if self.last_open_menu != Some(mid) {
                self.menu_switched = true;
                self.menu_pill_x_spring.set_target(mx, eff_motion);
                self.menu_pill_w_spring.set_target(mw, eff_motion);
                self.menu_drop_x_spring.set_target(target_dx, eff_motion);
            }
            self.menu_pill_x_spring.step(dt);
            self.menu_pill_w_spring.step(dt);
            self.menu_drop_x_spring.step(dt);
            if !self.menu_pill_x_spring.settled()
                || !self.menu_pill_w_spring.settled()
                || !self.menu_drop_x_spring.settled()
            {
                window.request_animation_frame();
            }
            (
                self.menu_pill_x_spring.pos,
                self.menu_pill_w_spring.pos,
                self.menu_drop_x_spring.pos.clamp(6.0, max_drop_x),
            )
        } else {
            self.menu_switched = false;
            (0.0, 0.0, 6.0)
        };
        let from_other_menu = self.menu_switched;
        self.last_open_menu = open_menu;

        let cur_modal_kind: u8 = match modal {
            ActiveModal::None => 0,
            ActiveModal::Options { .. } => 1,
            ActiveModal::TorrentSearch => 2,
            ActiveModal::TorrentPicker { .. } => 3,
            _ => 4,
        };
        if self.last_modal_kind != cur_modal_kind {
            if cur_modal_kind == 0 || self.last_modal_kind == 1 || self.last_modal_kind == 2 || self.last_modal_kind == 3 {
                self.motion_ui.reset_modal_tabs();
            }
            self.last_modal_kind = cur_modal_kind;
        }
        let filter_anim_key =
            (queue_filter as usize) * 8 + category_filter.map_or(0, |c| c as usize + 1);
        if self.last_queue_key != filter_anim_key {
            self.motion_ui.reset_main_list_scroll();
            self.last_queue_key = filter_anim_key;
        }
        if self.motion_ui.step_all(dt) {
            window.request_animation_frame();
        }
        let bg_probe_enabled = cur_modal_kind == 0 && open_menu.is_none();
        if !glass_on {
            dm_win32::clear_lens(hwnd, SLOT_SIDEBAR_LENS, false);
            dm_win32::clear_lens(hwnd, SLOT_ROW_LENS, false);
        }
        if selected_id.is_none() && glass_on {
            dm_win32::clear_lens(hwnd, SLOT_ROW_LENS, anim_on);
        }

        // 1. Native `rustyfiles` `rf_ui::title_bar::TitleBar` (SVG min/max/restore/close + Snap + Drag).
        let title_content = h_flex()
            .gap(px(8.0))
            .child(Icon::new(IconName::ArrowDownToLine).size(px(15.0)).text_color(p.accent))
            .child(
                div()
                    .text_size(px(p.px_scaled(13.0)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text)
                    .child("Slipstream"),
            )
            .child(if linked {
                badge("rustyfiles look", p.accent_text, p.accent.opacity(0.9))
            } else {
                badge("standalone", p.text_secondary, p.content_bg)
            });

        let titlebar = TitleBar {
            surface: TitleSurface::Window {
                background: p.sidebar_bg,
                text: p.text,
                hover: p.hover,
                pressed: p.pressed,
            },
            labels: TitleLabels {
                minimize: "Minimize",
                maximize: "Maximize",
                restore: "Restore",
                close: "Close",
            },
            height: px(38.0),
            content: title_content.into_any_element(),
        };

        // 2. Classic IDM Menu Bar with fluid sliding active pill (toggleable via Options → Interface).
        let menu_bar = cfg.show_menu_bar.then(|| {
            render_menu_bar(open_menu, menu_pill_x, menu_pill_w, &p, self.state.clone())
        });

        // 3. Classic IDM Lucide Icon Toolbar (toggleable via View / Options → Interface).
        let toolbar = cfg.show_toolbar.then(|| {
            let st_add = self.state.clone();
            let i_add = self.inputs.clone();
            let st_res = self.state.clone();
            let st_pau = self.state.clone();
            let st_swap = self.state.clone();
            let i_swap = self.inputs.clone();
            let st_res_all = self.state.clone();
            let st_pau_all = self.state.clone();
            let st_del = self.state.clone();
            let st_del_done = self.state.clone();
            let st_lim = self.state.clone();
            let st_opt = self.state.clone();
            let i_opt = self.inputs.clone();
            let st_insp = self.state.clone();
            let st_cmd = self.state.clone();
            let i_cmd = self.inputs.clone();
            let st_tor = self.state.clone();
            let i_tor = self.inputs.clone();
            let st_upload = self.state.clone();
            let st_mag = self.state.clone();

            h_flex()
                .h(px(40.0))
                .w_full()
                .px(px(8.0))
                .gap(px(4.0))
                .border_b_1()
                .border_color(p.divider)
                .bg(p.sidebar_bg)
                .child(toolbar_btn("tb-add", IconName::Plus, Some("Add URL"), "Add new download (Ctrl+N)", false, true, &p, move |_, window, cx| {
                    let clip = clipboard_url(cx);
                    if !clip.is_empty() {
                        i_add.add_url.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                    }
                    st_add.update(cx, |st, cx| { st.open_add_modal(String::new()); cx.notify(); });
                    i_add.focus_add_url(window, cx);
                }))
                .child(toolbar_btn("tb-tor-search", IconName::Magnet, Some("Torrents"), "Search torrents (Ctrl+F)", matches!(modal, ActiveModal::TorrentSearch), true, &p, move |_, window, cx| {
                    st_tor.update(cx, |st, cx| { st.open_torrent_search(); cx.notify(); });
                    i_tor.focus_tor_query(window, cx);
                }))
                .child(toolbar_btn("tb-tor-file", IconName::Upload, None, "Open .torrent file…", false, true, &p, move |_, _, cx| {
                    let st = st_upload.read(cx);
                    st.engine.send(EngineCommand::PickTorrentFile { hwnd: st.window_hwnd });
                }))
                .child(toolbar_btn("tb-paste-mag", IconName::Link, None, "Paste magnet link from clipboard", false, true, &p, move |_, _, cx| {
                    let clip = clipboard_text(cx);
                    st_mag.update(cx, |st, cx| { st.submit_pasted_magnet(clip); cx.notify(); });
                }))
                .child(toolbar_btn("tb-res", IconName::Play, Some("Resume"), "Resume selected", false, has_sel && sel_paused, &p, move |_, _, cx| {
                    st_res.update(cx, |st, _| {
                        if let Some(it) = st.selected_item() {
                            st.engine.send(EngineCommand::Resume { id: it.id.clone(), gid: it.gid.clone() });
                        }
                    });
                }))
                .child(toolbar_btn("tb-pau", IconName::Pause, Some("Pause"), "Pause selected", false, has_sel && !sel_paused, &p, move |_, _, cx| {
                    st_pau.update(cx, |st, _| {
                        if let Some(it) = st.selected_item() {
                            st.engine.send(EngineCommand::Pause { id: it.id.clone(), gid: it.gid.clone() });
                        }
                    });
                }))
                .child(toolbar_btn("tb-swap", IconName::RotateCw, Some("Hot-Swap"), "Replace expired signed URL", sel_expired, has_sel, &p, move |_, window, cx| {
                    let mut opened = false;
                    st_swap.update(cx, |st, cx| {
                        if let Some(it) = st.selected_item().cloned() {
                            st.open_hot_swap(it.id, it.name);
                            opened = true;
                        }
                        cx.notify();
                    });
                    if opened {
                        i_swap.focus_swap(window, cx);
                    }
                }))
                .child(div().w(px(1.0)).h(px(20.0)).mx(px(4.0)).bg(p.divider))
                .child(toolbar_btn("tb-res-all", IconName::Play, None, "Resume all", false, true, &p, move |_, _, cx| {
                    st_res_all.read(cx).engine.send(EngineCommand::ResumeAll);
                }))
                .child(toolbar_btn("tb-pau-all", IconName::Pause, None, "Pause all", false, true, &p, move |_, _, cx| {
                    st_pau_all.read(cx).engine.send(EngineCommand::PauseAll);
                }))
                .child(toolbar_btn("tb-del", IconName::Trash, None, "Remove selected (Del)", false, has_sel, &p, move |_, _, cx| {
                    st_del.update(cx, |st, cx| {
                        if let Some(id) = st.selected_id.clone() {
                            let gid = st.snapshot.items.iter().find(|i| i.id == id).and_then(|i| i.gid.clone());
                            st.engine.send(EngineCommand::Remove { id, gid });
                            st.selected_id = None;
                            cx.notify();
                        }
                    });
                }))
                .child(toolbar_btn("tb-del-done", IconName::CircleCheck, None, "Delete all completed", false, done_n > 0, &p, move |_, _, cx| {
                    st_del_done.update(cx, |st, cx| { st.remove_completed(); cx.notify(); });
                }))
                .child(div().flex_1())
                .child(toolbar_btn("tb-cmd", IconName::Search, Some("Ctrl+K"), "Search / Quick paste URL (Ctrl+K)", false, true, &p, move |_, window, cx| {
                    let clip = clipboard_url(cx);
                    if !clip.is_empty() {
                        i_cmd.pal.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                    }
                    st_cmd.update(cx, |st, cx| { st.open_command_palette(); cx.notify(); });
                    i_cmd.focus_palette(window, cx);
                }))
                .child(toolbar_btn("tb-lim", IconName::Gauge, None, "Cycle speed limit", cfg.speed_limit_bps > 0, true, &p, move |_, _, cx| {
                    st_lim.update(cx, |st, cx| { st.cycle_speed_limit(); cx.notify(); });
                }))
                .child(toolbar_btn("tb-opt", IconName::Settings, Some("Options"), "Open Slipstream Options (Ctrl+O)", false, true, &p, move |_, window, cx| {
                    st_opt.update(cx, |st, cx| {
                        i_opt.sync_from_settings(&st.settings, window, cx);
                        st.open_options(OptionsTab::General);
                        cx.notify();
                    });
                }))
                .child(toolbar_btn("tb-insp", IconName::PanelRight, None, "Toggle Inspector (Space)", inspector_open, true, &p, move |_, _, cx| {
                    st_insp.update(cx, |st, cx| {
                        st.inspector_open = !st.inspector_open;
                        st.sync_inspect_gid();
                        cx.notify();
                    });
                }))
        });

        let st_side_tor = self.state.clone();
        let i_side_tor = self.inputs.clone();
        let sidebar = cfg.show_sidebar.then(|| {
            let hover = p.hover;
            v_flex()
                .w(px(192.0))
                .h_full()
                .flex_shrink_0()
                .p(px(10.0))
                .gap(px(8.0))
                .border_r_1()
                .border_color(p.divider)
                .bg(p.sidebar_bg)
                .child(
                    h_flex()
                        .id("side-tor-search")
                        .px(px(8.0))
                        .py(px(6.0))
                        .gap(px(8.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(p.border)
                        .bg(p.content_bg)
                        .cursor_pointer()
                        .hover(move |el| el.bg(hover))
                        .text_size(px(p.px_scaled(12.0)))
                        .text_color(p.text)
                        .on_click(move |_, window, cx| {
                            st_side_tor.update(cx, |st, cx| { st.open_torrent_search(); cx.notify(); });
                            i_side_tor.focus_tor_query(window, cx);
                        })
                        .child(Icon::new(IconName::Magnet).size(px(14.0)).text_color(p.accent))
                        .child("Search Torrents"),
                )
                .child(sidebar_section_header(s.queues, &p))
                .child(queue_row("q-all", s.all, Some(IconName::List), all_n, queue_filter == QueueFilter::All && category_filter.is_none(), glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::All, None))
                .child(queue_row("q-act", s.active, Some(IconName::ArrowDownToLine), active_n, queue_filter == QueueFilter::Active, glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::Active, None))
                .child(queue_row("q-pau", s.paused, Some(IconName::Pause), paused_n, queue_filter == QueueFilter::Paused, glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::Paused, None))
                .child(queue_row("q-don", s.done, Some(IconName::CircleCheck), done_n, queue_filter == QueueFilter::Complete, glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::Complete, None))
                .child(queue_row("q-fai", s.failed, Some(IconName::CircleAlert), failed_n, queue_filter == QueueFilter::Failed, glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::Failed, None))
                .child(sidebar_section_header(s.types, &p))
                .child(queue_row("c-arc", s.archives, Some(IconName::Archive), arc_n, category_filter == Some(FileCategory::Archives), glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Archives)))
                .child(queue_row("c-med", s.media, Some(IconName::FileVideoCamera), med_n, category_filter == Some(FileCategory::Media), glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Media)))
                .child(queue_row("c-sof", s.software, Some(IconName::Package), sof_n, category_filter == Some(FileCategory::Software), glass_on, hwnd, anim_on, &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Software)))
                .child(sidebar_section_header(s.drives, &p))
                .children(snapshot.drives.iter().map(|d| {
                    let used = if d.total_bytes > 0 {
                        ((d.total_bytes.saturating_sub(d.free_bytes)) as f64 / d.total_bytes as f64)
                            .clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    let bar_fill = if used > 0.90 { p.danger } else { p.accent };
                    v_flex()
                        .px(px(8.0))
                        .py(px(3.0))
                        .gap(px(4.0))
                        .child(
                            h_flex()
                                .justify_between()
                                .text_size(px(p.px_scaled(11.5)))
                                .text_color(p.text_secondary)
                                .child(
                                    h_flex()
                                        .gap(px(5.0))
                                        .child(Icon::new(IconName::HardDrive).size(px(12.0)).text_color(p.text_tertiary))
                                        .child(d.root.clone()),
                                )
                                .child(format!("{} {}", format_bytes(d.free_bytes), s.free)),
                        )
                        .child(progress_bar(used, bar_fill, p.divider, 3.0))
                }))
        });

        let list_count = filtered.len();
        let list_palette = p.clone();
        let list_cfg = cfg.clone();
        let center: AnyElement = if list_count == 0 {
            let st_empty_add = self.state.clone();
            let i_empty_add = self.inputs.clone();
            let st_empty_tor = self.state.clone();
            let i_empty_tor = self.inputs.clone();
            let st_empty_file = self.state.clone();
            let st_empty_mag = self.state.clone();
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .p(px(24.0))
                .child(
                    v_flex()
                        .w(px(520.0))
                        .max_w(gpui::relative(0.92))
                        .p(px(28.0))
                        .gap(px(14.0))
                        .items_center()
                        .rounded(px(14.0))
                        .border_1()
                        .border_color(p.divider)
                        .bg(p.sidebar_bg.opacity(0.65))
                        .child(
                            div()
                                .size(px(54.0))
                                .rounded(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(p.accent.opacity(0.14))
                                .border_1()
                                .border_color(p.accent.opacity(0.28))
                                .child(
                                    Icon::new(IconName::ArrowDownToLine)
                                        .size(px(24.0))
                                        .text_color(p.accent),
                                ),
                        )
                        .child(
                            v_flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .text_size(px(p.px_scaled(16.0)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text)
                                        .child("Ready to download"),
                                )
                                .child(
                                    div()
                                        .text_size(px(p.px_scaled(12.2)))
                                        .text_color(p.text_secondary)
                                        .text_center()
                                        .child(
                                            "Add a direct link, open a .torrent file, paste a magnet URI, or search legal torrents.",
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .justify_center()
                                .gap(px(8.0))
                                .pt(px(4.0))
                                .child(button(
                                    "empty-add-btn",
                                    s.add_download,
                                    Some(IconName::Plus),
                                    true,
                                    &p,
                                    move |_, window, cx| {
                                        let clip = clipboard_url(cx);
                                        if !clip.is_empty() {
                                            i_empty_add.add_url.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                                        }
                                        st_empty_add.update(cx, |st, cx| {
                                            st.open_add_modal(String::new());
                                            cx.notify();
                                        });
                                        i_empty_add.focus_add_url(window, cx);
                                    },
                                ))
                                .child(button(
                                    "empty-tor-btn",
                                    "Search Torrents",
                                    Some(IconName::Magnet),
                                    false,
                                    &p,
                                    move |_, window, cx| {
                                        st_empty_tor.update(cx, |st, cx| {
                                            st.open_torrent_search();
                                            cx.notify();
                                        });
                                        i_empty_tor.focus_tor_query(window, cx);
                                    },
                                ))
                                .child(button(
                                    "empty-file-btn",
                                    "Upload .torrent",
                                    Some(IconName::Upload),
                                    false,
                                    &p,
                                    move |_, _, cx| {
                                        let st = st_empty_file.read(cx);
                                        st.engine.send(EngineCommand::PickTorrentFile { hwnd: st.window_hwnd });
                                    },
                                ))
                                .child(button(
                                    "empty-mag-btn",
                                    "Paste Magnet",
                                    Some(IconName::Link),
                                    false,
                                    &p,
                                    move |_, _, cx| {
                                        let clip = clipboard_text(cx);
                                        st_empty_mag.update(cx, |st, cx| {
                                            st.submit_pasted_magnet(clip);
                                            cx.notify();
                                        });
                                    },
                                )),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .justify_center()
                                .gap(px(12.0))
                                .pt(px(6.0))
                                .text_size(px(p.px_scaled(11.0)))
                                .text_color(p.text_tertiary)
                                .child(h_flex().gap(px(4.0)).child(key_chip("Ctrl+N", &p)).child("Add"))
                                .child(h_flex().gap(px(4.0)).child(key_chip("Ctrl+F", &p)).child("Torrents"))
                                .child(h_flex().gap(px(4.0)).child(key_chip("Ctrl+K", &p)).child("Palette"))
                                .child(h_flex().gap(px(4.0)).child(key_chip("Space", &p)).child("Inspector")),
                        ),
                )
                .into_any_element()
        } else {
            let col_header = h_flex()
                .h(px(26.0))
                .w_full()
                .flex_shrink_0()
                .pl(px(60.0))
                .pr(px(14.0))
                .gap(px(8.0))
                .border_b_1()
                .border_color(p.divider)
                .bg(p.sidebar_bg.opacity(0.45))
                .text_size(px(p.px_scaled(10.5)))
                .text_color(p.text_tertiary)
                .child(div().flex_1().min_w_0().child("Name"))
                .when(cfg.col_size, |el| el.child(metric_col(122.0, "Size", p.text_tertiary)))
                .when(cfg.col_speed, |el| el.child(metric_col(82.0, "Speed", p.text_tertiary)))
                .when(cfg.col_eta, |el| el.child(metric_col(54.0, "ETA", p.text_tertiary)))
                .child(div().w(px(86.0)).flex_shrink_0().text_right().child("Actions"));
            let items_vec = filtered;
            let main_scroll_handle = self.motion_ui.main_list.clone();
            let main_probe = MotionUi::probe_uniform(
                &self.motion_ui.main_list,
                &self.motion_ui.main_track,
                eff_motion,
                bg_probe_enabled,
            );
            let list_el = uniform_list(
                "download-list",
                list_count,
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        let item = &items_vec[idx];
                        let is_selected = selected_id.as_deref() == Some(item.id.as_str());
                        let is_expired = item.status == DownloadStatus::LinkExpired;
                        let is_paused = item.status == DownloadStatus::Paused;
                        let is_done = item.status == DownloadStatus::Complete;
                        let is_searching = item.status == DownloadStatus::Waiting && item.total_bytes == 0;
                        let fill = match item.status {
                            DownloadStatus::Complete => list_palette.success,
                            DownloadStatus::LinkExpired | DownloadStatus::Error => list_palette.danger,
                            DownloadStatus::Paused => list_palette.warning,
                            _ => list_palette.accent,
                        };
                        let hot_cap: Hsla = rgb(0xFFC59A).into();
                        let stripe_bg = if idx % 2 == 1 {
                            Hsla { a: if list_palette.dark { 0.032 } else { 0.028 }, ..list_palette.text }
                        } else {
                            list_palette.sidebar_bg
                        };
                        let hover = list_palette.hover;
                        let st_click = state_for_list.clone();
                        let row_id = item.id.clone();
                        let st_rclick = state_for_list.clone();
                        let rclick_id = item.id.clone();
                        let dbl_open_path = item.dest_path();

                        let (cat_icon, cat_tint) = if item.is_torrent {
                            (IconName::Magnet, list_palette.accent)
                        } else {
                            match item.category {
                                FileCategory::Archives => (IconName::Archive, list_palette.warning),
                                FileCategory::Media => (IconName::FileVideoCamera, list_palette.accent),
                                FileCategory::Software => (IconName::Package, list_palette.success),
                                FileCategory::Other => (IconName::File, list_palette.text_secondary),
                            }
                        };

                        let st_toggle = state_for_list.clone();
                        let toggle_item = item.clone();
                        let st_swap = state_for_list.clone();
                        let swap_id = item.id.clone();
                        let swap_name = item.name.clone();
                        let st_open = state_for_list.clone();
                        let open_path = item.dest_path();
                        let st_rm = state_for_list.clone();
                        let rm_id = item.id.clone();
                        let rm_gid = item.gid.clone();

                        let id_key = key_u64(&item.id);
                        let is_missing = is_done && !item.display.file_exists;
                        let is_seeding = item.is_seeding;
                        let is_streamable = item.gid.is_some()
                            && dm_core::is_streamable_media(&item.name)
                            && (item.status == DownloadStatus::Active || is_done || is_seeding);
                        let st_watch = state_for_list.clone();
                        let watch_gid = item.gid.clone();
                        let st_stop_seed = state_for_list.clone();
                        let seed_gid = item.gid.clone();
                        let bar_el = if is_searching {
                            searching_bar(id_key, fill, list_palette.divider, 5.5, anim_on)
                        } else if item.is_torrent {
                            piece_map_bar(&item.heatmap, fill, list_palette.divider, 5.5)
                        } else {
                            molten_segment_bar(
                                id_key,
                                &item.segments,
                                item.total_bytes,
                                item.completed_bytes,
                                fill,
                                hot_cap,
                                list_palette.divider,
                                5.5,
                                anim_on && item.status == DownloadStatus::Active,
                            )
                        };
                        let size_text = item.display.size_label.clone();
                        let speed_text = item.display.speed_label.clone();
                        let eta_text = item.display.eta_label.clone();
                        let dir_text = item.display.dir_label.clone();
                        let src_text = item.display.source_short.clone();
                        let pct_text = item.display.percent_label.clone();

                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("dl-{row_id}")))
                                .relative()
                                .w_full()
                                .h(px(row_height))
                                .pl(px(14.0))
                                .pr(px(14.0))
                                .gap(px(12.0))
                                .items_center()
                                .border_b_1()
                                .border_color(list_palette.divider)
                                .bg(if is_selected && !glass_on { list_palette.selection } else { stripe_bg })
                                .hover(move |el| el.bg(hover))
                                .cursor_pointer()
                                .when(is_selected && glass_on, |el| {
                                    el.child(glass_lens_probe(hwnd, SLOT_ROW_LENS, id_key, 8.0, anim_on))
                                })
                                .when(is_selected, |el| el.child(selection_pill(list_palette.accent)))
                                .on_mouse_down(MouseButton::Right, move |ev: &MouseDownEvent, _, cx| {
                                    let x = f32::from(ev.position.x);
                                    let y = f32::from(ev.position.y);
                                    st_rclick.update(cx, |st, cx| {
                                        st.selected_id = Some(rclick_id.clone());
                                        st.sync_inspect_gid();
                                        st.open_menu = None;
                                        st.row_menu = Some((rclick_id.clone(), x, y));
                                        cx.notify();
                                    });
                                    cx.stop_propagation();
                                })
                                .on_click(move |ev, _, cx| {
                                    st_click.update(cx, |st, cx| {
                                        st.row_menu = None;
                                        st.selected_id = Some(row_id.clone());
                                        st.sync_inspect_gid();
                                        if is_done && !is_missing && ev.click_count() >= 2 {
                                            st.engine.send(EngineCommand::OpenFile(dbl_open_path.clone()));
                                        }
                                        cx.notify();
                                    });
                                })
                                .child(
                                    div()
                                        .size(px(34.0))
                                        .flex_shrink_0()
                                        .rounded(px(8.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(cat_tint.opacity(0.14))
                                        .border_1()
                                        .border_color(cat_tint.opacity(0.24))
                                        .child(Icon::new(cat_icon).size(px(16.0)).text_color(cat_tint)),
                                )
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .py(px(if list_cfg.compact_rows { 5.0 } else { 7.0 }))
                                        .gap(px(if list_cfg.compact_rows { 3.0 } else { 5.0 }))
                                        .child(
                                            h_flex()
                                                .gap(px(8.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(list_palette.px_scaled(12.8)))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(if is_missing { list_palette.text_tertiary } else { list_palette.text })
                                                        .when(is_missing, |d| d.line_through())
                                                        .child(item.name.clone()),
                                                )
                                                .when(is_expired, |el| {
                                                    el.child(badge("Link Expired", list_palette.text, list_palette.danger.opacity(0.35)))
                                                })
                                                .when(is_seeding, |el| {
                                                    el.child(badge("Seeding", list_palette.accent_text, list_palette.accent.opacity(0.85)))
                                                })
                                                .when(list_cfg.col_size, |el| el.child(metric_col(122.0, size_text, list_palette.text_secondary)))
                                                .when(list_cfg.col_speed, |el| {
                                                    el.child(metric_col(
                                                        82.0,
                                                        speed_text,
                                                        if is_expired { list_palette.danger } else if is_done { list_palette.success } else if is_paused { list_palette.text_tertiary } else { list_palette.text },
                                                    ))
                                                })
                                                .when(list_cfg.col_eta, |el| el.child(metric_col(54.0, eta_text, list_palette.text_tertiary)))
                                                .child(
                                                    h_flex()
                                                        .min_w(px(86.0))
                                                        .justify_end()
                                                        .flex_shrink_0()
                                                        .gap(px(2.0))
                                                        .when(is_streamable, |el| {
                                                            el.child(row_icon_btn(
                                                                format!("r-watch-{}", item.id),
                                                                IconName::Video,
                                                                "Watch while downloading",
                                                                list_palette.accent,
                                                                hover,
                                                                move |_, _, cx| {
                                                                    if let Some(g) = &watch_gid {
                                                                        st_watch.read(cx).watch_download(g, 1);
                                                                    }
                                                                },
                                                            ))
                                                        })
                                                        .when(is_seeding, |el| {
                                                            el.child(row_icon_btn(
                                                                format!("r-stopseed-{}", item.id),
                                                                IconName::Square,
                                                                "Stop seeding",
                                                                list_palette.warning,
                                                                hover,
                                                                move |_, _, cx| {
                                                                    if let Some(g) = &seed_gid {
                                                                        st_stop_seed.read(cx).engine.send(EngineCommand::StopSeeding { gid: g.clone() });
                                                                    }
                                                                },
                                                            ))
                                                        })
                                                        .when(!is_done && !is_seeding, |el| {
                                                            el.child(row_icon_btn(
                                                                format!("r-tog-{}", toggle_item.id),
                                                                if is_paused { IconName::Play } else { IconName::Pause },
                                                                if is_paused { "Resume" } else { "Pause" },
                                                                list_palette.text_secondary,
                                                                hover,
                                                                move |_, _, cx| {
                                                                    let st = st_toggle.read(cx);
                                                                    if is_paused {
                                                                        st.engine.send(EngineCommand::Resume { id: toggle_item.id.clone(), gid: toggle_item.gid.clone() });
                                                                    } else {
                                                                        st.engine.send(EngineCommand::Pause { id: toggle_item.id.clone(), gid: toggle_item.gid.clone() });
                                                                    }
                                                                },
                                                            ))
                                                        })
                                                        .when(is_expired, |el| {
                                                            el.child(row_icon_btn(
                                                                format!("r-swap-{swap_id}"),
                                                                IconName::RotateCw,
                                                                "Hot-Swap URL",
                                                                list_palette.accent,
                                                                hover,
                                                                move |_, _, cx| {
                                                                    st_swap.update(cx, |st, cx| {
                                                                        st.open_hot_swap(swap_id.clone(), swap_name.clone());
                                                                        cx.notify();
                                                                    });
                                                                },
                                                            ))
                                                        })
                                                        .child(row_icon_btn(
                                                            format!("r-open-{}", item.id),
                                                            IconName::FolderOpen,
                                                            "Open folder",
                                                            list_palette.text_secondary,
                                                            hover,
                                                            move |_, _, cx| {
                                                                st_open.read(cx).engine.send(EngineCommand::OpenFolder(open_path.clone()));
                                                            },
                                                        ))
                                                        .child(row_icon_btn(
                                                            format!("r-rm-{rm_id}"),
                                                            IconName::X,
                                                            "Remove",
                                                            list_palette.danger,
                                                            list_palette.danger.opacity(0.22),
                                                            move |_, _, cx| {
                                                                st_rm.update(cx, |st, cx| {
                                                                    st.engine.send(EngineCommand::Remove { id: rm_id.clone(), gid: rm_gid.clone() });
                                                                    if st.selected_id.as_deref() == Some(rm_id.as_str()) {
                                                                        st.selected_id = None;
                                                                    }
                                                                    cx.notify();
                                                                });
                                                            },
                                                        )),
                                                ),
                                        )
                                        .child(bar_el)
                                        .when(!list_cfg.compact_rows, |el| {
                                            el.child(
                                                h_flex()
                                                    .justify_between()
                                                    .text_size(px(list_palette.px_scaled(11.0)))
                                                    .text_color(list_palette.text_tertiary)
                                                    .child(
                                                        div().flex_1().min_w_0().truncate().child(format!(
                                                            "{} • {}/{} CN{}",
                                                            dir_text,
                                                            item.connections,
                                                            item.max_connections,
                                                            if list_cfg.col_source {
                                                                format!(" • {src_text}")
                                                            } else {
                                                                String::new()
                                                            }
                                                        )),
                                                    )
                                                    .child(pct_text),
                                            )
                                        }),
                                ),
                        );
                    }
                    rows
                },
            )
            .track_scroll(&main_scroll_handle)
            .flex_1()
            .h_full();
            v_flex()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(col_header)
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(list_el)
                        .children(main_probe),
                )
                .into_any_element()
        };

        let insp_divider = (inspector_open && insp_w > 1.0).then(|| {
            let active_drag = self.resizing_inspector;
            let accent = p.accent;
            let divider_c = p.divider;
            div()
                .id("insp-divider")
                .w(px(5.0))
                .h_full()
                .flex_shrink_0()
                .cursor_col_resize()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |el| el.bg(accent.opacity(0.28)))
                .when(active_drag, |el| el.bg(accent.opacity(0.42)))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                    this.resizing_inspector = true;
                    this.drag_start_x = f32::from(ev.position.x);
                    this.drag_start_w = this.state.read(cx).settings.inspector_width_px.clamp(260, 440) as f32;
                    cx.stop_propagation();
                    cx.notify();
                }))
                .child(div().w(px(1.0)).h_full().bg(if active_drag { accent } else { divider_c }))
        });

        let inspector = (insp_w > 1.0).then(|| {
            let mut panel = v_flex()
                .w(px(insp_w))
                .h_full()
                .flex_shrink_0()
                .overflow_hidden()
                .p(px(12.0))
                .gap(px(10.0))
                .border_l_1()
                .border_color(p.divider)
                .bg(p.sidebar_bg)
                .child(sidebar_section_header(s.inspector, &p));

            if let Some(item) = selected_item {
                let it_id_shrink = item.id.clone();
                let it_id_verify = item.id.clone();
                let it_open_path = item.dest_path();
                let it_rm_id = item.id.clone();
                let it_rm_gid = item.gid.clone();
                let f_swap = self.inputs.clone();
                let sel_gid = item.gid.clone().unwrap_or_default();

                panel = panel
                    .child(div().truncate().text_size(px(p.px_scaled(13.5))).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(item.name.clone()))
                    .child(render_inspector_tab_strip(inspector_tab, eff_motion, &self.motion_ui, &p, self.state.clone()));

                let insp_content: AnyElement = if inspector_tab != InspectorTab::Overview && !sel_gid.is_empty() {
                    match inspector_tab {
                        InspectorTab::Files => render_files_tab(
                            detail_snap.as_ref(),
                            &sel_gid,
                            eff_motion,
                            bg_probe_enabled,
                            &self.motion_ui,
                            &p,
                            self.state.clone(),
                        ),
                        InspectorTab::Peers => render_peers_tab(
                            detail_snap.as_ref(),
                            &sel_gid,
                            eff_motion,
                            bg_probe_enabled,
                            &self.motion_ui,
                            &p,
                        ),
                        InspectorTab::Trackers => render_trackers_tab(
                            detail_snap.as_ref(),
                            &sel_gid,
                            eff_motion,
                            bg_probe_enabled,
                            &self.motion_ui,
                            &p,
                            self.state.clone(),
                            self.inputs.clone(),
                        ),
                        InspectorTab::Overview => unreachable!(),
                    }
                } else {
                    v_flex()
                    .id("insp-overview-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap(px(10.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.motion_ui.insp_overview)
                    .pr(px(2.0))
                    .child(div().truncate().text_size(px(p.px_scaled(11.0))).text_color(p.text_tertiary).child(short_source_label(&item.url, 46)))
                    .child(div().text_size(px(p.px_scaled(11.5))).text_color(p.text_secondary).child(format!("{} / {} • {} CN", format_bytes(item.completed_bytes), format_bytes(item.total_bytes), item.max_connections)))
                    .when(item.is_torrent && item.gid.is_some(), |el| {
                        let po_id = item.id.clone();
                        let po_gid = sel_gid.clone();
                        let po_queue = item.sequential_queue.clone();
                        let cur_po = item.piece_order;
                        el.child(
                            h_flex().gap(px(4.0)).children(PieceOrder::ALL.into_iter().map(|mode| {
                                let id = po_id.clone();
                                let g = po_gid.clone();
                                let q = po_queue.clone();
                                let s = self.state.clone();
                                crate::ui::widgets::choice_chip(
                                    format!("insp-po-{}", mode.label()),
                                    match mode {
                                        PieceOrder::SwarmRandom => "Random",
                                        PieceOrder::SequentialPreview => "Seq Prev",
                                        PieceOrder::SequentialFiles => "Seq Files",
                                    },
                                    cur_po == mode,
                                    &p,
                                    move |_, _, cx| {
                                        s.read(cx).engine.send(EngineCommand::SetPieceOrder {
                                            id: id.clone(),
                                            gid: g.clone(),
                                            piece_order: mode,
                                            sequential_queue: q.clone(),
                                        });
                                    },
                                )
                            })),
                        )
                    })
                    .when(item.sha256_verified == Some(true), |el| {
                        el.child(h_flex().gap(px(5.0)).text_size(px(11.5)).text_color(p.success).child(Icon::new(IconName::ShieldCheck).size(px(14.0)).text_color(p.success)).child("SHA-256 Verified"))
                    })
                    .when(item.is_seeding, |el| {
                        let sg = item.gid.clone().unwrap_or_default();
                        el.child(
                            h_flex().justify_between().gap(px(6.0))
                                .child(div().text_size(px(11.5)).text_color(p.accent).child(format!("Seeding • {:.2}× ({})", item.seed_ratio, format_bytes(item.uploaded_bytes))))
                                .child(button("btn-stop-seed", "Stop Seeding", Some(IconName::Square), false, &p, cx.listener(move |this, _, _, cx| {
                                    if !sg.is_empty() {
                                        this.state.read(cx).engine.send(EngineCommand::StopSeeding { gid: sg.clone() });
                                    }
                                }))),
                        )
                    })
                    .when(item.gid.is_some() && dm_core::is_streamable_media(&item.name) && matches!(item.status, DownloadStatus::Active | DownloadStatus::Complete), |el| {
                        let wg = item.gid.clone().unwrap_or_default();
                        el.child(button("btn-watch", "Watch Stream", Some(IconName::Video), true, &p, cx.listener(move |this, _, _, cx| {
                            if !wg.is_empty() {
                                this.state.read(cx).watch_download(&wg, 1);
                            }
                        })))
                    })
                    .when(item.error_message.is_some(), |el| {
                        el.child(div().p(px(8.0)).rounded(px(6.0)).bg(p.danger.opacity(0.18)).text_size(px(p.px_scaled(11.5))).text_color(p.danger).child(item.error_message.clone().unwrap_or_default()))
                    })
                    .child(sidebar_section_header(s.speed_graph, &p))
                    .child(speed_sparkline(&item.speed_history.normalized(), &p, 56.0))
                    .child(sidebar_section_header(s.chunk_heatmap, &p))
                    .child(chunk_heatmap(&item.heatmap, &p))
                    .child(sidebar_section_header(s.post_download, &p))
                    .child(switch_row("insp-shrink", s.shrink_in_place, None, item.post_process.shrink_in_place, eff_motion, &p, cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |st, cx| { st.toggle_post_process(&it_id_shrink, true, false); cx.notify(); });
                    })))
                    .child(switch_row("insp-verify", s.verify_sha256, None, item.post_process.verify_sha256, eff_motion, &p, cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |st, cx| { st.toggle_post_process(&it_id_verify, false, true); cx.notify(); });
                    })))
                    .when(item.status == DownloadStatus::Waiting && item.gid.is_some(), |el| {
                        let g_top = item.gid.clone().unwrap_or_default();
                        let g_up = g_top.clone();
                        let g_dn = g_top.clone();
                        el.child(
                            h_flex().gap(px(6.0))
                                .child(button("btn-q-top", "Top", None, false, &p, cx.listener(move |this, _, _, cx| {
                                    this.state.read(cx).engine.send(EngineCommand::MoveQueue { gid: g_top.clone(), pos: 0, how: "POS_SET".into() });
                                })))
                                .child(button("btn-q-up", "Up", None, false, &p, cx.listener(move |this, _, _, cx| {
                                    this.state.read(cx).engine.send(EngineCommand::MoveQueue { gid: g_up.clone(), pos: -1, how: "POS_CUR".into() });
                                })))
                                .child(button("btn-q-dn", "Down", None, false, &p, cx.listener(move |this, _, _, cx| {
                                    this.state.read(cx).engine.send(EngineCommand::MoveQueue { gid: g_dn.clone(), pos: 1, how: "POS_CUR".into() });
                                }))),
                        )
                    })
                    .child(
                        h_flex().gap(px(6.0))
                            .child(button("btn-pause-resume", if item.status == DownloadStatus::Paused { s.resume } else { s.pause }, Some(if item.status == DownloadStatus::Paused { IconName::Play } else { IconName::Pause }), false, &p, cx.listener({
                                let it = item.clone();
                                move |this, _, _, cx| {
                                    let st = this.state.read(cx);
                                    if it.status == DownloadStatus::Paused {
                                        st.engine.send(EngineCommand::Resume { id: it.id.clone(), gid: it.gid.clone() });
                                    } else {
                                        st.engine.send(EngineCommand::Pause { id: it.id.clone(), gid: it.gid.clone() });
                                    }
                                }
                            })))
                            .child(button("btn-open-folder", s.open_folder, Some(IconName::FolderOpen), false, &p, cx.listener(move |this, _, _, cx| {
                                this.state.read(cx).engine.send(EngineCommand::OpenFolder(it_open_path.clone()));
                            }))),
                    )
                    .child(
                        h_flex().gap(px(6.0))
                            .child(button("btn-hotswap", s.hot_swap_url, Some(IconName::RotateCw), item.status == DownloadStatus::LinkExpired, &p, cx.listener({
                                let id = item.id.clone();
                                let name = item.name.clone();
                                move |this, _, window, cx| {
                                    this.state.update(cx, |st, cx| { st.open_hot_swap(id.clone(), name.clone()); cx.notify(); });
                                    f_swap.focus_swap(window, cx);
                                }
                            })))
                            .child(button("btn-remove", s.cancel, Some(IconName::Trash), false, &p, cx.listener(move |this, _, _, cx| {
                                this.state.update(cx, |st, cx| {
                                    st.engine.send(EngineCommand::Remove { id: it_rm_id.clone(), gid: it_rm_gid.clone() });
                                    if st.selected_id.as_deref() == Some(it_rm_id.as_str()) {
                                        st.selected_id = None;
                                    }
                                    cx.notify();
                                });
                            }))),
                    )
                    .into_any_element()
                };
                let insp_ov_probe = (inspector_tab == InspectorTab::Overview || sel_gid.is_empty())
                    .then(|| {
                        MotionUi::probe_scroll(
                            &self.motion_ui.insp_overview,
                            &self.motion_ui.insp_overview_track,
                            eff_motion,
                            bg_probe_enabled,
                        )
                    })
                    .flatten();
                let insp_wrapped: AnyElement = if anim_on {
                    let ms = eff_motion.reveal_ms().max(145);
                    v_flex()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(insp_content)
                        .children(insp_ov_probe)
                        .with_animation(
                            ("insp-tab-body", inspector_tab as usize),
                            Animation::new(Duration::from_millis(ms))
                                .with_easing(move |t| eff_motion.ease_spatial(t)),
                            |el, t| {
                                el.opacity(0.45 + 0.55 * t.clamp(0.0, 1.0))
                                    .top(px(6.0 * (1.0 - t)))
                            },
                        )
                        .into_any_element()
                } else {
                    v_flex()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .child(insp_content)
                        .children(insp_ov_probe)
                        .into_any_element()
                };
                panel = panel.child(insp_wrapped);
            } else {
                panel = panel.child(div().text_size(px(p.px_scaled(12.0))).text_color(p.text_tertiary).child("Select a download to inspect live chunks and speed."));
            }
            panel
        });

        let (health_label, health_dot, health_busy) = match &snapshot.health {
            EngineHealth::Starting => ("aria2c: Starting".to_string(), p.warning, true),
            EngineHealth::Healthy { version, .. } => (format!("aria2c {version}: Healthy"), p.success, false),
            EngineHealth::Restarting { attempt, .. } => (format!("aria2c: Restarting (#{attempt})"), p.warning, true),
            EngineHealth::Unavailable { reason } => (format!("aria2c: {reason}"), p.danger, false),
        };

        let limit_text = if snapshot.speed_limit.is_unlimited() {
            s.unlimited.to_string()
        } else {
            format_speed(snapshot.speed_limit.bytes_per_sec)
        };

        let status_bar = cfg.show_status_bar.then(|| {
            h_flex()
                .h(px(30.0))
                .w_full()
                .px(px(12.0))
                .justify_between()
                .border_t_1()
                .border_color(p.divider)
                .text_size(px(p.px_scaled(11.5)))
                .text_color(p.text_secondary)
                .child(
                    h_flex()
                        .gap(px(14.0))
                        .child(h_flex().gap(px(4.0)).child(Icon::new(IconName::Zap).size(px(13.0)).text_color(p.accent)).child(format_speed(snapshot.aggregate_speed_bps)))
                        .child(format!("CN: {}", snapshot.active_connections))
                        .child(h_flex().gap(px(4.0)).child(Icon::new(IconName::Coffee).size(px(13.0)).text_color(p.text_tertiary)).child(if snapshot.sleep_locked { s.sleep_blocked } else { s.sleep_normal }))
                        .child(
                            div()
                                .id("status-limit")
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .hover({ let hover = p.hover; move |el| el.bg(hover) })
                                .child(format!("{}: {limit_text}", s.limit))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.update(cx, |st, cx| { st.cycle_speed_limit(); cx.notify(); });
                                })),
                        )
                        .when_some(status_toast, |el, msg| {
                            el.child(badge(msg, p.accent, p.accent.opacity(0.16)))
                        }),
                )
                .child(
                    h_flex()
                        .gap(px(12.0))
                        .when(cfg.show_fps_overlay, |el| {
                            el.child(badge(format!("{:.0} FPS", self.fps_ema), p.accent, p.selection))
                                .child(format!("Motion: {}", eff_motion.label()))
                                .child(format!("Material: {active_mat:?}"))
                        })
                        .child(
                            h_flex()
                                .gap(px(6.0))
                                .child(if health_busy {
                                    Icon::pulsing(IconName::LoaderCircle, px(12.0), health_dot).into_any_element()
                                } else {
                                    div().size(px(7.0)).rounded_full().bg(health_dot).into_any_element()
                                })
                                .child(health_label),
                        ),
                )
        });

        let list_title = match (category_filter, queue_filter) {
            (Some(FileCategory::Archives), _) => s.archives,
            (Some(FileCategory::Media), _) => s.media,
            (Some(FileCategory::Software), _) => s.software,
            (Some(FileCategory::Other), _) => s.other,
            (None, QueueFilter::All) => s.all_downloads,
            (None, QueueFilter::Active) => s.active,
            (None, QueueFilter::Paused) => s.paused,
            (None, QueueFilter::Complete) => s.done,
            (None, QueueFilter::Failed) => s.failed,
        };

        let list_header = v_flex()
            .w_full()
            .px(px(16.0))
            .pt(px(12.0))
            .pb(px(10.0))
            .gap(px(8.0))
            .border_b_1()
            .border_color(p.divider)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .child(div().text_size(px(p.px_scaled(16.0))).font_weight(FontWeight::SEMIBOLD).text_color(p.text).child(list_title))
                            .child(badge(list_count.to_string(), p.text_secondary, p.card_bg.opacity(0.75))),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .when(snapshot.aggregate_speed_bps > 0, |el| {
                                el.child(div().text_size(px(p.px_scaled(14.0))).font_weight(FontWeight::SEMIBOLD).text_color(p.accent).child(format_speed(snapshot.aggregate_speed_bps)))
                            })
                            .child(key_chip("Ctrl+N", &p))
                            .child(key_chip("Ctrl+K", &p))
                            .child(key_chip("Space", &p)),
                    ),
            )
            .when(snapshot.aggregate_speed_bps > 0 || !snapshot.global_speed_history.is_empty(), |el| {
                el.child(skyline_chart(&snapshot.global_speed_history.normalized(), &p, 32.0))
            });

        let center_view: AnyElement = if anim_on {
            let ms = eff_motion.reveal_ms().max(140);
            v_flex()
                .relative()
                .flex_1()
                .min_h_0()
                .w_full()
                .child(center)
                .with_animation(
                    ("queue-view", filter_anim_key),
                    Animation::new(Duration::from_millis(ms))
                        .with_easing(move |t| eff_motion.ease_spatial(t)),
                    |el, t| {
                        el.opacity(0.50 + 0.50 * t.clamp(0.0, 1.0))
                            .top(px(5.0 * (1.0 - t)))
                    },
                )
                .into_any_element()
        } else {
            center
        };

        let menu_top = 38.0 + if cfg.show_menu_bar { 28.0 } else { 0.0 };
        let menu_overlay = render_menu_dropdown(
            open_menu,
            menu_top,
            menu_drop_x,
            from_other_menu,
            &p,
            self.state.clone(),
            self.inputs.clone(),
            &cfg,
            inspector_open,
        );
        let row_menu_clamped = row_menu.map(|(id, x, y)| {
            let max_x = (f32::from(vp.width) - 226.0).max(8.0);
            let max_y = (f32::from(vp.height) - 250.0).max(40.0);
            (id, x.clamp(8.0, max_x), y.clamp(40.0, max_y))
        });
        let row_menu_overlay =
            render_row_context_menu(row_menu_clamped, &p, self.state.clone(), row_menu_item);
        let modal_overlay = render_modal(
            &modal,
            &p,
            s,
            self.state.clone(),
            self.inputs.clone(),
            &self.motion_ui,
            &cfg,
            tor_snapshot,
            linked,
            &config_dir_display,
        );
        if self.motion_ui.needs_frame() {
            window.request_animation_frame();
        }

        v_flex()
            .relative()
            .size_full()
            .font_family(font_family)
            .bg(p.window_bg)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                if !this.resizing_inspector {
                    return;
                }
                let delta = this.drag_start_x - f32::from(ev.position.x);
                let next = (this.drag_start_w + delta).clamp(260.0, 440.0).round() as u32;
                let changed = this.state.update(cx, |st, _| {
                    if st.settings.inspector_width_px != next {
                        st.settings.inspector_width_px = next;
                        true
                    } else {
                        false
                    }
                });
                if changed {
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.resizing_inspector {
                    this.resizing_inspector = false;
                    this.state.update(cx, |st, _| st.persist_settings());
                    cx.notify();
                }
            }))
            .child(titlebar)
            .children(menu_bar)
            .children(toolbar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .children(sidebar)
                    .child(v_flex().flex_1().min_w_0().h_full().bg(p.content_bg).child(list_header).child(center_view))
                    .children(insp_divider)
                    .children(inspector),
            )
            .children(status_bar)
            .children(menu_overlay)
            .children(row_menu_overlay)
            .children(modal_overlay)
    }
}

fn sidebar_section_header(label: &'static str, p: &ThemePalette) -> impl IntoElement {
    div()
        .px(px(8.0))
        .pt(px(4.0))
        .text_size(px(p.px_scaled(10.5)))
        .text_color(p.text_tertiary)
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn queue_row(
    id: &'static str,
    label: &'static str,
    icon: Option<IconName>,
    count: usize,
    active: bool,
    glass_on: bool,
    hwnd: isize,
    anim_on: bool,
    p: &ThemePalette,
    state: Entity<AppState>,
    queue: QueueFilter,
    category: Option<FileCategory>,
) -> impl IntoElement {
    let hover = p.hover;
    let icon_color = if active { p.accent } else { p.text_tertiary };
    h_flex()
        .id(id)
        .relative()
        .px(px(8.0))
        .py(px(5.0))
        .gap(px(8.0))
        .rounded(px(6.0))
        .justify_between()
        .cursor_pointer()
        .bg(if active && !glass_on { p.selection } else { p.sidebar_bg })
        .hover(move |s| s.bg(if active && !glass_on { p.selection } else { hover }))
        .text_size(px(p.px_scaled(12.5)))
        .text_color(if active { p.text } else { p.text_secondary })
        .when(active && glass_on, |el| {
            el.child(glass_lens_probe(hwnd, SLOT_SIDEBAR_LENS, key_u64(id), 6.0, anim_on))
        })
        .on_click(move |_, _, cx| {
            state.update(cx, |st, cx| {
                st.queue_filter = queue;
                st.category_filter = category;
                cx.notify();
            });
        })
        .child(
            h_flex()
                .gap(px(8.0))
                .when(icon.is_some(), |el| el.child(Icon::new(icon.unwrap()).size(px(14.0)).text_color(icon_color)))
                .child(label),
        )
        .when(count > 0, |el| {
            el.child(div().text_size(px(p.px_scaled(11.0))).text_color(p.text_tertiary).child(count.to_string()))
        })
}
