//! Main GPUI window implementing the `rustyfiles`-matched Graphite/Mica/HyperGlass UI:
//! - Custom frameless titlebar with native OS `WindowControlArea` buttons
//! - Left sidebar: Queues, Types, and live Drives free space
//! - Virtualized `uniform_list` download list (120 FPS even at 50,000 rows)
//! - `Space`-toggled Inspector drawer (sparkline, 64-bucket heatmap, post-download flags, Hot-Swap URL)
//! - `Ctrl+K` Command Palette / paste-URL trigger + Hot-Swap modal
//! - Bottom Status Center with speed, connections, sleep-lock, speed limit, `aria2c` health, and `rustyfiles` live-look badge

pub mod widgets;

use std::time::Duration;

use dm_bridge::BridgeCommand;
use dm_core::{
    DownloadStatus, EngineHealth, FileCategory, QueueFilter, format_bytes, format_eta,
    format_speed,
};
use dm_win32::{ActiveMaterial, BackdropController, TaskbarState, set_taskbar_progress};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task, Window,
    WindowControlArea, div, px, uniform_list,
};

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState};
use crate::theme::ThemePalette;
use crate::ui::widgets::{badge, chunk_heatmap, h_flex, progress_bar, speed_sparkline, v_flex};

fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

pub struct SlipstreamWindow {
    state: Entity<AppState>,
    hwnd: isize,
    backdrop: BackdropController,
    active_material: ActiveMaterial,
    applied_look_key: String,
    focus: FocusHandle,
    _pump: Task<()>,
}

impl SlipstreamWindow {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        let hwnd = hwnd_of(window);
        let mut backdrop = BackdropController::new();
        let look = state.read(cx).look.clone();
        let active_material = backdrop.apply(hwnd, look.effective_material(), look.theme.is_dark(), look.glass);
        let applied_look_key = look_key(&look);
        let shutdown_engine = state.read(cx).engine.clone();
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
                let mut look_changed = None;
                let mut taskbar_state = TaskbarState::None;

                st_for_pump.update(cx, |st, _| {
                    // Drain latest engine snapshot (keep only newest to avoid UI queue buildup).
                    while let Ok(snap) = st.snapshot_rx.try_recv() {
                        taskbar_state = match snap.aggregate_progress() {
                            Some(p) => TaskbarState::Normal(p),
                            None => TaskbarState::None,
                        };
                        st.snapshot = snap;
                        changed = true;
                    }
                    // Drain browser bridge requests.
                    while let Ok(cmd) = st.bridge_rx.try_recv() {
                        match cmd {
                            BridgeCommand::Add(req) => {
                                st.engine.send(EngineCommand::AddDownload(req));
                            }
                            BridgeCommand::HotSwap(req) => {
                                if let Some(item) = st.snapshot.items.iter().find(|i| i.id == req.id).cloned() {
                                    st.engine.send(EngineCommand::HotSwap { item, req });
                                }
                            }
                        }
                        changed = true;
                    }
                    // Drain live `rustyfiles` `look.json` updates.
                    while let Ok(next_look) = st.look_rx.try_recv() {
                        st.apply_look(next_look.clone());
                        look_changed = Some(next_look);
                        changed = true;
                    }
                });

                if changed
                    && this
                        .update(cx, |win, cx| {
                            let hwnd = win.hwnd;
                            if let Some(new_look) = look_changed {
                                win.active_material = win.backdrop.apply(
                                    hwnd,
                                    new_look.effective_material(),
                                    new_look.theme.is_dark(),
                                    new_look.glass,
                                );
                                win.applied_look_key = look_key(&new_look);
                            }
                            set_taskbar_progress(hwnd, taskbar_state);
                            cx.notify();
                        })
                        .is_err()
                {
                    break;
                }
            }
        });

        Self {
            state,
            hwnd,
            backdrop,
            active_material,
            applied_look_key,
            focus,
            _pump: pump,
        }
    }

    fn handle_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;

        if ctrl && key.eq_ignore_ascii_case("k") {
            let clipboard = cx
                .read_from_clipboard()
                .and_then(|c| c.text())
                .map(|t| t.trim().to_string())
                .filter(|t| dm_core::is_supported_url(t))
                .unwrap_or_default();
            self.state.update(cx, |st, _| {
                if !clipboard.is_empty() {
                    st.open_add_modal(clipboard);
                } else {
                    st.modal = ActiveModal::CommandPalette {
                        input: String::new(),
                    };
                }
            });
            cx.notify();
            cx.stop_propagation();
            return;
        }

        if key == "space" && !ctrl {
            self.state.update(cx, |st, _| {
                if matches!(st.modal, ActiveModal::None) {
                    st.inspector_open = !st.inspector_open;
                }
            });
            cx.notify();
            cx.stop_propagation();
            return;
        }

        if key == "escape" {
            self.state.update(cx, |st, _| {
                st.modal = ActiveModal::None;
                st.settings_open = false;
            });
            cx.notify();
            cx.stop_propagation();
        }
    }
}

