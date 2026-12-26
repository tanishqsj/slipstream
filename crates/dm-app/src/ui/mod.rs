//! Main GPUI window implementing the `rustyfiles`-matched Graphite/Mica/HyperGlass UI:
//! - Custom frameless titlebar with drag strictly on empty brand/spacer areas (never wrapping buttons)
//! - Left sidebar: Queues, Types, and live Drives free space with usage bars
//! - Virtualized `uniform_list` download list with selection highlight and inline row action buttons
//! - `Space`-toggled Inspector drawer (sparkline, 64-bucket heatmap, interactive post-download toggles,
//!   Pause/Resume, Open Folder, Hot-Swap URL, Remove)
//! - Real editable text input modals for `Ctrl+K` Command Palette / Quick Paste, `Add Download`, and `Hot-Swap URL`
//! - Bottom Status Center with speed, connections, sleep-lock, speed limit, `aria2c` health, and `rustyfiles` live-look badge

pub mod widgets;

use std::time::Duration;

use dm_bridge::BridgeCommand;
use dm_core::{
    DownloadStatus, EngineHealth, FileCategory, QueueFilter, format_bytes, format_eta,
    format_speed, short_source_label,
};
use dm_win32::{ActiveMaterial, BackdropController, TaskbarState, set_taskbar_progress};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClipboardItem, Context, Entity, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Task, Window, WindowControlArea, div, hsla, px, rgb, uniform_list, white,
};

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AddField, AppState};
use crate::theme::ThemePalette;
use crate::ui::widgets::{
    badge, button, checkbox_row, chunk_heatmap, h_flex, key_chip, metric_col, molten_segment_bar,
    piece_map_bar, progress_bar, row_action, searching_bar, selection_pill, skyline_chart,
    speed_sparkline, text_input_box, v_flex,
};

fn hwnd_of(window: &Window) -> isize {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(),
        _ => 0,
    }
}

fn clipboard_text(cx: &gpui::App) -> String {
    cx.read_from_clipboard()
        .and_then(|c| c.text())
        .map(|t| t.trim().to_string())
        .unwrap_or_default()
}

