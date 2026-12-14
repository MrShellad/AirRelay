//! Complete host-level Settings modal with a two-column left-sidebar layout
//! (General, Audio & Streaming, Network & Port).
//!
//! System fonts are scanned lazily on a background thread ONLY when the user opens
//! Settings (never at startup), and filtered to curated high-quality UI fonts
//! (OPPO Sans, HarmonyOS Sans, MiSans, PingFang, Noto/Source Han, etc.) that are
//! actually installed on the user's machine.

use gpui::{Context, FontWeight, IntoElement, KeyDownEvent, MouseButton, Role, div, prelude::*};
use relay_transport::detect_local_transport_hint;

use crate::{
    DesktopView,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        input::{Input, apply_key_to_text},
        select::{Select, SelectOption},
        switch::Switch,
    },
    icons::{self, Icon},
    theme::{AppThemePreset, Theme, filter_curated_installed_fonts, radius, sp as px, typography},
    view_model::{
        AUDIO_BITRATE_OPTIONS_KBPS, OUTPUT_BUFFER_OPTIONS_MS, SettingsTab, UI_SCALE_OPTIONS_PCT,
    },
};

impl DesktopView {
    /// Opens the Settings modal and lazily scans installed curated fonts off the UI thread
    /// on first open (never during application startup).
    pub(crate) fn open_settings_modal(&mut self, tab: Option<SettingsTab>, cx: &mut Context<Self>) {
        if let Some(t) = tab {
            self.ui.active_settings_tab = t;
        }
        self.ui.show_settings_modal = true;
        self.ui.settings_notice = None;
        self.ensure_curated_fonts_loaded_async(cx);
        self.ensure_video_adapters_loaded_async(cx);
        cx.notify();
    }

