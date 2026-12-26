//! Live Inspector sub-tabs for torrents & active downloads:
//! `Files` (per-file progress, post-add `select-file` toggle, per-file **Watch** button),
//! `Peers` (IP:port, client tag, speed, progress %, flags), and `Trackers` (announce tiers + add).

use dm_core::{
    InspectorDetail, MotionPreset, TorrentFileEntry, format_bytes, format_speed,
    is_streamable_media,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px, uniform_list,
};
use rf_ui::{Icon, IconName};

use crate::engine::EngineCommand;
use crate::state::{AppState, InspectorTab};
use crate::theme::ThemePalette;
use crate::ui::InputBundle;
use crate::ui::widgets::{
    badge, button, h_flex, progress_bar, rf_input_row, row_icon_btn, tab_chip, v_flex,
};
use crate::ui::clipboard_text;

pub fn render_inspector_tab_strip(
    active: InspectorTab,
    preset: MotionPreset,
    p: &ThemePalette,
    state: Entity<AppState>,
) -> AnyElement {
    let mut strip = h_flex().gap(px(4.0));
    for tab in InspectorTab::ALL {
        let s = state.clone();
        strip = strip.child(tab_chip(
            format!("insp-tab-{}", tab.label()),
            tab.label(),
            active == tab,
            preset,
            p,
            move |_, _, cx| {
                s.update(cx, |st, cx| {
                    st.inspector_tab = tab;
                    st.sync_inspect_gid();
                    cx.notify();
                });
            },
        ));
    }
    strip.into_any_element()
}

pub fn render_files_tab(
    detail: Option<&InspectorDetail>,
    gid: &str,
    p: &ThemePalette,
    state: Entity<AppState>,
) -> AnyElement {
    let Some(detail) = detail.filter(|d| d.gid == gid) else {
        return div()
            .text_size(px(p.px_scaled(11.5)))
            .text_color(p.text_tertiary)
            .child("Loading file list…")
            .into_any_element();
    };
    if detail.files.is_empty() {
        return div()
            .text_size(px(p.px_scaled(11.5)))
            .text_color(p.text_tertiary)
            .child("No files reported yet.")
            .into_any_element();
    }

    let files = detail.files.clone();
    let count = files.len();
    let lp = p.clone();
    let gid_owned = gid.to_string();
    let all_snapshot: Vec<TorrentFileEntry> = files.clone();

    v_flex()
        .flex_1()
        .min_h_0()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(p.px_scaled(10.5)))
                .text_color(p.text_tertiary)
                .child(format!("{count} file(s) • Click checkbox to toggle; aria2 keeps already-allocated data.")),
        )
        .child(
            uniform_list(
                "insp-files-list",
                count,
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(f) = files.get(idx) else {
                            break;
                        };
                        let name = f.name();
                        let watchable = is_streamable_media(&name);
                        let hover = lp.hover;
                        let g_tog = gid_owned.clone();
                        let g_watch = gid_owned.clone();
                        let file_idx = f.index;
                        let st_tog = state.clone();
                        let st_watch = state.clone();
                        let snapshot_for_tog = all_snapshot.clone();

                        rows.push(
                            v_flex()
                                .id(SharedString::from(format!("if-row-{file_idx}")))
                                .w_full()
                                .h(px(46.0))
                                .px(px(6.0))
                                .py(px(4.0))
                                .gap(px(3.0))
                                .rounded(px(5.0))
                                .hover(move |s| s.bg(hover))
                                .child(
                                    h_flex()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("if-chk-{file_idx}")))
                                                .size(px(15.0))
                                                .flex_shrink_0()
                                                .rounded(px(3.5))
                                                .border_1()
                                                .border_color(if f.selected { lp.accent } else { lp.border })
                                                .bg(if f.selected { lp.accent } else { lp.content_bg })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_click(move |_, _, cx| {
                                                    let sel: Vec<String> = snapshot_for_tog
                                                        .iter()
                                                        .filter(|entry| {
                                                            if entry.index == file_idx {
                                                                !entry.selected
                                                            } else {
                                                                entry.selected
                                                            }
                                                        })
                                                        .map(|e| e.index.to_string())
                                                        .collect();
                                                    if !sel.is_empty() {
                                                        st_tog.read(cx).engine.send(
                                                            EngineCommand::UpdateSelectedFiles {
                                                                gid: g_tog.clone(),
                                                                select_file: sel.join(","),
                                                            },
                                                        );
                                                    }
                                                })
                                                .when(f.selected, |d| {
                                                    d.child(
                                                        Icon::new(IconName::Check)
                                                            .size(px(10.0))
                                                            .text_color(lp.accent_text),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(lp.px_scaled(11.5)))
                                                .text_color(if f.selected {
                                                    lp.text
                                                } else {
                                                    lp.text_tertiary
                                                })
                                                .child(name),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(10.5))
                                                .text_color(lp.text_tertiary)
                                                .child(format_bytes(f.length)),
                                        )
                                        .when(watchable, |el| {
                                            el.child(row_icon_btn(
                                                format!("if-watch-{file_idx}"),
                                                IconName::Video,
                                                "Watch this file",
                                                lp.accent,
                                                hover,
                                                move |_, _, cx| {
                                                    st_watch
                                                        .read(cx)
                                                        .watch_download(&g_watch, file_idx);
                                                },
                                            ))
                                        }),
                                )
                                .child(progress_bar(
                                    f.progress(),
                                    if f.is_complete() {
                                        lp.success
                                    } else {
                                        lp.accent
                                    },
                                    lp.divider,
                                    3.0,
                                )),
                        );
                    }
                    rows
                },
            )
            .flex_1()
            .h_full(),
        )
        .into_any_element()
}