fn clipboard_url(cx: &gpui::App) -> String {
    let t = clipboard_text(cx);
    if dm_core::is_supported_url(&t) {
        t
    } else {
        String::new()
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
        focus.focus(window, cx);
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

    fn handle_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        let alt = ev.keystroke.modifiers.alt;
        let modal_open = self.state.read(cx).has_text_modal();

        if modal_open {
            match key {
                "escape" => {
                    self.state.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                }
                "enter" => {
                    self.state.update(cx, |st, cx| {
                        st.submit_active_modal();
                        cx.notify();
                    });
                }
                "tab" => {
                    self.state.update(cx, |st, cx| {
                        st.next_field();
                        cx.notify();
                    });
                }
                "backspace" => {
                    self.state.update(cx, |st, cx| {
                        if ctrl {
                            st.clear_active_input();
                        } else {
                            st.pop_char();
                        }
                        cx.notify();
                    });
                }
                k if ctrl && k.eq_ignore_ascii_case("v") => {
                    let clip = clipboard_text(cx);
                    if !clip.is_empty() {
                        self.state.update(cx, |st, cx| {
                            st.push_text(&clip);
                            cx.notify();
                        });
                    }
                }
                k if ctrl && k.eq_ignore_ascii_case("c") => {
                    if let Some(val) = self.state.read(cx).active_input_value() {
                        let copied = val.to_string();
                        cx.write_to_clipboard(ClipboardItem::new_string(copied));
                    }
                }
                k if ctrl && k.eq_ignore_ascii_case("u") => {
                    self.state.update(cx, |st, cx| {
                        st.clear_active_input();
                        cx.notify();
                    });
                }
                "space" if !ctrl && !alt => {
                    self.state.update(cx, |st, cx| {
                        st.push_text(" ");
                        cx.notify();
                    });
                }
                _ if !ctrl && !alt => {
                    let typed = ev.keystroke.key_char.as_deref().or_else(|| {
                        if key.chars().count() == 1 {
                            Some(key)
                        } else {
                            None
                        }
                    });
                    if let Some(ch) = typed {
                        self.state.update(cx, |st, cx| {
                            st.push_text(ch);
                            cx.notify();
                        });
                    }
                }
                _ => {}
            }
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("k") {
            let clip = clipboard_url(cx);
            self.state.update(cx, |st, cx| {
                st.open_command_palette(clip);
                cx.notify();
            });
            self.focus.focus(window, cx);
            cx.stop_propagation();
            return;
        }

        if ctrl && key.eq_ignore_ascii_case("n") {
            let clip = clipboard_url(cx);
            self.state.update(cx, |st, cx| {
                st.open_add_modal(clip);
                cx.notify();
            });
            self.focus.focus(window, cx);
            cx.stop_propagation();
            return;
        }

        if key == "space" && !ctrl && !alt {
            self.state.update(cx, |st, cx| {
                st.inspector_open = !st.inspector_open;
                cx.notify();
            });
            cx.stop_propagation();
            return;
        }

        if key == "delete" && !ctrl && !alt {
            self.state.update(cx, |st, cx| {
                if let Some(id) = st.selected_id.clone() {
                    let gid = st
                        .snapshot
                        .items
                        .iter()
                        .find(|i| i.id == id)
                        .and_then(|i| i.gid.clone());
                    st.engine.send(EngineCommand::Remove { id, gid });
                    st.selected_id = None;
                    cx.notify();
                }
            });
            cx.stop_propagation();
            return;
        }

        if key == "escape" {
            self.state.update(cx, |st, cx| {
                st.modal = ActiveModal::None;
                st.settings_open = false;
                cx.notify();
            });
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
        let selected_id = st.selected_id.clone();
        let selected_item = st.selected_item().cloned();
        let filtered: Vec<_> = st.filtered_items().into_iter().cloned().collect();
        let state_for_list = self.state.clone();
        let active_mat = self.active_material;
        let font_family = SharedString::from(p.font_family.clone());
        let focus_add = self.focus.clone();
        let focus_cmd = self.focus.clone();
        let focus_empty = self.focus.clone();
        let focus_modal = self.focus.clone();

        // Titlebar: ONLY the left brand strip and flexible center spacer carry `WindowControlArea::Drag`.
        // All interactive buttons sit outside Drag regions so Windows delivers normal clicks.
        let titlebar = h_flex()
            .h(px(38.0))
            .w_full()
            .border_b_1()
            .border_color(p.divider)
            .child(
                h_flex()
                    .id("title-drag-left")
                    .h_full()
                    .px(px(12.0))
                    .gap(px(8.0))
                    .window_control_area(WindowControlArea::Drag)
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
                div()
                    .id("title-drag-spacer")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                h_flex()
                    .h_full()
                    .flex_shrink_0()
                    .gap(px(6.0))
                    .pr(px(4.0))
                    .child(button(
                        "btn-add-url",
                        format!("+ {}", s.add_download),
                        true,
                        &p,
                        cx.listener({
                            let f = focus_add.clone();
                            move |this, _, window, cx| {
                                let clip = clipboard_url(cx);
                                this.state.update(cx, |st, cx| {
                                    st.open_add_modal(clip);
                                    cx.notify();
                                });
                                f.focus(window, cx);
                            }
                        }),
                    ))
                    .child(
                        div()
                            .id("btn-cmd-k")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(6.0))
                            .border_1()
                            .border_color(p.border)
                            .bg(p.card_bg.opacity(0.75))
                            .hover({
                                let hover = p.hover;
                                move |el| el.bg(hover)
                            })
                            .cursor_pointer()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.text_secondary)
                            .child(s.search_or_paste)
                            .on_click(cx.listener({
                                let f = focus_cmd.clone();
                                move |this, _, window, cx| {
                                    let clip = clipboard_url(cx);
                                    this.state.update(cx, |st, cx| {
                                        st.open_command_palette(clip);
                                        cx.notify();
                                    });
                                    f.focus(window, cx);
                                }
                            })),
                    )
                    .child(win_button("win-min", "—", WindowControlArea::Min, false, &p))
                    .child(win_button("win-max", "□", WindowControlArea::Max, false, &p))
                    .child(win_button("win-close", "×", WindowControlArea::Close, true, &p)),
            );

        let sidebar = v_flex()
            .w(px(188.0))
            .h_full()
            .flex_shrink_0()
            .p(px(10.0))
            .gap(px(10.0))
            .border_r_1()
            .border_color(p.divider)
            .bg(p.sidebar_bg)
            .child(sidebar_section_header(s.queues, &p))
            .child(queue_row("q-all", s.all, all_n, queue_filter == QueueFilter::All && category_filter.is_none(), &p, self.state.clone(), QueueFilter::All, None))
            .child(queue_row("q-act", s.active, active_n, queue_filter == QueueFilter::Active, &p, self.state.clone(), QueueFilter::Active, None))
            .child(queue_row("q-pau", s.paused, paused_n, queue_filter == QueueFilter::Paused, &p, self.state.clone(), QueueFilter::Paused, None))
            .child(queue_row("q-don", s.done, done_n, queue_filter == QueueFilter::Complete, &p, self.state.clone(), QueueFilter::Complete, None))
            .child(queue_row("q-fai", s.failed, failed_n, queue_filter == QueueFilter::Failed, &p, self.state.clone(), QueueFilter::Failed, None))
            .child(sidebar_section_header(s.types, &p))
            .child(queue_row("c-arc", s.archives, 0, category_filter == Some(FileCategory::Archives), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Archives)))
            .child(queue_row("c-med", s.media, 0, category_filter == Some(FileCategory::Media), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Media)))
            .child(queue_row("c-sof", s.software, 0, category_filter == Some(FileCategory::Software), &p, self.state.clone(), QueueFilter::All, Some(FileCategory::Software)))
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
                            .child(d.root.clone())
                            .child(format!("{} {}", format_bytes(d.free_bytes), s.free)),
                    )
                    .child(progress_bar(used, bar_fill, p.divider, 3.0))
            }));

        let list_count = filtered.len();
        let list_palette = p.clone();
        let center: AnyElement = if list_count == 0 {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .child(
                    div()
                        .text_size(px(p.px_scaled(13.0)))
                        .text_color(p.text_tertiary)
                        .child(s.empty_downloads),
                )
                .child(button(
                    "empty-add-btn",
                    format!("+ {}", s.add_download),
                    true,
                    &p,
                    cx.listener({
                        let f = focus_empty.clone();
                        move |this, _, window, cx| {
                            let clip = clipboard_url(cx);
                            this.state.update(cx, |st, cx| {
                                st.open_add_modal(clip);
                                cx.notify();
                            });
                            f.focus(window, cx);
                        }
                    }),
                ))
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
                            Hsla {
                                a: if list_palette.dark { 0.032 } else { 0.028 },
                                ..list_palette.text
                            }
                        } else {
                            list_palette.sidebar_bg
                        };
                        let hover = list_palette.hover;
                        let st_click = state_for_list.clone();
                        let row_id = item.id.clone();
                        let dbl_open_path = item.dest_path();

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

                        let bar_el = if is_searching {
                            searching_bar(fill, list_palette.divider, 6.0)
                        } else if item.is_torrent {
                            piece_map_bar(&item.heatmap, fill, list_palette.divider, 6.0)
                        } else {
                            molten_segment_bar(
                                &item.segments,
                                item.total_bytes,
                                item.completed_bytes,
                                fill,
                                hot_cap,
                                list_palette.divider,
                                6.0,
                            )
                        };
                        let size_text = if is_searching {
                            String::new()
                        } else if item.total_bytes > 0 {
                            format!(
                                "{} / {}",
                                format_bytes(item.completed_bytes),
                                format_bytes(item.total_bytes)
                            )
                        } else {
                            format_bytes(item.completed_bytes)
                        };
                        let speed_text = if is_paused {
                            "Paused".to_string()
                        } else if is_done {
                            "Done".to_string()
                        } else if is_expired {
                            "Expired".to_string()
                        } else {
                            format_speed(item.speed_bps)
                        };
                        let eta_text = if is_done || is_paused || is_expired {
                            "—".to_string()
                        } else {
                            format_eta(item.eta_seconds())
                        };

                        rows.push(
                            h_flex()
                                .id(SharedString::from(format!("dl-{row_id}")))
                                .relative()
                                .w_full()
                                .h(px(68.0))
                                .items_center()
                                .border_b_1()
                                .border_color(list_palette.divider)
                                .bg(if is_selected {
                                    list_palette.selection
                                } else {
                                    stripe_bg
                                })
                                .hover(move |el| el.bg(hover))
                                .cursor_pointer()
                                .when(is_selected, |el| el.child(selection_pill(list_palette.accent)))
                                .on_click(move |ev, _, cx| {
                                    st_click.update(cx, |st, cx| {
                                        st.selected_id = Some(row_id.clone());
                                        if is_done && ev.click_count() >= 2 {
                                            st.engine.send(EngineCommand::OpenFile(dbl_open_path.clone()));
                                        }
                                        cx.notify();
                                    });
                                })
                                .child(
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(14.0))
                                        .py(px(8.0))
                                        .gap(px(5.0))
                                        .child(
                                            h_flex()
                                                .gap(px(10.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(list_palette.px_scaled(13.0)))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(list_palette.text)
                                                        .child(item.name.clone()),
                                                )
                                                .when(is_expired, |el| {
                                                    el.child(badge(
                                                        "Link Expired",
                                                        list_palette.text,
                                                        list_palette.danger.opacity(0.35),
                                                    ))
                                                })
                                                .child(metric_col(122.0, size_text, list_palette.text_secondary))
                                                .child(metric_col(
                                                    82.0,
                                                    speed_text,
                                                    if is_expired {
                                                        list_palette.danger
                                                    } else if is_done {
                                                        list_palette.success
                                                    } else if is_paused {
                                                        list_palette.text_tertiary
                                                    } else {
                                                        list_palette.text
                                                    },
                                                ))
                                                .child(metric_col(54.0, eta_text, list_palette.text_tertiary))
                                                .child(
                                                    h_flex()
                                                        .flex_shrink_0()
                                                        .gap(px(4.0))
                                                        .when(!is_done, |el| {
                                                            el.child(row_action(
                                                                format!("r-tog-{}", toggle_item.id),
                                                                if is_paused { "▶" } else { "⏸" },
                                                                list_palette.text_secondary,
                                                                list_palette.card_bg.opacity(0.6),
                                                                hover,
                                                                move |_, _, cx| {
                                                                    let st = st_toggle.read(cx);
                                                                    if is_paused {
                                                                        st.engine.send(EngineCommand::Resume {
                                                                            id: toggle_item.id.clone(),
                                                                            gid: toggle_item.gid.clone(),
                                                                        });
                                                                    } else {
                                                                        st.engine.send(EngineCommand::Pause {
                                                                            id: toggle_item.id.clone(),
                                                                            gid: toggle_item.gid.clone(),
                                                                        });
                                                                    }
                                                                },
                                                            ))
                                                        })
                                                        .when(is_expired, |el| {
                                                            el.child(row_action(
                                                                format!("r-swap-{swap_id}"),
                                                                "↻",
                                                                list_palette.accent_text,
                                                                list_palette.accent,
                                                                list_palette.accent.opacity(0.85),
                                                                move |_, _, cx| {
                                                                    st_swap.update(cx, |st, cx| {
                                                                        st.open_hot_swap(swap_id.clone(), swap_name.clone());
                                                                        cx.notify();
                                                                    });
                                                                },
                                                            ))
                                                        })
                                                        .child(row_action(
                                                            format!("r-open-{}", item.id),
                                                            "Open",
                                                            list_palette.text_secondary,
                                                            list_palette.card_bg.opacity(0.6),
                                                            hover,
                                                            move |_, _, cx| {
                                                                st_open
                                                                    .read(cx)
                                                                    .engine
                                                                    .send(EngineCommand::OpenFolder(open_path.clone()));
                                                            },
                                                        ))
                                                        .child(row_action(
                                                            format!("r-rm-{rm_id}"),
                                                            "×",
                                                            list_palette.danger,
                                                            list_palette.card_bg.opacity(0.6),
                                                            list_palette.danger.opacity(0.22),
                                                            move |_, _, cx| {
                                                                st_rm.update(cx, |st, cx| {
                                                                    st.engine.send(EngineCommand::Remove {
                                                                        id: rm_id.clone(),
                                                                        gid: rm_gid.clone(),
                                                                    });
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
                                        .child(
                                            h_flex()
                                                .justify_between()
                                                .text_size(px(list_palette.px_scaled(11.0)))
                                                .text_color(list_palette.text_tertiary)
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(format!(
                                                            "{} • {}/{} CN • {}",
                                                            item.dir.display(),
                                                            item.connections,
                                                            item.max_connections,
                                                            short_source_label(&item.url, 48)
                                                        )),
                                                )
                                                .child(format!("{}%", (item.progress() * 100.0).round() as u32)),
                                        ),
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
                .w(px(296.0))
                .h_full()
                .flex_shrink_0()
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

                panel = panel
                    .child(
                        div()
                            .truncate()
                            .text_size(px(p.px_scaled(13.5)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(p.text)
                            .child(item.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(p.px_scaled(11.0)))
                            .text_color(p.text_tertiary)
                            .child(short_source_label(&item.url, 46)),
                    )
                    .child(
                        div()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.text_secondary)
                            .child(format!(
                                "{} / {} • {} CN",
                                format_bytes(item.completed_bytes),
                                format_bytes(item.total_bytes),
                                item.max_connections
                            )),
                    )
                    .when(item.error_message.is_some(), |el| {
                        el.child(
                            div()
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(p.danger.opacity(0.18))
                                .text_size(px(p.px_scaled(11.5)))
                                .text_color(p.danger)
                                .child(item.error_message.clone().unwrap_or_default()),
                        )
                    })
                    .child(sidebar_section_header(s.speed_graph, &p))
                    .child(speed_sparkline(&item.speed_history.normalized(), &p, 56.0))
                    .child(sidebar_section_header(s.chunk_heatmap, &p))
                    .child(chunk_heatmap(&item.heatmap, &p))
                    .child(sidebar_section_header(s.post_download, &p))
                    .child(checkbox_row(
                        "insp-shrink",
                        s.shrink_in_place,
                        item.post_process.shrink_in_place,
                        &p,
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |st, cx| {
                                st.toggle_post_process(&it_id_shrink, true, false);
                                cx.notify();
                            });
                        }),
                    ))
                    .child(checkbox_row(
                        "insp-verify",
                        s.verify_sha256,
                        item.post_process.verify_sha256,
                        &p,
                        cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |st, cx| {
                                st.toggle_post_process(&it_id_verify, false, true);
                                cx.notify();
                            });
                        }),
                    ))
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .child(button(
                                "btn-pause-resume",
                                if item.status == DownloadStatus::Paused { s.resume } else { s.pause },
                                false,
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
                            .child(button(
                                "btn-open-folder",
                                s.open_folder,
                                false,
                                &p,
                                cx.listener(move |this, _, _, cx| {
                                    this.state
                                        .read(cx)
                                        .engine
                                        .send(EngineCommand::OpenFolder(it_open_path.clone()));
                                }),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap(px(6.0))
                            .child(button(
                                "btn-hotswap",
                                s.hot_swap_url,
                                item.status == DownloadStatus::LinkExpired,
                                &p,
                                cx.listener({
                                    let id = item.id.clone();
                                    let name = item.name.clone();
                                    let f = self.focus.clone();
                                    move |this, _, window, cx| {
                                        this.state.update(cx, |st, cx| {
                                            st.open_hot_swap(id.clone(), name.clone());
                                            cx.notify();
                                        });
                                        f.focus(window, cx);
                                    }
                                }),
                            ))
                            .child(button(
                                "btn-remove",
                                s.cancel,
                                false,
                                &p,
                                cx.listener(move |this, _, _, cx| {
                                    this.state.update(cx, |st, cx| {
                                        st.engine.send(EngineCommand::Remove {
                                            id: it_rm_id.clone(),
                                            gid: it_rm_gid.clone(),
                                        });
                                        if st.selected_id.as_deref() == Some(it_rm_id.as_str()) {
                                            st.selected_id = None;
                                        }
                                        cx.notify();
                                    });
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
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover({
                                let hover = p.hover;
                                move |el| el.bg(hover)
                            })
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

        let overlay = render_modal(&modal, &p, s, self.state.clone(), focus_modal);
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
                            .child(
                                div()
                                    .text_size(px(p.px_scaled(16.0)))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.text)
                                    .child(list_title),
                            )
                            .child(badge(
                                list_count.to_string(),
                                p.text_secondary,
                                p.card_bg.opacity(0.75),
                            )),
                    )
                    .child(
                        h_flex()
                            .gap(px(10.0))
                            .when(snapshot.aggregate_speed_bps > 0, |el| {
                                el.child(
                                    div()
                                        .text_size(px(p.px_scaled(14.0)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.accent)
                                        .child(format_speed(snapshot.aggregate_speed_bps)),
                                )
                            })
                            .child(key_chip("Ctrl+K", &p))
                            .child(key_chip("Space", &p))
                            .child(key_chip("Del", &p)),
                    ),
            )
            .when(
                snapshot.aggregate_speed_bps > 0 || !snapshot.global_speed_history.is_empty(),
                |el| el.child(skyline_chart(&snapshot.global_speed_history.normalized(), &p, 32.0)),
            );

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
                            .child(list_header)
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
    is_close: bool,
    p: &ThemePalette,
) -> impl IntoElement {
    let hover: Hsla = if is_close { rgb(0xC42B1C).into() } else { p.hover };
    let hover_text: Hsla = if is_close { white() } else { p.text };
    div()
        .id(id)
        .w(px(36.0))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(12.0))
        .text_color(p.text_secondary)
        .hover(move |s| s.bg(hover).text_color(hover_text))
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

fn render_modal(
    modal: &ActiveModal,
    p: &ThemePalette,
    s: dm_core::Strings,
    state: Entity<AppState>,
    focus: FocusHandle,
) -> Vec<AnyElement> {
    if matches!(modal, ActiveModal::None) {
        return Vec::new();
    }

    let st_scrim = state.clone();
    // Matches `rustyfiles`'s `rf-ui::tokens::dialog::VEIL`.
    let scrim = div()
        .id("modal-scrim")
        .absolute()
        .inset_0()
        .bg(hsla(0.0, 0.0, 0.0, 0.35))
        .on_click(move |_, _, cx| {
            st_scrim.update(cx, |st, cx| {
                st.modal = ActiveModal::None;
                cx.notify();
            });
        })
        .into_any_element();

    let card = match modal {
        ActiveModal::None => unreachable!(),
        ActiveModal::CommandPalette { input, error } => {
            let st_focus = state.clone();
            let f_input = focus.clone();
            let st_paste = state.clone();
            let f_paste = focus.clone();
            let st_clear = state.clone();
            let st_go = state.clone();
            let st_add = state.clone();
            let f_add = focus.clone();
            let st_insp = state.clone();
            let st_lim = state.clone();
            let st_close = state.clone();

            v_flex()
                .absolute()
                .top(px(72.0))
                .left(px(280.0))
                .right(px(280.0))
                .p(px(16.0))
                .gap(px(10.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(p.border)
                .bg(p.card_bg)
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(p.px_scaled(14.0)))
                                .text_color(p.text)
                                .child(s.search_or_paste),
                        )
                        .child(row_action(
                            "pal-x",
                            "Esc",
                            p.text_tertiary,
                            p.content_bg,
                            p.hover,
                            move |_, _, cx| {
                                st_close.update(cx, |st, cx| {
                                    st.modal = ActiveModal::None;
                                    cx.notify();
                                });
                            },
                        )),
                )
                .child(text_input_box(
                    "pal-input",
                    input,
                    "Paste https:// or magnet:? URL to download, or type to filter…",
                    true,
                    p,
                    move |_, window, cx| {
                        f_input.focus(window, cx);
                        let _ = &st_focus;
                    },
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            st_paste.update(cx, |st, cx| {
                                st.clear_active_input();
                                st.push_text(&clip);
                                cx.notify();
                            });
                        }
                        f_paste.focus(window, cx);
                    },
                    move |_, _, cx| {
                        st_clear.update(cx, |st, cx| {
                            st.clear_active_input();
                            cx.notify();
                        });
                    },
                ))
                .when(error.is_some(), |el| {
                    el.child(
                        div()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.danger)
                            .child(error.clone().unwrap_or_default()),
                    )
                })
                .child(
                    div()
                        .text_size(px(p.px_scaled(11.0)))
                        .text_color(p.text_tertiary)
                        .child("Press Enter to start downloading a URL, Ctrl+V to paste, or choose a quick action:"),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .child(button("pal-dl", s.add_download, true, p, move |_, _, cx| {
                            st_go.update(cx, |st, cx| {
                                st.submit_active_modal();
                                cx.notify();
                            });
                        }))
                        .child(button("pal-full", "Full Options…", false, p, move |_, window, cx| {
                            let clip = clipboard_url(cx);
                            st_add.update(cx, |st, cx| {
                                let existing = match &st.modal {
                                    ActiveModal::CommandPalette { input, .. } if !input.trim().is_empty() => {
                                        input.clone()
                                    }
                                    _ => clip,
                                };
                                st.open_add_modal(existing);
                                cx.notify();
                            });
                            f_add.focus(window, cx);
                        }))
                        .child(button("pal-insp", "Toggle Inspector", false, p, move |_, _, cx| {
                            st_insp.update(cx, |st, cx| {
                                st.inspector_open = !st.inspector_open;
                                st.modal = ActiveModal::None;
                                cx.notify();
                            });
                        }))
                        .child(button("pal-lim", "Cycle Limit", false, p, move |_, _, cx| {
                            st_lim.update(cx, |st, cx| {
                                st.cycle_speed_limit();
                                st.modal = ActiveModal::None;
                                cx.notify();
                            });
                        })),
                )
                .into_any_element()
        }
        ActiveModal::AddUrl {
            url,
            filename,
            expected_sha256,
            shrink_in_place,
            verify_sha256,
            focused,
            error,
        } => {
            let st_f_url = state.clone();
            let f_url = focus.clone();
            let st_p_url = state.clone();
            let f_p_url = focus.clone();
            let st_c_url = state.clone();

            let st_f_name = state.clone();
            let f_name = focus.clone();
            let st_p_name = state.clone();
            let f_p_name = focus.clone();
            let st_c_name = state.clone();

            let st_f_sha = state.clone();
            let f_sha = focus.clone();
            let st_p_sha = state.clone();
            let f_p_sha = focus.clone();
            let st_c_sha = state.clone();

            let st_chk_shrink = state.clone();
            let st_chk_verify = state.clone();
            let st_ok = state.clone();
            let st_cancel = state.clone();

            v_flex()
                .absolute()
                .top(px(72.0))
                .left(px(260.0))
                .right(px(260.0))
                .p(px(18.0))
                .gap(px(10.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(p.border)
                .bg(p.card_bg)
                .child(
                    div()
                        .text_size(px(p.px_scaled(14.5)))
                        .text_color(p.text)
                        .child(s.add_download),
                )
                .child(sidebar_section_header("DOWNLOAD URL (HTTP / HTTPS / MAGNET)", p))
                .child(text_input_box(
                    "add-url-input",
                    url,
                    "https://example.com/file.zip or magnet:?xt=urn:btih:…",
                    *focused == AddField::Url,
                    p,
                    move |_, window, cx| {
                        st_f_url.update(cx, |st, cx| {
                            if let ActiveModal::AddUrl { focused, .. } = &mut st.modal {
                                *focused = AddField::Url;
                            }
                            cx.notify();
                        });
                        f_url.focus(window, cx);
                    },
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            st_p_url.update(cx, |st, cx| {
                                if let ActiveModal::AddUrl { url, focused, error, .. } = &mut st.modal {
                                    *url = clip;
                                    *focused = AddField::Url;
                                    *error = None;
                                }
                                cx.notify();
                            });
                        }
                        f_p_url.focus(window, cx);
                    },
                    move |_, _, cx| {
                        st_c_url.update(cx, |st, cx| {
                            if let ActiveModal::AddUrl { url, error, .. } = &mut st.modal {
                                url.clear();
                                *error = None;
                            }
                            cx.notify();
                        });
                    },
                ))
                .child(sidebar_section_header("SAVE AS FILENAME (OPTIONAL)", p))
                .child(text_input_box(
                    "add-name-input",
                    filename,
                    "Leave empty to auto-detect from URL",
                    *focused == AddField::Filename,
                    p,
                    move |_, window, cx| {
                        st_f_name.update(cx, |st, cx| {
                            if let ActiveModal::AddUrl { focused, .. } = &mut st.modal {
                                *focused = AddField::Filename;
                            }
                            cx.notify();
                        });
                        f_name.focus(window, cx);
                    },
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            st_p_name.update(cx, |st, cx| {
                                if let ActiveModal::AddUrl { filename, focused, .. } = &mut st.modal {
                                    *filename = clip;
                                    *focused = AddField::Filename;
                                }
                                cx.notify();
                            });
                        }
                        f_p_name.focus(window, cx);
                    },
                    move |_, _, cx| {
                        st_c_name.update(cx, |st, cx| {
                            if let ActiveModal::AddUrl { filename, .. } = &mut st.modal {
                                filename.clear();
                            }
                            cx.notify();
                        });
                    },
                ))
                .child(
                    h_flex()
                        .gap(px(14.0))
                        .child(checkbox_row(
                            "add-chk-shrink",
                            s.shrink_in_place,
                            *shrink_in_place,
                            p,
                            move |_, _, cx| {
                                st_chk_shrink.update(cx, |st, cx| {
                                    if let ActiveModal::AddUrl { shrink_in_place, .. } = &mut st.modal {
                                        *shrink_in_place = !*shrink_in_place;
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                        .child(checkbox_row(
                            "add-chk-verify",
                            s.verify_sha256,
                            *verify_sha256,
                            p,
                            move |_, _, cx| {
                                st_chk_verify.update(cx, |st, cx| {
                                    if let ActiveModal::AddUrl { verify_sha256, focused, .. } = &mut st.modal {
                                        *verify_sha256 = !*verify_sha256;
                                        if !*verify_sha256 && *focused == AddField::ExpectedSha256 {
                                            *focused = AddField::Url;
                                        }
                                    }
                                    cx.notify();
                                });
                            },
                        )),
                )
                .when(*verify_sha256, |el| {
                    el.child(sidebar_section_header("EXPECTED SHA-256 HEX (OPTIONAL)", p))
                        .child(text_input_box(
                            "add-sha-input",
                            expected_sha256,
                            "64-character SHA-256 digest",
                            *focused == AddField::ExpectedSha256,
                            p,
                            move |_, window, cx| {
                                st_f_sha.update(cx, |st, cx| {
                                    if let ActiveModal::AddUrl { focused, .. } = &mut st.modal {
                                        *focused = AddField::ExpectedSha256;
                                    }
                                    cx.notify();
                                });
                                f_sha.focus(window, cx);
                            },
                            move |_, window, cx| {
                                let clip = clipboard_text(cx);
                                if !clip.is_empty() {
                                    st_p_sha.update(cx, |st, cx| {
                                        if let ActiveModal::AddUrl { expected_sha256, focused, .. } = &mut st.modal {
                                            *expected_sha256 = clip;
                                            *focused = AddField::ExpectedSha256;
                                        }
                                        cx.notify();
                                    });
                                }
                                f_p_sha.focus(window, cx);
                            },
                            move |_, _, cx| {
                                st_c_sha.update(cx, |st, cx| {
                                    if let ActiveModal::AddUrl { expected_sha256, .. } = &mut st.modal {
                                        expected_sha256.clear();
                                    }
                                    cx.notify();
                                });
                            },
                        ))
                })
                .when(error.is_some(), |el| {
                    el.child(
                        div()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.danger)
                            .child(error.clone().unwrap_or_default()),
                    )
                })
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(p.px_scaled(11.0)))
                                .text_color(p.text_tertiary)
                                .child("Tab: next field • Ctrl+V: paste • Enter: start download"),
                        )
                        .child(
                            h_flex()
                                .gap(px(8.0))
                                .child(button("add-cancel", s.cancel, false, p, move |_, _, cx| {
                                    st_cancel.update(cx, |st, cx| {
                                        st.modal = ActiveModal::None;
                                        cx.notify();
                                    });
                                }))
                                .child(button("add-confirm", s.add_download, true, p, move |_, _, cx| {
                                    st_ok.update(cx, |st, cx| {
                                        st.submit_active_modal();
                                        cx.notify();
                                    });
                                })),
                        ),
                )
                .into_any_element()
        }
        ActiveModal::HotSwap { name, new_url, error, .. } => {
            let f_swap = focus.clone();
            let st_paste = state.clone();
            let f_paste = focus.clone();
            let st_clear = state.clone();
            let st_ok = state.clone();
            let st_cancel = state.clone();

            v_flex()
                .absolute()
                .top(px(96.0))
                .left(px(260.0))
                .right(px(260.0))
                .p(px(18.0))
                .gap(px(10.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(p.border)
                .bg(p.card_bg)
                .child(
                    div()
                        .text_size(px(p.px_scaled(14.5)))
                        .text_color(p.text)
                        .child(format!("{}: {name}", s.hot_swap_url)),
                )
                .child(
                    div()
                        .text_size(px(p.px_scaled(12.0)))
                        .text_color(p.text_secondary)
                        .child("Paste the fresh signed URL below to resume from the exact byte stopped at."),
                )
                .child(text_input_box(
                    "swap-url-input",
                    new_url,
                    "https://fresh-signed-cdn-url…",
                    true,
                    p,
                    move |_, window, cx| {
                        f_swap.focus(window, cx);
                    },
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            st_paste.update(cx, |st, cx| {
                                st.clear_active_input();
                                st.push_text(&clip);
                                cx.notify();
                            });
                        }
                        f_paste.focus(window, cx);
                    },
                    move |_, _, cx| {
                        st_clear.update(cx, |st, cx| {
                            st.clear_active_input();
                            cx.notify();
                        });
                    },
                ))
                .when(error.is_some(), |el| {
                    el.child(
                        div()
                            .text_size(px(p.px_scaled(11.5)))
                            .text_color(p.danger)
                            .child(error.clone().unwrap_or_default()),
                    )
                })
                .child(
                    h_flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(button("swap-cancel", s.cancel, false, p, move |_, _, cx| {
                            st_cancel.update(cx, |st, cx| {
                                st.modal = ActiveModal::None;
                                cx.notify();
                            });
                        }))
                        .child(button("swap-confirm", s.hot_swap_url, true, p, move |_, _, cx| {
                            st_ok.update(cx, |st, cx| {
                                st.submit_active_modal();
                                cx.notify();
                            });
                        })),
                )
                .into_any_element()
        }
    };

    vec![scrim, card]
}
