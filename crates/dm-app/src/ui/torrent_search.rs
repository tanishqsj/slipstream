//! TorrDroid-style torrent search modal with category tabs (`All`, `Audio`, `Video`,
//! `Ebook`, `Software`, `Game`), sort chips (`Relevance`, `Size`, `Seeders`), and virtualized
//! `uniform_list` results backed by Internet Archive (built-in) + optional user Torznab indexers.

use std::time::Duration;

use dm_core::{MotionPreset, TorrentCategory, TorrentSearchResult, TorrentSort, format_bytes};
use gpui::{
    Animation, AnimationExt, AnyElement, Entity, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, px,
    relative, uniform_list,
};
use rf_ui::{Icon, IconName};

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState};
use crate::theme::ThemePalette;
use crate::ui::motion_ui::MotionUi;
use crate::ui::widgets::{badge, button, glide_tab_btn, gliding_pill, h_flex, rf_input_row, v_flex};
use crate::ui::{InputBundle, clipboard_text};

const CAT_LAYOUT: [(TorrentCategory, f32, f32); 6] = [
    (TorrentCategory::All, 0.0, 44.0),
    (TorrentCategory::Audio, 50.0, 58.0),
    (TorrentCategory::Video, 114.0, 58.0),
    (TorrentCategory::Ebook, 178.0, 60.0),
    (TorrentCategory::Software, 244.0, 76.0),
    (TorrentCategory::Game, 326.0, 60.0),
];

const SORT_LAYOUT: [(TorrentSort, f32, f32); 3] = [
    (TorrentSort::Relevance, 0.0, 80.0),
    (TorrentSort::Size, 85.0, 54.0),
    (TorrentSort::Seeders, 144.0, 68.0),
];

