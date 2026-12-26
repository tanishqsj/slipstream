//! Modals built with `rf-ui`'s real `InputState` text fields and Fluent pill toggles:
//! - Command Palette / Quick Paste (`Ctrl+K`)
//! - Add Download (`Ctrl+N`)
//! - Hot-Swap Expired URL
//! - 5-tab IDM-style **Options Dialog** (`General`, `Connection`, `Post-Process`, `Interface`, `Browser & rustyfiles`)
//! - Keyboard Shortcuts & About Slipstream dialogs

use dm_core::{
    BtEncryption, MotionPreset, PieceOrder, ThemeMode, TorrentCategory, TorrentSearchResult,
    TorrentSort, WindowMaterial, format_speed,
};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, div, hsla, px, relative,
};
use rf_ui::IconName;
use std::time::Duration;

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState, OptionsTab};
use crate::theme::ThemePalette;
use crate::ui::motion_ui::MotionUi;
use crate::ui::widgets::{
    button, choice_chip, glide_tab_btn, gliding_pill, h_flex, key_chip, rf_input_row, switch_row,
    v_flex,
};
use crate::ui::{InputBundle, clipboard_text, clipboard_url};

#[derive(Clone)]
pub struct TorrentSearchSnapshot {
    pub results: Vec<TorrentSearchResult>,
    pub category: TorrentCategory,
    pub sort: TorrentSort,
    pub loading: bool,
    pub loading_more: bool,
    pub has_more: bool,
    pub error: Option<String>,
    pub has_torznab: bool,
}

pub fn render_modal(
    modal: &ActiveModal,
    p: &ThemePalette,
    s: dm_core::Strings,
    state: Entity<AppState>,
    inputs: InputBundle,
    motion_ui: &MotionUi,
    settings_snapshot: &dm_core::AppSettings,
    torrent_search: TorrentSearchSnapshot,
    linked_to_rustyfiles: bool,
    config_dir_display: &str,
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

    let preset = settings_snapshot.motion_preset;
    let eff_motion = if dm_win32::system_animations_enabled() {
        preset
    } else {
        MotionPreset::Off
    };
    let modal_key: u8 = match modal {
        ActiveModal::None => 0,
        ActiveModal::CommandPalette { .. } => 1,
        ActiveModal::AddUrl { .. } => 2,
        ActiveModal::HotSwap { .. } => 3,
        ActiveModal::TorrentPicker { .. } => 7,
        ActiveModal::FetchingMagnet { .. } => 9,
        ActiveModal::TorrentSearch => 8,
        ActiveModal::Options { .. } => 4,
        ActiveModal::Shortcuts => 5,
        ActiveModal::About => 6,
    };
    let card = match modal {
        ActiveModal::None => unreachable!(),
        ActiveModal::CommandPalette { error } => {
            render_palette(error.clone(), p, s, state, inputs)
        }
        ActiveModal::AddUrl {
            shrink_in_place,
            verify_sha256,
            error,
        } => render_add_url(*shrink_in_place, *verify_sha256, error.clone(), p, s, eff_motion, state, inputs),
        ActiveModal::HotSwap { id, name, error } => {
            render_hot_swap(id.clone(), name.clone(), error.clone(), p, s, state, inputs)
        }
        ActiveModal::TorrentPicker {
            name,
            info_hash,
            magnet_uri,
            duplicate,
            base64,
            tree,
            piece_order,
            error,
        } => crate::ui::torrent_tree::render_torrent_picker(
            name.clone(),
            info_hash.clone(),
            magnet_uri.clone(),
            *duplicate,
            base64.clone(),
            tree.clone(),
            *piece_order,
            error.clone(),
            eff_motion,
            motion_ui,
            p,
            state,
        ),
        ActiveModal::FetchingMagnet { gid, magnet } => {
            let st_cancel = state;
            let cancel_gid = gid.clone();
            let short_mag = dm_core::short_source_label(magnet, 60);
            v_flex()
                .id("mag-card")
                .w(px(480.0))
                .max_w(relative(0.92))
                .p(px(18.0))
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
                        .gap(px(8.0))
                        .child(rf_ui::Icon::pulsing(IconName::LoaderCircle, px(16.0), p.accent))
                        .child(
                            div()
                                .text_size(px(p.px_scaled(14.5)))
                                .text_color(p.text)
                                .child("Fetching magnet metadata…"),
                        ),
                )
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(p.text_secondary)
                        .child(short_mag),
                )
                .child(
                    h_flex().justify_end().child(button(
                        "mag-cancel",
                        "Cancel",
                        None,
                        false,
                        p,
                        move |_, _, cx| {
                            let g = cancel_gid.clone();
                            st_cancel.update(cx, |st, cx| {
                                st.engine.send(EngineCommand::CancelMagnetMetadata { gid: g });
                                st.modal = ActiveModal::None;
                                cx.notify();
                            });
                        },
                    )),
                )
                .into_any_element()
        }
        ActiveModal::TorrentSearch => crate::ui::torrent_search::render_torrent_search(
            torrent_search.results,
            torrent_search.category,
            torrent_search.sort,
            torrent_search.loading,
            torrent_search.loading_more,
            torrent_search.has_more,
            torrent_search.error,
            torrent_search.has_torznab,
            eff_motion,
            motion_ui,
            p,
            state,
            inputs,
        ),
        ActiveModal::Options { tab } => render_options(
            *tab,
            eff_motion,
            motion_ui,
            p,
            state,
            inputs,
            settings_snapshot,
            linked_to_rustyfiles,
            config_dir_display,
        ),
        ActiveModal::Shortcuts => render_shortcuts(p, state),
        ActiveModal::About => render_about(p, state, linked_to_rustyfiles),
    };

    let frame = div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(px(20.0))
        .child(card);
    let animated_card: AnyElement = if eff_motion.is_enabled() {
        let ms = eff_motion.reveal_ms().max(130);
        frame
            .with_animation(
                ("modal-pop", modal_key as usize),
                Animation::new(Duration::from_millis(ms)).with_easing(move |t| eff_motion.ease_spatial(t)),
                move |el, t| el.opacity(t.clamp(0.0, 1.0)).mt(px(16.0 * (1.0 - t))),
            )
            .into_any_element()
    } else {
        frame.into_any_element()
    };

    vec![scrim, animated_card]
}

