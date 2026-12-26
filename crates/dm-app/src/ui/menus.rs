//! Classic Internet Download Manager (IDM) menu bar (`Tasks`, `File`, `Downloads`, `View`,
//! `Options`, `Help`) rendered with `rustyfiles`'s `rf-ui` Lucide icons and live checkmarks.

use dm_core::{AppSettings, format_speed};
use gpui::{
    Animation, AnimationExt, AnyElement, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use rf_ui::IconName;
use std::time::Duration;

use crate::engine::EngineCommand;
use crate::state::{ActiveModal, AppState, MenuId, OptionsTab};
use crate::theme::ThemePalette;
use crate::ui::InputBundle;
use crate::ui::widgets::{h_flex, menu_divider, menu_item, v_flex};

const MENUS: [(MenuId, &str, &str, f32); 6] = [
    (MenuId::Tasks, "menu-tasks", "Tasks", 8.0),
    (MenuId::File, "menu-file", "File", 58.0),
    (MenuId::Downloads, "menu-downloads", "Downloads", 96.0),
    (MenuId::View, "menu-view", "View", 174.0),
    (MenuId::Options, "menu-options", "Options", 220.0),
    (MenuId::Help, "menu-help", "Help", 282.0),
];

pub fn render_menu_bar(
    open_menu: Option<MenuId>,
    p: &ThemePalette,
    state: Entity<AppState>,
) -> AnyElement {
    let hover = p.hover;
    let mut bar = h_flex()
        .h(px(28.0))
        .w_full()
        .px(px(6.0))
        .gap(px(2.0))
        .border_b_1()
        .border_color(p.divider)
        .bg(p.sidebar_bg);

    for (menu_id, elem_id, label, _) in MENUS {
        let active = open_menu == Some(menu_id);
        let st = state.clone();
        bar = bar.child(
            div()
                .id(elem_id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .bg(if active { p.selection } else { p.sidebar_bg })
                .hover(move |s| s.bg(if active { p.selection } else { hover }))
                .text_size(px(p.px_scaled(12.0)))
                .text_color(if active { p.text } else { p.text_secondary })
                .on_click(move |_, _, cx| {
                    st.update(cx, |st, cx| {
                        st.open_menu = if st.open_menu == Some(menu_id) {
                            None
                        } else {
                            Some(menu_id)
                        };
                        cx.notify();
                    });
                })
                .child(label),
        );
    }

    bar.into_any_element()
}

/// Renders the active dropdown overlay positioned under the opened menu bar button.
pub fn render_menu_dropdown(
    open_menu: Option<MenuId>,
    top_px: f32,
    p: &ThemePalette,
    state: Entity<AppState>,
    inputs: InputBundle,
    cfg: &AppSettings,
    inspector_open: bool,
) -> Vec<AnyElement> {
    let Some(menu_id) = open_menu else {
        return Vec::new();
    };
    let left_px = MENUS
        .iter()
        .find(|(id, _, _, _)| *id == menu_id)
        .map_or(8.0, |(_, _, _, x)| *x);

    let st_dismiss = state.clone();
    let dismiss = div()
        .id("menu-dismiss")
        .absolute()
        .inset_0()
        .on_click(move |_, _, cx| {
            st_dismiss.update(cx, |st, cx| {
                st.open_menu = None;
                cx.notify();
            });
        })
        .into_any_element();

    let panel = match menu_id {
        MenuId::Tasks => tasks_menu(p, state, inputs),
        MenuId::File => file_menu(p, state, inputs),
        MenuId::Downloads => downloads_menu(p, state, cfg),
        MenuId::View => view_menu(p, state, cfg, inspector_open),
        MenuId::Options => options_menu(p, state, inputs),
        MenuId::Help => help_menu(p, state),
    };

    let preset = cfg.motion_preset;
    let card = v_flex()
        .id("menu-card")
        .absolute()
        .top(px(top_px))
        .left(px(left_px))
        .w(px(252.0))
        .p(px(5.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card_bg)
        .shadow_md()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(panel);
    let card_el: AnyElement = if preset.is_enabled() && dm_win32::system_animations_enabled() {
        let ms = (preset.reveal_ms() * 3 / 4).max(95);
        card.with_animation(
            ("menu-pop", menu_id as usize),
            Animation::new(Duration::from_millis(ms)).with_easing(move |t| preset.ease_spatial(t)),
            move |el, t| {
                el.opacity(t.clamp(0.0, 1.0))
                    .top(px(top_px - 8.0 * (1.0 - t)))
            },
        )
        .into_any_element()
    } else {
        card.into_any_element()
    };

    vec![dismiss, card_el]
}

fn tasks_menu(p: &ThemePalette, state: Entity<AppState>, inputs: InputBundle) -> AnyElement {
    let s1 = state.clone();
    let i1 = inputs.clone();
    let s2 = state.clone();
    let i2 = inputs.clone();
    let s_tor = state.clone();
    let i_tor = inputs;
    let s_upload = state.clone();
    let s_mag = state.clone();
    let s3 = state.clone();
    let s4 = state.clone();
    let s5 = state.clone();
    let s_purge = state.clone();
    let s_save = state.clone();
    let s6 = state;
    v_flex()
        .w_full()
        .child(menu_item("m-add", "Add new download…", Some(IconName::Plus), Some("Ctrl+N"), None, p, move |_, window, cx| {
            let clip = crate::ui::clipboard_url(cx);
            if !clip.is_empty() {
                i1.add_url.update(cx, |inp, cx| inp.set_value(clip, window, cx));
            }
            s1.update(cx, |st, cx| {
                st.open_add_modal(String::new());
                cx.notify();
            });
            i1.focus_add_url(window, cx);
        }))
        .child(menu_item("m-cmd", "Search / Paste URL…", Some(IconName::Search), Some("Ctrl+K"), None, p, move |_, window, cx| {
            s2.update(cx, |st, cx| {
                st.open_command_palette();
                cx.notify();
            });
            i2.focus_palette(window, cx);
        }))
        .child(menu_item("m-tor-search", "Search torrents…", Some(IconName::Magnet), Some("Ctrl+F"), None, p, move |_, window, cx| {
            s_tor.update(cx, |st, cx| {
                st.open_torrent_search();
                cx.notify();
            });
            i_tor.focus_tor_query(window, cx);
        }))
        .child(menu_item("m-tor-open", "Open .torrent file…", Some(IconName::Upload), None, None, p, move |_, _, cx| {
            s_upload.update(cx, |st, cx| {
                st.open_menu = None;
                st.engine.send(EngineCommand::PickTorrentFile { hwnd: st.window_hwnd });
                cx.notify();
            });
        }))
        .child(menu_item("m-tor-mag", "Paste magnet link", Some(IconName::Link), None, None, p, move |_, _, cx| {
            let clip = crate::ui::clipboard_text(cx);
            s_mag.update(cx, |st, cx| {
                st.submit_pasted_magnet(clip);
                cx.notify();
            });
        }))
        .child(menu_divider(p))
        .child(menu_item("m-res-all", "Resume all downloads", Some(IconName::Play), None, None, p, move |_, _, cx| {
            s3.update(cx, |st, cx| {
                st.engine.send(EngineCommand::ResumeAll);
                cx.notify();
            });
        }))
        .child(menu_item("m-pau-all", "Pause all downloads", Some(IconName::Pause), None, None, p, move |_, _, cx| {
            s4.update(cx, |st, cx| {
                st.engine.send(EngineCommand::PauseAll);
                cx.notify();
            });
        }))
        .child(menu_item("m-rm-done", "Delete all completed", Some(IconName::Trash), None, None, p, move |_, _, cx| {
            s5.update(cx, |st, cx| {
                st.remove_completed();
                cx.notify();
            });
        }))
        .child(menu_item("m-purge", "Purge stopped results", Some(IconName::CircleAlert), None, None, p, move |_, _, cx| {
            s_purge.update(cx, |st, cx| {
                st.engine.send(EngineCommand::PurgeStopped);
                cx.notify();
            });
        }))
        .child(menu_item("m-save-sess", "Save aria2 session now", Some(IconName::Check), None, None, p, move |_, _, cx| {
            s_save.update(cx, |st, cx| {
                st.engine.send(EngineCommand::SaveSession);
                cx.notify();
            });
        }))
        .child(menu_divider(p))
        .child(menu_item("m-exit", "Exit", Some(IconName::X), None, None, p, move |_, _, cx| {
            s6.read(cx).engine.send(EngineCommand::Shutdown);
            cx.quit();
        }))
        .into_any_element()
}

fn file_menu(p: &ThemePalette, state: Entity<AppState>, inputs: InputBundle) -> AnyElement {
    let s1 = state.clone();
    let s2 = state.clone();
    let s3 = state.clone();
    let s4 = state;
    v_flex()
        .w_full()
        .child(menu_item("f-open", "Open file", Some(IconName::ExternalLink), Some("DblClick"), None, p, move |_, _, cx| {
            s1.update(cx, |st, cx| {
                if let Some(it) = st.selected_item() {
                    st.engine.send(EngineCommand::OpenFile(it.dest_path()));
                }
                cx.notify();
            });
        }))
        .child(menu_item("f-dir", "Open folder", Some(IconName::FolderOpen), None, None, p, move |_, _, cx| {
            s2.update(cx, |st, cx| {
                let target = st
                    .selected_item()
                    .map(|i| i.dest_path())
                    .unwrap_or_else(|| st.settings.default_download_dir.clone());
                st.engine.send(EngineCommand::OpenFolder(target));
                cx.notify();
            });
        }))
        .child(menu_item("f-swap", "Hot-Swap expired URL…", Some(IconName::RotateCw), None, None, p, move |_, window, cx| {
            let mut opened = false;
            s3.update(cx, |st, cx| {
                if let Some(it) = st.selected_item().cloned() {
                    st.open_hot_swap(it.id, it.name);
                    opened = true;
                }
                st.open_menu = None;
                cx.notify();
            });
            if opened {
                inputs.focus_swap(window, cx);
            }
        }))
        .child(menu_divider(p))
        .child(menu_item("f-rm", "Remove selected", Some(IconName::Trash), Some("Del"), None, p, move |_, _, cx| {
            s4.update(cx, |st, cx| {
                if let Some(id) = st.selected_id.clone() {
                    let gid = st.snapshot.items.iter().find(|i| i.id == id).and_then(|i| i.gid.clone());
                    st.engine.send(EngineCommand::Remove { id, gid });
                    st.selected_id = None;
                }
                cx.notify();
            });
        }))
        .into_any_element()
}

fn downloads_menu(p: &ThemePalette, state: Entity<AppState>, cfg: &AppSettings) -> AnyElement {
    let s_pau = state.clone();
    let s_res = state.clone();
    let s_l0 = state.clone();
    let s_l1 = state.clone();
    let s_l2 = state.clone();
    let s_l3 = state.clone();
    let s_l4 = state.clone();
    let s_sleep = state;
    let lim_label = if cfg.speed_limit_bps == 0 {
        "SPEED LIMITER (OFF)".to_string()
    } else {
        format!("SPEED LIMITER ({})", format_speed(cfg.speed_limit_bps))
    };
    v_flex()
        .w_full()
        .child(menu_item("d-res", "Resume all", Some(IconName::Play), None, None, p, move |_, _, cx| {
            s_res.update(cx, |st, cx| {
                st.engine.send(EngineCommand::ResumeAll);
                cx.notify();
            });
        }))
        .child(menu_item("d-pau", "Pause all", Some(IconName::Pause), None, None, p, move |_, _, cx| {
            s_pau.update(cx, |st, cx| {
                st.engine.send(EngineCommand::PauseAll);
                cx.notify();
            });
        }))
        .child(menu_divider(p))
        .child(
            div()
                .px(px(10.0))
                .py(px(3.0))
                .text_size(px(10.5))
                .text_color(p.text_tertiary)
                .child(lim_label),
        )
        .child(menu_item("d-l0", "Unlimited", None, None, Some(cfg.speed_limit_bps == 0), p, move |_, _, cx| {
            s_l0.update(cx, |st, cx| {
                st.set_speed_limit_bps(0);
                cx.notify();
            });
        }))
        .child(menu_item("d-l1", "1 MiB/s", None, None, Some(cfg.speed_limit_bps == 1_048_576), p, move |_, _, cx| {
            s_l1.update(cx, |st, cx| {
                st.set_speed_limit_bps(1_048_576);
                cx.notify();
            });
        }))
        .child(menu_item("d-l2", "5 MiB/s", None, None, Some(cfg.speed_limit_bps == 5 * 1_048_576), p, move |_, _, cx| {
            s_l2.update(cx, |st, cx| {
                st.set_speed_limit_bps(5 * 1_048_576);
                cx.notify();
            });
        }))
        .child(menu_item("d-l3", "10 MiB/s", None, None, Some(cfg.speed_limit_bps == 10 * 1_048_576), p, move |_, _, cx| {
            s_l3.update(cx, |st, cx| {
                st.set_speed_limit_bps(10 * 1_048_576);
                cx.notify();
            });
        }))
        .child(menu_item("d-l4", "25 MiB/s", None, None, Some(cfg.speed_limit_bps == 25 * 1_048_576), p, move |_, _, cx| {
            s_l4.update(cx, |st, cx| {
                st.set_speed_limit_bps(25 * 1_048_576);
                cx.notify();
            });
        }))
        .child(menu_divider(p))
        .child(menu_item("d-sleep", "Block sleep while downloading", None, None, Some(cfg.block_sleep), p, move |_, _, cx| {
            s_sleep.update(cx, |st, cx| {
                st.settings.block_sleep = !st.settings.block_sleep;
                st.persist_settings();
                cx.notify();
            });
        }))
        .into_any_element()
}

fn view_menu(p: &ThemePalette, state: Entity<AppState>, cfg: &AppSettings, inspector_open: bool) -> AnyElement {
    let s1 = state.clone();
    let s2 = state.clone();
    let s3 = state.clone();
    let s4 = state.clone();
    let s5 = state.clone();
    let s6 = state.clone();
    let s7 = state.clone();
    let s8 = state;
    v_flex()
        .w_full()
        .child(menu_item("v-tool", "Show toolbar", None, None, Some(cfg.show_toolbar), p, move |_, _, cx| {
            s1.update(cx, |st, cx| {
                st.settings.show_toolbar = !st.settings.show_toolbar;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_item("v-side", "Show sidebar", None, None, Some(cfg.show_sidebar), p, move |_, _, cx| {
            s2.update(cx, |st, cx| {
                st.settings.show_sidebar = !st.settings.show_sidebar;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_item("v-insp", "Show inspector", None, Some("Space"), Some(inspector_open), p, move |_, _, cx| {
            s3.update(cx, |st, cx| {
                st.inspector_open = !st.inspector_open;
                st.sync_inspect_gid();
                cx.notify();
            });
        }))
        .child(menu_item("v-stat", "Show status bar", None, None, Some(cfg.show_status_bar), p, move |_, _, cx| {
            s4.update(cx, |st, cx| {
                st.settings.show_status_bar = !st.settings.show_status_bar;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_item("v-compact", "Compact row density", None, None, Some(cfg.compact_rows), p, move |_, _, cx| {
            s5.update(cx, |st, cx| {
                st.settings.compact_rows = !st.settings.compact_rows;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_divider(p))
        .child(menu_item("v-c-size", "Column: Size", None, None, Some(cfg.col_size), p, move |_, _, cx| {
            s6.update(cx, |st, cx| {
                st.settings.col_size = !st.settings.col_size;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_item("v-c-speed", "Column: Speed", None, None, Some(cfg.col_speed), p, move |_, _, cx| {
            s7.update(cx, |st, cx| {
                st.settings.col_speed = !st.settings.col_speed;
                st.persist_settings();
                cx.notify();
            });
        }))
        .child(menu_item("v-c-eta", "Column: ETA", None, None, Some(cfg.col_eta), p, move |_, _, cx| {
            s8.update(cx, |st, cx| {
                st.settings.col_eta = !st.settings.col_eta;
                st.persist_settings();
                cx.notify();
            });
        }))
        .into_any_element()
}

fn options_menu(p: &ThemePalette, state: Entity<AppState>, inputs: InputBundle) -> AnyElement {
    let open_tab = |tab: OptionsTab, st_e: Entity<AppState>, inp: InputBundle| {
        move |_: &gpui::ClickEvent, window: &mut gpui::Window, cx: &mut gpui::App| {
            st_e.update(cx, |st, cx| {
                inp.sync_from_settings(&st.settings, window, cx);
                st.open_options(tab);
                cx.notify();
            });
        }
    };
    let s_reg = state.clone();
    let s_unreg = state.clone();
    v_flex()
        .w_full()
        .child(menu_item("o-gen", "General & Connections…", Some(IconName::Settings), Some("Ctrl+O"), None, p, open_tab(OptionsTab::General, state.clone(), inputs.clone())))
        .child(menu_item("o-conn", "Speed Limiter & Network…", Some(IconName::Gauge), None, None, p, open_tab(OptionsTab::Connection, state.clone(), inputs.clone())))
        .child(menu_item("o-post", "File Types & Post-Process…", Some(IconName::Archive), None, None, p, open_tab(OptionsTab::PostProcess, state.clone(), inputs.clone())))
        .child(menu_item("o-ui", "Interface & Customization…", Some(IconName::Palette), None, None, p, open_tab(OptionsTab::Interface, state.clone(), inputs.clone())))
        .child(menu_item("o-rf", "Browser & rustyfiles…", Some(IconName::Puzzle), None, None, p, open_tab(OptionsTab::Integration, state, inputs)))
        .child(menu_divider(p))
        .child(menu_item("o-reg", "Register browser host", Some(IconName::Globe), None, None, p, move |_, _, cx| {
            s_reg.update(cx, |st, cx| {
                st.engine.send(EngineCommand::RegisterBrowserHost);
                cx.notify();
            });
        }))
        .child(menu_item("o-unreg", "Unregister browser host", Some(IconName::X), None, None, p, move |_, _, cx| {
            s_unreg.update(cx, |st, cx| {
                st.engine.send(EngineCommand::UnregisterBrowserHost);
                cx.notify();
            });
        }))
        .into_any_element()
}

fn help_menu(p: &ThemePalette, state: Entity<AppState>) -> AnyElement {
    let s1 = state.clone();
    let s2 = state;
    v_flex()
        .w_full()
        .child(menu_item("h-keys", "Keyboard shortcuts", Some(IconName::Keyboard), None, None, p, move |_, _, cx| {
            s1.update(cx, |st, cx| {
                st.open_menu = None;
                st.modal = ActiveModal::Shortcuts;
                cx.notify();
            });
        }))
        .child(menu_item("h-about", "About Slipstream", Some(IconName::Info), None, None, p, move |_, _, cx| {
            s2.update(cx, |st, cx| {
                st.open_menu = None;
                st.modal = ActiveModal::About;
                cx.notify();
            });
        }))
        .into_any_element()
}
