//! Reusable Select component with top label, floating overlay option menu,
//! smooth open/close animations, concentric radii, and Default / Open / Disabled / Error states.

use std::f32::consts::PI;

use gpui::{App, ClickEvent, FontWeight, MouseButton, Role, SharedString, Window, div, prelude::*};

use crate::{
    components::{
        direction::Directional,
        overlay::{MODAL_CONTROL_PRIORITY, POPOVER_PRIORITY, at_priority},
    },
    icons::{self, Icon},
    localization::Language,
    theme::{Theme, radius, sp as px, typography},
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Vertical anchor direction for the floating [`Select`] dropdown menu.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SelectPlacement {
    #[default]
    Bottom,
    Top,
}

pub struct SelectOption {
    pub id: SharedString,
    pub label: SharedString,
    pub selected: bool,
    pub disabled: bool,
    pub on_select: Option<ClickHandler>,
}

#[allow(dead_code, reason = "full SelectOption builder API")]
impl SelectOption {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            disabled: false,
            on_select: None,
        }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Box::new(handler));
        self
    }
}

pub struct Select {
    id: SharedString,
    label: Option<SharedString>,
    selected_label: SharedString,
    open: bool,
    open_progress: Option<f32>,
    placement: SelectPlacement,
    in_modal: bool,
    max_menu_height: f32,
    disabled: bool,
    error: Option<SharedString>,
    on_toggle: Option<ClickHandler>,
    options: Vec<SelectOption>,
    language: Language,
}

