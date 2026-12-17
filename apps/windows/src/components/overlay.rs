//! Shared ordering for floating UI surfaces.
//!
//! GPUI deferred priorities are global within a window, so every reusable floating
//! surface must use this table instead of choosing a local priority.

use gpui::{Deferred, IntoElement, deferred};

/// Anchored menus, popovers, and context menus stay below modal dialogs.
pub const POPOVER_PRIORITY: usize = 10;
/// Modal backdrops and dialogs cover all ordinary anchored surfaces.
pub const MODAL_PRIORITY: usize = 20;
/// Reserved for controls that must escape a modal (for example, a future portal menu).
#[allow(dead_code)]
pub const MODAL_CONTROL_PRIORITY: usize = 30;
/// Reserved for blocking system level prompts.
#[allow(dead_code)]
pub const SYSTEM_PROMPT_PRIORITY: usize = 40;

pub fn at_priority(element: impl IntoElement, priority: usize) -> Deferred {
    deferred(element).with_priority(priority)
}
