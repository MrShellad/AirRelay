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
        input::{Input, apply_key_to_text},
        input_group::InputGroup,
        popover::{Popover, PopoverPlacement},
    },
    icons::{self, Icon},
    theme::{Theme, layout, radius, sp as px, typography},
    view_model::LayoutBreakpoint,
};

const TITLEBAR_CENTER_MIN_WIDTH: f32 = 1200.0;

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
        viewport_width: f32,
        breakpoint: LayoutBreakpoint,
        sidebar_visible: bool,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let show_center_info = viewport_width >= TITLEBAR_CENTER_MIN_WIDTH;
        let manual_input_focused =
            self.ui.focused_input_id.as_deref() == Some("manual-address-input");

        let manual_connect_popover = Popover::new("manual-connect-popover")
            .title("手动地址连接")
            .placement(PopoverPlacement::BottomEnd)
            .width(320.0)
            .on_close(cx.listener(|this, _, _, cx| {
                this.ui.show_manual_connect_popover = false;
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(typography::XXS))
                            .text_color(theme.text_muted)
                            .child("当局域网组播受限时，可直接输入设备 IP 与端口建立本地连接。"),
                    )
                    .child(
                        InputGroup::new(
                            Input::new("manual-address-input", self.ui.manual_address.clone())
                                .placeholder("192.168.1.105:8899")
                                .monospace(true)
                                .focused(manual_input_focused)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.focused_input_id = Some("manual-address-input".into());
                                    cx.notify();
                                }))
                                .on_key_down(cx.listener(|this, event, _, cx| {
                                    if apply_key_to_text(&mut this.ui.manual_address, event) {
                                        this.ui.manual_address_error = None;
                                        cx.notify();
                                    }
                                }))
                                .on_clear(cx.listener(|this, _, _, cx| {
                                    this.ui.manual_address.clear();
                                    this.ui.manual_address_error = None;
                                    cx.notify();
                                })),
                        )
                        .label("目标设备地址")
                        .prefix("ws://")
                        .error(self.ui.manual_address_error.clone())
                        .trailing(
                            Button::new("manual-connect-submit", "配对连接")
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.ui.validate_manual_address() {
                                        let addr = this.ui.manual_address.trim().to_string();
                                        this.begin_manual_address_pairing(addr, cx);
                                    } else {
                                        cx.notify();
                                    }
                                }))
                                .render(theme),
                        )
                        .render(theme),
                    ),
            );

        let (lan_status_text, lan_status_color, lan_status_bg) =
            if self.ui.discovery_error.is_some() {
                ("局域网发现受限", theme.rose_400, theme.rose_tint_bg)
            } else if self.ui.is_scanning {
                ("正在扫描局域网", theme.cyan_400, theme.cyan_tint_bg)
            } else if self.ui.local_ip_text.is_some() {
                ("局域网发现就绪", theme.emerald_400, theme.emerald_tint_bg)
            } else {
                ("未检测到局域网", theme.amber_400, theme.surface_raised)
            };
        let local_ip_display = self
            .ui
            .local_ip_text
            .clone()
            .unwrap_or_else(|| "未获取".into());
        let local_port_display = self.ui.local_port.to_string();

        div()
            .id("top-toolbar")
            .h(px(layout::TOOLBAR_HEIGHT))
            .px_4()
            .bg(theme.chrome)
            .flex()
            .items_center()
            .gap_3()
            // Left: Draggable brand mark + AirRelay + version pill
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_3()
                    .window_control_area(WindowControlArea::Drag)
                    .child(img(app_logo_image()).size(px(26.0)).rounded(px(radius::MD)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::BASE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .child("AirRelay"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(radius::FULL))
                                    .bg(theme.surface_raised)
                                    .text_size(px(typography::XXS))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("Pro v0.1.0"),
                            ),
                    ),
            )
            // Compact-mode sidebar toggle
            .when(breakpoint == LayoutBreakpoint::Compact, |view| {
                view.child(
                    div().flex_shrink_0().child(
                        Button::new(
                            "toggle-sidebar",
                            if sidebar_visible {
                                "收起设备"
                            } else {
                                "设备"
                            },
                        )
                        .variant(if sidebar_visible {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Secondary
                        })
                        .size(ButtonSize::Sm)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.effective_sidebar_visible();
                            this.sidebar_override = Some(next);
                            if next {
                                this.inspector_override = Some(false);
                            }
                            cx.notify();
                        }))
                        .render(theme),
                    ),
                )
            })
            // Left flexible drag spacer
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w(px(8.0))
                    .window_control_area(WindowControlArea::Drag),
            )
            // Center: LAN status & IP:Port capsule (auto-hidden when window width is insufficient)
            .when(show_center_info, |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .p(px(4.0))
                        .rounded(px(radius::FULL))
                        .bg(theme.surface_base)
                        .window_control_area(WindowControlArea::Drag)
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(typography::XS))
                        .child(
                            div()
                                .px_3()
                                .py(px(4.0))
                                .rounded(px(radius::FULL))
                                .bg(lan_status_bg)
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_color(lan_status_color)
                                .font_weight(FontWeight::MEDIUM)
                                .child(
                                    div()
                                        .size(px(7.0))
                                        .rounded(px(radius::FULL))
                                        .bg(lan_status_color),
                                )
                                .child(lan_status_text),
                        )
                        .child(
                            div()
                                .px_3()
                                .py(px(4.0))
                                .rounded(px(radius::FULL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .gap_2()
                                .font_family(typography::FONT_MONO)
                                .text_color(theme.text_secondary)
                                .child("本机 IP:")
                                .child(
                                    div()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_white)
                                        .child(local_ip_display),
                                ),
                        )
                        .child(
                            div()
                                .px_3()
                                .py(px(4.0))
                                .rounded(px(radius::FULL))
                                .bg(theme.surface_raised)
                                .flex()
                                .items_center()
                                .gap_1()
                                .font_family(typography::FONT_MONO)
                                .text_color(theme.text_muted)
                                .child("端口:")
                                .child(div().text_color(theme.cyan_400).child(local_port_display)),
                        ),
                )
                .child(
                    div()
                        .h_full()
                        .flex_1()
                        .min_w(px(8.0))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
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
                                Button::new("manual-connect-btn", "手动连接")
                                    .variant(if self.ui.show_manual_connect_popover {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.show_manual_connect_popover =
                                            !this.ui.show_manual_connect_popover;
                                        if this.ui.show_manual_connect_popover {
                                            this.ui.show_add_device_popover = false;
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .when(self.ui.show_manual_connect_popover, |anchor| {
                                anchor.child(manual_connect_popover.render(theme))
                            }),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Button::new("add-device-button", "添加设备")
                                    .icon(Icon::DeviceMobile)
                                    .variant(if self.ui.show_add_device_popover {
                                        ButtonVariant::Selected
                                    } else {
                                        ButtonVariant::Tinted
                                    })
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.show_add_device_popover =
                                            !this.ui.show_add_device_popover;
                                        if this.ui.show_add_device_popover {
                                            this.ui.show_manual_connect_popover = false;
                                            this.trigger_lan_scan(cx);
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .when(self.ui.show_add_device_popover, |anchor| {
                                anchor.child(
                                    Popover::new("add-device-popover")
                                        .title("添加设备")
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
                            Icon::PushPin,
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ui.is_pinned = !this.ui.is_pinned;
                            cx.notify();
                        }))
                        .render(theme),
                    )
                    .when(breakpoint != LayoutBreakpoint::Wide, |view| {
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
                                WindowControlArea::Min,
                                theme.surface_hover,
                                theme,
                                |window| window.minimize_window(),
                            ))
                            .child(window_control_button(
                                "maximize-window",
                                "最大化或还原窗口",
                                Icon::Maximize,
                                WindowControlArea::Max,
                                theme.surface_hover,
                                theme,
                                |window| window.zoom_window(),
                            ))
                            .child(window_control_button(
                                "close-window",
                                "关闭窗口",
                                Icon::Close,
                                WindowControlArea::Close,
                                theme.rose_500,
                                theme,
                                |window| window.remove_window(),
                            )),
                    ),
            )
    }
}

fn window_control_button(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    control_area: WindowControlArea,
    hover_bg: gpui::Rgba,
    theme: Theme,
    keyboard_action: fn(&mut gpui::Window),
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .size(px(layout::ICON_BUTTON_SIZE))
        .rounded(px(radius::LG))
        .bg(theme.chrome)
        .hover(move |style| style.bg(hover_bg))
        .focus_visible(move |style| style.bg(theme.focus_surface))
        .window_control_area(control_area)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .on_key_down(move |event: &gpui::KeyDownEvent, window, _| {
            if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                keyboard_action(window);
            }
        })
        .child(icons::render(icon, 14.0, theme.text_secondary))
}
