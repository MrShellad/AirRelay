//! Reusable Switch component supporting Off, On, Disabled, and Loading states
//! with explicit accessible state labeling and full-fill keyboard focus.

use gpui::{App, ClickEvent, Rgba, Role, SharedString, Window, div, prelude::*};

use crate::{
    components::direction::Directional,
    localization::{Language, Message},
    theme::{Theme, radius, sp as px, typography},
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

pub struct Switch {
    id: SharedString,
    aria_label: SharedString,
    checked: bool,
    disabled: bool,
    loading: bool,
    show_state_text: bool,
    active_bg: Option<Rgba>,
    language: Language,
    on_toggle: Option<ClickHandler>,
}

#[allow(dead_code, reason = "full Switch state builder API")]
impl Switch {
    pub fn new(
        id: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        checked: bool,
    ) -> Self {
        Self {
            id: id.into(),
            aria_label: aria_label.into(),
            checked,
            disabled: false,
            loading: false,
            show_state_text: false,
            active_bg: None,
            language: Language::SimplifiedChinese,
            on_toggle: None,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn show_state_text(mut self, show: bool) -> Self {
        self.show_state_text = show;
        self
    }

    pub fn active_color(mut self, color: Rgba) -> Self {
        self.active_bg = Some(color);
        self
    }

    pub fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub fn on_toggle(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Div {
        let interactive = !self.disabled && !self.loading;
        let on_color = self.active_bg.unwrap_or(theme.emerald_600);
        let track_bg = if !interactive {
            theme.surface_disabled
        } else if self.checked {
            on_color
        } else {
            theme.segmented_track
        };
        let knob_bg = if !interactive {
            theme.text_dim
        } else if self.checked || theme.is_light {
            theme.text_on_accent
        } else {
            theme.text_muted
        };
        let state_text = if self.loading {
            self.language.text(Message::Switching)
        } else if self.disabled {
            self.language.text(Message::Unavailable)
        } else if self.checked {
            self.language.text(Message::On)
        } else {
            self.language.text(Message::Off)
        };

        let mut track = div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(format!("{}：{}", self.aria_label, state_text))
            .w(px(40.0))
            .h(px(22.0))
            .p(px(3.0))
            .rounded(px(radius::FULL))
            .bg(track_bg)
            .when(interactive && self.checked, |el| {
                el.shadow(theme.glow(on_color, 8.0, 0.38))
            })
            .flex()
            .reading_order(self.language)
            .items_center()
            .when(self.checked, |el| el.justify_end())
            .child(
                div()
                    .size(px(16.0))
                    .rounded(px(radius::FULL))
                    .bg(knob_bg)
                    .when(interactive, |knob| knob.shadow(theme.shadow_control())),
            );

        if interactive {
            track = track
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .focus_visible(move |s| s.bg(theme.focus_surface));
            if let Some(on_toggle) = self.on_toggle {
                track = track.on_click(on_toggle);
            }
        } else {
            track = track.cursor_default();
        }

        div()
            .flex()
            .reading_order(self.language)
            .items_center()
            .gap_2()
            .when(self.show_state_text, |row| {
                row.child(
                    div()
                        .text_size(px(typography::MICRO))
                        .text_color(if self.checked && interactive {
                            theme.emerald_400
                        } else {
                            theme.text_dim
                        })
                        .child(state_text),
                )
            })
            .child(track)
    }
}
