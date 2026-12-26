//! Virtualized `.torrent` folder-tree picker modal backed by `uniform_list`
//! (handles 10,000+ file torrents smoothly at 120 FPS, modeled on `rustyfiles`'s `torrent_choice.rs`).

use dm_core::{MotionPreset, PieceOrder, TorrentMark, TorrentTree, format_bytes};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Entity, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, div, px, relative, uniform_list,
};
use rf_ui::{Icon, IconName};

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState};
use crate::theme::ThemePalette;
use crate::ui::motion_ui::MotionUi;
use crate::ui::widgets::{badge, button, choice_chip, glide_tab_btn, gliding_pill, h_flex, v_flex};

const ORDER_LAYOUT: [(PieceOrder, f32, f32); 3] = [
    (PieceOrder::SwarmRandom, 0.0, 122.0),
    (PieceOrder::SequentialPreview, 128.0, 134.0),
    (PieceOrder::SequentialFiles, 268.0, 118.0),
];

#[allow(clippy::too_many_arguments)]
pub fn render_torrent_picker(
    name: String,
    info_hash: String,
    magnet_uri: String,
    duplicate: bool,
    base64: String,
    tree: TorrentTree,
    piece_order: PieceOrder,
    error: Option<String>,
    preset: MotionPreset,
    motion_ui: &MotionUi,
    p: &ThemePalette,
    state: Entity<AppState>,
) -> AnyElement {
    let visible = tree.visible_rows();
    let row_count = visible.len();
    let chosen_count = tree.chosen().len();
    let total_count = tree.checked.len();
    let chosen_bytes = tree.chosen_bytes();
    let summary = format!("{chosen_count} / {total_count} • {}", format_bytes(chosen_bytes));

    let st_all = state.clone();
    let st_none = state.clone();
    let st_list = state.clone();
    let st_cancel = state.clone();
    let st_dl = state.clone();

    let lp = p.clone();
    let scroll_handle = motion_ui.torrent_tree.clone();
    let tt_probe = MotionUi::probe_uniform(
        &motion_ui.torrent_tree,
        &motion_ui.torrent_tree_track,
        preset,
        true,
    );
    let list_el = uniform_list(
        "torrent-tree-list",
        row_count,
        move |range: std::ops::Range<usize>, _window, _cx| {
            let mut rows = Vec::with_capacity(range.len());
            for r in range {
                let Some(&node_idx) = visible.get(r) else {
                    break;
                };
                let node = &tree.nodes[node_idx];
                let is_folder = node.is_folder();
                let is_open = tree.open[node_idx];
                let mark = tree.mark(node_idx);
                let on = mark != TorrentMark::None;
                let hover = lp.hover;

                let st_chev = st_list.clone();
                let st_row = st_list.clone();

                let checkbox = div()
                    .size(px(16.0))
                    .flex_shrink_0()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if on { lp.accent } else { lp.border })
                    .bg(if on { lp.accent } else { lp.content_bg })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(mark == TorrentMark::All, |d| {
                        d.child(Icon::new(IconName::Check).size(px(11.0)).text_color(lp.accent_text))
                    })
                    .when(mark == TorrentMark::Some, |d| {
                        d.child(Icon::new(IconName::Minus).size(px(11.0)).text_color(lp.accent_text))
                    });

                let chevron = div()
                    .id(SharedString::from(format!("tt-chev-{node_idx}")))
                    .size(px(18.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .when(is_folder, |d| {
                        d.hover(move |s| s.bg(hover))
                            .child(
                                Icon::new(if is_open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(px(13.0))
                                .text_color(lp.text_secondary),
                            )
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                st_chev.update(cx, |st, cx| {
                                    if let ActiveModal::TorrentPicker { tree, .. } = &mut st.modal {
                                        tree.toggle_open(node_idx);
                                    }
                                    cx.notify();
                                });
                            })
                    });

                rows.push(
                    h_flex()
                        .id(SharedString::from(format!("tt-row-{node_idx}")))
                        .w_full()
                        .h(px(30.0))
                        .pl(px(8.0 + 18.0 * node.depth as f32))
                        .pr(px(10.0))
                        .gap(px(8.0))
                        .rounded(px(5.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(move |_, _, cx| {
                            st_row.update(cx, |st, cx| {
                                if let ActiveModal::TorrentPicker { tree, error, .. } =
                                    &mut st.modal
                                {
                                    tree.toggle(node_idx);
                                    *error = None;
                                }
                                cx.notify();
                            });
                        })
                        .child(chevron)
                        .child(checkbox)
                        .child(
                            Icon::new(if is_folder {
                                IconName::Folder
                            } else {
                                IconName::File
                            })
                            .size(px(14.0))
                            .text_color(if is_folder {
                                lp.accent
                            } else {
                                lp.text_secondary
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(lp.px_scaled(12.0)))
                                .text_color(lp.text)
                                .child(node.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(lp.px_scaled(11.0)))
                                .text_color(lp.text_tertiary)
                                .child(format_bytes(node.bytes)),
                        ),
                );
            }
            rows
        },
    )
    .track_scroll(&scroll_handle)
    .flex_1()
    .h_full();

    v_flex()
        .id("tt-card")
        .w(px(740.0))
        .max_w(relative(0.94))
        .h(px(580.0))
        .max_h(relative(0.88))
        .p(px(16.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            v_flex()
                .gap(px(2.0))
                .child(
                    h_flex()
                        .gap(px(8.0))
                        .child(Icon::new(IconName::Magnet).size(px(16.0)).text_color(p.accent))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(p.px_scaled(15.0)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child(name.clone()),
                        )
                        .when(duplicate, |el| {
                            el.child(badge("Already in list", p.text, p.warning.opacity(0.32)))
                        })
                        .when(!magnet_uri.is_empty(), |el| {
                            let mag = magnet_uri.clone();
                            let st_copy = state.clone();
                            el.child(button(
                                "tt-copy-mag",
                                "Copy Magnet",
                                Some(IconName::Copy),
                                false,
                                p,
                                move |_, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(mag.clone()));
                                    st_copy.update(cx, |st, cx| {
                                        st.set_status_toast("Magnet link copied to clipboard");
                                        cx.notify();
                                    });
                                },
                            ))
                        }),
                )
                .child(
                    h_flex()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(p.px_scaled(12.0)))
                                .text_color(p.text_secondary)
                                .child("Select files to download (folders toggle all descendants)"),
                        )
                        .when(!info_hash.is_empty(), |el| {
                            let short: String = info_hash.chars().take(12).collect();
                            el.child(badge(
                                format!("btih:{short}…"),
                                p.text_tertiary,
                                p.content_bg,
                            ))
                        }),
                ),
        )
        .child(
            h_flex()
                .gap(px(6.0))
                .child(choice_chip("tt-all", "Select All", false, p, move |_, _, cx| {
                    st_all.update(cx, |st, cx| {
                        if let ActiveModal::TorrentPicker { tree, error, .. } = &mut st.modal {
                            tree.set_all(true);
                            *error = None;
                        }
                        cx.notify();
                    });
                }))
                .child(choice_chip("tt-none", "Select None", false, p, move |_, _, cx| {
                    st_none.update(cx, |st, cx| {
                        if let ActiveModal::TorrentPicker { tree, .. } = &mut st.modal {
                            tree.set_all(false);
                        }
                        cx.notify();
                    });
                }))
                .child(div().flex_1())
                .child(
                    div()
                        .text_size(px(p.px_scaled(11.5)))
                        .text_color(p.text_secondary)
                        .child(summary),
                ),
        )
        .child({
            let (po_idx, po_x, po_w) = ORDER_LAYOUT
                .iter()
                .enumerate()
                .find(|(_, (m, _, _))| *m == piece_order)
                .map_or((0, 0.0, 122.0), |(i, (_, x, w))| (i, *x, *w));
            let (px_pos, pw_pos) = motion_ui
                .tt_order
                .borrow_mut()
                .update_target(po_idx, po_x, po_w, preset);
            let mut strip = div()
                .relative()
                .w(px(386.0))
                .h(px(28.0))
                .flex_shrink_0()
                .child(gliding_pill(px_pos, pw_pos, p));
            for (mode, x, w) in ORDER_LAYOUT {
                let s = state.clone();
                strip = strip.child(glide_tab_btn(
                    format!("tt-po-{}", mode.label()),
                    mode.label(),
                    x,
                    w,
                    piece_order == mode,
                    11.5,
                    p,
                    move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            if let ActiveModal::TorrentPicker { piece_order, .. } = &mut st.modal {
                                *piece_order = mode;
                            }
                            cx.notify();
                        });
                    },
                ));
            }
            h_flex()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(p.px_scaled(11.0)))
                        .text_color(p.text_tertiary)
                        .child("Piece order:"),
                )
                .child(strip)
        })
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .p(px(6.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.content_bg)
                .child(list_el)
                .children(tt_probe),
        )
        .when(error.is_some(), |el| {
            el.child(
                div()
                    .text_size(px(p.px_scaled(11.5)))
                    .text_color(p.danger)
                    .child(error.unwrap_or_default()),
            )
        })
        .child(
            h_flex()
                .justify_end()
                .gap(px(8.0))
                .child(button("tt-cancel", "Cancel", None, false, p, move |_, _, cx| {
                    st_cancel.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                }))
                .child(button(
                    "tt-download",
                    "Download Selected",
                    Some(IconName::Download),
                    true,
                    p,
                    move |_, _, cx| {
                        let b64 = base64.clone();
                        let tname = name.clone();
                        st_dl.update(cx, |st, cx| {
                            if let ActiveModal::TorrentPicker {
                                tree,
                                piece_order,
                                error,
                                ..
                            } = &mut st.modal
                            {
                                if tree.chosen().is_empty() {
                                    *error = Some("Select at least one file.".into());
                                    cx.notify();
                                    return;
                                }
                                let select_file = tree.aria2_select_file_arg();
                                let sequential_queue: Vec<usize> = tree
                                    .order
                                    .iter()
                                    .filter(|&&orig| tree.checked[orig])
                                    .map(|&orig| orig + 1)
                                    .collect();
                                let dir = st.settings.default_download_dir.clone();
                                let order = *piece_order;
                                st.engine.send(EngineCommand::AddTorrent {
                                    base64: b64,
                                    name: tname,
                                    dir,
                                    select_file,
                                    piece_order: order,
                                    sequential_queue,
                                });
                                st.modal = ActiveModal::None;
                            }
                            cx.notify();
                        });
                    },
                )),
        )
        .into_any_element()
}