#[allow(dead_code, reason = "full Select builder API")]
impl Select {
    pub fn new(id: impl Into<SharedString>, selected_label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            selected_label: selected_label.into(),
            open: false,
            open_progress: None,
            placement: SelectPlacement::Bottom,
            in_modal: false,
            max_menu_height: 240.0,
            disabled: false,
            error: None,
            on_toggle: None,
            options: Vec::new(),
            language: Language::SimplifiedChinese,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub(crate) fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Drives the smooth open (`0.0 -> 1.0`) and close (`1.0 -> 0.0`) dropdown animation.
    pub fn open_progress(mut self, progress: f32) -> Self {
        self.open_progress = Some(progress.clamp(0.0, 1.0));
        self
    }

    /// Controls whether the floating option menu opens below or above the trigger.
    pub fn placement(mut self, placement: SelectPlacement) -> Self {
        self.placement = placement;
        self
    }

    /// Elevates the floating menu to `MODAL_CONTROL_PRIORITY` so selects inside modal dialogs
    /// escape modal clipping and stack cleanly above the dialog surface.
    pub fn in_modal(mut self, in_modal: bool) -> Self {
        self.in_modal = in_modal;
        self
    }

    pub fn max_menu_height(mut self, max_h_dp: f32) -> Self {
        self.max_menu_height = max_h_dp.max(80.0);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }

    pub fn options(mut self, options: impl IntoIterator<Item = SelectOption>) -> Self {
        self.options.extend(options);
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Div {
        let language = self.language;
        let has_error = self.error.is_some();
        let progress = self
            .open_progress
            .unwrap_or(if self.open { 1.0 } else { 0.0 })
            .clamp(0.0, 1.0);
        let is_visually_open = self.open || progress > 0.005;
        let show_menu = !self.disabled && is_visually_open && !self.options.is_empty();
        let accept_option_clicks = self.open;

        let trigger_bg = if self.disabled {
            theme.surface_disabled
        } else if has_error {
            theme.rose_tint_bg
        } else if self.open {
            theme.surface_selected
        } else {
            theme.surface_control
        };

        let aria = match &self.label {
            Some(lbl) => format!("{lbl}：{}", self.selected_label),
            None => self.selected_label.to_string(),
        };

        let chevron_color = if self.disabled {
            theme.text_dim
        } else if self.open {
            theme.blue_400
        } else {
            theme.text_muted
        };

        let mut trigger = div()
            .id(self.id.clone())
            .role(Role::ComboBox)
            .aria_label(aria)
            .w_full()
            .h(px(38.0))
            .px(px(12.0))
            .rounded(px(radius::LG))
            .bg(trigger_bg)
            .flex()
            .reading_order(language)
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(typography::XS))
                    .font_weight(if self.open {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if self.disabled {
                        theme.text_dim
                    } else if self.open {
                        theme.text_white
                    } else {
                        theme.text_primary
                    })
                    .child(self.selected_label),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::render_rotated(
                        Icon::CaretDown,
                        13.0,
                        chevron_color,
                        progress * PI,
                    )),
            );

        if !self.disabled {
            trigger = trigger
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .when(!self.open, |el| {
                    el.hover(move |s| s.bg(theme.surface_hover))
                })
                .focus_visible(move |s| s.bg(theme.focus_surface).text_color(theme.text_white));
            if let Some(on_toggle) = self.on_toggle {
                trigger = trigger.on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_toggle(event, window, cx);
                });
            }
        } else {
            trigger = trigger.cursor_default();
        }

        let menu_overlay = if show_menu {
            let option_count = self.options.len();
            let estimated_full_h = ((option_count as f32) * 34.0 + 12.0).min(self.max_menu_height);
            let animated_max_h = (estimated_full_h * progress).max(1.0);
            let is_settled = progress >= 0.99;
            let slide_gap_dp = 4.0 - (1.0 - progress) * 6.0;
            let menu_outer_radius = radius::XL;
            let menu_inset = 4.0;
            let option_radius = radius::concentric(menu_outer_radius, menu_inset);
            let priority = if self.in_modal {
                MODAL_CONTROL_PRIORITY
            } else {
                POPOVER_PRIORITY
            };

            let mut list = div()
                .id(SharedString::from(format!("{}-menu-list", self.id)))
                .w_full()
                .max_h(px(animated_max_h))
                .flex()
                .flex_col()
                .gap(px(2.0));

            list = if is_settled {
                list.overflow_y_scroll()
            } else {
                list.overflow_hidden()
            };

            list = list.children(self.options.into_iter().map(|opt| {
                let mut row = div()
                    .id(opt.id)
                    .role(Role::MenuItem)
                    .aria_label(opt.label.clone())
                    .w_full()
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(option_radius))
                    .text_size(px(typography::XS))
                    .font_weight(if opt.selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .flex()
                    .reading_order(language)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().min_w_0().flex_1().truncate().child(opt.label))
                    .when(opt.selected, |r| {
                        r.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icons::render(Icon::Check, 13.0, theme.blue_400)),
                        )
                    });

                if opt.disabled {
                    row = row.text_color(theme.text_dim).cursor_default();
                } else {
                    row = row
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .bg(if opt.selected {
                            theme.surface_selected
                        } else {
                            gpui::rgba(0x00000000)
                        })
                        .text_color(if opt.selected {
                            theme.text_white
                        } else {
                            theme.text_secondary
                        })
                        .when(!opt.selected, |r| {
                            r.hover(move |s| s.bg(theme.surface_hover).text_color(theme.text_white))
                        })
                        .focus_visible(move |s| {
                            s.bg(theme.focus_surface).text_color(theme.text_white)
                        });
                    if accept_option_clicks && let Some(on_select) = opt.on_select {
                        row = row.on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            on_select(event, window, cx);
                        });
                    }
                }
                row
            }));

            let mut panel = div()
                .id(SharedString::from(format!("{}-menu", self.id)))
                .role(Role::ListBox)
                .occlude()
                .absolute()
                .left_0()
                .w_full()
                .p(px(menu_inset))
                .rounded(px(menu_outer_radius))
                .bg(theme.popover_bg)
                .shadow(theme.shadow_floating())
                .opacity(progress)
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
                })
                .child(list);

            panel = match self.placement {
                SelectPlacement::Bottom => panel.top_full().mt(px(slide_gap_dp)),
                SelectPlacement::Top => panel.bottom_full().mb(px(slide_gap_dp)),
            };

            Some(at_priority(panel, priority))
        } else {
            None
        };

        div()
            .flex()
            .flex_col()
            .gap_1()
            .when_some(self.label, |col, label| {
                col.child(
                    div()
                        .text_size(px(typography::XXS))
                        .text_color(theme.text_muted)
                        .child(label),
                )
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(trigger)
                    .when_some(menu_overlay, |anchor, menu| anchor.child(menu)),
            )
            .when_some(self.error, |col, err| {
                col.child(
                    div()
                        .text_size(px(typography::MICRO))
                        .text_color(theme.rose_400)
                        .child(err),
                )
            })
    }
}
