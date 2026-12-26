//! Reusable GPUI layout, `rf-ui` icon/input/switch wrappers, and `rustyfiles`-inspired visualizations.

use dm_core::{MotionPreset, SegmentRange};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Animation, AnimationExt, AnyElement, App, ClickEvent, Div, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled,
    Window, canvas, div, ease_in_out, px, relative, rgb,
};
use rf_ui::input::{Input, InputState};
use rf_ui::{Icon, IconName, tooltip};
use std::time::Duration;

use crate::theme::ThemePalette;

#[inline]
#[track_caller]
pub fn h_flex() -> Div {
    div().flex().flex_row().items_center()
}

#[inline]
#[track_caller]
pub fn v_flex() -> Div {
    div().flex().flex_col()
}

/// No-op context menu handler for `rf_ui::input::Input::new`.
pub fn noop_input_menu(_: &Entity<InputState>, _: Point<Pixels>, _: &mut Window, _: &mut App) {}

/// Renders a real `rf_ui::input::Input` (blinking caret, selection, IME, undo/redo, clipboard)
/// paired with optional inline Paste / Clear icon buttons.
pub fn rf_input_row(
    id_prefix: &'static str,
    input: &Entity<InputState>,
    p: &ThemePalette,
    on_paste: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let hover = p.hover;
    h_flex()
        .w_full()
        .gap(px(6.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    Input::new(input, noop_input_menu)
                        .form(p.content_bg)
                        .w_full(),
                ),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-paste")))
                .size(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.selection)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .tooltip(|_, cx| tooltip::label("Paste from clipboard", cx))
                .on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    on_paste(ev, window, cx);
                })
                .child(Icon::new(IconName::ClipboardPaste).size(px(14.0)).text_color(p.accent)),
        )
        .child(
            div()
                .id(SharedString::from(format!("{id_prefix}-clear")))
                .size(px(30.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(p.border)
                .bg(p.content_bg)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .tooltip(|_, cx| tooltip::label("Clear", cx))
                .on_click(move |ev, window, cx| {
                    cx.stop_propagation();
                    on_clear(ev, window, cx);
                })
                .child(Icon::new(IconName::X).size(px(14.0)).text_color(p.text_secondary)),
        )
        .into_any_element()
}

/// Fluent rounded vertical selection pill inspired by `rustyfiles::theme::selection_pill`.
pub fn selection_pill(color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .top(px(10.0))
        .bottom(px(10.0))
        .w(px(3.0))
        .rounded(px(1.5))
        .bg(color)
}

/// Fixed-width right-aligned tabular metric column so speeds/sizes/ETAs never dance while updating.
pub fn metric_col(width_px: f32, text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .w(px(width_px))
        .flex_shrink_0()
        .text_right()
        .whitespace_nowrap()
        .text_size(px(11.5))
        .text_color(color)
        .child(text.into())
}

/// Compact shortcut hint chip (`Ctrl+K`, `Space`, `Del`).
pub fn key_chip(label: &'static str, p: &ThemePalette) -> impl IntoElement {
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(p.border)
        .bg(p.content_bg)
        .text_size(px(10.0))
        .text_color(p.text_tertiary)
        .child(label)
}

/// Invisible `gpui::canvas` bounds probe that drives a spring-animated liquid glass lens
/// on `rf-glass`'s dedicated Direct3D 11 GPU thread when HyperGlass is active.
pub fn glass_lens_probe(
    hwnd: isize,
    slot: u8,
    key: u64,
    radius_px: f32,
    animate: bool,
) -> AnyElement {
    canvas(
        move |bounds, window, _| {
            let clip = window.content_mask().bounds;
            let scale = window.scale_factor();
            let rect = [
                f32::from(bounds.origin.x) * scale,
                f32::from(bounds.origin.y) * scale,
                f32::from(bounds.size.width) * scale,
                f32::from(bounds.size.height) * scale,
            ];
            let clip_rect = [
                f32::from(clip.origin.x) * scale,
                f32::from(clip.origin.y) * scale,
                f32::from(clip.size.width) * scale,
                f32::from(clip.size.height) * scale,
            ];
            dm_win32::set_lens(hwnd, slot, key, rect, clip_rect, radius_px * scale, animate);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// GPU-drawn horizontal progress bar.
pub fn progress_bar(fraction: f32, fill: Hsla, track: Hsla, height_px: f32) -> AnyElement {
    div()
        .h(px(height_px))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(track)
        .child(
            div()
                .h_full()
                .w(relative(fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(fill),
        )
        .into_any_element()
}

/// `rustyfiles`-inspired **molten multi-segment bar**: proportional connection spans with bright
/// leading hot caps that pulse smoothly on actively writing connections.
#[allow(clippy::too_many_arguments)]
pub fn molten_segment_bar(
    id_key: u64,
    segments: &[SegmentRange],
    total: u64,
    done: u64,
    fill: Hsla,
    hot_cap: Hsla,
    track: Hsla,
    height_px: f32,
    animate: bool,
) -> AnyElement {
    if segments.is_empty() || total == 0 {
        let f = if total > 0 {
            (done as f64 / total as f64).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        return progress_bar(f, fill, track, height_px);
    }
    let span_all: u64 = segments
        .iter()
        .map(|s| s.end.saturating_sub(s.start))
        .sum::<u64>()
        .max(1);
    let last = segments.len() - 1;
    let mut row = h_flex().h(px(height_px)).w_full();
    for (i, seg) in segments.iter().enumerate() {
        let span = seg.end.saturating_sub(seg.start).max(1);
        let share = span as f32 / span_all as f32;
        let frac = (seg.written as f64 / span as f64).clamp(0.0, 1.0) as f32;
        let inner = h_flex()
            .h_full()
            .w(relative(frac))
            .justify_end()
            .rounded_full()
            .bg(fill)
            .when(seg.active && frac > 0.0 && frac < 1.0, |d| {
                let cap = div().h_full().w(px(3.5)).rounded_full().bg(hot_cap);
                if animate {
                    d.child(cap.with_animation(
                        ("hot-cap", id_key.wrapping_add(i as u64) as usize),
                        Animation::new(Duration::from_millis(1200)).repeat().with_easing(ease_in_out),
                        |el, t| el.opacity(0.45 + 0.55 * t),
                    ))
                } else {
                    d.child(cap)
                }
            });
        row = row.child(
            div()
                .h_full()
                .w(relative(share))
                .when(i < last && segments.len() <= 32, |d| d.pr(px(1.5)))
                .child(div().size_full().rounded_full().overflow_hidden().bg(track).child(inner)),
        );
    }
    row.into_any_element()
}

/// Compact 64-cell piece-map progress bar for torrents.
pub fn piece_map_bar(buckets: &[f32], fill: Hsla, track: Hsla, height_px: f32) -> AnyElement {
    let n = buckets.len().min(64).max(1);
    let mut row = h_flex()
        .h(px(height_px))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(track);
    for &frac in buckets.iter().take(n) {
        let f = frac.clamp(0.0, 1.0);
        row = row.child(
            div()
                .h_full()
                .w(relative(1.0 / n as f32))
                .when(f > 0.01, |d| d.bg(fill.opacity(0.2 + 0.8 * f))),
        );
    }
    row.into_any_element()
}

/// GPU-animated indeterminate shimmer bar matching `rustyfiles`'s `downloads_view::searching_bar`.
pub fn searching_bar(id_key: u64, accent: Hsla, track: Hsla, height_px: f32, animate: bool) -> AnyElement {
    let stripe = div()
        .absolute()
        .top_0()
        .h_full()
        .w(relative(0.32))
        .rounded_full()
        .bg(accent.opacity(0.75));
    let stripe = if animate {
        stripe
            .with_animation(
                ("search-sweep", id_key as usize),
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(ease_in_out),
                |el, t| el.left(relative(t * 1.32 - 0.32)),
            )
            .into_any_element()
    } else {
        stripe.left(relative(0.34)).into_any_element()
    };
    div()
        .relative()
        .h(px(height_px))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(track)
        .child(stripe)
        .into_any_element()
}

/// Global speed skyline inspired by `rustyfiles::DownloadsView::render_skyline`.
pub fn skyline_chart(normalized: &[f32], p: &ThemePalette, height_px: f32) -> AnyElement {
    let n = normalized.len().max(1);
    let mut bars = h_flex().size_full().items_end().gap(px(2.0));
    for (i, &val) in normalized.iter().enumerate() {
        let newest = i + 1 == n;
        let alpha = if newest {
            0.95
        } else {
            0.22 + 0.42 * (i as f32 / n as f32)
        };
        bars = bars.child(if val <= 0.001 {
            div().flex_1()
        } else {
            div()
                .flex_1()
                .h(relative(val.clamp(0.04, 1.0)))
                .rounded_t(px(1.5))
                .bg(p.accent.opacity(alpha))
        });
    }
    div()
        .relative()
        .h(px(height_px))
        .w_full()
        .child(
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .h(px(1.0))
                .bg(p.divider),
        )
        .child(bars)
        .into_any_element()
}

/// Live 64-bucket chunk heatmap decoded from aria2's piece `bitfield` hex string.
pub fn chunk_heatmap(buckets: &[f32], p: &ThemePalette) -> AnyElement {
    let hot: Hsla = rgb(0xFFC59A).into();
    let mut row = h_flex().w_full().h(px(22.0)).gap(px(1.5));
    for &frac in buckets.iter().take(64) {
        let color = if frac <= 0.001 {
            p.divider
        } else if frac < 0.99 {
            hot.opacity(0.45 + 0.45 * frac.clamp(0.0, 1.0))
        } else {
            p.accent.opacity(0.88)
        };
        row = row.child(div().flex_1().h_full().rounded(px(1.5)).bg(color));
    }
    div()
        .w_full()
        .p(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.content_bg)
        .child(row)
        .into_any_element()
}

/// Real-time 60-sample speed sparkline rendered inside the Inspector.
pub fn speed_sparkline(normalized: &[f32], p: &ThemePalette, height_px: f32) -> AnyElement {
    div()
        .w_full()
        .p(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.content_bg)
        .child(skyline_chart(normalized, p, height_px))
        .into_any_element()
}

/// Compact pill badge.
pub fn badge(text: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(bg)
        .text_size(px(11.0))
        .text_color(fg)
        .child(text.into())
}

/// Primary or secondary button with optional Lucide SVG icon.
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
    primary: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if primary { p.accent } else { p.card_bg };
    let fg = if primary { p.accent_text } else { p.text };
    let hover = if primary { p.accent.opacity(0.86) } else { p.hover };
    let pressed = if primary { p.accent.opacity(0.72) } else { p.pressed };
    let border = if primary { p.accent } else { p.border };
    h_flex()
        .id(id.into())
        .px(px(10.0))
        .py(px(5.0))
        .gap(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .text_size(px(p.px_scaled(12.0)))
        .text_color(fg)
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .when(icon.is_some(), |el| {
            el.child(Icon::new(icon.unwrap()).size(px(14.0)).text_color(fg))
        })
        .child(label.into())
}

/// IDM-style toolbar button with Lucide SVG icon, optional short caption, and Fluent tooltip.
#[allow(clippy::too_many_arguments)]
pub fn toolbar_btn(
    id: &'static str,
    icon: IconName,
    label: Option<&'static str>,
    tip: &'static str,
    active: bool,
    enabled: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if !enabled {
        p.text_tertiary
    } else if active {
        p.accent
    } else {
        p.text
    };
    let hover = p.hover;
    let bg = if active { p.selection } else { p.sidebar_bg };
    h_flex()
        .id(id)
        .h(px(30.0))
        .px(px(if label.is_some() { 8.0 } else { 7.0 }))
        .gap(px(5.0))
        .rounded(px(6.0))
        .bg(bg)
        .text_size(px(p.px_scaled(11.5)))
        .text_color(fg)
        .when(enabled, |el| {
            el.cursor_pointer().hover(move |s| s.bg(hover)).on_click(on_click)
        })
        .tooltip(move |_, cx| tooltip::label(tip, cx))
        .child(Icon::new(icon).size(px(15.0)).text_color(fg))
        .when(label.is_some(), |el| el.child(label.unwrap()))
}

/// Small inline Lucide SVG icon button for download rows.
pub fn row_icon_btn(
    id: impl Into<SharedString>,
    icon: IconName,
    tip: &'static str,
    fg: Hsla,
    hover_bg: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .size(px(26.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip(move |_, cx| tooltip::label(tip, cx))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(Icon::new(icon).size(px(14.0)).text_color(fg))
}

/// Fluent pill toggle switch with smooth/bouncy spring thumb slide.
pub fn switch_row(
    id: impl Into<SharedString>,
    label: &'static str,
    desc: Option<&'static str>,
    on: bool,
    preset: MotionPreset,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id_str: SharedString = id.into();
    let hover = p.hover;
    let track_bg = if on { p.accent } else { p.divider };
    let thumb_bg = if on { p.accent_text } else { p.text_secondary };
    let thumb = div().size(px(14.0)).rounded_full().bg(thumb_bg);
    let thumb_el: AnyElement = if preset.is_enabled() {
        let from_x = if on { 0.0 } else { 16.0 };
        let to_x = if on { 16.0 } else { 0.0 };
        let ms = preset.reveal_ms().max(110);
        thumb
            .with_animation(
                SharedString::from(format!("{id_str}-thumb-{}", u8::from(on))),
                Animation::new(Duration::from_millis(ms)).with_easing(move |t| preset.ease_spatial(t)),
                move |el, t| el.ml(px((from_x + (to_x - from_x) * t).clamp(-2.0, 18.0))),
            )
            .into_any_element()
    } else {
        thumb.ml(px(if on { 16.0 } else { 0.0 })).into_any_element()
    };

    h_flex()
        .id(id_str)
        .w_full()
        .px(px(6.0))
        .py(px(5.0))
        .gap(px(10.0))
        .justify_between()
        .rounded(px(6.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.0))
                .child(
                    div()
                        .text_size(px(p.px_scaled(12.5)))
                        .text_color(p.text)
                        .child(label),
                )
                .when(desc.is_some(), |el| {
                    el.child(
                        div()
                            .text_size(px(p.px_scaled(11.0)))
                            .text_color(p.text_tertiary)
                            .child(desc.unwrap()),
                    )
                }),
        )
        .child(
            h_flex()
                .w(px(36.0))
                .h(px(20.0))
                .px(px(3.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(track_bg)
                .child(thumb_el),
        )
}

/// Tab chip with a fluid animated center-out accent underline for tab strips.
pub fn tab_chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    preset: MotionPreset,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id_str: SharedString = id.into();
    let ind_id = SharedString::from(format!("{id_str}-ind"));
    let hover = p.hover;
    let accent = p.accent;
    div()
        .id(id_str)
        .relative()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(if selected { p.accent.opacity(0.45) } else { p.border })
        .bg(if selected { p.selection } else { p.content_bg })
        .cursor_pointer()
        .hover(move |s| s.bg(if selected { p.selection } else { hover }))
        .text_size(px(p.px_scaled(11.5)))
        .text_color(if selected { p.accent } else { p.text_secondary })
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .when(selected, |el| {
            let bar = div()
                .absolute()
                .left(px(8.0))
                .right(px(8.0))
                .bottom(px(0.0))
                .h(px(2.0))
                .rounded_full()
                .bg(accent);
            if preset.is_enabled() {
                let ms = preset.reveal_ms().max(130);
                el.child(bar.with_animation(
                    ind_id,
                    Animation::new(Duration::from_millis(ms))
                        .with_easing(move |t| preset.ease_spatial(t)),
                    |d, t| {
                        let inset = (10.0 * (1.0 - t.clamp(0.0, 1.0))).max(0.0);
                        d.opacity(t.clamp(0.0, 1.0))
                            .left(px(8.0 + inset))
                            .right(px(8.0 + inset))
                    },
                ))
            } else {
                el.child(bar)
            }
        })
        .child(label.into())
}

/// Selectable chip used in Options steppers (connections, concurrency, speed presets, theme, material).
pub fn choice_chip(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    selected: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = p.hover;
    div()
        .id(id.into())
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(if selected { p.accent } else { p.border })
        .bg(if selected { p.selection } else { p.content_bg })
        .cursor_pointer()
        .hover(move |s| s.bg(if selected { p.selection } else { hover }))
        .text_size(px(p.px_scaled(11.5)))
        .text_color(if selected { p.accent } else { p.text_secondary })
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(label.into())
}

/// Dropdown menu item row inside the IDM menu bar.
pub fn menu_item(
    id: &'static str,
    label: &'static str,
    icon: Option<IconName>,
    shortcut: Option<&'static str>,
    checked: Option<bool>,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = p.hover;
    h_flex()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .gap(px(8.0))
        .justify_between()
        .rounded(px(5.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active({ let pressed = p.pressed; move |s| s.bg(pressed) })
        .text_size(px(p.px_scaled(12.0)))
        .text_color(p.text)
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx);
        })
        .child(
            h_flex()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(checked == Some(true), |el| {
                            el.child(Icon::new(IconName::Check).size(px(13.0)).text_color(p.accent))
                        })
                        .when(checked.is_none() && icon.is_some(), |el| {
                            el.child(
                                Icon::new(icon.unwrap())
                                    .size(px(13.0))
                                    .text_color(p.text_secondary),
                            )
                        }),
                )
                .child(label),
        )
        .when(shortcut.is_some(), |el| {
            el.child(
                div()
                    .text_size(px(10.5))
                    .text_color(p.text_tertiary)
                    .child(shortcut.unwrap()),
            )
        })
}

pub fn menu_divider(p: &ThemePalette) -> impl IntoElement {
    div().w_full().h(px(1.0)).my(px(3.0)).bg(p.divider)
}