    fn ensure_video_adapters_loaded_async(&self, cx: &mut Context<Self>) {
        if self.ui.available_video_adapters.is_some() {
            return;
        }
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let adapters = bg
                .spawn(async move { relay_windows::list_video_decode_adapters() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.ui.available_video_adapters = Some(adapters);
                cx.notify();
            });
        })
        .detach();
    }

    fn ensure_curated_fonts_loaded_async(&self, cx: &mut Context<Self>) {
        if self.ui.available_fonts.is_some() {
            return;
        }
        let text_system = cx.text_system().clone();
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let curated = bg
                .spawn(async move {
                    let all_fonts = text_system.all_font_names();
                    filter_curated_installed_fonts(&all_fonts)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.ui.available_fonts = Some(curated);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_settings_modal(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_tab = self.ui.active_settings_tab;
        let (section_title, section_subtitle) = match active_tab {
            SettingsTab::General => ("常规设置", "设备身份、开机自启与系统托盘行为"),
            SettingsTab::Appearance => ("外观设置", "界面主题、全局缩放比例与显示字体"),
            SettingsTab::AudioVideo => (
                "音视频设置",
                "本机播放预缓冲、控制端降噪策略与视频硬件解码器",
            ),
            SettingsTab::Streaming => ("串流设置", "局域网音频串流码率、Hi-Res 无损与远程控制权限"),
            SettingsTab::Network => ("网络与端口", "自定义服务监听端口与当前局域网连接状态"),
        };

        div()
            .id("settings-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.show_settings_modal = false;
                this.ui.focused_input_id = None;
                this.ui.open_select_id = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("settings-modal-dialog")
                    .occlude()
                    .role(Role::Dialog)
                    .aria_label("本机常规设置")
                    .w(px(680.0))
                    .max_w_full()
                    .h(px(540.0))
                    .max_h_full()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .shadow(theme.shadow_floating())
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Left Sidebar Navigation
                    .child(
                        div()
                            .w(px(176.0))
                            .flex_shrink_0()
                            .h_full()
                            .p_3()
                            .rounded_l(px(radius::XL))
                            .bg(theme.surface_base)
                            .flex()
                            .flex_col()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    // Sidebar title
                                    .child(
                                        div()
                                            .px_2()
                                            .py_1()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .size(px(26.0))
                                                    .rounded(px(radius::MD))
                                                    .bg(theme.blue_tint_bg)
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .child(icons::render(
                                                        Icon::Gear,
                                                        14.0,
                                                        theme.blue_400,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::SM))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_white)
                                                    .child("本机设置"),
                                            ),
                                    )
                                    // Vertical nav list
                                    .child(div().flex().flex_col().gap_1().children(
                                        SettingsTab::ALL.into_iter().map(|tab| {
                                            let is_active = active_tab == tab;
                                            let icon = match tab {
                                                SettingsTab::General => Icon::Gear,
                                                SettingsTab::Appearance => Icon::Desktop,
                                                SettingsTab::AudioVideo => Icon::SlidersHorizontal,
                                                SettingsTab::Streaming => Icon::BroadcastFill,
                                                SettingsTab::Network => Icon::WifiHigh,
                                            };
                                            div()
                                                .id(format!("settings-nav-{tab:?}"))
                                                .role(Role::Button)
                                                .aria_label(tab.label())
                                                .focusable()
                                                .tab_stop(true)
                                                .w_full()
                                                .px(px(10.0))
                                                .py(px(8.0))
                                                .rounded(px(radius::LG))
                                                .bg(if is_active {
                                                    theme.blue_600
                                                } else {
                                                    theme.surface_base
                                                })
                                                .when(!is_active, |el| {
                                                    el.hover(move |s| s.bg(theme.surface_hover))
                                                })
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.ui.active_settings_tab = tab;
                                                    this.ui.focused_input_id = None;
                                                    this.ui.open_select_id = None;
                                                    cx.notify();
                                                }))
                                                .child(icons::render(
                                                    icon,
                                                    15.0,
                                                    if is_active {
                                                        theme.text_on_accent
                                                    } else {
                                                        theme.text_muted
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(typography::XS))
                                                        .font_weight(if is_active {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .text_color(if is_active {
                                                            theme.text_on_accent
                                                        } else {
                                                            theme.text_primary
                                                        })
                                                        .child(tab.label()),
                                                )
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child("AirRelay Pro v0.1.0"),
                            ),
                    )
                    // Right Content Pane
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded_r(px(radius::XL))
                            .bg(theme.popover_bg)
                            .flex()
                            .flex_col()
                            // Section Header
                            .child(
                                div()
                                    .w_full()
                                    .px_5()
                                    .pt_4()
                                    .pb_3()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(
                                                div()
                                                    .text_size(px(typography::BASE))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_white)
                                                    .child(section_title),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .child(section_subtitle),
                                            ),
                                    )
                                    .child(
                                        Button::icon_only(
                                            "close-settings-modal",
                                            Icon::Close,
                                            "关闭设置",
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.show_settings_modal = false;
                                            this.ui.focused_input_id = None;
                                            this.ui.open_select_id = None;
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    ),
                            )
                            // Scrollable section body
                            .child(
                                div()
                                    .id("settings-modal-body")
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .px_5()
                                    .pb_3()
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(match active_tab {
                                        SettingsTab::General => {
                                            self.render_general_settings(theme, cx)
                                        }
                                        SettingsTab::Appearance => {
                                            self.render_appearance_settings(theme, cx)
                                        }
                                        SettingsTab::AudioVideo => {
                                            self.render_audio_video_settings(theme, cx)
                                        }
                                        SettingsTab::Streaming => {
                                            self.render_streaming_settings(theme, cx)
                                        }
                                        SettingsTab::Network => {
                                            self.render_network_settings(theme, cx)
                                        }
                                    })
                                    .when_some(self.ui.settings_notice.clone(), |col, notice| {
                                        col.child(
                                            div()
                                                .w_full()
                                                .px_3()
                                                .py_2()
                                                .rounded(px(radius::LG))
                                                .bg(theme.cyan_tint_bg)
                                                .text_size(px(typography::XXS))
                                                .text_color(theme.cyan_400)
                                                .child(notice),
                                        )
                                    }),
                            )
                            // Footer
                            .child(
                                div()
                                    .w_full()
                                    .px_5()
                                    .py_3()
                                    .rounded_br(px(radius::XL))
                                    .bg(theme.surface_base)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_dim)
                                            .child("所有设置自动保存至本地配置"),
                                    )
                                    .child(
                                        Button::new("settings-modal-done", "完成")
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.ui.show_settings_modal = false;
                                                this.ui.focused_input_id = None;
                                                this.ui.open_select_id = None;
                                                cx.notify();
                                            }))
                                            .render(theme),
                                    ),
                            ),
                    ),
            )
    }

    fn render_general_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let name_focused = self.ui.focused_input_id.as_deref() == Some("settings-device-name");
        let system_name = crate::discovery_bridge::detect_host_name();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Device name
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("本机设备名称"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child("修改后下次启动生效"),
                            ),
                    )
                    .child(
                        Input::new("settings-device-name", self.ui.custom_device_name.clone())
                            .placeholder(format!("默认使用系统名称：{system_name}"))
                            .focused(name_focused)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.focused_input_id = Some("settings-device-name".into());
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if apply_key_to_text(&mut this.ui.custom_device_name, event) {
                                    this.ui.settings_notice =
                                        Some("设备名称已保存，重启后将按新名称在局域网广播".into());
                                    cx.notify();
                                }
                            }))
                            .on_clear(cx.listener(|this, _, _, cx| {
                                this.ui.custom_device_name.clear();
                                this.ui.settings_notice =
                                    Some("已恢复默认系统名称，重启后生效".into());
                                cx.notify();
                            }))
                            .render(theme),
                    ),
            )
            // Launch at startup
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("开机自动启动"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child("登录 Windows 时自动在后台拉起 AirRelay"),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-launch-startup",
                            "开机自动启动",
                            self.ui.launch_at_startup,
                        )
                        .show_state_text(true)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            let next = !this.ui.launch_at_startup;
                            match relay_windows::set_launch_at_startup(next) {
                                Ok(()) => {
                                    this.ui.launch_at_startup = next;
                                    this.ui.settings_notice = Some(if next {
                                        "已开启 Windows 开机自动启动".into()
                                    } else {
                                        "已关闭 Windows 开机自动启动".into()
                                    });
                                }
                                Err(err) => {
                                    this.ui.settings_notice = Some(err);
                                }
                            }
                            cx.notify();
                        }))
                        .render(theme),
                    ),
            )
            // Hide to system tray on close
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("关闭窗口时隐藏到系统托盘"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child("点击关闭按钮后在后台保持推流，右键托盘图标可彻底退出"),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-close-to-tray",
                            "关闭窗口时隐藏到系统托盘",
                            self.ui.close_to_tray,
                        )
                        .show_state_text(true)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.close_to_tray = !this.ui.close_to_tray;
                            cx.notify();
                        }))
                        .render(theme),
                    ),
            )
    }

    fn render_appearance_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let font_select_id = "settings-font-select";
        let font_select_open = self.ui.open_select_id.as_deref() == Some(font_select_id);

        let font_trigger_label = if let Some(list) = self.ui.available_fonts.as_ref() {
            list.iter()
                .find(|opt| opt.family_name.eq_ignore_ascii_case(&self.ui.font_family))
                .map(|opt| opt.display_name.clone())
                .unwrap_or_else(|| {
                    if self.ui.font_family.is_empty() {
                        "系统默认 (Segoe UI)".into()
                    } else {
                        self.ui.font_family.clone()
                    }
                })
        } else if self.ui.font_family.is_empty() {
            "正在读取已安装字体...".into()
        } else {
            self.ui.font_family.clone()
        };

        let font_options: Vec<SelectOption> = self
            .ui
            .available_fonts
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .map(|opt| {
                let fam = opt.family_name.clone();
                let selected = opt.family_name.eq_ignore_ascii_case(&self.ui.font_family);
                SelectOption::new(
                    format!("font-opt-{}", opt.display_name),
                    opt.display_name.clone(),
                )
                .selected(selected)
                .on_select(cx.listener(move |this, _, _, cx| {
                    this.ui.font_family = fam.clone();
                    this.ui.open_select_id = None;
                    this.ui.settings_notice = None;
                    cx.notify();
                }))
            })
            .collect();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Theme preset
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("界面主题"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.cyan_400)
                                    .child(self.ui.theme_preset.label()),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-theme-group", "界面主题")
                            .items(AppThemePreset::ALL.into_iter().map(|preset| {
                                ButtonGroupItem::new(
                                    format!("theme-preset-{preset:?}"),
                                    preset.label(),
                                )
                                .active(self.ui.theme_preset == preset)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.ui.theme_preset = preset;
                                        this.ui.settings_notice = None;
                                        cx.notify();
                                    },
                                ))
                            }))
                            .render(theme),
                    ),
            )
            // UI Scaling
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("界面缩放比例"),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.cyan_400)
                                    .child(format!("{}% · Ctrl + / - / 0", self.ui.ui_scale_pct)),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-ui-scale-group", "界面缩放比例")
                            .items(UI_SCALE_OPTIONS_PCT.into_iter().map(|(pct, label)| {
                                ButtonGroupItem::new(format!("ui-scale-{pct}"), label)
                                    .active(self.ui.ui_scale_pct == pct)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ui.ui_scale_pct = pct;
                                        this.ui.settings_notice = None;
                                        cx.notify();
                                    }))
                            }))
                            .render(theme),
                    ),
            )
            // Curated installed system fonts (lazy-loaded on Settings open)
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("界面字体"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child("仅展示本机已安装的常用优化字体"),
                            ),
                    )
                    .child(
                        Select::new(font_select_id, font_trigger_label)
                            .open(font_select_open && !font_options.is_empty())
                            .on_toggle(cx.listener(move |this, _, _, cx| {
                                this.ensure_curated_fonts_loaded_async(cx);
                                this.ui.toggle_select(font_select_id);
                                cx.notify();
                            }))
                            .options(font_options)
                            .render(theme),
                    ),
            )
    }

    fn render_audio_video_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Output buffer latency
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("本机播放预缓冲延迟"),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.cyan_400)
                                    .child(format!("{} ms", self.ui.master_bus.output_buffer_ms)),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-output-buffer", "本机播放预缓冲延迟")
                            .items(OUTPUT_BUFFER_OPTIONS_MS.into_iter().map(|(ms, label)| {
                                ButtonGroupItem::new(format!("settings-buf-{ms}"), label)
                                    .active(self.ui.master_bus.output_buffer_ms == ms)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ui.master_bus.output_buffer_ms = ms;
                                        cx.notify();
                                    }))
                            }))
                            .render(theme),
                    ),
            )
            // Controller-side forced denoise override (default OFF: denoise executes on controlled sender peer)
            .child(
                div()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("控制端强制启用本地降噪"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child("默认仅在推流被控端执行降噪，控制端只作远程开关以降低负载；开启后可在本机强制执行降噪"),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-force-controller-denoise",
                            "控制端强制启用本地降噪",
                            self.ui.force_controller_denoise,
                        )
                        .show_state_text(true)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.force_controller_denoise = !this.ui.force_controller_denoise;
                            this.audio.sync_playback_controls(&this.ui);
                            this.ui.settings_notice = Some(if this.ui.force_controller_denoise {
                                "已开启控制端强制本地降噪".into()
                            } else {
                                "已恢复默认：降噪仅在推流被控端执行".into()
                            });
                            cx.notify();
                        }))
                        .render(theme),
                    ),
            )
            // Video hardware decoder adapter selection (D3D11 GPU / CPU fallback, hot-swapped live)
            .child({
                let select_id = "settings-video-decoder-adapter";
                let select_open = self.ui.open_select_id.as_deref() == Some(select_id);
                let adapters = self.ui.available_video_adapters.as_deref().unwrap_or(&[]);
                let trigger_label = adapters
                    .iter()
                    .find(|a| a.id == self.ui.video_decoder_adapter)
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| match self.ui.video_decoder_adapter.as_str() {
                        "software" => "仅 CPU 软解（MediaFoundation SW）".into(),
                        _ => "自动选择（优先 GPU 硬解）".into(),
                    });
                let active_backend = if self.ui.video_telemetry.decoder_backend.is_empty() {
                    "就绪".to_string()
                } else {
                    self.ui.video_telemetry.decoder_backend.clone()
                };
                let options: Vec<SelectOption> = adapters
                    .iter()
                    .enumerate()
                    .map(|(idx, adapter)| {
                        let id_clone = adapter.id.clone();
                        let name_clone = adapter.name.clone();
                        let is_selected = self.ui.video_decoder_adapter == adapter.id;
                        SelectOption::new(format!("video-adapter-{idx}"), adapter.name.clone())
                            .selected(is_selected)
                            .on_select(cx.listener(move |this, _, _, cx| {
                                this.ui.video_decoder_adapter = id_clone.clone();
                                this.ui.open_select_id = None;
                                let paired = this.ui.paired_device_ids.clone();
                                this.video.restart_with_adapter(&id_clone, &paired);
                                this.ui.settings_notice =
                                    Some(format!("已切换视频解码器：{name_clone}"));
                                cx.notify();
                            }))
                    })
                    .collect();

                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("视频硬件解码器 (1080p / 4K 加速)"),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.emerald_400)
                                    .truncate()
                                    .child(active_backend),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(typography::MICRO))
                            .text_color(theme.text_muted)
                            .child("双显卡主机可指定核显（QuickSync）或独显（NVDEC/AMF）承担 H.264 硬解，切换即时生效"),
                    )
                    .child(
                        Select::new(select_id, trigger_label)
                            .open(select_open && !options.is_empty())
                            .on_toggle(cx.listener(move |this, _, _, cx| {
                                this.ui.toggle_select(select_id);
                                cx.notify();
                            }))
                            .options(options)
                            .render(theme),
                    )
            })
    }

    fn render_streaming_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let kbps = self.ui.master_bus.stream_bitrate_kbps;
        let is_hires = kbps == relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
        let tier = AUDIO_BITRATE_OPTIONS_KBPS
            .iter()
            .find(|(k, _, _)| *k == kbps)
            .map(|(_, _, t)| *t)
            .unwrap_or("标准");

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Opus streaming bitrate
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("局域网串流码率品质 (Opus)"),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(if is_hires {
                                        theme.amber_400
                                    } else {
                                        theme.cyan_400
                                    })
                                    .child(if is_hires {
                                        "Hi-Res 24-bit PCM · 2.30 Mbps".to_string()
                                    } else if kbps == 0 {
                                        "无损 PCM · 1.54 Mbps".to_string()
                                    } else {
                                        format!("{kbps} kbps · {tier}")
                                    }),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-stream-bitrate", "局域网串流码率品质")
                            .items(AUDIO_BITRATE_OPTIONS_KBPS.into_iter().map(
                                |(val, label, desc)| {
                                    ButtonGroupItem::new(
                                        format!("settings-bitrate-{val}"),
                                        if val == 0 {
                                            "无损".to_string()
                                        } else {
                                            format!("{label}·{desc}")
                                        },
                                    )
                                    .active(kbps == val)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.ui.master_bus.stream_bitrate_kbps = val;
                                            this.ui.settings_notice = Some(if val == 0 {
                                                "已实时切换为无损 PCM（48 kHz 16-bit，不断流）"
                                                    .into()
                                            } else {
                                                format!(
                                                    "已实时切换串流码率为 Opus {val} kbps（不断流）"
                                                )
                                            });
                                            cx.notify();
                                        },
                                    ))
                                },
                            ))
                            .render(theme),
                    ),
            )
            // Separate extra Hi-Res 24-bit lossless PCM tier with Hi-Res SVG badge
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(if is_hires {
                        theme.surface_selected
                    } else {
                        theme.surface_raised
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .size(px(34.0))
                                    .flex_shrink_0()
                                    .rounded(px(radius::LG))
                                    .bg(theme.surface_base)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icons::render(
                                        Icon::HiResBadge,
                                        24.0,
                                        if is_hires {
                                            theme.amber_400
                                        } else {
                                            theme.text_secondary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_white)
                                                    .child("Hi-Res 24-bit 无损母带"),
                                            )
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(radius::MD))
                                                    .bg(theme.surface_base)
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.amber_400)
                                                    .child("2.30 Mbps"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_muted)
                                            .child(
                                                "48 kHz · 24-bit 立体声直传（2.5 ms 超短帧，建议千兆有线或 5 GHz Wi-Fi）",
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-hires-pcm24-switch",
                            "启用 Hi-Res 24-bit 无损",
                            is_hires,
                        )
                        .active_color(theme.amber_400)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            let next_hires = this.ui.master_bus.stream_bitrate_kbps
                                != relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
                            if next_hires {
                                this.ui.master_bus.stream_bitrate_kbps =
                                    relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
                                this.ui.settings_notice = Some(
                                    "已实时切换为 Hi-Res 24-bit 无损 PCM（48 kHz / 2.30 Mbps，不断流）"
                                        .into(),
                                );
                            } else {
                                this.ui.master_bus.stream_bitrate_kbps = 0;
                                this.ui.settings_notice = Some(
                                    "已切回标准无损 PCM（48 kHz 16-bit / 1.54 Mbps）".into(),
                                );
                            }
                            cx.notify();
                        }))
                        .render(theme),
                    ),
            )
            // Remote control permission
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("允许已配对设备远程控制"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child("允许远端一键将本机切换为临时喇叭或拉取本机音源"),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-allow-remote",
                            "允许已配对设备远程控制",
                            self.ui.allow_remote_control,
                        )
                        .show_state_text(true)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.allow_remote_control = !this.ui.allow_remote_control;
                            cx.notify();
                        }))
                        .render(theme),
                    ),
            )
    }

    fn render_network_settings(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let port_focused = self.ui.focused_input_id.as_deref() == Some("settings-service-port");
        let transport_label = detect_local_transport_hint().badge_label();
        let ip_text = self
            .ui
            .local_ip_text
            .clone()
            .unwrap_or_else(|| "未检测到局域网 IP".into());

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Custom listen port
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child("服务监听端口 (TCP / UDP)"),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child("默认 8899 · 范围 1024-65535"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(
                                        "settings-service-port",
                                        self.ui.port_draft_input.clone(),
                                    )
                                    .placeholder("8899")
                                    .focused(port_focused)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.focused_input_id =
                                            Some("settings-service-port".into());
                                        cx.notify();
                                    }))
                                    .on_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if apply_key_to_text(
                                                &mut this.ui.port_draft_input,
                                                event,
                                            ) {
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .on_clear(cx.listener(|this, _, _, cx| {
                                        this.ui.port_draft_input =
                                            relay_protocol::discovery::DEFAULT_SERVICE_PORT
                                                .to_string();
                                        this.ui.preferred_service_port =
                                            relay_protocol::discovery::DEFAULT_SERVICE_PORT;
                                        this.ui.settings_notice =
                                            Some("已恢复默认端口 8899，重启后生效".into());
                                        cx.notify();
                                    }))
                                    .render(theme),
                                ),
                            )
                            .child(
                                Button::new("apply-service-port", "应用端口")
                                    .variant(ButtonVariant::Tinted)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        match this.ui.port_draft_input.trim().parse::<u16>() {
                                            Ok(port) if port >= 1024 => {
                                                this.ui.preferred_service_port = port;
                                                this.ui.settings_notice = Some(format!(
                                                    "已保存监听端口 {port}，重启应用后生效"
                                                ));
                                            }
                                            _ => {
                                                this.ui.settings_notice = Some(
                                                    "端口号无效，请输入 1024 到 65535 之间的数字"
                                                        .into(),
                                                );
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    ),
            )
            // Optional LAN encrypted transport toggle
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        Switch::new(
                            "settings-encrypted-transport",
                            "局域网加密传输 (QUIC TLS 1.3)",
                            self.ui.encrypted_transport,
                        )
                        .show_state_text(true)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.encrypted_transport = !this.ui.encrypted_transport;
                            this.audio
                                .set_encrypted_transport(this.ui.encrypted_transport);
                            this.ui.settings_notice = Some(if this.ui.encrypted_transport {
                                "已开启局域网加密传输（对外推流使用 QUIC TLS 1.3）".into()
                            } else {
                                "已切换为局域网免加密直连（低延迟 UDP，秒连）".into()
                            });
                            cx.notify();
                        }))
                        .render(theme),
                    )
                    .child(
                        div()
                            .text_size(px(typography::MICRO))
                            .text_color(theme.text_muted)
                            .child(
                                "默认关闭以使用免加密低延迟局域网 UDP 直连；开启后本机对外推流走 QUIC TLS 1.3 加密。接收端同时兼容加密与直连。",
                            ),
                    ),
            )
            // Current network status summary
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_white)
                            .child("当前本机网络状态"),
                    )
                    .child(network_kv_row("本机连接方式", transport_label, theme))
                    .child(network_kv_row(
                        "当前局域网地址",
                        &format!("{ip_text}:{}", self.ui.local_port),
                        theme,
                    ))
                    .child(network_kv_row(
                        "本机设备 ID",
                        self.audio.local_device_id(),
                        theme,
                    )),
            )
    }
}

fn network_kv_row(label: &str, value: &str, theme: Theme) -> gpui::Div {
    div()
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(radius::LG))
        .bg(theme.input_bg)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .text_size(px(typography::XXS))
                .text_color(theme.text_muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .font_family(typography::FONT_MONO)
                .text_size(px(typography::XXS))
                .text_color(theme.text_primary)
                .child(value.to_string()),
        )
}
