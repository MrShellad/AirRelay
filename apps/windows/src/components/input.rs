//! Reusable interactive Input component supporting Default, Focused, Disabled,
//! ReadOnly, and Error states, real keyboard text entry, clear button, and
//! full-surface focus indication (zero borders/shadows).

use gpui::{App, ClickEvent, KeyDownEvent, Role, SharedString, Window, div, prelude::*};

use crate::{
    components::direction::Directional,
    icons::{self, Icon},
    localization::{Language, Message},
    theme::{Theme, radius, sp as px, typography},
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type KeyHandler = Box<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>;

/// Helper that mutates a `String` buffer in response to a GPUI `KeyDownEvent`.
/// Returns `true` if the value changed.
pub fn apply_key_to_text(buffer: &mut String, event: &KeyDownEvent) -> bool {
    match event.keystroke.key.as_str() {
        "backspace" => buffer.pop().is_some(),
        "escape" => false,
        _ => {
            if event.keystroke.modifiers.control
                || event.keystroke.modifiers.alt
                || event.keystroke.modifiers.platform
            {
                return false;
            }
            if let Some(ch) = &event.keystroke.key_char
                && !ch.chars().any(|c| c.is_control())
            {
                buffer.push_str(ch);
                return true;
            }
            false
        }
    }
}

pub struct Input {
    id: SharedString,
    label: Option<SharedString>,
    value: SharedString,
    placeholder: SharedString,
    leading_icon: Option<Icon>,
    monospace: bool,
    focused: bool,
    disabled: bool,
    read_only: bool,
    error: Option<SharedString>,
    embedded: bool,
    on_click: Option<ClickHandler>,
    on_key_down: Option<KeyHandler>,
    on_clear: Option<ClickHandler>,
    language: Language,
}

#[allow(dead_code, reason = "full Input builder API")]
impl Input {
    pub fn new(id: impl Into<SharedString>, value: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: None,
            value: value.into(),
            placeholder: SharedString::default(),
            leading_icon: None,
            monospace: false,
            focused: false,
            disabled: false,
            read_only: false,
            error: None,
            embedded: false,
            on_click: None,
            on_key_down: None,
            on_clear: None,
            language: Language::SimplifiedChinese,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub(crate) fn layout_language(&self) -> Language {
        self.language
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn leading_icon(mut self, icon: Icon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    pub fn monospace(mut self, monospace: bool) -> Self {
        self.monospace = monospace;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    /// Used by `InputGroup` so the inner input blends seamlessly into the group container.
    pub fn embedded(mut self, embedded: bool) -> Self {
        self.embedded = embedded;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_key_down = Some(Box::new(handler));
        self
    }

    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Box::new(handler));
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Div {
        let has_error = self.error.is_some();
        let is_empty = self.value.is_empty();
        let interactive = !self.disabled;

        let field_bg = if self.disabled {
            theme.chrome
        } else if has_error {
            theme.rose_tint_bg
        } else if self.focused {
            theme.surface_selected
        } else {
            theme.input_bg
        };

        let aria = self
            .label
            .clone()
            .unwrap_or_else(|| self.placeholder.clone());

        let mut field = div()
            .id(self.id.clone())
            .role(Role::TextInput)
            .aria_label(aria)
            .h(px(32.0))
            .flex_1()
            .min_w_0()
            .px(px(10.0))
            .rounded(px(radius::MD))
            .bg(field_bg)
            .flex()
            .reading_order(self.language)
            .items_center()
            .gap_2();

        if let Some(icon) = self.leading_icon {
            field = field.child(icons::render(
                icon,
                13.0,
                if self.focused {
                    theme.cyan_400
                } else {
                    theme.text_muted
                },
            ));
        }

        let mut text_box = div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .overflow_hidden()
            .text_size(px(typography::XS))
            .text_color(if self.disabled || is_empty {
                theme.text_dim
            } else {
                theme.text_primary
            });

        if self.monospace {
            text_box = text_box.font_family(typography::FONT_MONO).text_left();
        } else {
            text_box = text_box.reading_order(self.language);
        }

        text_box = text_box.child(if is_empty {
            self.placeholder.clone()
        } else {
            self.value.clone()
        });

        if self.focused && !self.disabled && !self.read_only {
            text_box = text_box.child(div().ml(px(1.0)).w(px(1.5)).h(px(13.0)).bg(theme.cyan_400));
        }

        field = field.child(text_box);

        if !is_empty
            && interactive
            && !self.read_only
            && let Some(on_clear) = self.on_clear
        {
            field = field.child(
                div()
                    .id(format!("{}-clear", self.id))
                    .role(Role::Button)
                    .aria_label(self.language.text(Message::ClearInput))
                    .size(px(18.0))
                    .rounded(px(radius::FULL))
                    .bg(theme.chrome)
                    .hover(move |s| s.bg(theme.surface_hover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(on_clear)
                    .child(icons::render(Icon::Close, 10.0, theme.text_muted)),
            );
        }

        if interactive {
            field = field
                .focusable()
                .tab_stop(true)
                .cursor_text()
                .hover(move |s| {
                    if self.focused {
                        s
                    } else {
                        s.bg(theme.surface_hover)
                    }
                })
                .focus_visible(move |s| s.bg(theme.surface_selected));
            if let Some(on_click) = self.on_click {
                field = field.on_click(on_click);
            }
            if !self.read_only
                && let Some(on_key_down) = self.on_key_down
            {
                field = field.on_key_down(on_key_down);
            }
        } else {
            field = field.cursor_default();
        }

        if self.embedded {
            return div().flex_1().min_w_0().flex().child(field);
        }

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
            .child(field)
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

#[cfg(test)]
mod tests {
    use super::apply_key_to_text;

    #[test]
    fn backspace_removes_last_char() {
        let mut buf = "192.168".to_string();
        let event = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("backspace").unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        assert!(apply_key_to_text(&mut buf, &event));
        assert_eq!(buf, "192.16");
    }
}
