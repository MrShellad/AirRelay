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
        direction::Directional,
        input::{Input, apply_key_to_text},
        select::{Select, SelectOption},
        switch::Switch,
    },
    icons::{self, Icon},
    localization::Message,
    theme::{AppThemePreset, Theme, filter_curated_installed_fonts, radius, sp as px, typography},
    view_model::{
        AUDIO_BITRATE_OPTIONS_KBPS, OUTPUT_BUFFER_OPTIONS_MS, SettingsTab, UI_SCALE_OPTIONS_PCT,
    },
};

fn settings_tab_message(tab: SettingsTab) -> Message {
    match tab {
        SettingsTab::General => Message::General,
        SettingsTab::Appearance => Message::Appearance,
        SettingsTab::AudioVideo => Message::AudioVideo,
        SettingsTab::Streaming => Message::Streaming,
        SettingsTab::Network => Message::Network,
    }
}

fn theme_message(preset: AppThemePreset) -> Message {
    match preset {
        AppThemePreset::ObsidianDark => Message::ThemeDark,
        AppThemePreset::MidnightSlate => Message::ThemeMidnight,
        AppThemePreset::StudioLight => Message::ThemeLight,
    }
}

fn bitrate_tier_message(kbps: u16) -> Message {
    match kbps {
        64 => Message::Economy,
        192 => Message::HighQuality,
        320 => Message::Maximum,
        0 => Message::Lossless,
        _ => Message::Standard,
    }
}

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
        let lang = self.ui.language;
        let (section_title, section_subtitle) = match active_tab {
            SettingsTab::General => (Message::GeneralTitle, Message::GeneralSubtitle),
            SettingsTab::Appearance => (Message::AppearanceTitle, Message::AppearanceSubtitle),
            SettingsTab::AudioVideo => (Message::AudioVideoTitle, Message::AudioVideoSubtitle),
            SettingsTab::Streaming => (Message::StreamingTitle, Message::StreamingSubtitle),
            SettingsTab::Network => (Message::NetworkTitle, Message::NetworkSubtitle),
        };

        div()
            .id("settings-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .reading_order(lang)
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
                    .aria_label(lang.text(Message::SettingsDialog))
                    .w(px(680.0))
                    .max_w_full()
                    .h(px(540.0))
                    .max_h_full()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .shadow(theme.shadow_floating())
                    .flex()
                    .flex_row()
                    .reading_order(lang)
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
                            .when(lang.is_rtl(), |nav| nav.rounded_r(px(radius::XL)))
                            .when(!lang.is_rtl(), |nav| nav.rounded_l(px(radius::XL)))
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
                                            .reading_order(lang)
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .size(px(26.0))
                                                    .rounded(px(radius::MD))
                                                    .bg(theme.blue_tint_bg)
                                                    .flex()
                                                    .reading_order(lang)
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
                                                    .child(lang.text(Message::Settings)),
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
                                                .aria_label(lang.text(settings_tab_message(tab)))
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
                                                .reading_order(lang)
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
                                                        .child(
                                                            lang.text(settings_tab_message(tab)),
                                                        ),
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
                                    .child(concat!("AirRelay Pro v", env!("CARGO_PKG_VERSION"))),
                            ),
                    )
                    // Right Content Pane
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(lang.is_rtl(), |body| body.rounded_l(px(radius::XL)))
                            .when(!lang.is_rtl(), |body| body.rounded_r(px(radius::XL)))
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
                                    .reading_order(lang)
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
                                                    .child(lang.text(section_title)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .child(lang.text(section_subtitle)),
                                            ),
                                    )
                                    .child(
                                        Button::icon_only(
                                            "close-settings-modal",
                                            Icon::Close,
                                            lang.text(Message::CloseSettings),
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
                                    .reading_order(lang)
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_dim)
                                            .child(lang.text(Message::SettingsAutosaved)),
                                    )
                                    .child(
                                        Button::new(
                                            "settings-modal-done",
                                            lang.text(Message::Done),
                                        )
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
        let lang = self.ui.language;
        let name_focused = self.ui.focused_input_id.as_deref() == Some("settings-device-name");
        let system_name = crate::discovery_bridge::detect_host_name();

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Language selection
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::Language)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child(lang.text(Message::LanguageHint)),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-language-group", lang.text(Message::Language))
                            .language(self.ui.language)
                            .items(crate::localization::LanguageChoice::ALL.into_iter().map(
                                |choice| {
                                    ButtonGroupItem::new(
                                        format!("language-{}", choice.as_str()),
                                        choice.label(lang),
                                    )
                                    .active(self.ui.language_choice == choice)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.ui.language_choice = choice;
                                            this.ui.language = choice.resolve();
                                            this.active_resize = None;
                                            this.ui.settings_notice = None;
                                            cx.notify();
                                        },
                                    ))
                                },
                            ))
                            .render(theme),
                    ),
            )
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::DeviceName)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child(lang.text(Message::NameRestartHint)),
                            ),
                    )
                    .child(
                        Input::new("settings-device-name", self.ui.custom_device_name.clone())
                            .language(lang)
                            .placeholder(format!(
                                "{}{system_name}",
                                lang.text(Message::DefaultSystemName)
                            ))
                            .focused(name_focused)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.focused_input_id = Some("settings-device-name".into());
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                                if apply_key_to_text(&mut this.ui.custom_device_name, event) {
                                    this.ui.settings_notice =
                                        Some(lang.text(Message::NameSavedNotice).into());
                                    cx.notify();
                                }
                            }))
                            .on_clear(cx.listener(move |this, _, _, cx| {
                                this.ui.custom_device_name.clear();
                                this.ui.settings_notice =
                                    Some(lang.text(Message::NameResetNotice).into());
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
                    .reading_order(lang)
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
                                    .child(lang.text(Message::LaunchAtStartup)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::LaunchAtStartupHint)),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-launch-startup",
                            lang.text(Message::LaunchAtStartup),
                            self.ui.launch_at_startup,
                        )
                        .show_state_text(true)
                        .language(lang)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(move |this, _, _, cx| {
                            let next = !this.ui.launch_at_startup;
                            match relay_windows::set_launch_at_startup(next) {
                                Ok(()) => {
                                    this.ui.launch_at_startup = next;
                                    this.ui.settings_notice = Some(if next {
                                        lang.text(Message::StartupEnabledNotice).into()
                                    } else {
                                        lang.text(Message::StartupDisabledNotice).into()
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
                    .reading_order(lang)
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
                                    .child(lang.text(Message::CloseToTray)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::CloseToTrayHint)),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-close-to-tray",
                            lang.text(Message::CloseToTray),
                            self.ui.close_to_tray,
                        )
                        .show_state_text(true)
                        .language(lang)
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
        let lang = self.ui.language;
        let font_select_id = "settings-font-select";
        let font_select_open = self.ui.open_select_id.as_deref() == Some(font_select_id);

        let font_trigger_label = if let Some(list) = self.ui.available_fonts.as_ref() {
            list.iter()
                .find(|opt| opt.family_name.eq_ignore_ascii_case(&self.ui.font_family))
                .map(|opt| {
                    if opt.family_name.is_empty() {
                        lang.text(Message::SystemDefaultFont).into()
                    } else {
                        opt.display_name.clone()
                    }
                })
                .unwrap_or_else(|| {
                    if self.ui.font_family.is_empty() {
                        lang.text(Message::SystemDefaultFont).into()
                    } else {
                        self.ui.font_family.clone()
                    }
                })
        } else if self.ui.font_family.is_empty() {
            lang.text(Message::LoadingFonts).into()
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
                    if opt.family_name.is_empty() {
                        lang.text(Message::SystemDefaultFont).into()
                    } else {
                        opt.display_name.clone()
                    },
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::Theme)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.cyan_400)
                                    .child(lang.text(theme_message(self.ui.theme_preset))),
                            ),
                    )
                    .child(
                        ButtonGroup::new("settings-theme-group", lang.text(Message::Theme))
                            .language(self.ui.language)
                            .items(AppThemePreset::ALL.into_iter().map(|preset| {
                                ButtonGroupItem::new(
                                    format!("theme-preset-{preset:?}"),
                                    lang.text(theme_message(preset)),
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::UiScale)),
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
                        ButtonGroup::new("settings-ui-scale-group", lang.text(Message::UiScale))
                            .language(self.ui.language)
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::Font)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child(lang.text(Message::FontHint)),
                            ),
                    )
                    .child(
                        Select::new(font_select_id, font_trigger_label)
                            .language(self.ui.language)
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
        let lang = self.ui.language;
        let vmic = &self.ui.virtual_mic_status;
        let show_native_ui = crate::view_model::SHOW_NATIVE_VMIC_UI;
        let vmic_ready = if show_native_ui {
            vmic.state.is_ready()
        } else {
            vmic.bridge_device_count > 0
        };
        let vmic_badge_color = if vmic_ready {
            theme.emerald_400
        } else {
            theme.amber_400
        };
        let vmic_badge_bg = if vmic_ready {
            theme.emerald_tint_bg
        } else {
            theme.surface_base
        };
        let vmic_badge_label = if show_native_ui {
            lang.display_label(vmic.state.label())
        } else if vmic_ready {
            lang.text(Message::Ready)
        } else {
            lang.text(Message::DriverNotFound)
        }
        .to_owned();
        let vmic_probe_summary = if show_native_ui {
            format!(
                "{}: {} · {}: {}",
                lang.text(Message::NativeDriver),
                if vmic.native_driver_detected {
                    lang.text(Message::Ready)
                } else {
                    lang.text(Message::NotInstalled)
                },
                lang.text(Message::VirtualAudioEndpoints),
                vmic.bridge_device_count
            )
        } else if vmic_ready {
            format!(
                "{}: {} · {}",
                lang.text(Message::VirtualAudioEndpoints),
                vmic.bridge_device_count,
                lang.text(Message::VirtualAudioEndpointHint)
            )
        } else {
            lang.text(Message::VbCableMixHint).to_string()
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            // Desktop Virtual Microphone Status & Driver Setup
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .reading_order(lang)
                                    .items_center()
                                    .gap_1p5()
                                    .child(icons::render(
                                        Icon::MicrophoneFill,
                                        14.0,
                                        if vmic_ready {
                                            theme.emerald_400
                                        } else {
                                            theme.cyan_400
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(typography::XS))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_white)
                                            .child(if show_native_ui {
                                                lang.text(Message::VmicBackend)
                                            } else {
                                                lang.text(Message::VbCableMic)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py(px(2.0))
                                    .rounded(px(radius::FULL))
                                    .bg(vmic_badge_bg)
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(vmic_badge_color)
                                    .child(vmic_badge_label),
                            ),
                    )
                    .when(show_native_ui, |col| {
                        col.child(
                            ButtonGroup::new(
                                "settings-vmic-backend",
                                lang.text(Message::VmicBackend),
                            )
                            .language(self.ui.language)
                            .items(
                                relay_core::virtual_mic::VirtualMicBackendKind::ALL
                                    .into_iter()
                                    .map(|kind| {
                                        ButtonGroupItem::new(
                                            format!("settings-vmic-{}", kind.as_str()),
                                            kind.short_label(),
                                        )
                                        .active(self.ui.virtual_mic_backend == kind)
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                this.ui.virtual_mic_backend = kind;
                                                this.audio.sync_virtual_mic_backend(&mut this.ui);
                                                this.ui.settings_notice = Some(format!(
                                                    "{}: {}",
                                                    this.ui
                                                        .language
                                                        .text(Message::VmicBackendChanged),
                                                    this.ui.language.display_label(kind.label())
                                                ));
                                                cx.notify();
                                            }),
                                        )
                                    }),
                            )
                            .render(theme),
                        )
                    })
                    .child(
                        div()
                            .w_full()
                            .px_2p5()
                            .py_2()
                            .rounded(px(radius::LG))
                            .bg(theme.surface_base)
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(vmic_ready, |info| {
                                        info.child(
                                            div()
                                                .text_size(px(typography::MICRO))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(theme.text_primary)
                                                .truncate()
                                                .child(format!(
                                                    "{}: {} ({} kHz)",
                                                    lang.text(Message::CurrentEndpoint),
                                                    vmic.endpoint_name,
                                                    vmic.sample_rate_hz / 1000
                                                )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_muted)
                                            .child(vmic_probe_summary),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .reading_order(lang)
                                    .items_center()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .when(!vmic_ready && !show_native_ui, |row| {
                                        row.child(
                                            Button::new(
                                                "settings-download-vbcable-btn",
                                                lang.text(Message::VmicDownload),
                                            )
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(|_, _, _, cx| {
                                                cx.open_url(
                                                    crate::view_model::VBCABLE_DOWNLOAD_URL,
                                                );
                                            }))
                                            .render(theme),
                                        )
                                    })
                                    .child(
                                        Button::new(
                                            "reprobe-vmic-backend-btn",
                                            lang.text(Message::VmicReprobe),
                                        )
                                        .icon(Icon::Refresh)
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Xs)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_output_devices_async(cx);
                                            this.ui.settings_notice = Some(
                                                this.ui.language.text(Message::VmicProbing).into(),
                                            );
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    ),
                            ),
                    )
                    .when(show_native_ui, |col| {
                        col.child(
                            div()
                                .text_size(px(typography::MICRO))
                                .text_color(theme.text_muted)
                                .child(lang.text(Message::VmicAutoHint)),
                        )
                    }),
            )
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::OutputBuffer)),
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
                        ButtonGroup::new(
                            "settings-output-buffer",
                            lang.text(Message::OutputBuffer),
                        )
                        .language(self.ui.language)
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
                    .reading_order(lang)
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
                                    .child(lang.text(Message::ForceDenoise)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::ForceDenoiseHint)),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-force-controller-denoise",
                            lang.text(Message::ForceDenoise),
                            self.ui.force_controller_denoise,
                        )
                        .language(lang)
                        .show_state_text(true)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.force_controller_denoise = !this.ui.force_controller_denoise;
                            this.audio.sync_playback_controls(&this.ui);
                            this.ui.settings_notice = Some(if this.ui.force_controller_denoise {
                                this.ui.language.text(Message::ForceDenoiseOn).into()
                            } else {
                                this.ui.language.text(Message::ForceDenoiseOff).into()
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
                        "software" => lang.text(Message::SoftwareDecoder).into(),
                        _ => lang.text(Message::AutoDecoder).into(),
                    });
                let active_backend = if self.ui.video_telemetry.decoder_backend.is_empty() {
                    lang.text(Message::Ready).to_string()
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
                                this.ui.settings_notice = Some(format!(
                                    "{}{name_clone}",
                                    this.ui.language.text(Message::DecoderChangedPrefix)
                                ));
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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::VideoDecoder)),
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
                            .child(lang.text(Message::VideoDecoderHint)),
                    )
                    .child(
                        Select::new(select_id, trigger_label)
                            .language(self.ui.language)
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
        let lang = self.ui.language;
        let kbps = self.ui.master_bus.stream_bitrate_kbps;
        let is_hires = kbps == relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
        let tier = lang.text(bitrate_tier_message(kbps));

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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::Bitrate)),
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
                                        lang.text(Message::LosslessPcm).to_string()
                                    } else {
                                        format!("{kbps} kbps · {tier}")
                                    }),
                            ),
                    )
                    .child(
                        ButtonGroup::new(
                            "settings-stream-bitrate",
                            lang.text(Message::BitrateControl),
                        )
                        .language(self.ui.language)
                        .items(
                            AUDIO_BITRATE_OPTIONS_KBPS
                                .into_iter()
                                .map(|(val, label, _desc)| {
                                    ButtonGroupItem::new(
                                        format!("settings-bitrate-{val}"),
                                        if val == 0 {
                                            lang.text(Message::Lossless).to_string()
                                        } else {
                                            format!(
                                                "{label}·{}",
                                                lang.text(bitrate_tier_message(val))
                                            )
                                        },
                                    )
                                    .active(kbps == val)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.ui.master_bus.stream_bitrate_kbps = val;
                                            this.ui.settings_notice = Some(if val == 0 {
                                                this.ui
                                                    .language
                                                    .text(Message::BitrateLosslessNotice)
                                                    .into()
                                            } else {
                                                format!(
                                                    "{}{val}{}",
                                                    this.ui
                                                        .language
                                                        .text(Message::BitrateChangedPrefix),
                                                    this.ui
                                                        .language
                                                        .text(Message::BitrateChangedSuffix)
                                                )
                                            });
                                            cx.notify();
                                        },
                                    ))
                                }),
                        )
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
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2p5()
                            .child(
                                div()
                                    .size(px(34.0))
                                    .flex_shrink_0()
                                    .rounded(px(radius::LG))
                                    .bg(theme.surface_base)
                                    .flex()
                                    .reading_order(lang)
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
                                            .reading_order(lang)
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_white)
                                                    .child(lang.text(Message::HiResTitle)),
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
                                            .child(lang.text(Message::HiResHint)),
                                    ),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-hires-pcm24-switch",
                            lang.text(Message::HiResEnable),
                            is_hires,
                        )
                        .active_color(theme.amber_400)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            let next_hires = this.ui.master_bus.stream_bitrate_kbps
                                != relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
                            if next_hires {
                                this.ui.master_bus.stream_bitrate_kbps =
                                    relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
                                this.ui.settings_notice =
                                    Some(this.ui.language.text(Message::HiResOnNotice).into());
                            } else {
                                this.ui.master_bus.stream_bitrate_kbps = 0;
                                this.ui.settings_notice =
                                    Some(this.ui.language.text(Message::HiResOffNotice).into());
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
                    .reading_order(lang)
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
                                    .child(lang.text(Message::RemoteControl)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::RemoteControlHint)),
                            ),
                    )
                    .child(
                        Switch::new(
                            "settings-allow-remote",
                            lang.text(Message::RemoteControl),
                            self.ui.allow_remote_control,
                        )
                        .language(lang)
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
        let lang = self.ui.language;
        let port_focused = self.ui.focused_input_id.as_deref() == Some("settings-service-port");
        let transport_label = detect_local_transport_hint().badge_label();
        let ip_text = self
            .ui
            .local_ip_text
            .clone()
            .unwrap_or_else(|| lang.text(Message::NoLanIp).into());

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
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_white)
                                    .child(lang.text(Message::ServicePort)),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child(lang.text(Message::ServicePortHint)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(
                                        "settings-service-port",
                                        self.ui.port_draft_input.clone(),
                                    )
                                    .language(lang)
                                    .placeholder("8899")
                                    .monospace(true)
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
                                        this.ui.settings_notice = Some(
                                            this.ui.language.text(Message::PortResetNotice).into(),
                                        );
                                        cx.notify();
                                    }))
                                    .render(theme),
                                ),
                            )
                            .child(
                                Button::new("apply-service-port", lang.text(Message::ApplyPort))
                                    .variant(ButtonVariant::Tinted)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        match crate::localization::normalize_network_digits(
                                            &this.ui.port_draft_input,
                                        )
                                        .parse::<u16>()
                                        {
                                            Ok(port) if port >= 1024 => {
                                                this.ui.preferred_service_port = port;
                                                this.ui.port_draft_input = port.to_string();
                                                this.ui.settings_notice = Some(format!(
                                                    "{}{port}{}",
                                                    this.ui.language.text(Message::PortSavedPrefix),
                                                    this.ui.language.text(Message::PortSavedSuffix)
                                                ));
                                            }
                                            _ => {
                                                this.ui.settings_notice = Some(
                                                    this.ui
                                                        .language
                                                        .text(Message::InvalidPort)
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
                            lang.text(Message::EncryptedTransport),
                            self.ui.encrypted_transport,
                        )
                        .language(lang)
                        .show_state_text(true)
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.encrypted_transport = !this.ui.encrypted_transport;
                            this.audio
                                .set_encrypted_transport(this.ui.encrypted_transport);
                            this.ui.settings_notice = Some(if this.ui.encrypted_transport {
                                this.ui.language.text(Message::EncryptionOnNotice).into()
                            } else {
                                this.ui.language.text(Message::EncryptionOffNotice).into()
                            });
                            cx.notify();
                        }))
                        .render(theme),
                    )
                    .child(
                        div()
                            .text_size(px(typography::MICRO))
                            .text_color(theme.text_muted)
                            .child(lang.text(Message::EncryptionHint)),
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
                            .child(lang.text(Message::NetworkStatus)),
                    )
                    .child(network_kv_row(
                        lang.text(Message::ConnectionType),
                        transport_label,
                        theme,
                    ))
                    .child(network_kv_row(
                        lang.text(Message::LanAddress),
                        &format!("{ip_text}:{}", self.ui.local_port),
                        theme,
                    ))
                    .child(network_kv_row(
                        lang.text(Message::DeviceId),
                        self.audio.local_device_id(),
                        theme,
                    )),
            )
    }

    /// Lightweight, non-intrusive first-launch onboarding modal shown once when no virtual
    /// audio cable (VB-Cable / VoiceMeeter) is detected on the host.
    pub(crate) fn render_vbcable_guide_modal(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        div()
            .id("vbcable-guide-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.show_vbcable_guide_modal = false;
                this.ui.vbcable_guide_dismissed = true;
                cx.notify();
            }))
            .child(
                div()
                    .id("vbcable-guide-dialog")
                    .occlude()
                    .role(Role::Dialog)
                    .aria_label(lang.text(Message::VmicSetup))
                    .w(px(396.0))
                    .max_w_full()
                    .p_5()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .shadow(theme.shadow_floating())
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .size(px(46.0))
                            .rounded(px(radius::XL))
                            .bg(theme.cyan_tint_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::render(Icon::MicrophoneFill, 22.0, theme.cyan_400)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(typography::BASE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .text_center()
                                    .child(lang.text(Message::VmicSetup)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_secondary)
                                    .text_center()
                                    .child(lang.text(Message::VmicSetupHint)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded(px(radius::LG))
                            .bg(theme.surface_base)
                            .text_size(px(typography::MICRO))
                            .text_color(theme.text_muted)
                            .child(lang.text(Message::VmicSampleRateHint)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                Button::new(
                                    "vbcable-guide-download",
                                    lang.text(Message::VmicGetVbCable),
                                )
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Md)
                                .full_width(true)
                                .on_click(cx.listener(|_, _, _, cx| {
                                    cx.open_url(crate::view_model::VBCABLE_DOWNLOAD_URL);
                                }))
                                .render(theme),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new(
                                            "vbcable-guide-reprobe",
                                            lang.text(Message::VmicInstalled),
                                        )
                                        .icon(Icon::Refresh)
                                        .variant(ButtonVariant::Tinted)
                                        .size(ButtonSize::Sm)
                                        .full_width(true)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.refresh_output_devices_async(cx);
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    )
                                    .child(
                                        Button::new(
                                            "vbcable-guide-skip",
                                            lang.text(Message::NotNow),
                                        )
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .full_width(true)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.show_vbcable_guide_modal = false;
                                            this.ui.vbcable_guide_dismissed = true;
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    ),
                            ),
                    ),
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
