//! Reusable GPUI layout, button, input, and data-visualization primitives (no `gpui-component`).

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative,
};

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

/// Live 64-bucket chunk heatmap decoded from aria2's piece `bitfield` hex string.
pub fn chunk_heatmap(buckets: &[f32], p: &ThemePalette) -> AnyElement {
    let mut row = h_flex().w_full().h(px(22.0)).gap(px(1.5));
    for &frac in buckets.iter().take(64) {
        let color = if frac <= 0.001 {
            p.divider
        } else {
            let alpha = 0.25 + 0.75 * frac.clamp(0.0, 1.0);
            p.accent.opacity(alpha)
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

/// Real-time 60-sample speed sparkline rendered as thin GPU bars.
pub fn speed_sparkline(normalized: &[f32], p: &ThemePalette, height_px: f32) -> AnyElement {
    let total = normalized.len().max(1);
    let mut bars = h_flex().size_full().items_end().gap(px(1.5));
    for (i, &val) in normalized.iter().enumerate() {
        let newest = i + 1 == total;
        let alpha = if newest {
            0.95
        } else {
            0.25 + 0.55 * (i as f32 / total as f32)
        };
        bars = bars.child(if val <= 0.001 {
            div().flex_1()
        } else {
            div()
                .flex_1()
                .h(relative(val.clamp(0.05, 1.0)))
                .rounded_t(px(1.5))
                .bg(p.accent.opacity(alpha))
        });
    }
    div()
        .relative()
        .w_full()
        .h(px(height_px))
        .p(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(p.border)
        .bg(p.content_bg)
        .child(bars)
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

/// Primary or secondary button.
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let bg = if primary { p.accent } else { p.card_bg };
    let fg = if primary { p.accent_text } else { p.text };
    let hover = if primary { p.accent.opacity(0.86) } else { p.hover };
    let border = if primary { p.accent } else { p.border };
    div()
        .id(id.into())
        .px(px(12.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .text_size(px(p.px_scaled(12.0)))
        .text_color(fg)
        .on_click(on_click)
        .child(label.into())
}

/// Small inline icon/text button for download rows.
pub fn row_action(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    fg: Hsla,
    bg: Hsla,
    hover: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id.into())
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(5.0))
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .text_size(px(11.0))
        .text_color(fg)
        .on_click(on_click)
        .child(label.into())
}

/// Clickable checkbox toggle row.
pub fn checkbox_row(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    checked: bool,
    p: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover = p.hover;
    let box_bg = if checked { p.accent } else { p.content_bg };
    let box_border = if checked { p.accent } else { p.border };
    h_flex()
        .id(id.into())
        .px(px(6.0))
        .py(px(4.0))
        .gap(px(8.0))
        .rounded(px(5.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(on_click)
        .child(
            div()
                .size(px(15.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.0))
                .border_1()
                .border_color(box_border)
                .bg(box_bg)
                .text_size(px(10.0))
                .text_color(p.accent_text)
                .when(checked, |el| el.child("✓")),
        )
        .child(
            div()
                .text_size(px(p.px_scaled(12.0)))
                .text_color(p.text_secondary)
                .child(label.into()),
        )
}

/// Editable single-line input box rendered directly in GPUI with visible caret,
/// placeholder text, inline Paste button, and Clear (`×`) button.
#[allow(clippy::too_many_arguments)]
pub fn text_input_box(
    id: impl Into<SharedString>,
    value: &str,
    placeholder: &str,
    focused: bool,
    p: &ThemePalette,
    on_focus: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_paste: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_clear: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let id_str: SharedString = id.into();
    let paste_id = SharedString::from(format!("{id_str}-paste"));
    let clear_id = SharedString::from(format!("{id_str}-clear"));
    let border = if focused { p.accent } else { p.border };
    let display = if value.is_empty() {
        placeholder.to_string()
    } else {
        value.to_string()
    };
    let text_color = if value.is_empty() {
        p.text_tertiary
    } else {
        p.text
    };
    let has_value = !value.is_empty();
    let hover = p.hover;

    h_flex()
        .id(id_str)
        .w_full()
        .min_h(px(36.0))
        .px(px(10.0))
        .py(px(5.0))
        .gap(px(6.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(border)
        .bg(p.content_bg)
        .cursor_pointer()
        .on_click(on_focus)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(p.px_scaled(12.5)))
                .text_color(text_color)
                .child(display)
                .when(focused, |el| {
                    el.child(div().w(px(1.5)).h(px(14.0)).ml(px(1.0)).bg(p.accent))
                }),
        )
        .when(has_value, |el| {
            el.child(row_action(
                clear_id,
                "×",
                p.text_secondary,
                p.sidebar_bg,
                hover,
                on_clear,
            ))
        })
        .child(row_action(
            paste_id,
            "Paste",
            p.accent,
            p.selection,
            hover,
            on_paste,
        ))
        .into_any_element()
}
