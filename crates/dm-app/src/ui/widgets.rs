//! Reusable GPUI layout, button, input, and `rustyfiles`-inspired data-visualization primitives.
//!
//! Includes `rustyfiles`'s molten multi-segment bar (with hot writing caps), piece-map bar,
//! global speed skyline, Fluent selection pill, fixed-width tabular metric columns, and key chips.

use dm_core::SegmentRange;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px, relative, rgb,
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

/// Fluent rounded vertical selection pill inspired by `rustyfiles::theme::selection_pill`.
pub fn selection_pill(color: Hsla) -> Div {
    div()
        .absolute()
        .left(px(0.0))
        .top(px(12.0))
        .bottom(px(12.0))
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

/// Compact shortcut hint chip (`Ctrl+K`, `Space`, `Del`), inspired by `rustyfiles`'s command palette.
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

/// `rustyfiles`-inspired **molten multi-segment bar**: splits an HTTP download across its
/// connection byte ranges, with a bright leading "hot cap" on actively writing connections.
pub fn molten_segment_bar(
    segments: &[SegmentRange],
    total: u64,
    done: u64,
    fill: Hsla,
    hot_cap: Hsla,
    track: Hsla,
    height_px: f32,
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
                d.child(div().h_full().w(px(3.0)).rounded_full().bg(hot_cap))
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

/// Compact torrent/heatmap progress bar (64 cells, opacity ramp `0.2 + 0.8 * f`),
/// inspired by `rustyfiles`'s `downloads_view::map_bar`.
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

/// Calm indeterminate bar shown while a waiting download/magnet still has unknown size.
pub fn searching_bar(accent: Hsla, track: Hsla, height_px: f32) -> AnyElement {
    div()
        .relative()
        .h(px(height_px))
        .w_full()
        .rounded_full()
        .overflow_hidden()
        .bg(track)
        .child(
            div()
                .absolute()
                .top_0()
                .left(relative(0.32))
                .h_full()
                .w(relative(0.36))
                .rounded_full()
                .bg(accent.opacity(0.65)),
        )
        .into_any_element()
}

/// Global speed skyline inspired by `rustyfiles`'s `DownloadsView::render_skyline`:
/// thin columns over a crisp hairline baseline, brightest at the newest reading on the right.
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

/// Real-time 60-sample speed sparkline rendered as thin GPU bars inside the Inspector.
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
