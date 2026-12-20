//! Reusable GPUI UI component library (`docs/design-tokens.md` & `docs/ui-ux.md`).
//!
//! All components are decoupled from domain state (`relay-core`), strictly avoid
//! borders/strokes/dividers/shadows, and express hierarchy and states through
//! layered surface colors and Phosphor `regular` icons.

pub mod button;
pub mod button_group;
pub mod direction;
pub mod input;
pub mod input_group;
pub mod overlay;
pub mod popover;
pub mod resizable;
pub mod select;
pub mod switch;
pub mod tooltip;