fn section_label(text: &'static str, p: &ThemePalette) -> impl IntoElement {
    div()
        .text_size(px(p.px_scaled(10.5)))
        .text_color(p.text_tertiary)
        .child(text)
}

fn render_palette(
    error: Option<String>,
    p: &ThemePalette,
    s: dm_core::Strings,
    state: Entity<AppState>,
    inputs: InputBundle,
) -> AnyElement {
    let i_paste = inputs.pal.clone();
    let i_clear = inputs.pal.clone();
    let st_go = state.clone();
    let i_go = inputs.pal.clone();
    let st_full = state.clone();
    let i_full_src = inputs.pal.clone();
    let i_full_dst = inputs.add_url.clone();
    let i_full_bundle = inputs.clone();
    let st_opt = state.clone();
    let i_opt = inputs.clone();
    let st_close = state;

    v_flex()
        .id("pal-card")
        .w(px(620.0))
        .max_w(relative(0.92))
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
                .child(div().text_size(px(p.px_scaled(14.0))).text_color(p.text).child(s.search_or_paste))
                .child(key_chip("Esc", p)),
        )
        .child(rf_input_row(
            "pal",
            &inputs.pal,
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
        ))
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
                .gap(px(6.0))
                .child(button("pal-go", s.add_download, Some(IconName::Download), true, p, move |_, _, cx| {
                    let val = i_go.read(cx).value().to_string();
                    st_go.update(cx, |st, cx| {
                        let trimmed = val.trim().to_string();
                        if dm_core::is_supported_url(&trimmed) {
                            st.submit_add_url(trimmed, String::new(), String::new(), st.settings.default_shrink_in_place, st.settings.default_verify_sha256);
                        } else {
                            st.modal = ActiveModal::CommandPalette {
                                error: Some("Paste a full http://, https://, or magnet:? link.".into()),
                            };
                        }
                        cx.notify();
                    });
                }))
                .child(button("pal-full", "Full Options…", Some(IconName::Plus), false, p, move |_, window, cx| {
                    let existing = i_full_src.read(cx).value().to_string();
                    let clip = clipboard_url(cx);
                    let target = if dm_core::is_supported_url(&existing) { existing } else { clip };
                    if !target.is_empty() {
                        i_full_dst.update(cx, |inp, cx| inp.set_value(target, window, cx));
                    }
                    st_full.update(cx, |st, cx| {
                        st.open_add_modal(String::new());
                        cx.notify();
                    });
                    i_full_bundle.focus_add_url(window, cx);
                }))
                .child(button("pal-opts", "Options…", Some(IconName::Settings), false, p, move |_, window, cx| {
                    st_opt.update(cx, |st, cx| {
                        i_opt.sync_from_settings(&st.settings, window, cx);
                        st.open_options(OptionsTab::General);
                        cx.notify();
                    });
                }))
                .child(button("pal-cancel", s.cancel, None, false, p, move |_, _, cx| {
                    st_close.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                })),
        )
        .into_any_element()
}

fn render_add_url(
    shrink_in_place: bool,
    verify_sha256: bool,
    error: Option<String>,
    p: &ThemePalette,
    s: dm_core::Strings,
    preset: MotionPreset,
    state: Entity<AppState>,
    inputs: InputBundle,
) -> AnyElement {
    let i_url_p = inputs.add_url.clone();
    let i_url_c = inputs.add_url.clone();
    let i_name_p = inputs.add_name.clone();
    let i_name_c = inputs.add_name.clone();
    let i_sha_p = inputs.add_sha.clone();
    let i_sha_c = inputs.add_sha.clone();

    let st_chk_s = state.clone();
    let st_chk_v = state.clone();
    let st_upload = state.clone();
    let st_mag = state.clone();
    let st_ok = state.clone();
    let i_ok = inputs.clone();
    let st_cancel = state;

    v_flex()
        .id("add-card")
        .w(px(640.0))
        .max_w(relative(0.92))
        .max_h(relative(0.90))
        .p(px(18.0))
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
                .gap(px(8.0))
                .child(div().text_size(px(p.px_scaled(15.0))).text_color(p.text).child(s.add_download))
                .child(
                    h_flex()
                        .gap(px(6.0))
                        .child(button("add-upload-tor", "Upload .torrent", Some(IconName::Upload), false, p, move |_, _, cx| {
                            let st = st_upload.read(cx);
                            st.engine.send(EngineCommand::PickTorrentFile { hwnd: st.window_hwnd });
                        }))
                        .child(button("add-paste-mag", "Paste Magnet", Some(IconName::Link), false, p, move |_, _, cx| {
                            let clip = clipboard_text(cx);
                            st_mag.update(cx, |st, cx| {
                                st.submit_pasted_magnet(clip);
                                cx.notify();
                            });
                        })),
                ),
        )
        .child(section_label("DOWNLOAD URL (HTTP / HTTPS / MAGNET / .TORRENT PATH)", p))
        .child(rf_input_row(
            "add-url",
            &inputs.add_url,
            p,
            move |_, window, cx| {
                let clip = clipboard_text(cx);
                if !clip.is_empty() {
                    i_url_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                }
            },
            move |_, window, cx| {
                i_url_c.update(cx, |inp, cx| inp.set_value("", window, cx));
            },
        ))
        .child(section_label("SAVE AS FILENAME (OPTIONAL)", p))
        .child(rf_input_row(
            "add-name",
            &inputs.add_name,
            p,
            move |_, window, cx| {
                let clip = clipboard_text(cx);
                if !clip.is_empty() {
                    i_name_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                }
            },
            move |_, window, cx| {
                i_name_c.update(cx, |inp, cx| inp.set_value("", window, cx));
            },
        ))
        .child(switch_row(
            "add-sw-shrink",
            s.shrink_in_place,
            Some("Extract ZIP archives in place without needing 2× free disk space"),
            shrink_in_place,
            preset,
            p,
            move |_, _, cx| {
                st_chk_s.update(cx, |st, cx| {
                    if let ActiveModal::AddUrl { shrink_in_place, .. } = &mut st.modal {
                        *shrink_in_place = !*shrink_in_place;
                    }
                    cx.notify();
                });
            },
        ))
        .child(switch_row(
            "add-sw-sha",
            s.verify_sha256,
            Some("Verify file digest after completion (uses native aria2 checksum when 64-hex)"),
            verify_sha256,
            preset,
            p,
            move |_, _, cx| {
                st_chk_v.update(cx, |st, cx| {
                    if let ActiveModal::AddUrl { verify_sha256, .. } = &mut st.modal {
                        *verify_sha256 = !*verify_sha256;
                    }
                    cx.notify();
                });
            },
        ))
        .when(verify_sha256, |el| {
            el.child(section_label("EXPECTED SHA-256 HEX", p)).child(rf_input_row(
                "add-sha",
                &inputs.add_sha,
                p,
                move |_, window, cx| {
                    let clip = clipboard_text(cx);
                    if !clip.is_empty() {
                        i_sha_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                    }
                },
                move |_, window, cx| {
                    i_sha_c.update(cx, |inp, cx| inp.set_value("", window, cx));
                },
            ))
        })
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
                .child(button("add-cancel", s.cancel, None, false, p, move |_, _, cx| {
                    st_cancel.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                }))
                .child(button("add-ok", s.add_download, Some(IconName::Download), true, p, move |_, window, cx| {
                    let url = i_ok.add_url.read(cx).value().to_string();
                    let name = i_ok.add_name.read(cx).value().to_string();
                    let sha = i_ok.add_sha.read(cx).value().to_string();
                    let ok = {
                        let mut res = false;
                        st_ok.update(cx, |st, cx| {
                            let (sip, vsha) = match st.modal {
                                ActiveModal::AddUrl { shrink_in_place, verify_sha256, .. } => (shrink_in_place, verify_sha256),
                                _ => (false, false),
                            };
                            res = st.submit_add_url(url, name, sha, sip, vsha);
                            cx.notify();
                        });
                        res
                    };
                    if ok {
                        i_ok.add_url.update(cx, |inp, cx| inp.set_value("", window, cx));
                        i_ok.add_name.update(cx, |inp, cx| inp.set_value("", window, cx));
                        i_ok.add_sha.update(cx, |inp, cx| inp.set_value("", window, cx));
                    }
                })),
        )
        .into_any_element()
}

