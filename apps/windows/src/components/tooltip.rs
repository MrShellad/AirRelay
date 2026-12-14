//! Reusable GPUI Tooltip component supporting single-line hints and multi-state status badges.
//!
//! Uses GPUI's native top-level tooltip overlay layer so tooltips are never clipped by
//! `overflow_hidden` or `overflow_*_scroll` ancestors, while adhering strictly to AirRelay's
//! borderless surface hierarchy, concentric corners, and restrained token-driven lighting.

use std::{cell::Cell, rc::Rc, time::Duration};

use gpui::{
    AnyElement, AnyView, App, Bounds, Context, Display, Div, Element, ElementId, FontWeight,
    GlobalElementId, InspectorElementId, IntoElement, LayoutId, Pixels, Point, Position, Rgba,
    SharedString, Size, Stateful, Style, Window, canvas, div, point, prelude::*,
};

use crate::theme::{Theme, radius, sp as px, typography};

/// Responsive hover delay before presenting a tooltip (matches macOS / pro audio responsiveness).
pub const TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(280);
const TOOLTIP_GAP: f32 = 6.0;
const WINDOW_MARGIN: f32 = 6.0;

pub type TooltipAnchor = Rc<Cell<Option<Bounds<Pixels>>>>;

/// Attaches a tooltip to the actual bounds of an interactive element.
pub trait AnchoredTooltipExt {
    fn anchored_tooltip(self, tooltip: Tooltip, theme: Theme) -> Self;
}

impl AnchoredTooltipExt for Stateful<Div> {
    fn anchored_tooltip(self, tooltip: Tooltip, theme: Theme) -> Self {
        let anchor: TooltipAnchor = Rc::new(Cell::new(None));
        let measured_anchor = Rc::clone(&anchor);
        self.relative()
            .child(
                canvas(
                    move |bounds, _, _| measured_anchor.set(Some(bounds)),
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .tooltip_show_delay(TOOLTIP_SHOW_DELAY)
            .tooltip(tooltip.build_with_anchor(theme, Some(anchor)))
    }
}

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
        self.build_with_anchor(theme, None)
    }

    /// Anchors the tooltip to a measured control instead of the mouse pointer.
    pub fn build_with_anchor(
        self,
        theme: Theme,
        anchor: Option<TooltipAnchor>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_window, cx| {
            let model = self.clone();
            let anchor = anchor.clone();
            cx.new(move |_| TooltipView {
                tooltip: model,
                theme,
                anchor,
            })
            .into()
        }
    }
}

struct TooltipView {
    tooltip: Tooltip,
    theme: Theme,
    anchor: Option<TooltipAnchor>,
}

impl Render for TooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let outer_radius = 10.0;
        let badge_radius = radius::concentric(outer_radius, 4.0);

        let body = div()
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
            });

        PositionedTooltip {
            body: body.into_any_element(),
            anchor: self.anchor.clone(),
        }
    }
}

/// The native tooltip layer handles hover timing and top-level painting. This element
/// replaces its cursor-based placement with measured control-based placement.
struct PositionedTooltip {
    body: AnyElement,
    anchor: Option<TooltipAnchor>,
}

impl IntoElement for PositionedTooltip {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for PositionedTooltip {
    type RequestLayoutState = LayoutId;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let body_layout = self.body.request_layout(window, cx);
        let layout = window.request_layout(
            Style {
                position: Position::Absolute,
                display: Display::Flex,
                ..Style::default()
            },
            [body_layout],
            cx,
        );
        (layout, body_layout)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        body_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let body_size = window.layout_bounds(*body_layout).size;
        let target = self
            .anchor
            .as_ref()
            .and_then(|anchor| anchor.get())
            .unwrap_or_else(|| Bounds::new(window.mouse_position(), Size::default()));
        let origin = choose_tooltip_origin(target, body_size, window.viewport_size());
        let offset = origin - bounds.origin;
        window.with_element_offset(offset, |window| self.body.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.body.paint(window, cx);
    }
}

fn choose_tooltip_origin(
    target: Bounds<Pixels>,
    tooltip: Size<Pixels>,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let (left, top, right, bottom) = (
        target.left().as_f32(),
        target.top().as_f32(),
        target.right().as_f32(),
        target.bottom().as_f32(),
    );
    let (width, height) = (tooltip.width.as_f32(), tooltip.height.as_f32());
    let (view_width, view_height) = (viewport.width.as_f32(), viewport.height.as_f32());
    let center_x = (left + right) / 2.0;
    let center_y = (top + bottom) / 2.0;
    let candidates = [
        (center_x - width / 2.0, top - TOOLTIP_GAP - height),
        (center_x - width / 2.0, bottom + TOOLTIP_GAP),
        (right + TOOLTIP_GAP, center_y - height / 2.0),
        (left - TOOLTIP_GAP - width, center_y - height / 2.0),
    ];
    let max_x = (view_width - WINDOW_MARGIN - width).max(WINDOW_MARGIN);
    let max_y = (view_height - WINDOW_MARGIN - height).max(WINDOW_MARGIN);
    let mut best = (f32::INFINITY, f32::INFINITY, 0.0, 0.0);
    for (x, y) in candidates {
        let clamped_x = x.clamp(WINDOW_MARGIN, max_x);
        let clamped_y = y.clamp(WINDOW_MARGIN, max_y);
        let overlap_width = (clamped_x + width).min(right) - clamped_x.max(left);
        let overlap_height = (clamped_y + height).min(bottom) - clamped_y.max(top);
        let overlap = overlap_width.max(0.0) * overlap_height.max(0.0);
        let displacement = (x - clamped_x).abs() + (y - clamped_y).abs();
        if (overlap, displacement) < (best.0, best.1) {
            best = (overlap, displacement, clamped_x, clamped_y);
        }
    }
    point(gpui::px(best.2), gpui::px(best.3))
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

#[cfg(test)]
mod tests {
    use gpui::{Bounds, point, px, size};

    use super::choose_tooltip_origin;

    #[test]
    fn places_tooltip_on_a_clear_side_of_its_control() {
        let tip = size(px(80.0), px(30.0));
        let viewport = size(px(300.0), px(200.0));

        let center = Bounds::new(point(px(130.0), px(90.0)), size(px(30.0), px(20.0)));
        let above = choose_tooltip_origin(center, tip, viewport);
        assert!(above.y + tip.height < center.top());

        let near_top = Bounds::new(point(px(130.0), px(5.0)), size(px(30.0), px(20.0)));
        let below = choose_tooltip_origin(near_top, tip, viewport);
        assert!(below.y > near_top.bottom());

        let short_viewport = size(px(300.0), px(60.0));
        let middle = Bounds::new(point(px(100.0), px(20.0)), size(px(30.0), px(20.0)));
        let right = choose_tooltip_origin(middle, tip, short_viewport);
        assert!(right.x > middle.right());

        let near_right = Bounds::new(point(px(255.0), px(20.0)), size(px(30.0), px(20.0)));
        let left = choose_tooltip_origin(near_right, tip, short_viewport);
        assert!(left.x + tip.width < near_right.left());
    }
}
