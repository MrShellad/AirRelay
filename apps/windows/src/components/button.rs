//! Reusable Button component supporting variants, sizes, and interactive states
//! (default, hover, selected/active, focus_visible, disabled, loading).

use gpui::{
    App, ClickEvent, FontWeight, KeyDownEvent, Rgba, Role, SharedString, Window, div, prelude::*,
};

use crate::{
    components::tooltip::{AnchoredTooltipExt, Tooltip},
    icons::{self, Icon},
    theme::{Theme, radius, sp as px, typography},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "full component variant API")]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Tinted,
    SuccessTinted,
    Ghost,
    Danger,
    Selected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "full component size API")]
pub enum ButtonSize {
    Xs,
    Sm,
    Md,
    Icon,
    IconSm,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type KeyActivateHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

pub struct Button {
    id: SharedString,
    label: Option<SharedString>,
    aria_label: SharedString,
    icon: Option<Icon>,
    icon_rotation_rad: Option<f32>,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    loading: bool,
    full_width: bool,
    tooltip: Option<Tooltip>,
    on_click: Option<ClickHandler>,
    on_key_activate: Option<KeyActivateHandler>,
}

#[allow(dead_code, reason = "builder methods exposed for all UI callers")]
impl Button {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        let label_str: SharedString = label.into();
        Self {
            id: id.into(),
            aria_label: label_str.clone(),
            label: Some(label_str),
            icon: None,
            icon_rotation_rad: None,
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Md,
            disabled: false,
            loading: false,
            full_width: false,
            tooltip: None,
            on_click: None,
            on_key_activate: None,
        }
    }

    pub fn icon_only(
        id: impl Into<SharedString>,
        icon: Icon,
        aria_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            label: None,
            aria_label: aria_label.into(),
            icon: Some(icon),
            icon_rotation_rad: None,
            variant: ButtonVariant::Ghost,
            size: ButtonSize::Icon,
            disabled: false,
            loading: false,
            full_width: false,
            tooltip: None,
            on_click: None,
            on_key_activate: None,
        }
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = label.into();
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_rotation(mut self, angle_rad: f32) -> Self {
        self.icon_rotation_rad = Some(angle_rad);
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    pub fn tooltip(mut self, tooltip: Tooltip) -> Self {
        self.tooltip = Some(tooltip);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_key_activate(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_key_activate = Some(Box::new(handler));
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Stateful<gpui::Div> {
        let interactive = !self.disabled && !self.loading;
        let (bg, fg, hover_bg, hover_fg) = resolve_colors(self.variant, interactive, theme);

        let (height, px_pad, text_size, icon_size, corner_radius) = match self.size {
            ButtonSize::Xs => (24.0, 8.0, typography::MICRO, 11.0, radius::MD),
            ButtonSize::Sm => (28.0, 10.0, typography::XXS, 13.0, radius::LG),
            ButtonSize::Md => (34.0, 12.0, typography::XS, 14.0, radius::LG),
            ButtonSize::Icon => (32.0, 0.0, typography::XS, 15.0, radius::LG),
            ButtonSize::IconSm => (26.0, 0.0, typography::XXS, 13.5, radius::MD),
        };

        let display_icon = if self.loading {
            Some(Icon::Refresh)
        } else {
            self.icon
        };

        let mut el = div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.aria_label)
            .h(px(height))
            .rounded(px(corner_radius))
            .bg(bg)
            .text_color(fg)
            .text_size(px(text_size))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0));

        if matches!(self.size, ButtonSize::Icon | ButtonSize::IconSm) {
            el = el.w(px(height));
        } else {
            el = el.px(px(px_pad));
        }

        if self.full_width {
            el = el.flex_1();
        }

        if interactive {
            match self.variant {
                ButtonVariant::Primary => {
                    el = el.shadow(theme.shadow_accent_button(theme.blue_600));
                }
                ButtonVariant::Danger => {
                    el = el.shadow(theme.shadow_accent_button(theme.rose_500));
                }
                _ => {}
            }
            el = el
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
                .focus_visible(move |style| {
                    style.bg(theme.focus_surface).text_color(theme.text_white)
                });
            if let Some(on_click) = self.on_click {
                el = el
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(move |event, window, cx| {
                        cx.stop_propagation();
                        on_click(event, window, cx);
                    });
            }
            if let Some(on_key) = self.on_key_activate {
                el = el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        on_key(window, cx);
                    }
                });
            }
        } else {
            el = el.cursor_default();
        }

        if let Some(icon) = display_icon {
            let icon_svg = match self.icon_rotation_rad {
                Some(angle) => icons::render_rotated(icon, icon_size, fg, angle),
                None => icons::render(icon, icon_size, fg),
            };
            el = el.child(icon_svg);
        }
        if let Some(label) = self.label {
            el = el.child(label);
        }

        if let Some(tip) = self.tooltip {
            el = el.anchored_tooltip(tip, theme);
        }

        el
    }
}

fn resolve_colors(
    variant: ButtonVariant,
    interactive: bool,
    theme: Theme,
) -> (Rgba, Rgba, Rgba, Rgba) {
    if !interactive {
        return (
            theme.surface_disabled,
            theme.text_dim,
            theme.surface_disabled,
            theme.text_dim,
        );
    }
    match variant {
        ButtonVariant::Primary => (
            theme.blue_600,
            theme.text_on_accent,
            theme.blue_500,
            theme.text_on_accent,
        ),
        ButtonVariant::Secondary => (
            theme.surface_control,
            theme.text_primary,
            theme.surface_hover,
            theme.text_white,
        ),
        ButtonVariant::Tinted => (
            theme.blue_tint_bg,
            theme.blue_300,
            theme.blue_600,
            theme.text_on_accent,
        ),
        ButtonVariant::SuccessTinted => (
            theme.emerald_tint_bg,
            theme.emerald_400,
            theme.emerald_600,
            theme.text_on_accent,
        ),
        ButtonVariant::Ghost => (
            gpui::rgba(0x00000000),
            theme.text_muted,
            theme.surface_hover,
            theme.text_white,
        ),
        ButtonVariant::Danger => (
            theme.rose_500,
            theme.text_on_accent,
            theme.rose_400,
            theme.text_on_accent,
        ),
        ButtonVariant::Selected => (
            theme.surface_selected,
            theme.blue_300,
            theme.surface_hover,
            theme.text_white,
        ),
    }
}