pub fn render_peers_tab(detail: Option<&InspectorDetail>, gid: &str, p: &ThemePalette) -> AnyElement {
    let Some(detail) = detail.filter(|d| d.gid == gid) else {
        return div()
            .text_size(px(p.px_scaled(11.5)))
            .text_color(p.text_tertiary)
            .child("Polling swarm peers…")
            .into_any_element();
    };
    if detail.peers.is_empty() {
        return div()
            .text_size(px(p.px_scaled(11.5)))
            .text_color(p.text_tertiary)
            .child("No active peers connected.")
            .into_any_element();
    }

    let peers = detail.peers.clone();
    let count = peers.len();
    let lp = p.clone();
    v_flex()
        .flex_1()
        .min_h_0()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(p.px_scaled(10.5)))
                .text_color(p.text_tertiary)
                .child(format!("{count} connected peer(s)")),
        )
        .child(
            uniform_list(
                "insp-peers-list",
                count,
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(peer) = peers.get(idx) else {
                            break;
                        };
                        rows.push(
                            v_flex()
                                .w_full()
                                .h(px(40.0))
                                .px(px(6.0))
                                .py(px(3.0))
                                .border_b_1()
                                .border_color(lp.divider)
                                .gap(px(2.0))
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.0))
                                                .text_color(lp.text)
                                                .child(peer.addr.clone()),
                                        )
                                        .child(badge(
                                            if peer.seeder { "Seed" } else { "Leech" },
                                            if peer.seeder {
                                                lp.success
                                            } else {
                                                lp.text_secondary
                                            },
                                            lp.content_bg,
                                        )),
                                )
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .text_size(px(10.5))
                                        .text_color(lp.text_tertiary)
                                        .child(format!(
                                            "{} • {} • {:.0}%",
                                            peer.peer_id,
                                            peer.flags,
                                            peer.progress * 100.0
                                        ))
                                        .child(format!(
                                            "↓{} ↑{}",
                                            format_speed(peer.down_bps),
                                            format_speed(peer.up_bps)
                                        )),
                                ),
                        );
                    }
                    rows
                },
            )
            .flex_1()
            .h_full(),
        )
        .into_any_element()
}

pub fn render_trackers_tab(
    detail: Option<&InspectorDetail>,
    gid: &str,
    p: &ThemePalette,
    state: Entity<AppState>,
    inputs: InputBundle,
) -> AnyElement {
    let trackers = detail
        .filter(|d| d.gid == gid)
        .map(|d| d.trackers.clone())
        .unwrap_or_default();
    let i_p = inputs.insp_tracker.clone();
    let i_c = inputs.insp_tracker.clone();
    let i_add = inputs.insp_tracker.clone();
    let gid_add = gid.to_string();
    let lp = p.clone();
    let count = trackers.len();

    v_flex()
        .flex_1()
        .min_h_0()
        .gap(px(8.0))
        .child(rf_input_row(
            "insp-trk",
            &inputs.insp_tracker,
            p,
            move |_, window, cx| {
                let clip = clipboard_text(cx);
                if !clip.is_empty() {
                    i_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                }
            },
            move |_, window, cx| i_c.update(cx, |inp, cx| inp.set_value("", window, cx)),
        ))
        .child(button(
            "insp-trk-add",
            "Add Tracker(s)",
            Some(IconName::Plus),
            false,
            p,
            move |_, window, cx| {
                let val = i_add.read(cx).value().trim().to_string();
                if !val.is_empty() {
                    state.read(cx).engine.send(EngineCommand::AddTrackers {
                        gid: gid_add.clone(),
                        trackers: val,
                    });
                    i_add.update(cx, |inp, cx| inp.set_value("", window, cx));
                }
            },
        ))
        .child(if count == 0 {
            div()
                .text_size(px(11.5))
                .text_color(p.text_tertiary)
                .child("No trackers or HTTP mirrors reported.")
                .into_any_element()
        } else {
            uniform_list(
                "insp-trackers-list",
                count,
                move |range: std::ops::Range<usize>, _window, _cx| {
                    let mut rows = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(t) = trackers.get(idx) else {
                            break;
                        };
                        rows.push(
                            h_flex()
                                .w_full()
                                .h(px(28.0))
                                .px(px(6.0))
                                .gap(px(6.0))
                                .border_b_1()
                                .border_color(lp.divider)
                                .child(badge(
                                    if t.tier == 99 {
                                        "HTTP".to_string()
                                    } else {
                                        format!("T{}", t.tier)
                                    },
                                    lp.text_secondary,
                                    lp.content_bg,
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(lp.text_secondary)
                                        .child(t.url.clone()),
                                ),
                        );
                    }
                    rows
                },
            )
            .flex_1()
            .h_full()
            .into_any_element()
        })
        .into_any_element()
}
