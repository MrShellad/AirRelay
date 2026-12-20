//! Reusable ButtonGroup (segmented / grouped actions) using recessed surface tracks
//! and full-fill active/hover/focus/disabled states without borders or dividers.

use std::{cell::RefCell, rc::Rc};

use gpui::{
    AnimationExt, App, Bounds, ClickEvent, Corners, FontWeight, Pixels, Role, SharedString,
    SpringAnimation, Window, canvas, div, fill, prelude::*, size,
};

use crate::{
    components::direction::Directional,
    localization::Language,
    theme::{Theme, motion, radius, sp as px, typography},
};

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "full component orientation API")]
pub enum ButtonGroupOrientation {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code, reason = "full component size API")]
pub enum ButtonGroupSize {
    Sm,
    Md,
}

pub struct ButtonGroupItem {
    id: SharedString,
    label: SharedString,
    active: bool,
    disabled: bool,
    on_click: Option<ClickHandler>,
}

#[allow(dead_code, reason = "builder API for grouped buttons")]
impl ButtonGroupItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            active: false,
            disabled: false,
            on_click: None,
        }
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

pub struct ButtonGroup {
    id: SharedString,
    aria_label: SharedString,
    items: Vec<ButtonGroupItem>,
    orientation: ButtonGroupOrientation,
    size: ButtonGroupSize,
    use_primary_active: bool,
    animate_selection: bool,
    language: Language,
}

#[allow(dead_code, reason = "builder API for ButtonGroup")]
impl ButtonGroup {
    pub fn new(id: impl Into<SharedString>, aria_label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            aria_label: aria_label.into(),
            items: Vec::new(),
            orientation: ButtonGroupOrientation::Horizontal,
            size: ButtonGroupSize::Sm,
            use_primary_active: true,
            animate_selection: false,
            language: Language::SimplifiedChinese,
        }
    }

    pub fn item(mut self, item: ButtonGroupItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn items(mut self, items: impl IntoIterator<Item = ButtonGroupItem>) -> Self {
        self.items.extend(items);
        self
    }

    pub fn orientation(mut self, orientation: ButtonGroupOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn size(mut self, size: ButtonGroupSize) -> Self {
        self.size = size;
        self
    }

    pub fn surface_active_style(mut self) -> Self {
        self.use_primary_active = false;
        self
    }

    pub fn animated_selection(mut self) -> Self {
        self.animate_selection = true;
        self
    }

    pub(crate) fn language(mut self, language: Language) -> Self {
        self.language = language;
        self
    }

    pub fn render(self, theme: Theme) -> gpui::Stateful<gpui::Div> {
        let (py, text_size) = match self.size {
            ButtonGroupSize::Sm => (5.0, typography::XXS),
            ButtonGroupSize::Md => (7.0, typography::XS),
        };
        let active_bg = if self.use_primary_active {
            theme.blue_600
        } else {
            theme.segmented_active()
        };
        let outer_radius = 10.0;
        let track_inset = 3.0;
        let inner_radius = radius::concentric(outer_radius, track_inset);

        let mut container = div()
            .p(px(track_inset))
            .rounded(px(outer_radius))
            .bg(theme.segmented_track)
            .flex()
            .gap(px(2.0));

        if self.orientation == ButtonGroupOrientation::Vertical {
            container = container.flex_col();
        } else {
            container = container.reading_order(self.language);
        }

        let mut active_items = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.active);
        let has_thumb = match (active_items.next(), active_items.next()) {
            (Some((index, item)), None) if self.animate_selection && !item.disabled => {
                let bounds = Rc::new(RefCell::new(Vec::new()));
                let thumb_bounds = bounds.clone();
                let thumb = div().absolute().inset_0().with_spring(
                    "selection-thumb",
                    SpringAnimation::new(motion::TAB_SELECTION).to(index as f32),
                    move |layer, position| {
                        layer.child(
                            canvas(
                                |_, _, _| (),
                                move |_, (), window, _| {
                                    let children = thumb_bounds.borrow();
                                    // The first child is the absolute thumb layer itself.
                                    let bounds = selection_bounds(&children[1..], position);
                                    let corners = Corners::from(
                                        px(inner_radius).to_pixels(window.rem_size()),
                                    );
                                    window.paint_drop_shadows(
                                        bounds,
                                        corners,
                                        &theme.shadow_control(),
                                    );
                                    window
                                        .paint_quad(fill(bounds, active_bg).corner_radii(corners));
                                },
                            )
                            .size_full(),
                        )
                    },
                );
                container = container
                    .relative()
                    .on_children_prepainted(move |children, _, _| {
                        *bounds.borrow_mut() = children;
                    })
                    .child(thumb);
                true
            }
            _ => false,
        };

        for item in self.items {
            let mut btn = div()
                .id(item.id)
                .role(Role::Button)
                .aria_label(item.label.clone())
                .flex_1()
                .px_2p5()
                .py(px(py))
                .rounded(px(inner_radius))
                .text_size(px(text_size))
                .whitespace_nowrap()
                .font_weight(if item.active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .flex()
                .items_center()
                .justify_center();

            if item.disabled {
                btn = btn
                    .bg(gpui::rgba(0x00000000))
                    .text_color(theme.text_dim)
                    .cursor_default();
            } else {
                let active_fg = if self.use_primary_active {
                    theme.text_on_accent
                } else {
                    theme.text_white
                };
                btn = btn
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .bg(if item.active && !has_thumb {
                        active_bg
                    } else {
                        gpui::rgba(0x00000000)
                    })
                    .text_color(if item.active {
                        active_fg
                    } else {
                        theme.text_muted
                    })
                    .when(item.active && !has_thumb, |el| {
                        el.shadow(theme.shadow_control())
                    })
                    .when(!item.active, |el| {
                        el.hover(move |s| s.bg(theme.surface_hover).text_color(theme.text_white))
                    })
                    .focus_visible(move |s| {
                        s.bg(theme.focus_surface).text_color(theme.text_on_accent)
                    });
                if let Some(on_click) = item.on_click {
                    btn = btn.on_click(on_click);
                }
            }

            container = container.child(btn.child(item.label));
        }

        container
            .id(self.id)
            .role(Role::Group)
            .aria_label(self.aria_label)
    }
}

fn selection_bounds(segments: &[Bounds<Pixels>], position: f32) -> Bounds<Pixels> {
    if segments.len() == 1 {
        return segments[0];
    }

    let start = (position.floor() as usize).min(segments.len() - 2);
    let offset = position - start as f32;
    let from = segments[start];
    let to = segments[start + 1];
    Bounds::new(
        from.origin + (to.origin - from.origin) * offset,
        size(
            from.size.width + (to.size.width - from.size.width) * offset,
            from.size.height + (to.size.height - from.size.height) * offset,
        ),
    )
}
