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
        popover::{Popover, PopoverPlacement},
        tooltip::{Tooltip, TooltipTone},
    },
    icons::{self, Icon},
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
        sidebar_visible: bool,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_maximized = self.window_maximized;
        let hovered_ctrl = self.hovered_window_control;

        let brand_cluster = div()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .window_control_area(WindowControlArea::Drag)
            .child(img(app_logo_image()).size(px(22.0)))
            .child(
                div()
                    .text_size(px(typography::SM))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_white)
                    .child("AirRelay"),
            );

        div()
            .id("top-toolbar")
            .relative()
            .h(px(layout::TOOLBAR_HEIGHT))
            .pl_4()
            .pr_2()
            .bg(theme.chrome)
            .flex()
            .items_center()
            .gap_2p5()
            // Left: Brand signature + always-available sidebar collapse/expand toggle
            .child(brand_cluster)
            .child(
                div().flex_shrink_0().child(
                    Button::new(
                        "toggle-sidebar",
                        if sidebar_visible {
                            "收起侧栏"
                        } else {
                            "展开侧栏"
                        },
                    )
                    .variant(if sidebar_visible {
                        ButtonVariant::Ghost
                    } else {
                        ButtonVariant::Tinted
                    })
                    .size(ButtonSize::Sm)
                    .tooltip(Tooltip::state(
                        "左侧设备栏",
                        if sidebar_visible {
                            "已展开"
                        } else {
                            "已收起"
                        },
                        if sidebar_visible {
                            TooltipTone::Info
                        } else {
                            TooltipTone::Neutral
                        },
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = !this.effective_sidebar_visible();
                        this.sidebar_override = Some(next);
                        if next && breakpoint == LayoutBreakpoint::Compact {
                            this.inspector_override = Some(false);
                        }
                        cx.notify();
                    }))
                    .render(theme),
                ),
            )
            // NDI-style inbound Tally badge when a remote mixer/receiver is actively using this PC
            .when(self.ui.inbound_tally.is_active(), |bar| {
                let is_program = self.ui.inbound_tally.on_program;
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
                let text = if is_program {
                    "ON AIR · 远端混音中"
                } else {
                    "PREVIEW · 远端预览中"
                };
                bar.child(
                    div()
                        .flex_shrink_0()
                        .px(px(9.0))
                        .py(px(4.0))
                        .rounded(px(radius::FULL))
                        .bg(bg)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .size(px(7.0))
                                .rounded(px(radius::FULL))
                                .bg(dot_color)
                                .shadow(theme.glow(dot_color, 8.0, 0.65)),
                        )
                        .child(
                            div()
                                .text_size(px(typography::MICRO))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(fg)
                                .child(text),
                        ),
                )
            })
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
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::icon_only(
                                    "add-device-button",
                                    Icon::PlugsConnected,
                                    "添加与连接设备",
                                )
                                .variant(if self.ui.show_add_device_popover {
                                    ButtonVariant::Selected
                                } else {
                                    ButtonVariant::Tinted
                                })
                                .tooltip(Tooltip::state(
                                    "添加与连接设备",
                                    if self.ui.is_scanning {
                                        "扫描中"
                                    } else {
                                        "发现 / 扫码 / 手动"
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
                                        .title("添加与连接设备")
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
                                "取消窗口置顶"
                            } else {
                                "置顶窗口"
                            },
                        )
                        .variant(if self.ui.is_pinned {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Ghost
                        })
                        .tooltip(Tooltip::state(
                            "窗口置顶",
                            if self.ui.is_pinned {
                                "已置顶"
                            } else {
                                "未置顶"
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
                                    "收起参数"
                                } else {
                                    "参数"
                                },
                            )
                            .variant(if inspector_visible {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .tooltip(Tooltip::state(
                                "参数检查器",
                                if inspector_visible {
                                    "已展开"
                                } else {
                                    "已收起"
                                },
                                if inspector_visible {
                                    TooltipTone::Info
                                } else {
                                    TooltipTone::Neutral
                                },
                            ))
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
                        Button::icon_only("open-settings-btn", Icon::Gear, "打开本机设置")
                            .variant(if self.ui.show_settings_modal {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Ghost
                            })
                            .tooltip(Tooltip::state(
                                "本机设置",
                                if self.ui.show_settings_modal {
                                    "已打开"
                                } else {
                                    "外观与音频"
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
                            .ml_2()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(window_control_button(
                                "minimize-window",
                                "最小化窗口",
                                Icon::Minimize,
                                Icon::MinimizeBold,
                                14.0,
                                15.0,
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
                                    "还原窗口"
                                } else {
                                    "最大化窗口"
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
                                if is_maximized { 14.0 } else { 13.0 },
                                if is_maximized { 15.0 } else { 14.5 },
                                hovered_ctrl == Some("maximize-window"),
                                WindowControlArea::Max,
                                theme.blue_400,
                                theme,
                                |window| window.zoom_window(),
                                cx,
                            ))
                            .child(window_control_button(
                                "close-window",
                                "关闭窗口",
                                Icon::Close,
                                Icon::CloseBold,
                                14.0,
                                15.5,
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
        .size(px(layout::ICON_BUTTON_SIZE))
        .rounded(px(radius::LG))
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