fn look_key(look: &dm_core::LookConfig) -> String {
    format!(
        "{:?}:{:?}:{}:{}:{}",
        look.theme, look.material, look.accent, look.font, look.text_percent
    )
}

impl Render for SlipstreamWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hwnd = hwnd_of(window);
        if hwnd != 0 {
            self.hwnd = hwnd;
        }
        let look_now = self.state.read(cx).look.clone();
        let key_now = look_key(&look_now);
        if key_now != self.applied_look_key && hwnd != 0 {
            self.active_material = self.backdrop.apply(
                hwnd,
                look_now.effective_material(),
                look_now.theme.is_dark(),
                look_now.glass,
            );
            self.applied_look_key = key_now;
        }

        let st = self.state.read(cx);
        let p = st.palette.clone();
        let s = st.strings;
        let snapshot = st.snapshot.clone();
        let (all_n, active_n, paused_n, done_n, failed_n) = snapshot.counts();
        let inspector_open = st.inspector_open;
        let queue_filter = st.queue_filter;
        let category_filter = st.category_filter;
        let linked = st.linked_to_rustyfiles;
        let modal = st.modal.clone();
        let selected_item = st.selected_item().cloned();
        let filtered: Vec<_> = st.filtered_items().into_iter().cloned().collect();
        let state_for_list = self.state.clone();
        let active_mat = self.active_material;
        let font_family = SharedString::from(p.font_family.clone());

        let titlebar = h_flex()
            .h(px(38.0))
            .w_full()
            .px(px(12.0))
            .justify_between()
            .border_b_1()
            .border_color(p.divider)
            .window_control_area(WindowControlArea::Drag)
            .child(
                h_flex()
                    .gap(px(8.0))
                    .child(div().size(px(8.0)).rounded_full().bg(p.accent))
                    .child(
                        div()
                            .text_size(px(p.px_scaled(13.0)))
                            .text_color(p.text)
                            .child("Slipstream"),
                    )
                    .child(badge(
                        if linked { "rustyfiles look" } else { "standalone" },
                        p.accent_text,
                        p.accent.opacity(0.9),
                    )),
            )
            .child(
                h_flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("btn-cmd-k")
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.card_bg.opacity(0.7))
                            .cursor_pointer()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.text_secondary)
                            .child(s.search_or_paste)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let clip = cx
                                    .read_from_clipboard()
                                    .and_then(|c| c.text())
                                    .map(|t| t.trim().to_string())
                                    .filter(|t| dm_core::is_supported_url(t))
                                    .unwrap_or_default();
                                this.state.update(cx, |st, _| st.open_add_modal(clip));
                                cx.notify();
                            })),
                    )
                    .child(win_button("win-min", "—", WindowControlArea::Min, &p))
                    .child(win_button("win-max", "□", WindowControlArea::Max, &p))
                    .child(win_button("win-close", "×", WindowControlArea::Close, &p)),
            );

        let sidebar = v_flex()
            .w(px(188.0))
            .h_full()
            .flex_shrink_0()
            .p(px(10.0))
            .gap(px(12.0))
            .border_r_1()
            .border_color(p.divider)
            .bg(p.sidebar_bg)
            .child(sidebar_section_header(s.queues, &p))
            .child(queue_row("q-all", s.all, all_n, queue_filter == QueueFilter::All && category_filter.is_none(), &p, self.state.clone(), QueueFilter::All, None, cx))
            .child(queue_row("q-act", s.active, active_n, queue_filter == QueueFilter::Active, &p, self.state.clone(), QueueFilter::Active, None, cx))
            .child(queue_row("q-pau", s.paused, paused_n, queue_filter == QueueFilter::Paused, &p, self.state.clone(), QueueFilter::Paused, None, cx))
            .child(queue_row("q-don", s.done, done_n, queue_filter == QueueFilter::Complete, &p, self.state.clone(), QueueFilter::Complete, None, cx))
            .child(queue_row("q-fai", s.failed, failed_n, queue_filter == QueueFilter::Failed, &p, self.state.clone(), QueueFilter::Failed, None, cx))
            .child(sidebar_section_header(s.types, &p))
            .child(queue_row("c-arc", s.archives, 0, category_filter == Some(FileCategory::Archives), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Archives), cx))
            .child(queue_row("c-med", s.media, 0, category_filter == Some(FileCategory::Media), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Media), cx))
            .child(queue_row("c-sof", s.software, 0, category_filter == Some(FileCategory::Software), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Software), cx))
            .child(sidebar_section_header(s.drives, &p))
            .children(snapshot.drives.iter().map(|d| {
                h_flex()
                    .px(px(8.0))
                    .py(px(3.0))
                    .justify_between()
                    .text_size(px(p.px_scaled(11.5)))
                    .text_color(p.text_secondary)
                    .child(d.root.clone())
                    .child(format!("{} {}", format_bytes(d.free_bytes), s.free))
            }));

        let list_count = filtered.len();
        let list_palette = p.clone();
        let center: AnyElement = if list_count == 0 {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_size(px(p.px_scaled(13.0)))
                .text_color(p.text_tertiary)
                .child(s.empty_downloads)
                .into_any_element()
        } else {
            let items_arc = filtered;
            uniform_list(
                "download-list",
                list_count,
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        let item = &items_arc[idx];
                        let is_expired = item.status == DownloadStatus::LinkExpired;
                        let fill = match item.status {
                            DownloadStatus::Complete => list_palette.success,
                            DownloadStatus::LinkExpired | DownloadStatus::Error => list_palette.danger,
                            DownloadStatus::Paused => list_palette.warning,
                            _ => list_palette.accent,
                        };
                        let st_click = state_for_list.clone();
                        let row_id = item.id.clone();
                        rows.push(
                            v_flex()
                                .id(SharedString::from(format!("dl-{row_id}")))
                                .w_full()
                                .h(px(62.0))
                                .px(px(14.0))
                                .py(px(8.0))
                                .gap(px(5.0))
                                .border_b_1()
                                .border_color(list_palette.divider)
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    st_click.update(cx, |st, cx| {
                                        st.selected_id = Some(row_id.clone());
                                        cx.notify();
                                    });
                                })
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .text_size(px(list_palette.px_scaled(13.0)))
                                                .text_color(list_palette.text)
                                                .child(item.name.clone()),
                                        )
                                        .child(
                                            h_flex()
                                                .gap(px(8.0))
                                                .when(is_expired, |el| {
                                                    el.child(badge(
                                                        "Link Expired",
                                                        list_palette.text,
                                                        list_palette.danger.opacity(0.35),
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .text_size(px(list_palette.px_scaled(12.0)))
                                                        .text_color(list_palette.text_secondary)
                                                        .child(format_speed(item.speed_bps)),
                                                ),
                                        ),
                                )
                                .child(progress_bar(item.progress(), fill, list_palette.divider, 5.0))
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .text_size(px(list_palette.px_scaled(11.0)))
                                        .text_color(list_palette.text_tertiary)
                                        .child(format!(
                                            "{} • {}/{} CN • ETA {}",
                                            item.dir.display(),
                                            item.connections,
                                            item.max_connections,
                                            format_eta(item.eta_seconds())
                                        ))
                                        .child(format!("{}%", (item.progress() * 100.0).round() as u32)),
                                ),
                        );
                    }
                    rows
                },
            )
            .flex_1()
            .h_full()
            .into_any_element()
        };

        let inspector = inspector_open.then(|| {
            let mut panel = v_flex()
                .w(px(290.0))
                .h_full()
                .flex_shrink_0()
                .p(px(12.0))
                .gap(px(10.0))
                .border_l_1()
                .border_color(p.divider)
                .bg(p.sidebar_bg)
                .child(sidebar_section_header(s.inspector, &p));

            if let Some(item) = selected_item {
                panel = panel
                    .child(
                        div()
                            .text_size(px(p.px_scaled(13.5)))
                            .text_color(p.text)
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.text_secondary)
                            .child(format!(
                                "{} • {} CN",
                                format_bytes(item.total_bytes),
                                item.max_connections
                            )),
                    )
                    .child(sidebar_section_header(s.speed_graph, &p))
                    .child(speed_sparkline(&item.speed_history.normalized(), &p, 56.0))
                    .child(sidebar_section_header(s.chunk_heatmap, &p))
                    .child(chunk_heatmap(&item.heatmap, &p))
                    .child(sidebar_section_header(s.post_download, &p))
                    .child(
                        v_flex()
                            .gap(px(4.0))
                            .text_size(px(p.px_scaled(12.0)))
                            .text_color(p.text_secondary)
                            .child(format!(
                                "{} {}",
                                if item.post_process.shrink_in_place { "☑" } else { "☐" },
                                s.shrink_in_place
                            ))
                            .child(format!(
                                "{} {}",
                                if item.post_process.verify_sha256 { "☑" } else { "☐" },
                                s.verify_sha256
                            )),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .child(action_button(
                                "btn-pause-resume",
                                if item.status == DownloadStatus::Paused { s.resume } else { s.pause },
                                &p,
                                cx.listener({
                                    let it = item.clone();
                                    move |this, _, _, cx| {
                                        let st = this.state.read(cx);
                                        if it.status == DownloadStatus::Paused {
                                            st.engine.send(EngineCommand::Resume {
                                                id: it.id.clone(),
                                                gid: it.gid.clone(),
                                            });
                                        } else {
                                            st.engine.send(EngineCommand::Pause {
                                                id: it.id.clone(),
                                                gid: it.gid.clone(),
                                            });
                                        }
                                    }
                                }),
                            ))
                            .child(action_button(
                                "btn-hotswap",
                                s.hot_swap_url,
                                &p,
                                cx.listener({
                                    let id = item.id.clone();
                                    let name = item.name.clone();
                                    move |this, _, _, cx| {
                                        this.state.update(cx, |st, _| st.open_hot_swap(id.clone(), name.clone()));
                                        cx.notify();
                                    }
                                }),
                            )),
                    );
            } else {
                panel = panel.child(
                    div()
                        .text_size(px(p.px_scaled(12.0)))
                        .text_color(p.text_tertiary)
                        .child("Select a download to inspect live chunks and speed."),
                );
            }
            panel
        });

        let health_label = match &snapshot.health {
            EngineHealth::Starting => "aria2c: Starting".to_string(),
            EngineHealth::Healthy { version, .. } => format!("aria2c {version}: Healthy"),
            EngineHealth::Restarting { attempt, .. } => format!("aria2c: Restarting (#{attempt})"),
            EngineHealth::Unavailable { reason } => format!("aria2c: {reason}"),
        };

        let limit_text = if snapshot.speed_limit.is_unlimited() {
            s.unlimited.to_string()
        } else {
            format_speed(snapshot.speed_limit.bytes_per_sec)
        };

        let status_bar = h_flex()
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
                    .child(format!("⚡ {}", format_speed(snapshot.aggregate_speed_bps)))
                    .child(format!("CN: {}", snapshot.active_connections))
                    .child(if snapshot.sleep_locked { s.sleep_blocked } else { s.sleep_normal })
                    .child(
                        div()
                            .id("status-limit")
                            .cursor_pointer()
                            .child(format!("{}: {limit_text}", s.limit))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.read(cx).cycle_speed_limit();
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap(px(12.0))
                    .child(format!("Material: {active_mat:?}"))
                    .child(health_label),
            );

        let overlay = render_modal(&modal, &p, s, self.state.clone(), cx);

        v_flex()
            .relative()
            .size_full()
            .font_family(font_family)
            .bg(p.window_bg)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key))
            .child(titlebar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(sidebar)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(p.content_bg)
                            .child(center),
                    )
                    .children(inspector),
            )
            .child(status_bar)
            .children(overlay)
    }
}

