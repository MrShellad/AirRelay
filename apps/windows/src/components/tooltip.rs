//! Reusable GPUI Tooltip component supporting single-line hints and multi-state status badges.
//!
//! Uses GPUI's native top-level tooltip overlay layer so tooltips are never clipped by
//! `overflow_hidden` or `overflow_*_scroll` ancestors, while adhering strictly to AirRelay's
//! borderless surface hierarchy, concentric corners, and restrained token-driven lighting.

use std::time::Duration;

use gpui::{
    AnyView, App, Context, FontWeight, IntoElement, Rgba, SharedString, Window, div, prelude::*,
};

use crate::theme::{Theme, radius, sp as px, typography};

/// Responsive hover delay before presenting a tooltip (matches macOS / pro audio responsiveness).
pub const TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(280);

/// Semantic tone for a Tooltip's live status indicator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    dead_code,
    reason = "complete semantic tone palette for multi-state tooltips"
)]
pub enum TooltipTone {
    Neutral,
    Info,
    Success,
    Warning,
    Danger,
}

/// Declarative Tooltip configuration that can be attached to `Button` or any `Stateful<Div>`.
#[derive(Clone, Debug)]
pub struct Tooltip {
    title: SharedString,
    status: Option<(SharedString, TooltipTone)>,
    detail: Option<SharedString>,
}

#[allow(
    dead_code,
    reason = "complete builder API for single-line and multi-state tooltips"
)]
impl Tooltip {
    /// Creates a concise single-line tooltip.
    pub fn text(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            status: None,
            detail: None,
        }
    }

    /// Creates a multi-state tooltip pairing a control name with its current semantic state.
    pub fn state(
        title: impl Into<SharedString>,
        status_label: impl Into<SharedString>,
        tone: TooltipTone,
    ) -> Self {
        Self {
            title: title.into(),
            status: Some((status_label.into(), tone)),
            detail: None,
        }
    }

    /// Appends a secondary hint line below the title/status row.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Converts this tooltip into a GPUI tooltip view builder closure for `.tooltip(...)`.
    pub fn build(self, theme: Theme) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_window, cx| {
            let model = self.clone();
            cx.new(move |_| TooltipView {
                tooltip: model,
                theme,
            })
            .into()
        }
    }
}

struct TooltipView {
    tooltip: Tooltip,
    theme: Theme,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let outer_radius = 10.0;
        let badge_radius = radius::concentric(outer_radius, 4.0);

        div()
            .max_w(px(260.0))
            .px(px(10.0))
            .py(px(7.0))
            .rounded(px(outer_radius))
            .bg(theme.popover_bg)
            .shadow(theme.shadow_floating())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(typography::XXS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_white)
                            .whitespace_nowrap()
                            .child(self.tooltip.title.clone()),
                    )
                    .when_some(self.tooltip.status.clone(), |row, (status_label, tone)| {
                        let (dot_color, text_color, badge_bg, should_glow) =
                            resolve_tone_colors(tone, theme);
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(badge_radius))
                                .bg(badge_bg)
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .size(px(5.0))
                                        .rounded(px(radius::FULL))
                                        .bg(dot_color)
                                        .when(should_glow, |dot| {
                                            dot.shadow(theme.glow(dot_color, 6.0, 0.55))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_size(px(typography::MICRO))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(text_color)
                                        .whitespace_nowrap()
                                        .child(status_label),
                                ),
                        )
                    }),
            )
            .when_some(self.tooltip.detail.clone(), |col, detail| {
                col.child(
                    div()
                        .text_size(px(typography::MICRO))
                        .text_color(theme.text_muted)
                        .child(detail),
                )
            })
    }
}

fn resolve_tone_colors(tone: TooltipTone, theme: Theme) -> (Rgba, Rgba, Rgba, bool) {
    match tone {
        TooltipTone::Neutral => (
            theme.text_dim,
            theme.text_secondary,
            theme.surface_control,
            false,
        ),
        TooltipTone::Info => (theme.cyan_400, theme.cyan_300, theme.cyan_tint_bg, true),
        TooltipTone::Success => (
            theme.emerald_400,
            theme.emerald_400,
            theme.emerald_tint_bg,
            true,
        ),
        TooltipTone::Warning => (
            theme.amber_400,
            theme.amber_400,
            theme.surface_control,
            true,
        ),
        TooltipTone::Danger => (theme.rose_400, theme.rose_400, theme.rose_tint_bg, true),
    }
}
