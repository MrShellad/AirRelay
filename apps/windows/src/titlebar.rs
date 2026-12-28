//! Top navigation bar and window controls built with unified Button, Popover, Input, and InputGroup.

use std::sync::{Arc, OnceLock};

use gpui::{
    Context, FontWeight, Image, ImageFormat, IntoElement, Role, WindowControlArea, div, img,
    prelude::*,
};

use crate::{
    DesktopView,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        direction::Directional,
        popover::{Popover, PopoverPlacement},
        tooltip::{Tooltip, TooltipTone},
    },
    icons::{self, Icon},
    localization::Message,
    theme::{Theme, layout, radius, sp as px, typography},
    view_model::LayoutBreakpoint,
};

pub(crate) fn app_logo_png_bytes() -> &'static [u8] {
    include_bytes!(concat!(env!("OUT_DIR"), "/logo.png"))
}

fn app_logo_image() -> Arc<Image> {
    static LOGO: OnceLock<Arc<Image>> = OnceLock::new();
    Arc::clone(LOGO.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            app_logo_png_bytes().to_vec(),
        ))
    }))
}

impl DesktopView {
    pub(crate) fn render_titlebar(
        &self,
        theme: Theme,
        _viewport_width: f32,
        breakpoint: LayoutBreakpoint,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_maximized = self.window_maximized;
        let hovered_ctrl = self.hovered_window_control;
        let lang = self.ui.language;

        let brand_cluster = div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .reading_order(lang)
            .items_center()
            .gap_2()
            .window_control_area(WindowControlArea::Drag)
            .child(img(app_logo_image()).size(px(18.0)))
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_white)
                    .child("AirRelay"),
            );

        div()
            .id("top-toolbar")
            .relative()
            .h(px(layout::TOOLBAR_HEIGHT))
            .when(lang.is_rtl(), |bar| bar.pr_3().pl_2())
            .when(!lang.is_rtl(), |bar| bar.pl_3().pr_2())
            .bg(theme.chrome)
            .flex()
            .reading_order(lang)
            .items_center()
            .gap_2()
            // Left: Brand signature (sidebar collapse/expand lives at bottom of left sidebar / rail)
            .child(brand_cluster)
            // NDI-style real-time On Air / Preview badge reflecting this device's active states
            .when_some(
                {
                    let status = self.ui.local_on_air_status();
                    lang.format_on_air_badge(status)
                        .map(|text| (status.is_on_air(), text))
                },
                |bar, (is_program, text)| {
                    let dot_color = if is_program {
                        theme.rose_500
                    } else {
                        theme.emerald_400
                    };
                    let bg = if is_program {
                        theme.rose_tint_bg
                    } else {
                        theme.emerald_tint_bg
                    };
                    let fg = if is_program {
                        theme.rose_400
                    } else {
                        theme.emerald_400
                    };
                    bar.child(
                        div()
                            .flex_shrink_0()
                            .px(px(8.0))
                            .py(px(2.5))
                            .rounded(px(radius::FULL))
                            .bg(bg)
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .size(px(6.0))
                                    .rounded(px(radius::FULL))
                                    .bg(dot_color)
                                    .shadow(theme.glow(dot_color, 7.0, 0.65)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child(text),
                            ),
                    )
                },
            )
            // Flexible drag spacer between left brand and right toolbar actions
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w(px(16.0))
                    .window_control_area(WindowControlArea::Drag),
            )
            // Right: Interactive toolbar actions + always-visible native Windows control areas
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::icon_only(
                                    "add-device-button",
                                    if self.ui.show_add_device_popover {
                                        Icon::QrCodeFill
                                    } else {
                                        Icon::QrCode
                                    },
                                    lang.text(Message::AddConnectDevices),
                                )
                                .size(ButtonSize::IconSm)
                                .variant(if self.ui.show_add_device_popover {
                                    ButtonVariant::Selected
                                } else {
                                    ButtonVariant::Tinted
                                })
                                .tooltip(Tooltip::state(
                                    lang.text(Message::AddConnectDevices),
                                    if self.ui.is_scanning {
                                        lang.text(Message::Scanning)
                                    } else {
                                        lang.text(Message::DiscoverScanManual)
                                    },
                                    if self.ui.is_scanning {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.show_add_device_popover =
                                        !this.ui.show_add_device_popover;
                                    if this.ui.show_add_device_popover {
                                        this.trigger_lan_scan(cx);
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            )
                            .when(self.ui.show_add_device_popover, |anchor| {
                                anchor.child(
                                    Popover::new("add-device-popover")
                                        .language(lang)
                                        .title(lang.text(Message::AddConnectDevices))
                                        .placement(PopoverPlacement::BottomEnd)
                                        .width(560.0)
                                        .on_close(cx.listener(|this, _, _, cx| {
                                            this.ui.show_add_device_popover = false;
                                            cx.notify();
                                        }))
                                        .child(self.render_add_device_popover_body(theme, cx))
                                        .render(theme),
                                )
                            }),
                    )
                    .child(
                        Button::icon_only(
                            "pin-window-button",
                            if self.ui.is_pinned {
                                Icon::PushPinFill
                            } else {
                                Icon::PushPin
                            },
                            if self.ui.is_pinned {
                                lang.text(Message::UnpinWindow)
                            } else {
                                lang.text(Message::PinWindow)
                            },
                        )
                        .size(ButtonSize::IconSm)
                        .variant(if self.ui.is_pinned {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Ghost
                        })
                        .tooltip(Tooltip::state(
                            lang.text(Message::WindowPin),
                            if self.ui.is_pinned {
                                lang.text(Message::Pinned)
                            } else {
                                lang.text(Message::Unpinned)
                            },
                            if self.ui.is_pinned {
                                TooltipTone::Info
                            } else {
                                TooltipTone::Neutral
                            },
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ui.is_pinned = !this.ui.is_pinned;
                            cx.notify();
                        }))
                        .render(theme),
                    )
                    .when(breakpoint == LayoutBreakpoint::Compact, |view| {
                        view.child(
                            Button::new(
                                "inspector-button",
                                if inspector_visible {
                                    lang.text(Message::HideParameters)
                                } else {
                                    lang.text(Message::Parameters)
                                },
                            )
                            .variant(if inspector_visible {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Xs)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let next = !this.effective_inspector_visible();
                                this.inspector_override = Some(next);
                                if next && breakpoint == LayoutBreakpoint::Compact {
                                    this.sidebar_override = Some(false);
                                }
                                cx.notify();
                            }))
                            .render(theme),
                        )
                    })
                    .child(
                        Button::icon_only(
                            "open-settings-btn",
                            Icon::Gear,
                            lang.text(Message::OpenSettings),
                        )
                        .size(ButtonSize::IconSm)
                        .variant(if self.ui.show_settings_modal {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Ghost
                        })
                        .tooltip(Tooltip::state(
                            lang.text(Message::Settings),
                            if self.ui.show_settings_modal {
                                lang.text(Message::SettingsOpen)
                            } else {
                                lang.text(Message::AppearanceAudio)
                            },
                            if self.ui.show_settings_modal {
                                TooltipTone::Info
                            } else {
                                TooltipTone::Neutral
                            },
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.ui.show_settings_modal;
                            this.dismiss_overlays();
                            if next {
                                this.open_settings_modal(None, cx);
                            } else {
                                cx.notify();
                            }
                        }))
                        .render(theme),
                    )
                    .child(
                        div()
                            .when(lang.is_rtl(), |controls| controls.mr_2())
                            .when(!lang.is_rtl(), |controls| controls.ml_2())
                            .flex_shrink_0()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1()
                            .child(window_control_button(
                                "minimize-window",
                                lang.text(Message::MinimizeWindow),
                                Icon::Minimize,
                                Icon::MinimizeBold,
                                12.5,
                                13.5,
                                hovered_ctrl == Some("minimize-window"),
                                WindowControlArea::Min,
                                theme.text_white,
                                theme,
                                |window| window.minimize_window(),
                                cx,
                            ))
                            .child(window_control_button(
                                "maximize-window",
                                if is_maximized {
                                    lang.text(Message::RestoreWindow)
                                } else {
                                    lang.text(Message::MaximizeWindow)
                                },
                                if is_maximized {
                                    Icon::Restore
                                } else {
                                    Icon::Maximize
                                },
                                if is_maximized {
                                    Icon::RestoreBold
                                } else {
                                    Icon::MaximizeBold
                                },
                                if is_maximized { 12.5 } else { 11.5 },
                                if is_maximized { 13.5 } else { 13.0 },
                                hovered_ctrl == Some("maximize-window"),
                                WindowControlArea::Max,
                                theme.blue_400,
                                theme,
                                |window| window.zoom_window(),
                                cx,
                            ))
                            .child(window_control_button(
                                "close-window",
                                lang.text(Message::CloseWindow),
                                Icon::Close,
                                Icon::CloseBold,
                                12.5,
                                14.0,
                                hovered_ctrl == Some("close-window"),
                                WindowControlArea::Close,
                                theme.rose_500,
                                theme,
                                |window| window.remove_window(),
                                cx,
                            )),
                    ),
            )
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "explicit stateless window control builder"
)]
fn window_control_button(
    id: &'static str,
    label: &'static str,
    idle_icon: Icon,
    hover_icon: Icon,
    idle_size: f32,
    hover_size: f32,
    hovered: bool,
    control_area: WindowControlArea,
    hover_color: gpui::Rgba,
    theme: Theme,
    keyboard_action: fn(&mut gpui::Window),
    cx: &mut Context<DesktopView>,
) -> gpui::Stateful<gpui::Div> {
    let icon = if hovered { hover_icon } else { idle_icon };
    let size = if hovered { hover_size } else { idle_size };
    let is_close = control_area == WindowControlArea::Close;
    let bg = if hovered {
        if is_close {
            theme.rose_500
        } else {
            theme.surface_hover
        }
    } else {
        gpui::rgba(0x00000000)
    };
    let color = if hovered {
        if is_close {
            theme.text_on_accent
        } else {
            hover_color
        }
    } else {
        theme.text_muted
    };

    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .size(px(layout::TITLEBAR_BUTTON_SIZE))
        .rounded(px(radius::MD))
        .bg(bg)
        .focus_visible(move |style| style.bg(theme.focus_surface))
        .window_control_area(control_area)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_hover(cx.listener(move |this, is_hovered: &bool, _, cx| {
            let next = if *is_hovered {
                Some(id)
            } else if this.hovered_window_control == Some(id) {
                None
            } else {
                this.hovered_window_control
            };
            if this.hovered_window_control != next {
                this.hovered_window_control = next;
                cx.notify();
            }
        }))
        .on_key_down(move |event: &gpui::KeyDownEvent, window, _| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                keyboard_action(window);
            }
        })
        .child(icons::render(icon, size, color))
}
