//! Reusable Popover floating surface container (zero borders/shadows).
//!
//! Renders an anchored surface panel above sibling content using GPUI deferred/absolute
//! positioning with optional title header and close button.

use gpui::{
    AnyElement, App, ClickEvent, Deferred, FontWeight, IntoElement, MouseButton, Role,
    SharedString, Window, div, prelude::*,
};

use crate::{
    components::direction::Directional,
    components::overlay::{POPOVER_PRIORITY, at_priority},
    icons::{self, Icon},
    localization::{Language, Message},
    theme::{Theme, radius, sp as px, typography},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "full Popover placement options")]
pub enum PopoverPlacement {
    BottomStart,
    BottomEnd,
    TopStart,
    TopEnd,
}

type CloseHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub struct Popover {
    id: SharedString,
    title: Option<SharedString>,
    placement: PopoverPlacement,
    width: Option<f32>,
    on_close: Option<CloseHandler>,
    content: Option<AnyElement>,
    language: Language,
}

#[allow(dead_code, reason = "full Popover builder API")]
impl Popover {
    pub fn new(id: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: None,
            placement: PopoverPlacement::BottomStart,
            width: None,
            on_close: None,
            content: None,
            language: Language::SimplifiedChinese,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub fn placement(mut self, placement: PopoverPlacement) -> Self {
        self.placement = placement;
        self
    }

    pub fn width(mut self, width_dp: f32) -> Self {
        self.width = Some(width_dp);
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.content = Some(child.into_any_element());
        self
    }

    pub fn render(self, theme: Theme) -> Deferred {
        let mut panel = div()
            .id(self.id)
            .role(Role::Dialog)
            .occlude()
            .absolute()
            .p_3()
            .rounded(px(radius::XL))
            .bg(theme.popover_bg)
            .shadow(theme.shadow_floating())
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(|_, _, cx| {
                cx.stop_propagation();
            });

        panel = match self.placement {
            PopoverPlacement::BottomStart => panel.top_full().inline_start(self.language).mt_1(),
            PopoverPlacement::BottomEnd => panel.top_full().inline_end(self.language).mt_1(),
            PopoverPlacement::TopStart => panel.bottom_full().inline_start(self.language).mb_1(),
            PopoverPlacement::TopEnd => panel.bottom_full().inline_end(self.language).mb_1(),
        };

        if let Some(w) = self.width {
            panel = panel.w(px(w));
        } else {
            panel = panel.w_full();
        }

        if let Some(title) = self.title {
            let mut header = div()
                .flex()
                .reading_order(self.language)
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_size(px(typography::XS))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_white)
                        .child(title),
                );
            if let Some(on_close) = self.on_close {
                header = header.child(
                    div()
                        .id("popover-close-btn")
                        .focusable()
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.language.text(Message::ClosePopover))
                        .size(px(24.0))
                        .rounded(px(radius::MD))
                        .bg(gpui::rgba(0x00000000))
                        .hover(move |s| s.bg(theme.surface_hover))
                        .focus_visible(move |s| s.bg(theme.focus_surface))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(on_close)
                        .child(icons::render(Icon::Close, 12.0, theme.text_muted)),
                );
            }
            panel = panel.child(header);
        }

        if let Some(content) = self.content {
            panel = panel.child(content);
        }

        at_priority(panel, POPOVER_PRIORITY)
    }
}
