use gpui::Styled;

use crate::localization::Language;

/// GPUI lays out flex rows left-to-right unless the view explicitly reverses them.
pub(crate) trait Directional: Styled + Sized {
    fn reading_order(self, language: Language) -> Self {
        if language.is_rtl() {
            self.flex_row_reverse()
        } else {
            self
        }
    }

    fn inline_start(self, language: Language) -> Self {
        if language.is_rtl() {
            self.right_0()
        } else {
            self.left_0()
        }
    }

    fn inline_end(self, language: Language) -> Self {
        if language.is_rtl() {
            self.left_0()
        } else {
            self.right_0()
        }
    }
}

impl<T: Styled> Directional for T {}