fn category_icon(cat: TorrentCategory) -> IconName {
    match cat {
        TorrentCategory::Audio => IconName::Music,
        TorrentCategory::Video => IconName::FileVideoCamera,
        TorrentCategory::Ebook => IconName::FileText,
        TorrentCategory::Software => IconName::Package,
        TorrentCategory::Game => IconName::Cpu,
        TorrentCategory::All => IconName::Magnet,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_torrent_search(
    results: Vec<TorrentSearchResult>,
    category: TorrentCategory,
    sort: TorrentSort,
    loading: bool,
    loading_more: bool,
    has_more: bool,
    error: Option<String>,
    has_torznab: bool,
    preset: MotionPreset,
    motion_ui: &MotionUi,
    p: &ThemePalette,
    state: Entity<AppState>,
    inputs: InputBundle,
) -> AnyElement {
    let total_found = results.len();
    let i_paste = inputs.tor_query.clone();
    let i_clear = inputs.tor_query.clone();
    let i_go = inputs.tor_query.clone();
    let st_go = state.clone();
    let st_more = state.clone();
    let st_upload = state.clone();
    let st_mag = state.clone();
    let st_close = state.clone();

    let (cat_idx, cat_x, cat_w) = CAT_LAYOUT
        .iter()
        .enumerate()
        .find(|(_, (c, _, _))| *c == category)
        .map_or((0, 0.0, 44.0), |(i, (_, x, w))| (i, *x, *w));
    let (cp_x, cp_w) = motion_ui
        .ts_cat
        .borrow_mut()
        .update_target(cat_idx, cat_x, cat_w, preset);
    let mut cat_strip = div()
        .relative()
        .w(px(386.0))
        .h(px(28.0))
        .flex_shrink_0()
        .child(gliding_pill(cp_x, cp_w, p));
    for (cat, x, w) in CAT_LAYOUT {
        let st_cat = state.clone();
        let i_cat = inputs.tor_query.clone();
        let mu = motion_ui.clone();
        cat_strip = cat_strip.child(glide_tab_btn(
            format!("ts-cat-{}", cat.label()),
            cat.label(),
            x,
            w,
            category == cat,
            11.5,
            p,
            move |_, _, cx| {
                let q = i_cat.read(cx).value().to_string();
                mu.reset_torrent_search_scroll();
                st_cat.update(cx, |st, cx| {
                    st.tor_category = cat;
                    st.trigger_torrent_search(q);
                    cx.notify();
                });
            },
        ));
    }

    let (sort_idx, sort_x, sort_w) = SORT_LAYOUT
        .iter()
        .enumerate()
        .find(|(_, (s, _, _))| *s == sort)
        .map_or((0, 0.0, 80.0), |(i, (_, x, w))| (i, *x, *w));
    let (sp_x, sp_w) = motion_ui
        .ts_sort
        .borrow_mut()
        .update_target(sort_idx, sort_x, sort_w, preset);
    let mut sort_strip = div()
        .relative()
        .w(px(212.0))
        .h(px(28.0))
        .flex_shrink_0()
        .child(gliding_pill(sp_x, sp_w, p));
    for (s_mode, x, w) in SORT_LAYOUT {
        let st_s = state.clone();
        let mu = motion_ui.clone();
        sort_strip = sort_strip.child(glide_tab_btn(
            format!("ts-sort-{}", s_mode.label()),
            s_mode.label(),
            x,
            w,
            sort == s_mode,
            11.5,
            p,
            move |_, _, cx| {
                mu.reset_torrent_search_scroll();
                st_s.update(cx, |st, cx| {
                    st.set_torrent_sort(s_mode);
                    cx.notify();
                });
            },
        ));
    }

    let body: AnyElement = if loading {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .child(Icon::pulsing(IconName::LoaderCircle, px(22.0), p.accent))
            .child(
                div()
                    .text_size(px(p.px_scaled(12.5)))
                    .text_color(p.text_secondary)
                    .child(format!("Searching {}…", category.label())),
            )
            .into_any_element()
    } else if results.is_empty() {
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .child(Icon::new(IconName::Search).size(px(24.0)).text_color(p.text_tertiary))
            .child(
                div()
                    .text_size(px(p.px_scaled(12.5)))
                    .text_color(p.text_tertiary)
                    .child(if let Some(err) = error.clone() {
                        err
                    } else {
                        "No torrents found. Try a broader query or switch categories.".to_string()
                    }),
            )
            .into_any_element()
    } else {
        let count = results.len();
        let lp = p.clone();
        let st_list = state.clone();
        let scroll_handle = motion_ui.torrent_search.clone();
        let probe = MotionUi::probe_uniform(
            &motion_ui.torrent_search,
            &motion_ui.torrent_search_track,
            preset,
            true,
        );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(
                uniform_list(
                    "torrent-search-list",
                    count,
                    move |range: std::ops::Range<usize>, _window, _cx| {
                let mut rows = Vec::with_capacity(range.len());
                for idx in range {
                    let Some(item) = results.get(idx) else {
                        break;
                    };
                    let hover = lp.hover;
                    let dl_url = item.download_url.clone();
                    let dl_name = item.title.clone();
                    let st_dl = st_list.clone();

                    let mut meta_parts = vec![item.source.clone()];
                    if let Some(creator) = item.creator.as_deref().filter(|s| !s.trim().is_empty()) {
                        meta_parts.push(creator.to_string());
                    }
                    if let Some(s) = item.seeders {
                        let l = item.leechers.unwrap_or(0);
                        meta_parts.push(format!("▲ {s}  ▼ {l}"));
                    }
                    let meta_line = meta_parts.join(" • ");
                    let size_label = if item.size_bytes > 0 {
                        format_bytes(item.size_bytes)
                    } else {
                        "—".to_string()
                    };

                    rows.push(
                        h_flex()
                            .id(SharedString::from(format!("ts-row-{idx}")))
                            .w_full()
                            .h(px(58.0))
                            .px(px(12.0))
                            .gap(px(10.0))
                            .border_b_1()
                            .border_color(lp.divider)
                            .hover(move |s| s.bg(hover))
                            .child(
                                Icon::new(category_icon(item.category))
                                    .size(px(16.0))
                                    .text_color(lp.accent),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.0))
                                    .child(
                                        h_flex()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(lp.px_scaled(12.5)))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(lp.text)
                                                    .child(item.title.clone()),
                                            )
                                            .child(badge(
                                                item.category.label(),
                                                lp.text_secondary,
                                                lp.card_bg,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(lp.px_scaled(11.0)))
                                            .text_color(lp.text_tertiary)
                                            .child(meta_line),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(74.0))
                                    .flex_shrink_0()
                                    .text_right()
                                    .text_size(px(lp.px_scaled(11.5)))
                                    .text_color(lp.text_secondary)
                                    .child(size_label),
                            )
                            .child(button(
                                format!("ts-dl-{idx}"),
                                if item.is_magnet { "Magnet" } else { "Download" },
                                Some(IconName::Download),
                                true,
                                &lp,
                                move |_, _, cx| {
                                    st_dl.read(cx).engine.send(EngineCommand::FetchTorrentUrl {
                                        url: dl_url.clone(),
                                        fallback_name: dl_name.clone(),
                                    });
                                },
                            )),
                    );
                }
                rows
            },
        )
        .track_scroll(&scroll_handle)
        .flex_1()
        .h_full(),
            )
            .children(probe)
            .into_any_element()
    };

    v_flex()
        .id("ts-card")
        .w(px(940.0))
        .max_w(relative(0.95))
        .h(px(620.0))
        .max_h(relative(0.90))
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
            h_flex()
                .justify_between()
                .child(
                    h_flex()
                        .gap(px(8.0))
                        .child(Icon::new(IconName::Magnet).size(px(16.0)).text_color(p.accent))
                        .child(
                            div()
                                .text_size(px(p.px_scaled(15.0)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text)
                                .child("Torrent Search"),
                        )
                        .child(badge(
                            if has_torznab {
                                "Archive.org + Torznab"
                            } else {
                                "Internet Archive"
                            },
                            p.text_secondary,
                            p.content_bg,
                        )),
                )
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .child(button(
                            "ts-upload",
                            "Upload .torrent",
                            Some(IconName::Upload),
                            false,
                            p,
                            move |_, _, cx| {
                                let st = st_upload.read(cx);
                                st.engine.send(EngineCommand::PickTorrentFile { hwnd: st.window_hwnd });
                            },
                        ))
                        .child(button(
                            "ts-paste-mag",
                            "Paste Magnet",
                            Some(IconName::Link),
                            false,
                            p,
                            move |_, _, cx| {
                                let clip = clipboard_text(cx);
                                st_mag.update(cx, |st, cx| {
                                    st.submit_pasted_magnet(clip);
                                    cx.notify();
                                });
                            },
                        ))
                        .child(button("ts-close", "Close", None, false, p, move |_, _, cx| {
                            st_close.update(cx, |st, cx| {
                                st.modal = ActiveModal::None;
                                cx.notify();
                            });
                        })),
                ),
        )
        .child(
            h_flex()
                .gap(px(8.0))
                .child(
                    div().flex_1().min_w_0().child(rf_input_row(
                        "ts-q",
                        &inputs.tor_query,
                        p,
                        move |_, window, cx| {
                            let clip = clipboard_text(cx);
                            if !clip.is_empty() {
                                i_paste.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                            }
                        },
                        move |_, window, cx| {
                            i_clear.update(cx, |inp, cx| inp.set_value("", window, cx));
                        },
                    )),
                )
                .child(button(
                    "ts-go",
                    "Search",
                    Some(IconName::Search),
                    true,
                    p,
                    move |_, _, cx| {
                        let q = i_go.read(cx).value().to_string();
                        st_go.update(cx, |st, cx| {
                            st.trigger_torrent_search(q);
                            cx.notify();
                        });
                    },
                )),
        )
        .child(
            h_flex()
                .justify_between()
                .gap(px(10.0))
                .child(cat_strip)
                .child(sort_strip),
        )
        .child({
            let body_box = div()
                .relative()
                .flex_1()
                .min_h_0()
                .rounded(px(8.0))
                .border_1()
                .border_color(p.border)
                .bg(p.content_bg)
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(body);
            if preset.is_enabled() {
                let ms = preset.reveal_ms().max(150);
                body_box
                    .with_animation(
                        ("ts-body-fade", (category as usize) * 8 + (sort as usize)),
                        Animation::new(Duration::from_millis(ms))
                            .with_easing(move |t| preset.ease_spatial(t)),
                        |el, t| el.opacity(0.45 + 0.55 * t.clamp(0.0, 1.0)).top(px(5.0 * (1.0 - t))),
                    )
                    .into_any_element()
            } else {
                body_box.into_any_element()
            }
        })
        .child(
            h_flex()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(p.px_scaled(11.0)))
                        .text_color(p.text_tertiary)
                        .child(format!(
                            "{total_found} result(s) • Built-in: Internet Archive. Configure Torznab / Prowlarr / Jackett in Options → Browser & rustyfiles."
                        )),
                )
                .child(if loading_more {
                    badge("Loading more…", p.accent, p.selection).into_any_element()
                } else if has_more {
                    button("ts-load-more", "Load More", Some(IconName::Plus), false, p, move |_, _, cx| {
                        st_more.update(cx, |st, cx| {
                            st.load_more_torrents();
                            cx.notify();
                        });
                    })
                    .into_any_element()
                } else {
                    div().into_any_element()
                }),
        )
        .into_any_element()
}
