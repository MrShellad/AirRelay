//! Reusable Resizable state and drag handle supporting Horizontal and Vertical
//! panel resizing with clamped bounds and double-click reset (zero divider lines).

use gpui::{App, MouseDownEvent, Role, SharedString, Window, div, prelude::*};

use crate::theme::{Theme, radius, sp as px};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResizableOrientation {
    /// Vertical handle resizing left/right panel width.
    Horizontal,
    /// Horizontal handle resizing top/bottom panel height.
    #[allow(dead_code, reason = "reusable resizable handle orientation")]
    Vertical,
}

/// Clamped dimension state for a resizable panel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizableState {
    pub size_dp: f32,
    pub default_dp: f32,
    pub min_dp: f32,
    pub max_dp: f32,
}

impl ResizableState {
    pub fn new(default_dp: f32, min_dp: f32, max_dp: f32) -> Self {
        let clamped = default_dp.clamp(min_dp, max_dp);
        Self {
            size_dp: clamped,
            default_dp: clamped,
            min_dp,
            max_dp,
        }
    }

    pub fn set_size(&mut self, value_dp: f32) {
        self.size_dp = value_dp.clamp(self.min_dp, self.max_dp);
    }

    pub fn reset(&mut self) {
        self.size_dp = self.default_dp;
    }
}

type MouseDownHandler = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

pub struct ResizableHandle {
    id: SharedString,
    aria_label: SharedString,
    orientation: ResizableOrientation,
    active: bool,
    on_mouse_down: Option<MouseDownHandler>,
}

impl ResizableHandle {
    pub fn new(
        id: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        orientation: ResizableOrientation,
    ) -> Self {
        Self {
            id: id.into(),
            aria_label: aria_label.into(),
            orientation,
            active: false,
            on_mouse_down: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn on_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down = Some(Box::new(handler));
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Stateful<gpui::Div> {
        let pill_color = if self.active {
            theme.blue_500
        } else {
            gpui::rgba(0x00000000)
        };

        let mut handle = div()
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.aria_label)
            .bg(if self.active {
                theme.surface_hover
            } else {
                theme.surface_base
            })
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(theme.surface_hover));

        handle = match self.orientation {
            ResizableOrientation::Horizontal => {
                handle.w(px(6.0)).h_full().cursor_col_resize().child(
                    div()
                        .w(px(2.0))
                        .h(px(32.0))
                        .rounded(px(radius::FULL))
                        .bg(pill_color),
                )
            }
            ResizableOrientation::Vertical => handle.h(px(6.0)).w_full().cursor_row_resize().child(
                div()
                    .h(px(2.0))
                    .w(px(36.0))
                    .rounded(px(radius::FULL))
                    .bg(pill_color),
            ),
        };

        if let Some(on_mouse_down) = self.on_mouse_down {
            handle = handle.on_mouse_down(gpui::MouseButton::Left, on_mouse_down);
        }

        handle
    }
}

#[cfg(test)]
mod tests {
    use super::ResizableState;

    #[test]
    fn resizable_state_clamps_and_resets() {
        let mut state = ResizableState::new(304.0, 264.0, 360.0);
        state.set_size(120.0);
        assert_eq!(state.size_dp, 264.0);
        state.set_size(500.0);
        assert_eq!(state.size_dp, 360.0);
        state.reset();
        assert_eq!(state.size_dp, 304.0);
    }
}