fn render_hot_swap(
    id: String,
    name: String,
    error: Option<String>,
    p: &ThemePalette,
    s: dm_core::Strings,
    state: Entity<AppState>,
    inputs: InputBundle,
) -> AnyElement {
    let i_p = inputs.swap_url.clone();
    let i_c = inputs.swap_url.clone();
    let i_ok = inputs.swap_url.clone();
    let st_ok = state.clone();
    let st_cancel = state;

    v_flex()
        .id("swap-card")
        .w(px(580.0))
        .max_w(relative(0.92))
        .p(px(18.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(p.px_scaled(14.5))).text_color(p.text).child(format!("{}: {name}", s.hot_swap_url)))
        .child(div().text_size(px(p.px_scaled(12.0))).text_color(p.text_secondary).child("Enter a fresh signed CDN URL to resume from the exact byte stopped at."))
        .child(rf_input_row(
            "swap-url",
            &inputs.swap_url,
            p,
            move |_, window, cx| {
                let clip = clipboard_text(cx);
                if !clip.is_empty() {
                    i_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                }
            },
            move |_, window, cx| {
                i_c.update(cx, |inp, cx| inp.set_value("", window, cx));
            },
        ))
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
                .child(button("swap-cancel", s.cancel, None, false, p, move |_, _, cx| {
                    st_cancel.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                }))
                .child(button("swap-ok", s.hot_swap_url, Some(IconName::RotateCw), true, p, move |_, window, cx| {
                    let fresh = i_ok.read(cx).value().to_string();
                    let mut ok = false;
                    st_ok.update(cx, |st, cx| {
                        ok = st.submit_hot_swap(id.clone(), fresh);
                        cx.notify();
                    });
                    if ok {
                        i_ok.update(cx, |inp, cx| inp.set_value("", window, cx));
                    }
                })),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_options(
    tab: OptionsTab,
    eff_motion: MotionPreset,
    motion_ui: &MotionUi,
    p: &ThemePalette,
    state: Entity<AppState>,
    inputs: InputBundle,
    cfg: &dm_core::AppSettings,
    linked: bool,
    config_dir_display: &str,
) -> AnyElement {
    const OPT_TABS: [(OptionsTab, &str, &str, f32, f32); 6] = [
        (OptionsTab::General, "opt-tab-gen", "General", 0.0, 74.0),
        (OptionsTab::Connection, "opt-tab-conn", "Connection", 80.0, 92.0),
        (OptionsTab::BitTorrent, "opt-tab-bt", "BitTorrent", 178.0, 84.0),
        (OptionsTab::PostProcess, "opt-tab-post", "File Types", 268.0, 82.0),
        (OptionsTab::Interface, "opt-tab-ui", "Interface", 356.0, 78.0),
        (OptionsTab::Integration, "opt-tab-int", "Browser & rustyfiles", 440.0, 146.0),
    ];
    let (tab_idx, tx, tw) = OPT_TABS
        .iter()
        .enumerate()
        .find(|(_, (t, _, _, _, _))| *t == tab)
        .map_or((0, 0.0, 74.0), |(i, (_, _, _, x, w))| (i, *x, *w));
    let (pill_x, pill_w) = motion_ui
        .opt_tab
        .borrow_mut()
        .update_target(tab_idx, tx, tw, eff_motion);

    let mut strip_inner = div()
        .relative()
        .w(px(586.0))
        .h(px(29.0))
        .flex_shrink_0()
        .child(gliding_pill(pill_x, pill_w, p));
    for (t, id, label, x, w) in OPT_TABS {
        let st_t = state.clone();
        let mu = motion_ui.clone();
        strip_inner = strip_inner.child(glide_tab_btn(id, label, x, w, tab == t, 11.5, p, move |_, _, cx| {
            mu.reset_options_body();
            st_t.update(cx, |st, cx| {
                st.modal = ActiveModal::Options { tab: t };
                cx.notify();
            });
        }));
    }
    let tab_strip = div()
        .w_full()
        .border_b_1()
        .border_color(p.divider)
        .pb(px(10.0))
        .child(strip_inner);

    let body: AnyElement = match tab {
        OptionsTab::General => {
            let st_c = state.clone();
            let st_k = state.clone();
            let st_win = state.clone();
            let st_toast = state.clone();
            let st_sleep = state.clone();
            let st_sort = state.clone();
            let i_dir_p = inputs.opt_dir.clone();
            let i_dir_c = inputs.opt_dir.clone();
            let motion = cfg.motion_preset;
            v_flex()
                .gap(px(9.0))
                .child(section_label("DEFAULT DOWNLOAD FOLDER", p))
                .child(rf_input_row(
                    "opt-dir",
                    &inputs.opt_dir,
                    p,
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            i_dir_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                        }
                    },
                    move |_, window, cx| {
                        i_dir_c.update(cx, |inp, cx| inp.set_value("", window, cx));
                    },
                ))
                .child(section_label("MAX CONNECTIONS PER SERVER", p))
                .child(h_flex().gap(px(6.0)).children([1u32, 4, 8, 12, 16].into_iter().map(|n| {
                    let s = st_c.clone();
                    choice_chip(format!("opt-cn-{n}"), format!("{n}"), cfg.max_connections_per_server == n, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.max_connections_per_server = n;
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("MAX CONCURRENT DOWNLOADS", p))
                .child(h_flex().gap(px(6.0)).children([1u32, 3, 5, 8, 10].into_iter().map(|n| {
                    let s = st_k.clone();
                    choice_chip(format!("opt-par-{n}"), format!("{n}"), cfg.max_concurrent_downloads == n, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.max_concurrent_downloads = n;
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(switch_row("opt-sort", "Sort downloads by type", Some("Auto-route into Images, Videos, Documents, Compressed, Softwares, Games, and Torrents"), cfg.sort_by_type_folders, motion, p, move |_, _, cx| {
                    st_sort.update(cx, |st, cx| {
                        st.settings.sort_by_type_folders = !st.settings.sort_by_type_folders;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(switch_row("opt-sleep", "Block sleep while downloading", Some("SetThreadExecutionState active during transfers"), cfg.block_sleep, motion, p, move |_, _, cx| {
                    st_sleep.update(cx, |st, cx| {
                        st.settings.block_sleep = !st.settings.block_sleep;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(switch_row("opt-toast", "Action Center notifications", Some("Notify when downloads finish or signed links expire"), cfg.toast_notifications, motion, p, move |_, _, cx| {
                    st_toast.update(cx, |st, cx| {
                        st.settings.toast_notifications = !st.settings.toast_notifications;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(switch_row("opt-auto", "Start with Windows", Some("Off by default; removed cleanly by --uninstall"), cfg.start_with_windows, motion, p, move |_, _, cx| {
                    st_win.update(cx, |st, cx| {
                        st.settings.start_with_windows = !st.settings.start_with_windows;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .into_any_element()
        }
        OptionsTab::Connection => {
            let presets = [
                (0u64, "Unlimited"),
                (1_048_576, "1 MiB/s"),
                (2 * 1_048_576, "2 MiB/s"),
                (5 * 1_048_576, "5 MiB/s"),
                (10 * 1_048_576, "10 MiB/s"),
                (25 * 1_048_576, "25 MiB/s"),
            ];
            let i_ua_p = inputs.opt_ua.clone();
            let i_ua_c = inputs.opt_ua.clone();
            let i_px_p = inputs.opt_proxy.clone();
            let i_px_c = inputs.opt_proxy.clone();
            let s_optc = state.clone();
            let s_cache = state.clone();
            let s_sel = state.clone();
            let s_ret = state.clone();
            let motion = cfg.motion_preset;
            let cur_limit = if cfg.speed_limit_bps == 0 {
                "Unlimited".to_string()
            } else {
                format_speed(cfg.speed_limit_bps)
            };
            v_flex()
                .gap(px(8.0))
                .child(section_label("SPEED LIMITER", p))
                .child(div().text_size(px(12.0)).text_color(p.text_secondary).child(format!("Current limit: {cur_limit}")))
                .child(h_flex().gap(px(6.0)).children(presets.into_iter().map(|(bps, label)| {
                    let s = state.clone();
                    choice_chip(format!("opt-lim-{bps}"), label, cfg.speed_limit_bps == bps, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.set_speed_limit_bps(bps);
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("HTTP/FTP PIECE SELECTOR (NON-TORRENT)", p))
                .child(h_flex().gap(px(6.0)).children([
                    ("default", "Default"),
                    ("inorder", "In-Order"),
                    ("geom", "Geom"),
                    ("random", "Random"),
                ].into_iter().map(|(val, label)| {
                    let s = s_sel.clone();
                    choice_chip(format!("opt-sel-{val}"), label, cfg.stream_piece_selector == val, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.stream_piece_selector = val.to_string();
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("ARIA2C DISK CACHE & RETRIES", p))
                .child(h_flex().gap(px(6.0))
                    .children([16u32, 32, 64, 128].into_iter().map(|mb| {
                        let s = s_cache.clone();
                        choice_chip(format!("opt-dc-{mb}"), format!("{mb}M"), cfg.disk_cache_mb == mb, p, move |_, _, cx| {
                            s.update(cx, |st, cx| {
                                st.settings.disk_cache_mb = mb;
                                st.persist_settings();
                                cx.notify();
                            });
                        })
                    }))
                    .child(div().w(px(12.0)))
                    .children([(3u32, "3 tries"), (5, "5 tries"), (10, "10 tries"), (0, "∞ tries")].into_iter().map(|(n, label)| {
                        let s = s_ret.clone();
                        choice_chip(format!("opt-rt-{n}"), label, cfg.max_tries == n, p, move |_, _, cx| {
                            s.update(cx, |st, cx| {
                                st.settings.max_tries = n;
                                st.persist_settings();
                                cx.notify();
                            });
                        })
                    })),
                )
                .child(switch_row("opt-optc", "Optimize concurrent downloads", Some("aria2c auto-tunes concurrency from live throughput"), cfg.optimize_concurrent, motion, p, move |_, _, cx| {
                    s_optc.update(cx, |st, cx| {
                        st.settings.optimize_concurrent = !st.settings.optimize_concurrent;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(section_label("PROXY URL (HTTP / SOCKS5, OPTIONAL)", p))
                .child(rf_input_row(
                    "opt-proxy",
                    &inputs.opt_proxy,
                    p,
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            i_px_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                        }
                    },
                    move |_, window, cx| {
                        i_px_c.update(cx, |inp, cx| inp.set_value("", window, cx));
                    },
                ))
                .child(section_label("CUSTOM USER-AGENT (OPTIONAL)", p))
                .child(rf_input_row(
                    "opt-ua",
                    &inputs.opt_ua,
                    p,
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() {
                            i_ua_p.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                        }
                    },
                    move |_, window, cx| {
                        i_ua_c.update(cx, |inp, cx| inp.set_value("", window, cx));
                    },
                ))
                .into_any_element()
        }
        OptionsTab::BitTorrent => {
            let motion = cfg.motion_preset;
            let s_dht = state.clone();
            let s_dht6 = state.clone();
            let s_pex = state.clone();
            let s_mag = state.clone();
            let i_port_p = inputs.opt_bt_port.clone();
            let i_port_c = inputs.opt_bt_port.clone();
            let i_trk_p = inputs.opt_bt_trackers.clone();
            let i_trk_c = inputs.opt_bt_trackers.clone();
            v_flex()
                .gap(px(8.0))
                .child(section_label("DEFAULT PIECE ORDER (NEW TORRENTS)", p))
                .child(h_flex().gap(px(6.0)).children(PieceOrder::ALL.into_iter().map(|mode| {
                    let s = state.clone();
                    choice_chip(format!("bt-po-{}", mode.label()), mode.label(), cfg.default_piece_order == mode, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.default_piece_order = mode;
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("SEQUENTIAL PREVIEW HEAD WINDOW", p))
                .child(h_flex().gap(px(6.0)).children([8u32, 16, 32, 64].into_iter().map(|mb| {
                    let s = state.clone();
                    choice_chip(format!("bt-hd-{mb}"), format!("{mb} MiB"), cfg.sequential_head_mb == mb, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.sequential_head_mb = mb;
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("GLOBAL UPLOAD LIMIT", p))
                .child(h_flex().gap(px(6.0)).children([
                    (0u64, "Unlimited"),
                    (262_144, "256 KiB/s"),
                    (1_048_576, "1 MiB/s"),
                    (5 * 1_048_576, "5 MiB/s"),
                    (10 * 1_048_576, "10 MiB/s"),
                ].into_iter().map(|(bps, label)| {
                    let s = state.clone();
                    choice_chip(format!("bt-ul-{bps}"), label, cfg.upload_limit_bps == bps, p, move |_, _, cx| {
                        s.update(cx, |st, cx| {
                            st.settings.upload_limit_bps = bps;
                            st.persist_settings();
                            cx.notify();
                        });
                    })
                })))
                .child(section_label("ENCRYPTION & SEEDING LIMITS", p))
                .child(h_flex().gap(px(6.0))
                    .children(BtEncryption::ALL.into_iter().map(|enc| {
                        let s = state.clone();
                        choice_chip(format!("bt-enc-{}", enc.label()), enc.label(), cfg.bt_encryption == enc, p, move |_, _, cx| {
                            s.update(cx, |st, cx| {
                                st.settings.bt_encryption = enc;
                                st.persist_settings();
                                cx.notify();
                            });
                        })
                    }))
                    .child(div().w(px(10.0)))
                    .children(["0.0", "0.5", "1.0", "2.0"].into_iter().map(|r| {
                        let s = state.clone();
                        choice_chip(format!("opt-sr-{r}"), format!("{r}×"), cfg.seed_ratio == r, p, move |_, _, cx| {
                            s.update(cx, |st, cx| {
                                st.settings.seed_ratio = r.to_string();
                                st.persist_settings();
                                cx.notify();
                            });
                        })
                    })),
                )
                .child(switch_row("bt-mag-pick", "Fetch magnet metadata for file picker", Some("Pause magnets to pick files before downloading payload"), cfg.pick_magnet_files, motion, p, move |_, _, cx| {
                    s_mag.update(cx, |st, cx| {
                        st.settings.pick_magnet_files = !st.settings.pick_magnet_files;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(h_flex().gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(switch_row("bt-dht", "DHT (IPv4)", None, cfg.bt_enable_dht, motion, p, move |_, _, cx| {
                        s_dht.update(cx, |st, cx| { st.settings.bt_enable_dht = !st.settings.bt_enable_dht; st.persist_settings(); cx.notify(); });
                    })))
                    .child(div().flex_1().min_w_0().child(switch_row("bt-dht6", "DHT (IPv6)", None, cfg.bt_enable_dht6, motion, p, move |_, _, cx| {
                        s_dht6.update(cx, |st, cx| { st.settings.bt_enable_dht6 = !st.settings.bt_enable_dht6; st.persist_settings(); cx.notify(); });
                    })))
                    .child(div().flex_1().min_w_0().child(switch_row("bt-pex", "PEX", None, cfg.bt_enable_pex, motion, p, move |_, _, cx| {
                        s_pex.update(cx, |st, cx| { st.settings.bt_enable_pex = !st.settings.bt_enable_pex; st.persist_settings(); cx.notify(); });
                    }))),
                )
                .child(section_label("LISTEN PORT RANGE (APPLIES ON RESTART)", p))
                .child(rf_input_row(
                    "bt-port",
                    &inputs.opt_bt_port,
                    p,
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() { i_port_p.update(cx, |inp, cx| inp.set_value(clip, window, cx)); }
                    },
                    move |_, window, cx| i_port_c.update(cx, |inp, cx| inp.set_value("", window, cx)),
                ))
                .child(section_label("EXTRA DEFAULT TRACKERS (COMMA-SEPARATED, APPLIES ON RESTART)", p))
                .child(rf_input_row(
                    "bt-trk",
                    &inputs.opt_bt_trackers,
                    p,
                    move |_, window, cx| {
                        let clip = clipboard_text(cx);
                        if !clip.is_empty() { i_trk_p.update(cx, |inp, cx| inp.set_value(clip, window, cx)); }
                    },
                    move |_, window, cx| i_trk_c.update(cx, |inp, cx| inp.set_value("", window, cx)),
                ))
                .into_any_element()
        }
        OptionsTab::PostProcess => {
            let s1 = state.clone();
            let s2 = state.clone();
            let motion = cfg.motion_preset;
            v_flex()
                .gap(px(10.0))
                .child(section_label("DEFAULT POST-DOWNLOAD ACTIONS", p))
                .child(switch_row("opt-pp-shrink", "Auto shrink-in-place ZIP", Some("Default for newly added downloads"), cfg.default_shrink_in_place, motion, p, move |_, _, cx| {
                    s1.update(cx, |st, cx| {
                        st.settings.default_shrink_in_place = !st.settings.default_shrink_in_place;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .child(switch_row("opt-pp-sha", "Auto verify SHA-256", Some("Uses native aria2 checksum=sha-256 for 64-hex digests"), cfg.default_verify_sha256, motion, p, move |_, _, cx| {
                    s2.update(cx, |st, cx| {
                        st.settings.default_verify_sha256 = !st.settings.default_verify_sha256;
                        st.persist_settings();
                        cx.notify();
                    });
                }))
                .into_any_element()
        }
        OptionsTab::Interface => {
            let s_mb = state.clone();
            let s_tb = state.clone();
            let s_sb = state.clone();
            let s_st = state.clone();
            let s_cp = state.clone();
            let s_fps = state.clone();
            let s_cs = state.clone();
            let s_cv = state.clone();
            let s_ce = state.clone();
            let s_th = state.clone();
            let s_mt = state.clone();
            let s_mo = state.clone();
            let motion = cfg.motion_preset;
            v_flex()
                .gap(px(7.0))
                .child(section_label("MOTION FEEL (CLOSED-FORM GPU SPRINGS)", p))
                .child(h_flex().gap(px(6.0)).children([
                    MotionPreset::Snappy,
                    MotionPreset::Bouncy,
                    MotionPreset::Calm,
                    MotionPreset::Off,
                ].into_iter().map(|preset| {
                    let s = s_mo.clone();
                    choice_chip(format!("opt-mo-{}", preset.label()), preset.label(), cfg.motion_preset == preset, p, move |_, _, cx| {
                        s.update(cx, |st, cx| { st.settings.motion_preset = preset; st.persist_settings(); cx.notify(); });
                    })
                })))
                .child(section_label("LAYOUT & BARS (IDM CUSTOMIZATION)", p))
                .child(switch_row("opt-ui-mb", "Show Menu Bar", None, cfg.show_menu_bar, motion, p, move |_, _, cx| {
                    s_mb.update(cx, |st, cx| { st.settings.show_menu_bar = !st.settings.show_menu_bar; st.persist_settings(); cx.notify(); });
                }))
                .child(switch_row("opt-ui-tb", "Show Action Toolbar", None, cfg.show_toolbar, motion, p, move |_, _, cx| {
                    s_tb.update(cx, |st, cx| { st.settings.show_toolbar = !st.settings.show_toolbar; st.persist_settings(); cx.notify(); });
                }))
                .child(switch_row("opt-ui-sb", "Show Left Sidebar", None, cfg.show_sidebar, motion, p, move |_, _, cx| {
                    s_sb.update(cx, |st, cx| { st.settings.show_sidebar = !st.settings.show_sidebar; st.persist_settings(); cx.notify(); });
                }))
                .child(switch_row("opt-ui-st", "Show Status Bar", None, cfg.show_status_bar, motion, p, move |_, _, cx| {
                    s_st.update(cx, |st, cx| { st.settings.show_status_bar = !st.settings.show_status_bar; st.persist_settings(); cx.notify(); });
                }))
                .child(switch_row("opt-ui-cp", "Compact Download Rows", Some("Fit more items per screen"), cfg.compact_rows, motion, p, move |_, _, cx| {
                    s_cp.update(cx, |st, cx| { st.settings.compact_rows = !st.settings.compact_rows; st.persist_settings(); cx.notify(); });
                }))
                .child(switch_row("opt-ui-fps", "Show Live FPS Readout", Some("Display frame cadence in the Status Bar during motion"), cfg.show_fps_overlay, motion, p, move |_, _, cx| {
                    s_fps.update(cx, |st, cx| { st.settings.show_fps_overlay = !st.settings.show_fps_overlay; st.persist_settings(); cx.notify(); });
                }))
                .child(section_label("VISIBLE COLUMNS", p))
                .child(h_flex().gap(px(6.0))
                    .child(choice_chip("col-sz", "Size", cfg.col_size, p, move |_, _, cx| { s_cs.update(cx, |st, cx| { st.settings.col_size = !st.settings.col_size; st.persist_settings(); cx.notify(); }); }))
                    .child(choice_chip("col-sp", "Speed", cfg.col_speed, p, move |_, _, cx| { s_cv.update(cx, |st, cx| { st.settings.col_speed = !st.settings.col_speed; st.persist_settings(); cx.notify(); }); }))
                    .child(choice_chip("col-et", "ETA", cfg.col_eta, p, move |_, _, cx| { s_ce.update(cx, |st, cx| { st.settings.col_eta = !st.settings.col_eta; st.persist_settings(); cx.notify(); }); })),
                )
                .child(section_label("THEME OVERRIDE", p))
                .child(h_flex().gap(px(6.0)).children([
                    (None, "Follow rustyfiles"),
                    (Some(ThemeMode::Dark), "Dark"),
                    (Some(ThemeMode::Light), "Light"),
                    (Some(ThemeMode::Black), "OLED Black"),
                ].into_iter().map(|(val, label)| {
                    let s = s_th.clone();
                    choice_chip(format!("opt-th-{label}"), label, cfg.theme_override == val, p, move |_, _, cx| {
                        s.update(cx, |st, cx| { st.settings.theme_override = val; st.persist_settings(); cx.notify(); });
                    })
                })))
                .child(section_label("WINDOW MATERIAL OVERRIDE", p))
                .child(h_flex().gap(px(6.0)).children([
                    (None, "Auto"),
                    (Some(WindowMaterial::Mica), "Mica"),
                    (Some(WindowMaterial::MicaAlt), "Mica Alt"),
                    (Some(WindowMaterial::Acrylic), "Acrylic"),
                    (Some(WindowMaterial::Solid), "Solid"),
                    (Some(WindowMaterial::Glass), "HyperGlass"),
                ].into_iter().map(|(val, label)| {
                    let s = s_mt.clone();
                    choice_chip(format!("opt-mt-{label}"), label, cfg.material_override == val, p, move |_, _, cx| {
                        s.update(cx, |st, cx| { st.settings.material_override = val; st.persist_settings(); cx.notify(); });
                    })
                })))
                .into_any_element()
        }
        OptionsTab::Integration => {
            let s_reg = state.clone();
            let s_unreg = state.clone();
            let s_treg = state.clone();
            let s_tunreg = state.clone();
            let s_cfg = state.clone();
            let cfg_path = std::path::PathBuf::from(config_dir_display);
            let handlers_on = dm_win32::are_torrent_handlers_registered();
            v_flex()
                .gap(px(10.0))
                .child(section_label("RUSTYFILES LIVE LOOK", p))
                .child(div().text_size(px(12.0)).text_color(p.text_secondary).child(if linked {
                    "Connected to rustyfiles look.json — theme, accent, font, language, and material sync live."
                } else {
                    "Running standalone (Graphite fallback). Launch from rustyfiles to auto-sync look.json."
                }))
                .child(section_label("BROWSER NATIVE MESSAGING HOST (CHROME / EDGE / BRAVE / FIREFOX)", p))
                .child(h_flex().gap(px(8.0))
                    .child(button("opt-reg", "Register Host", Some(IconName::Globe), true, p, move |_, _, cx| {
                        s_reg.update(cx, |st, cx| {
                            st.engine.send(EngineCommand::RegisterBrowserHost);
                            st.set_status_toast("Browser native host registered");
                            cx.notify();
                        });
                    }))
                    .child(button("opt-unreg", "Unregister", Some(IconName::X), false, p, move |_, _, cx| {
                        s_unreg.update(cx, |st, cx| {
                            st.engine.send(EngineCommand::UnregisterBrowserHost);
                            st.set_status_toast("Browser native host removed");
                            cx.notify();
                        });
                    }))
                    .child(button("opt-open-cfg", "Open Config Folder", Some(IconName::FolderOpen), false, p, move |_, _, cx| {
                        s_cfg.read(cx).engine.send(EngineCommand::OpenFolder(cfg_path.clone()));
                    })),
                )
                .child(section_label("OPT-IN .TORRENT & MAGNET: ASSOCIATIONS (HKCU)", p))
                .child(div().text_size(px(11.5)).text_color(p.text_tertiary).child(if handlers_on {
                    "Registered for current user. Skipped under RUSTYFILES_CONFIG_DIR and removed cleanly by --uninstall."
                } else {
                    "Not registered (off by default). Click Register to open .torrent files & magnet: links in Slipstream."
                }))
                .child(h_flex().gap(px(8.0))
                    .child(button("opt-treg", "Register .torrent / magnet:", Some(IconName::Magnet), false, p, move |_, _, cx| {
                        s_treg.update(cx, |st, cx| {
                            st.settings.register_torrents = true;
                            st.engine.send(EngineCommand::RegisterTorrentHandlers);
                            st.persist_settings();
                            cx.notify();
                        });
                    }))
                    .child(button("opt-tunreg", "Unregister", Some(IconName::X), false, p, move |_, _, cx| {
                        s_tunreg.update(cx, |st, cx| {
                            st.settings.register_torrents = false;
                            st.engine.send(EngineCommand::UnregisterTorrentHandlers);
                            st.persist_settings();
                            cx.notify();
                        });
                    })),
                )
                .child(section_label("CUSTOM TORZNAB / PROWLARR / JACKETT INDEXER (OPTIONAL)", p))
                .child(rf_input_row(
                    "opt-tz-url",
                    &inputs.opt_torznab_url,
                    p,
                    {
                        let i = inputs.opt_torznab_url.clone();
                        move |_, window, cx| {
                            let clip = clipboard_text(cx);
                            if !clip.is_empty() {
                                i.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                            }
                        }
                    },
                    {
                        let i = inputs.opt_torznab_url.clone();
                        move |_, window, cx| i.update(cx, |inp, cx| inp.set_value("", window, cx))
                    },
                ))
                .child(rf_input_row(
                    "opt-tz-key",
                    &inputs.opt_torznab_key,
                    p,
                    {
                        let i = inputs.opt_torznab_key.clone();
                        move |_, window, cx| {
                            let clip = clipboard_text(cx);
                            if !clip.is_empty() {
                                i.update(cx, |inp, cx| inp.set_value(clip, window, cx));
                            }
                        }
                    },
                    {
                        let i = inputs.opt_torznab_key.clone();
                        move |_, window, cx| i.update(cx, |inp, cx| inp.set_value("", window, cx))
                    },
                ))
                .into_any_element()
        }
    };

    let st_save = state.clone();
    let i_dir_save = inputs.opt_dir;
    let i_ua_save = inputs.opt_ua;
    let i_px_save = inputs.opt_proxy;
    let i_tz_url_save = inputs.opt_torznab_url;
    let i_tz_key_save = inputs.opt_torznab_key;
    let i_bt_port_save = inputs.opt_bt_port;
    let i_bt_trk_save = inputs.opt_bt_trackers;
    let st_done = state;

    v_flex()
        .id("opt-card")
        .w(px(740.0))
        .max_w(relative(0.94))
        .max_h(relative(0.88))
        .p(px(18.0))
        .gap(px(12.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(p.px_scaled(15.5))).text_color(p.text).child("Slipstream Options"))
        .child(tab_strip)
        .child({
            let animated_body: AnyElement = if eff_motion.is_enabled() {
                let ms = eff_motion.reveal_ms().max(150);
                v_flex()
                    .relative()
                    .w_full()
                    .child(body)
                    .with_animation(
                        ("opt-body-fade", tab as usize),
                        Animation::new(Duration::from_millis(ms))
                            .with_easing(move |t| eff_motion.ease_spatial(t)),
                        |el, t| {
                            el.opacity(0.45 + 0.55 * t.clamp(0.0, 1.0))
                                .top(px(8.0 * (1.0 - t)))
                        },
                    )
                    .into_any_element()
            } else {
                body
            };
            let opt_probe = MotionUi::probe_scroll(
                &motion_ui.options_body,
                &motion_ui.options_body_track,
                eff_motion,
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
                    v_flex()
                        .id("opt-body-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&motion_ui.options_body)
                        .pr(px(4.0))
                        .child(animated_body),
                )
                .children(opt_probe)
        })
        .child(
            h_flex()
                .justify_end()
                .gap(px(8.0))
                .pt(px(6.0))
                .border_t_1()
                .border_color(p.divider)
                .child(button("opt-close", "Close", None, false, p, move |_, _, cx| {
                    st_done.update(cx, |st, cx| {
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                }))
                .child(button("opt-save", "Save & Apply", Some(IconName::Check), true, p, move |_, _, cx| {
                    let dir_str = i_dir_save.read(cx).value().to_string();
                    let ua_str = i_ua_save.read(cx).value().to_string();
                    let px_str = i_px_save.read(cx).value().to_string();
                    let tz_url_str = i_tz_url_save.read(cx).value().to_string();
                    let tz_key_str = i_tz_key_save.read(cx).value().to_string();
                    let bt_port_str = i_bt_port_save.read(cx).value().to_string();
                    let bt_trk_str = i_bt_trk_save.read(cx).value().to_string();
                    st_save.update(cx, |st, cx| {
                        if !dir_str.trim().is_empty() {
                            st.settings.default_download_dir = std::path::PathBuf::from(dir_str.trim());
                        }
                        st.settings.user_agent = ua_str.trim().to_string();
                        st.settings.proxy_url = px_str.trim().to_string();
                        st.settings.torznab_url = tz_url_str.trim().to_string();
                        st.settings.torznab_api_key = tz_key_str.trim().to_string();
                        st.settings.bt_listen_port = bt_port_str.trim().to_string();
                        st.settings.bt_extra_trackers = bt_trk_str.trim().to_string();
                        st.persist_settings();
                        st.set_status_toast("Settings saved & applied");
                        st.modal = ActiveModal::None;
                        cx.notify();
                    });
                })),
        )
        .into_any_element()
}

fn render_shortcuts(p: &ThemePalette, state: Entity<AppState>) -> AnyElement {
    let rows = [
        ("Ctrl+N", "Add new download (full options)"),
        ("Ctrl+F", "Search torrents (Audio / Video / Ebook / Software / Game)"),
        ("Ctrl+K", "Search / Quick Paste URL palette"),
        ("Ctrl+O", "Open Options dialog"),
        ("Space", "Toggle Inspector drawer"),
        ("Delete", "Remove selected download"),
        ("Double-click", "Open completed file"),
        ("Esc", "Close active menu or dialog"),
    ];
    v_flex()
        .id("keys-card")
        .w(px(480.0))
        .max_w(relative(0.92))
        .p(px(18.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(p.px_scaled(15.0))).text_color(p.text).child("Keyboard Shortcuts"))
        .children(rows.into_iter().map(|(k, desc)| {
            h_flex()
                .justify_between()
                .py(px(2.0))
                .child(div().text_size(px(12.0)).text_color(p.text_secondary).child(desc))
                .child(key_chip(k, p))
        }))
        .child(h_flex().justify_end().child(button("keys-close", "Close", None, true, p, move |_, _, cx| {
            state.update(cx, |st, cx| { st.modal = ActiveModal::None; cx.notify(); });
        })))
        .into_any_element()
}

fn render_about(p: &ThemePalette, state: Entity<AppState>, linked: bool) -> AnyElement {
    v_flex()
        .id("about-card")
        .w(px(460.0))
        .max_w(relative(0.92))
        .p(px(18.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(div().text_size(px(p.px_scaled(16.0))).text_color(p.text).child("Slipstream 0.1.0"))
        .child(div().text_size(px(12.0)).text_color(p.text_secondary).child(
            "Native Windows 11 download manager built on rustyfiles' rf-gpui, rf-ui, and rf-glass stack, powered by a supervised aria2c sidecar.",
        ))
        .child(div().text_size(px(11.5)).text_color(p.text_tertiary).child(format!(
            "Look mode: {} • License: MIT",
            if linked { "rustyfiles look.json" } else { "Standalone Graphite" }
        )))
        .child(h_flex().justify_end().child(button("about-close", "Close", None, true, p, move |_, _, cx| {
            state.update(cx, |st, cx| { st.modal = ActiveModal::None; cx.notify(); });
        })))
        .into_any_element()
}
