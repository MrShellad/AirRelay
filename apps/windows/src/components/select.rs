//! Reusable Select component with top label, expandable option menu,
//! and Default / Open / Disabled / Error states (zero borders/shadows).

use gpui::{App, ClickEvent, FontWeight, Role, SharedString, Window, div, prelude::*};

use crate::{
    components::direction::Directional,
    localization::Language,
    theme::{Theme, radius, sp as px, typography},
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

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
        let trigger_bg = if self.disabled {
            theme.chrome
        } else if has_error {
            theme.rose_tint_bg
        } else if self.open {
            theme.surface_selected
        } else {
            theme.surface_raised
        };

        let aria = match &self.label {
            Some(lbl) => format!("{lbl}：{}", self.selected_label),
            None => self.selected_label.to_string(),
        };

        let mut trigger = div()
            .id(self.id)
            .role(Role::ComboBox)
            .aria_label(aria)
            .w_full()
            .h(px(36.0))
            .px(px(10.0))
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
                    .text_color(if self.disabled {
                        theme.text_dim
                    } else {
                        theme.text_primary
                    })
                    .child(self.selected_label),
            )
            .child(
                div()
                    .text_size(px(typography::MICRO))
                    .text_color(if self.open {
                        theme.cyan_400
                    } else {
                        theme.text_muted
                    })
                    .child(if self.open { "▴" } else { "▾" }),
            );

        if !self.disabled {
            trigger = trigger
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .hover(move |s| s.bg(theme.surface_hover))
                .focus_visible(move |s| s.bg(theme.focus_surface).text_color(theme.text_white));
            if let Some(on_toggle) = self.on_toggle {
                trigger = trigger.on_click(on_toggle);
            }
        } else {
            trigger = trigger.cursor_default();
        }

        let menu = div()
            .p_1()
            .rounded(px(radius::LG))
            .bg(theme.chrome)
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(self.options.into_iter().map(|opt| {
                let mut row = div()
                    .id(opt.id)
                    .role(Role::MenuItem)
                    .aria_label(opt.label.clone())
                    .w_full()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(radius::MD))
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
                    .child(div().truncate().child(opt.label));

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
                            theme.chrome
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
                    if let Some(on_select) = opt.on_select {
                        row = row.on_click(on_select);
                    }
                }
                row
            }));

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
            .child(trigger)
            .when(self.open && !self.disabled, |col| col.child(menu))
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