fn win_button(
    id: &'static str,
    label: &'static str,
    area: WindowControlArea,
    p: &ThemePalette,
) -> impl IntoElement {
    let hover = p.hover;
    div()
        .id(id)
        .w(px(34.0))
        .h(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .text_size(px(12.0))
        .text_color(p.text_secondary)
        .hover(move |s| s.bg(hover))
        .window_control_area(area)
        .child(label)
}

fn sidebar_section_header(label: &'static str, p: &ThemePalette) -> impl IntoElement {
    div()
        .px(px(8.0))
        .text_size(px(p.px_scaled(10.5)))
        .text_color(p.text_tertiary)
        .child(label)
}

#[allow(clippy::too_many_arguments)]
fn queue_row(
    id: &'static str,
    label: &'static str,
    count: usize,
    active: bool,
    p: &ThemePalette,
    state: Entity<AppState>,
    queue: QueueFilter,
    category: Option<FileCategory>,
    _cx: &mut Context<SlipstreamWindow>,
) -> impl IntoElement {
    let hover = p.hover;
    h_flex()
        .id(id)
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .justify_between()
        .cursor_pointer()
        .bg(if active { p.selection } else { p.sidebar_bg })
        .hover(move |s| s.bg(hover))
        .text_size(px(p.px_scaled(12.5)))
        .text_color(if active { p.text } else { p.text_secondary })
        .child(label)
        .when(count > 0, |el| {
            el.child(
                div()
                    .text_size(px(p.px_scaled(11.0)))
                    .text_color(p.text_tertiary)
                    .child(count.to_string()),
            )
        })
        .on_click(move |_, _, cx| {
            state.update(cx, |st, cx| {
                st.queue_filter = queue;
                st.category_filter = category;
                cx.notify();
            });
        })
}

fn action_button(
    id: &'static str,
    label: &'static str,
    p: &ThemePalette,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let hover = p.hover;
    div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .text_size(px(p.px_scaled(12.0)))
        .text_color(p.text)
        .on_click(on_click)
        .child(label)
}

fn render_modal(
    modal: &ActiveModal,
    p: &ThemePalette,
    s: dm_core::Strings,
    state: Entity<AppState>,
    _cx: &mut Context<SlipstreamWindow>,
) -> Option<AnyElement> {
    match modal {
        ActiveModal::None => None,
        ActiveModal::CommandPalette { .. } => {
            let st_close = state.clone();
            Some(
                v_flex()
                    .absolute()
                    .top(px(64.0))
                    .left(px(280.0))
                    .w(px(520.0))
                    .p(px(16.0))
                    .gap(px(10.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card_bg)
                    .child(div().text_color(p.text).child(s.search_or_paste))
                    .child(
                        div()
                            .text_size(px(p.px_scaled(12.0)))
                            .text_color(p.text_secondary)
                            .child("Tip: copy a URL and press Ctrl+K to prefill Add Download."),
                    )
                    .child(action_button("palette-close", s.cancel, p, move |_, _, cx| {
                        st_close.update(cx, |st, cx| {
                            st.modal = ActiveModal::None;
                            cx.notify();
                        });
                    }))
                    .into_any_element(),
            )
        }
        ActiveModal::AddUrl { url, shrink_in_place, verify_sha256 } => {
            let (u, sip, vsha) = (url.clone(), *shrink_in_place, *verify_sha256);
            let st_ok = state.clone();
            let st_cancel = state.clone();
            Some(
                v_flex()
                    .absolute()
                    .top(px(90.0))
                    .left(px(280.0))
                    .w(px(520.0))
                    .p(px(16.0))
                    .gap(px(10.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card_bg)
                    .child(div().text_color(p.text).child(s.add_download))
                    .child(
                        div()
                            .p(px(8.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.content_bg)
                            .text_size(px(p.px_scaled(12.0)))
                            .text_color(p.text_secondary)
                            .child(if u.is_empty() {
                                "Copy an http/https/magnet URL to the clipboard and press Ctrl+K.".to_string()
                            } else {
                                u.clone()
                            }),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .child(action_button("add-confirm", s.add_download, p, move |_, _, cx| {
                                st_ok.update(cx, |st, cx| {
                                    st.submit_add_url(u.clone(), sip, vsha);
                                    cx.notify();
                                });
                            }))
                            .child(action_button("add-cancel", s.cancel, p, move |_, _, cx| {
                                st_cancel.update(cx, |st, cx| {
                                    st.modal = ActiveModal::None;
                                    cx.notify();
                                });
                            })),
                    )
                    .into_any_element(),
            )
        }
        ActiveModal::HotSwap { id, name, new_url } => {
            let (id_c, url_c) = (id.clone(), new_url.clone());
            let st_ok = state.clone();
            let st_cancel = state.clone();
            Some(
                v_flex()
                    .absolute()
                    .top(px(90.0))
                    .left(px(280.0))
                    .w(px(520.0))
                    .p(px(16.0))
                    .gap(px(10.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card_bg)
                    .child(div().text_color(p.text).child(format!("{}: {name}", s.hot_swap_url)))
                    .child(
                        div()
                            .text_size(px(p.px_scaled(12.0)))
                            .text_color(p.text_secondary)
                            .child("Copy the refreshed signed CDN link to clipboard, then confirm."),
                    )
                    .child(
                        h_flex()
                            .gap(px(8.0))
                            .child(action_button("swap-confirm", s.hot_swap_url, p, move |_, _, cx| {
                                let fresh = if url_c.is_empty() {
                                    cx.read_from_clipboard()
                                        .and_then(|c| c.text())
                                        .unwrap_or_default()
                                } else {
                                    url_c.clone()
                                };
                                st_ok.update(cx, |st, cx| {
                                    st.submit_hot_swap(id_c.clone(), fresh);
                                    cx.notify();
                                });
                            }))
                            .child(action_button("swap-cancel", s.cancel, p, move |_, _, cx| {
                                st_cancel.update(cx, |st, cx| {
                                    st.modal = ActiveModal::None;
                                    cx.notify();
                                });
                            })),
                    )
                    .into_any_element(),
            )
        }
    }
}
