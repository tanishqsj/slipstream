//! Reusable GPUI layout and data-visualization primitives (no `gpui-component` dependency).

use gpui::{AnyElement, Div, IntoElement, ParentElement, Styled, div, px, relative};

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
pub fn progress_bar(fraction: f32, fill: gpui::Hsla, track: gpui::Hsla, height_px: f32) -> AnyElement {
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
pub fn badge(text: impl Into<gpui::SharedString>, fg: gpui::Hsla, bg: gpui::Hsla) -> impl IntoElement {
    div()
        .px(px(6.0))
        .py(px(2.0))
        .rounded(px(4.0))
        .bg(bg)
        .text_size(px(11.0))
        .text_color(fg)
        .child(text.into())
}
