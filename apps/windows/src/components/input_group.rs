//! Reusable InputGroup component that composes leading addon, an embedded `Input`,
//! and trailing addon / action `Button` in a single recessed surface container.

use gpui::{AnyElement, IntoElement, SharedString, div, prelude::*};

use crate::{
    components::{direction::Directional, input::Input},
    theme::{Theme, radius, sp as px, typography},
};

pub struct InputGroup {
    label: Option<SharedString>,
    prefix: Option<SharedString>,
    input: Input,
    trailing: Option<AnyElement>,
    error: Option<SharedString>,
}

#[allow(dead_code, reason = "full InputGroup builder API")]
impl InputGroup {
    pub fn new(input: Input) -> Self {
        Self {
            label: None,
            prefix: None,
            input: input.embedded(true),
            trailing: None,
            error: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn prefix(mut self, prefix: impl Into<SharedString>) -> Self {
        self.prefix = Some(prefix.into());
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub fn error(mut self, error: Option<impl Into<SharedString>>) -> Self {
        self.error = error.map(Into::into);
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Div {
        let group_bg = if self.error.is_some() {
            theme.rose_tint_bg
        } else {
            theme.chrome
        };

        let mut row = div()
            .w_full()
            .p_1()
            .rounded(px(radius::LG))
            .bg(group_bg)
            .flex()
            .reading_order(self.input.layout_language())
            .items_center()
            .gap_1();

        if let Some(prefix) = self.prefix {
            row = row.child(
                div()
                    .h(px(32.0))
                    .px_2()
                    .rounded(px(radius::MD))
                    .bg(theme.surface_raised)
                    .flex()
                    .items_center()
                    .font_family(typography::FONT_MONO)
                    .text_size(px(typography::XXS))
                    .text_color(theme.text_muted)
                    .child(prefix),
            );
        }

        row = row.child(self.input.render(theme));

        if let Some(trailing) = self.trailing {
            row = row.child(trailing);
        }

        div()
            .w_full()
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
            .child(row)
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
