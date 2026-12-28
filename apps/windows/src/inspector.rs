//! Right Context-Sensitive Inspector built with unified Switch, ButtonGroup, and Select components.

use gpui::{Context, FontWeight, IntoElement, Rgba, Role, div, prelude::*};

use crate::{
    DesktopView,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        direction::Directional,
        select::{Select, SelectOption},
        switch::Switch,
    },
    icons::{self, Icon},
    localization::Message,
    theme::{Theme, radius, sp as px, typography},
    view_model::{
        AUDIO_BITRATE_OPTIONS_KBPS, CODEC_OPTIONS, ChannelMode, DenoiseLevel, FPS_OPTIONS,
        InspectorPanelTab, InspectorTarget, LENS_OPTIONS, RESOLUTION_OPTIONS, SYNC_OFFSETS_MS,
        SettingsTab,
    },
};

impl DesktopView {
    pub(crate) fn render_inspector(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active_tab = self.ui.inspector_panel_tab;
        let lang = self.ui.language;
        let output_count =
            self.ui.master_output_device_ids.len() + self.ui.audio_streaming_target_ids.len();
        let output_tab_label = if output_count > 0 {
            format!("{} ({output_count})", lang.text(Message::MixerOutput))
        } else {
            lang.text(Message::MixerOutput).into()
        };

        div()
            .id("parameter-inspector")
            .w(px(self.inspector_size.size_dp))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            // Pinned top segmented control separating Track Settings from Mixer Output
            .child(
                div().w_full().flex_shrink_0().px_4().pt_4().pb_1p5().child(
                    ButtonGroup::new("inspector-top-tabs", lang.text(Message::InspectorTabs))
                        .language(self.ui.language)
                        .animated_selection()
                        .item(
                            ButtonGroupItem::new(
                                "inspector-tab-settings",
                                lang.text(Message::TrackSettings),
                            )
                            .active(active_tab == InspectorPanelTab::TrackSettings)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.inspector_panel_tab = InspectorPanelTab::TrackSettings;
                                cx.notify();
                            })),
                        )
                        .item(
                            ButtonGroupItem::new("inspector-tab-output", output_tab_label)
                                .active(active_tab == InspectorPanelTab::Output)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.inspector_panel_tab = InspectorPanelTab::Output;
                                    cx.notify();
                                })),
                        )
                        .item(
                            ButtonGroupItem::new(
                                "inspector-tab-remote",
                                lang.text(Message::RemoteControlTab),
                            )
                            .active(active_tab == InspectorPanelTab::RemoteDevice)
                            .disabled(self.devices.is_empty())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ui.inspector_panel_tab = InspectorPanelTab::RemoteDevice;
                                if this.selected_device_id.is_none()
                                    && let Some(first) = this.devices.first()
                                {
                                    this.selected_device_id = Some(first.id.clone());
                                    if let Ok(addr) = first.address.parse() {
                                        this.audio.query_remote_peer_state(addr);
                                    }
                                } else if let Some(sel_id) = this.selected_device_id.as_deref()
                                    && let Some(dev) = this.devices.iter().find(|d| d.id == sel_id)
                                    && let Ok(addr) = dev.address.parse()
                                {
                                    this.audio.query_remote_peer_state(addr);
                                }
                                cx.notify();
                            })),
                        )
                        .render(theme),
                ),
            )
            // Scrollable body below the pinned top segmented control
            .child(
                div()
                    .id("inspector-scroll-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_4()
                    .pt(px(10.0))
                    .pb_4()
                    .overflow_y_scroll()
                    .child(match active_tab {
                        InspectorPanelTab::TrackSettings => {
                            self.render_track_settings_panel(theme, cx)
                        }
                        InspectorPanelTab::Output => self.render_output_sidebar_panel(theme, cx),
                        InspectorPanelTab::RemoteDevice => {
                            self.render_remote_device_panel(theme, cx)
                        }
                    }),
            )
    }

    fn render_track_settings_panel(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.ui.language;
        let show_video = self.ui.inspector_target == InspectorTarget::VideoStage;
        let selected_track_id = match &self.ui.inspector_target {
            InspectorTarget::Track(id) => Some(id.clone()),
            _ => self.ui.mixer_tracks.first().map(|t| t.source_id.clone()),
        };

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                ButtonGroup::new(
                    "inspector-context-tabs",
                    lang.text(Message::InspectorContext),
                )
                .language(self.ui.language)
                .surface_active_style()
                .animated_selection()
                .item(
                    ButtonGroupItem::new("ctx-tab-track", lang.text(Message::CurrentTrack))
                        .active(!show_video)
                        .disabled(self.ui.mixer_tracks.is_empty())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(first) = this.ui.mixer_tracks.first() {
                                this.ui.inspector_target =
                                    InspectorTarget::Track(first.source_id.clone());
                                cx.notify();
                            }
                        })),
                )
                .item(
                    ButtonGroupItem::new("ctx-tab-video", lang.text(Message::VideoFrame))
                        .active(show_video)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.ui.inspector_target = InspectorTarget::VideoStage;
                            cx.notify();
                        })),
                )
                .render(theme),
            )
            .child(if show_video {
                self.render_video_inspector(theme, cx)
            } else if let Some(source_id) = selected_track_id {
                self.render_track_inspector(source_id, theme, cx)
            } else {
                div()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .text_size(px(typography::XS))
                    .text_color(theme.text_muted)
                    .child(lang.text(Message::SelectTrackHint))
            })
    }

    fn render_output_sidebar_panel(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.ui.language;
        let active_tracks = self.ui.active_virtual_mic_track_count();

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_4()
            // Section 1: Virtual Driver Output Switches
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(section_header(
                        Icon::DeviceMobile,
                        lang.text(Message::VirtualDriverStatus),
                        theme,
                    ))
                    .child(virtual_device_card(
                        "AirRelay Camera",
                        if !self.ui.vcam_enabled {
                            lang.text(Message::VideoOutputPaused).into()
                        } else if self.ui.vcam_status.state.is_active()
                            && self.ui.vcam_status.active_width > 0
                        {
                            format!(
                                "已激活 · {}×{}",
                                self.ui.vcam_status.active_width, self.ui.vcam_status.active_height
                            )
                        } else if !self.ui.vcam_status.detail.is_empty() {
                            self.ui.vcam_status.state.label().into()
                        } else {
                            lang.text(Message::VideoDriverWaiting).into()
                        },
                        self.ui.vcam_enabled,
                        theme.blue_tint_bg,
                        theme.blue_400,
                        Switch::new(
                            "toggle-vcam",
                            "AirRelay Camera",
                            self.ui.vcam_enabled,
                        )
                        .active_color(theme.blue_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.vcam_enabled = !this.ui.vcam_enabled;
                            this.video.set_vcam_enabled(this.ui.vcam_enabled);
                            cx.notify();
                        }))
                        .render(theme),
                        theme,
                    ))
                    .child(virtual_device_card(
                        lang.text(Message::MasterBusOutput),
                        if !self.ui.vmic_enabled {
                            lang.text(Message::MasterBusMuted).into()
                        } else {
                            let local_count = self.ui.master_output_device_ids.len();
                            let remote_on = !self.ui.audio_streaming_target_ids.is_empty();
                            lang.mixer_output_summary(local_count, remote_on, active_tracks)
                        },
                        self.ui.vmic_enabled,
                        theme.cyan_tint_bg,
                        theme.cyan_400,
                        Switch::new(
                            "toggle-vmic",
                            "AirRelay Virtual Microphone",
                            self.ui.vmic_enabled,
                        )
                        .active_color(theme.cyan_600)
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.ui.vmic_enabled = !this.ui.vmic_enabled;
                            cx.notify();
                        }))
                        .render(theme),
                        theme,
                    )),
            )
            // Section 2: Three-Category Output Routing (Virtual Mic / Local Speakers / Paired Devices)
            .child({
                let virtual_devices: Vec<_> = self
                    .ui
                    .output_devices
                    .iter()
                    .filter(|d| d.is_virtual)
                    .collect();
                let physical_devices: Vec<_> = self
                    .ui
                    .output_devices
                    .iter()
                    .filter(|d| !d.is_virtual)
                    .collect();

                // 2.1 Virtual Microphone Select
                let vmic_open =
                    self.ui.open_select_id.as_deref() == Some("select-output-virtual-mic");
                let selected_vmics: Vec<&str> = virtual_devices
                    .iter()
                    .filter(|d| self.ui.master_output_device_ids.contains(&d.id))
                    .map(|d| d.name.as_str())
                    .collect();
                let vmic_trigger = match selected_vmics.len() {
                    0 => {
                        if virtual_devices.is_empty() {
                            lang.text(Message::NoVirtualAudioDevice).to_string()
                        } else {
                            lang.text(Message::VirtualMicDisabled).to_string()
                        }
                    }
                    1 => selected_vmics[0].to_string(),
                    n => match lang {
                        crate::localization::Language::SimplifiedChinese => format!("已选 {n} 个虚拟麦克风"),
                        crate::localization::Language::TraditionalChinese => format!("已選擇 {n} 個虛擬麥克風"),
                        crate::localization::Language::English => format!("{n} virtual microphones selected"),
                        crate::localization::Language::Arabic => format!("الميكروفونات الافتراضية المحدّدة: {n}"),
                    },
                };
                let mut vmic_options: Vec<SelectOption> = Vec::new();
                if !selected_vmics.is_empty() {
                    vmic_options.push(
                        SelectOption::new("vmic-opt-clear", lang.text(Message::ClearVirtualMic))
                            .selected(false)
                            .on_select(cx.listener(|this, _, _, cx| {
                                this.audio
                                    .clear_master_output_devices_by_virtual(true, &mut this.ui);
                                this.close_select_animated(cx);
                            })),
                    );
                }
                for (idx, dev) in virtual_devices.iter().enumerate() {
                    let is_selected = self.ui.master_output_device_ids.contains(&dev.id);
                    let dev_id = dev.id.clone();
                    vmic_options.push(
                        SelectOption::new(format!("vmic-opt-{idx}"), dev.name.clone())
                            .selected(is_selected)
                            .on_select(cx.listener(move |this, _, _, cx| {
                                this.audio
                                    .toggle_master_output_device(dev_id.clone(), &mut this.ui);
                                cx.notify();
                            })),
                    );
                }

                // 2.2 Local Speakers / Headphones Select
                let spk_open =
                    self.ui.open_select_id.as_deref() == Some("select-output-local-speakers");
                let selected_spks: Vec<&str> = physical_devices
                    .iter()
                    .filter(|d| self.ui.master_output_device_ids.contains(&d.id))
                    .map(|d| d.name.as_str())
                    .collect();
                let spk_trigger = match selected_spks.len() {
                    0 => lang.text(Message::LocalSpeakersDisabled).to_string(),
                    1 => selected_spks[0].to_string(),
                    n => match lang {
                        crate::localization::Language::SimplifiedChinese => format!("已选 {n} 台扬声器 / 耳机"),
                        crate::localization::Language::TraditionalChinese => format!("已選擇 {n} 部揚聲器／耳機"),
                        crate::localization::Language::English => format!("{n} speakers / headphones selected"),
                        crate::localization::Language::Arabic => format!("مكبّرات الصوت وسماعات الرأس المحدّدة: {n}"),
                    },
                };
                let mut spk_options: Vec<SelectOption> = Vec::new();
                if !selected_spks.is_empty() {
                    spk_options.push(
                        SelectOption::new("spk-opt-clear", lang.text(Message::ClearLocalSpeakers))
                            .selected(false)
                            .on_select(cx.listener(|this, _, _, cx| {
                                this.audio
                                    .clear_master_output_devices_by_virtual(false, &mut this.ui);
                                this.close_select_animated(cx);
                            })),
                    );
                }
                for (idx, dev) in physical_devices.iter().enumerate() {
                    let is_selected = self.ui.master_output_device_ids.contains(&dev.id);
                    let dev_id = dev.id.clone();
                    let label = if dev.is_default {
                        format!("{}{}", dev.name, lang.text(Message::DefaultSuffix))
                    } else {
                        dev.name.clone()
                    };
                    spk_options.push(
                        SelectOption::new(format!("spk-opt-{idx}"), label)
                            .selected(is_selected)
                            .on_select(cx.listener(move |this, _, _, cx| {
                                this.audio
                                    .toggle_master_output_device(dev_id.clone(), &mut this.ui);
                                cx.notify();
                            })),
                    );
                }

                // 2.3 Paired Remote Devices Multi-Select
                let peer_open =
                    self.ui.open_select_id.as_deref() == Some("select-output-paired-devices");
                let active_peer_names: Vec<&str> = self
                    .ui
                    .audio_streaming_target_ids
                    .iter()
                    .filter_map(|id| self.devices.iter().find(|d| &d.id == id))
                    .map(|d| d.name.as_str())
                    .collect();
                let peer_trigger = match active_peer_names.len() {
                    0 if self.devices.is_empty() => lang.text(Message::NoPairedDevices).to_string(),
                    0 => lang.text(Message::NoRemoteStream).to_string(),
                    1 => match lang {
                        crate::localization::Language::SimplifiedChinese => format!("推流中 · {}", active_peer_names[0]),
                        crate::localization::Language::TraditionalChinese => format!("串流中 · {}", active_peer_names[0]),
                        crate::localization::Language::English => format!("Streaming · {}", active_peer_names[0]),
                        crate::localization::Language::Arabic => format!("البث جارٍ · {}", active_peer_names[0]),
                    },
                    n => match lang {
                        crate::localization::Language::SimplifiedChinese => format!("已同时推流至 {n} 台设备"),
                        crate::localization::Language::TraditionalChinese => format!("已同時串流至 {n} 部裝置"),
                        crate::localization::Language::English => format!("Streaming to {n} devices"),
                        crate::localization::Language::Arabic => format!("الأجهزة التي تتلقى البث: {n}"),
                    },
                };
                let mut peer_options: Vec<SelectOption> = Vec::new();
                if !self.ui.audio_streaming_target_ids.is_empty() {
                    peer_options.push(
                        SelectOption::new("peer-opt-stop", lang.text(Message::StopAllRemoteStreams))
                            .selected(false)
                            .on_select(cx.listener(|this, _, _, cx| {
                                this.audio.stop_sending(&mut this.ui);
                                this.close_select_animated(cx);
                            })),
                    );
                }
                for (idx, dev) in self.devices.iter().enumerate() {
                    let is_streaming = self.ui.is_streaming_to(&dev.id);
                    let dev_id = dev.id.clone();
                    let dev_addr = dev.address.clone();
                    let status_suffix = if is_streaming {
                        lang.text(Message::StreamingSuffix)
                    } else if dev.is_online {
                        lang.text(Message::OnlineSuffix)
                    } else {
                        lang.text(Message::OfflineSuffix)
                    };
                    peer_options.push(
                        SelectOption::new(
                            format!("peer-opt-{idx}"),
                            format!("{}{status_suffix}", dev.name),
                        )
                        .selected(is_streaming)
                        .on_select(cx.listener(move |this, _, _, cx| {
                            if this.audio.is_sending_to(&dev_id) {
                                this.audio.stop_sending_to(&dev_id, &mut this.ui);
                            } else if let Ok(addr) = dev_addr.parse() {
                                this.audio.start_sending_to(&dev_id, addr, &mut this.ui);
                            }
                            cx.notify();
                        })),
                    );
                }

                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(section_header(Icon::WifiHigh, lang.text(Message::MixOutputTargets), theme))
                            .child(
                                Button::icon_only(
                                    "refresh-output-devices",
                                    Icon::Refresh,
                                    lang.text(Message::RefreshOutputDevices),
                                )
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_output_devices_async(cx);
                                }))
                                .render(theme),
                            ),
                    )
                    .child(
                        Select::new("select-output-virtual-mic", vmic_trigger)
                            .language(self.ui.language)
                            .label(lang.text(Message::VirtualMicMulti))
                            .open(vmic_open && !vmic_options.is_empty())
                            .open_progress(self.ui.select_progress("select-output-virtual-mic"))
                            .on_toggle(cx.listener(|this, _, _, cx| {
                                this.toggle_select_animated("select-output-virtual-mic", cx);
                            }))
                            .options(vmic_options)
                            .render(theme),
                    )
                    .child(
                        Select::new("select-output-local-speakers", spk_trigger)
                            .language(self.ui.language)
                            .label(lang.text(Message::LocalSpeakersMulti))
                            .open(spk_open && !spk_options.is_empty())
                            .open_progress(self.ui.select_progress("select-output-local-speakers"))
                            .on_toggle(cx.listener(|this, _, _, cx| {
                                this.toggle_select_animated("select-output-local-speakers", cx);
                            }))
                            .options(spk_options)
                            .render(theme),
                    )
                    .child(
                        Select::new("select-output-paired-devices", peer_trigger)
                            .language(self.ui.language)
                            .label(lang.text(Message::PairedDevicesMulti))
                            .open(peer_open && !peer_options.is_empty())
                            .open_progress(self.ui.select_progress("select-output-paired-devices"))
                            .on_toggle(cx.listener(|this, _, _, cx| {
                                this.toggle_select_animated("select-output-paired-devices", cx);
                            }))
                            .options(peer_options)
                            .render(theme),
                    )
            })
            // Section 3: Output & Latency Parameters
            .child({
                let sync_open = self.ui.open_select_id.as_deref() == Some("select-master-sync");
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section_header(
                        Icon::SlidersHorizontal,
                        lang.text(Message::OutputLatencyParams),
                        theme,
                    ))
                    .child(
                        div()
                            .p_3()
                            .rounded(px(radius::XL))
                            .bg(theme.surface_raised)
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::MixerSampleRate)),
                            )
                            .child(
                                div()
                                    .font_family(typography::FONT_MONO)
                                    .text_size(px(typography::XS))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.cyan_400)
                                    .child(format!(
                                        "{} kHz · {}",
                                        self.ui.master_bus.sample_rate_khz,
                                        lang.text(Message::FloatPcm)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded(px(radius::XL))
                            .bg(theme.surface_raised)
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
                                    .child(
                                        div()
                                            .text_size(px(typography::XS))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .truncate()
                                            .child(lang.text(Message::LimiterTitle)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_dim)
                                            .child(lang.text(Message::LimiterHint)),
                                    ),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Switch::new(
                                        "toggle-master-limiter",
                                        lang.text(Message::LimiterLabel),
                                        self.ui.master_bus.limiter_enabled,
                                    )
                                    .show_state_text(true)
                                    .language(lang)
                                    .active_color(theme.emerald_600)
                                    .on_toggle(cx.listener(|this, _, _, cx| {
                                        this.ui.master_bus.limiter_enabled =
                                            !this.ui.master_bus.limiter_enabled;
                                        cx.notify();
                                    }))
                                    .render(theme),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded(px(radius::XL))
                            .bg(theme.surface_raised)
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
                                    .child(
                                        div()
                                            .text_size(px(typography::XS))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_primary)
                                            .child(lang.text(Message::BitrateBufferSettings)),
                                    )
                                    .child(
                                        div()
                                            .font_family(typography::FONT_MONO)
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.cyan_400)
                                            .child(
                                                if self.ui.master_bus.stream_bitrate_kbps
                                                    == relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
                                                {
                                                    format!(
                                                        "Hi-Res 24-bit PCM · {} ms",
                                                        self.ui.master_bus.output_buffer_ms
                                                    )
                                                } else if self.ui.master_bus.stream_bitrate_kbps
                                                    == 0
                                                {
                                                    format!(
                                                        "{} · {} ms",
                                                        lang.text(Message::LosslessPcmShort),
                                                        self.ui.master_bus.output_buffer_ms
                                                    )
                                                } else {
                                                    format!(
                                                        "{} kbps · {} ms",
                                                        self.ui.master_bus.stream_bitrate_kbps,
                                                        self.ui.master_bus.output_buffer_ms
                                                    )
                                                },
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("open-audio-settings-from-output", lang.text(Message::SettingsButton))
                                    .icon(Icon::Gear)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_settings_modal(Some(SettingsTab::Streaming), cx);
                                    }))
                                    .render(theme),
                            ),
                    )
                    .child(
                        Select::new(
                            "select-master-sync",
                            format!("{} ms", self.ui.master_bus.sync_offset_ms),
                        )
                        .language(self.ui.language)
                        .label(lang.text(Message::SyncOffset))
                        .open(sync_open)
                        .open_progress(self.ui.select_progress("select-master-sync"))
                        .on_toggle(cx.listener(|this, _, _, cx| {
                            this.toggle_select_animated("select-master-sync", cx);
                        }))
                        .options(SYNC_OFFSETS_MS.into_iter().map(|offset| {
                            SelectOption::new(
                                format!("master-sync-{offset}"),
                                format!("{offset} ms"),
                            )
                            .selected(self.ui.master_bus.sync_offset_ms == offset)
                            .on_select(cx.listener(
                                move |this, _, _, cx| {
                                    this.ui.master_bus.sync_offset_ms = offset;
                                    this.close_select_animated(cx);
                                },
                            ))
                        }))
                        .render(theme),
                    )
            })
    }

    fn render_remote_device_panel(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.ui.language;
        let target_device = self
            .selected_device_id
            .as_deref()
            .and_then(|id| self.devices.iter().find(|d| d.id == id))
            .or_else(|| self.devices.first());

        let Some(device) = target_device else {
            return div()
                .w_full()
                .p_4()
                .rounded(px(radius::XL))
                .bg(theme.surface_raised)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(px(typography::SM))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_white)
                        .child(lang.text(Message::NoRemoteDevice)),
                )
                .child(
                    div()
                        .text_size(px(typography::XS))
                        .text_color(theme.text_muted)
                        .child(lang.text(Message::NoRemoteDeviceHint)),
                );
        };

        let dev_id = device.id.clone();
        let dev_name = device.name.clone();
        let dev_kind = device.device_kind;
        let dev_addr_str = device.address.clone();
        let dev_online = device.is_online;
        let snapshot = self.ui.remote_peer_states.get(&dev_id);

        let local_id = self.audio.local_device_id();
        let input_active = self.ui.has_track(&device.audio_source_id)
            || self.ui.is_receiving_audio_from(&dev_id)
            || snapshot
                .and_then(|s| s.sending_to_device_id.as_deref())
                .is_some_and(|target| target == local_id);
        let output_active = self.ui.is_streaming_to(&dev_id);

        let remote_allowed = snapshot.map(|s| s.allow_remote_control).unwrap_or(true);
        let remote_muted = snapshot.map(|s| s.playback_muted).unwrap_or(false);
        let refresh_addr = dev_addr_str.clone();

        let mut panel = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_3()
            // 1. Remote device identity banner (clearly distinguished from local mixer)
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_selected)
                    .shadow(theme.shadow_card_selected())
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .w_full()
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
                                    .reading_order(lang)
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .size(px(40.0))
                                            .flex_shrink_0()
                                            .rounded(px(radius::LG))
                                            .bg(theme.cyan_tint_bg)
                                            .flex()
                                            .reading_order(lang)
                                            .items_center()
                                            .justify_center()
                                            .child(icons::render(
                                                icons::for_device_icon(
                                                    self.ui.resolved_device_icon(
                                                        &dev_id, dev_kind, &dev_name,
                                                    ),
                                                ),
                                                20.0,
                                                theme.cyan_400,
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
                                                            .text_size(px(typography::MICRO))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.cyan_400)
                                                            .child(
                                                                lang.text(Message::RemoteDevice),
                                                            ),
                                                    )
                                                    .when(input_active, |row| {
                                                        row.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(radius::MD))
                                                                .bg(theme.emerald_tint_bg)
                                                                .text_size(px(typography::MICRO))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.emerald_400)
                                                                .child(
                                                                    lang.text(Message::InputTrack),
                                                                ),
                                                        )
                                                    })
                                                    .when(output_active, |row| {
                                                        row.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(radius::MD))
                                                                .bg(theme.cyan_tint_bg)
                                                                .text_size(px(typography::MICRO))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.cyan_400)
                                                                .child(
                                                                    lang.text(Message::OutputTrack),
                                                                ),
                                                        )
                                                    })
                                                    .when(!input_active && !output_active, |row| {
                                                        row.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(radius::MD))
                                                                .bg(theme.surface_control)
                                                                .text_size(px(typography::MICRO))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.text_secondary)
                                                                .child(lang.display_label("待机")),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::SM))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_white)
                                                    .truncate()
                                                    .child(dev_name),
                                            )
                                            .child(
                                                div()
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .truncate()
                                                    .child({
                                                        let health_suffix = self
                                                            .ui
                                                            .peer_metadata
                                                            .get(&dev_id)
                                                            .and_then(|m| m.health)
                                                            .and_then(|h| {
                                                                h.battery_percent.map(|pct| {
                                                                    if h.is_charging {
                                                                        format!(
                                                                            " · {}{pct}%",
                                                                            lang.text(
                                                                                Message::Charging
                                                                            )
                                                                        )
                                                                    } else {
                                                                        format!(
                                                                            " · {}{pct}%",
                                                                            lang.text(
                                                                                Message::Battery
                                                                            )
                                                                        )
                                                                    }
                                                                })
                                                            })
                                                            .unwrap_or_default();
                                                        if dev_online {
                                                            format!("{dev_addr_str}{health_suffix}")
                                                        } else {
                                                            format!(
                                                                "{dev_addr_str} · {}",
                                                                lang.text(Message::Offline)
                                                            )
                                                        }
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new("btn-refresh-remote-state", lang.text(Message::Sync))
                                    .icon(Icon::Refresh)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Ok(addr) = refresh_addr.parse() {
                                            this.audio.query_remote_peer_state(addr);
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    )
                    .when(self.devices.len() > 1, |card| {
                        card.child(
                            div()
                                .w_full()
                                .p(px(3.0))
                                .rounded(px(radius::LG))
                                .bg(theme.segmented_track)
                                .flex()
                                .flex_wrap()
                                .gap(px(4.0))
                                .children(self.devices.iter().map(|peer| {
                                    let is_current = peer.id == dev_id;
                                    let switch_id = peer.id.clone();
                                    let switch_addr = peer.address.clone();
                                    let dot_color = if peer.is_online {
                                        theme.emerald_400
                                    } else {
                                        theme.rose_400
                                    };
                                    div()
                                        .id(format!("remote-switch-{}", peer.id))
                                        .role(Role::Button)
                                        .aria_label(format!(
                                            "{} {}",
                                            lang.text(Message::SwitchRemoteDevice),
                                            peer.name
                                        ))
                                        .focusable()
                                        .tab_stop(true)
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(radius::MD))
                                        .bg(if is_current {
                                            theme.blue_600
                                        } else {
                                            gpui::rgba(0x00000000)
                                        })
                                        .when(is_current, |chip| {
                                            chip.shadow(theme.shadow_control())
                                        })
                                        .when(!is_current, |chip| {
                                            chip.hover(move |s| {
                                                s.bg(theme.surface_hover)
                                                    .text_color(theme.text_white)
                                            })
                                        })
                                        .focus_visible(move |s| {
                                            s.bg(theme.focus_surface)
                                                .text_color(theme.text_on_accent)
                                        })
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.selected_device_id = Some(switch_id.clone());
                                            if let Ok(addr) = switch_addr.parse() {
                                                this.audio.query_remote_peer_state(addr);
                                            }
                                            cx.notify();
                                        }))
                                        .child(div().size(px(5.0)).rounded(px(radius::FULL)).bg(
                                            if is_current {
                                                theme.text_on_accent
                                            } else {
                                                dot_color
                                            },
                                        ))
                                        .child(
                                            div()
                                                .text_size(px(typography::MICRO))
                                                .font_weight(if is_current {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(if is_current {
                                                    theme.text_on_accent
                                                } else if peer.is_online {
                                                    theme.text_primary
                                                } else {
                                                    theme.text_muted
                                                })
                                                .child(peer.name.clone()),
                                        )
                                })),
                        )
                    }),
            );

        if !remote_allowed {
            panel = panel.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .text_size(px(typography::XS))
                    .text_color(theme.amber_400)
                    .child(lang.text(Message::RemoteControlDenied)),
            );
        }

        // 2. Routing guidance when neither Input Track nor Output Track is active
        // (Input tracks are managed in the Device Sidebar / Mixer; Output tracks are uniformly controlled in Output Routes.)
        if !input_active && !output_active {
            panel = panel.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(typography::XXS))
                            .text_color(theme.text_muted)
                            .child(lang.text(Message::RemoteRoutingHint)),
                    )
                    .when_some(self.ui.remote_control_notice.clone(), |col, notice| {
                        col.child(
                            div()
                                .text_size(px(typography::MICRO))
                                .text_color(theme.cyan_400)
                                .child(lang.notice(&notice)),
                        )
                    }),
            );
        }

        // 2.5 Real-time Link Telemetry & Latency Waveform Chart
        let is_this_peer_streaming =
            self.ui.is_receiving_audio_from(&dev_id) || self.ui.is_streaming_to(&dev_id);
        panel = panel.child(self.render_remote_telemetry_card(
            &dev_id,
            is_this_peer_streaming,
            theme,
            cx,
        ));

        let is_mobile_peer = matches!(
            dev_kind,
            relay_protocol::discovery::DeviceKind::AppleIos
                | relay_protocol::discovery::DeviceKind::AndroidPhone
        );
        let remote_input_devices = snapshot
            .map(|s| s.input_devices.clone())
            .unwrap_or_default();

        // 3. Output Track Hardware Controls (only when active in Output Routes)
        if output_active {
            let output_select_id = "select-remote-output-device";
            let output_open = self.ui.open_select_id.as_deref() == Some(output_select_id);
            let active_out_id = snapshot
                .and_then(|s| s.selected_output_device_ids.first())
                .cloned();
            let trigger_label = snapshot
                .and_then(|s| {
                    active_out_id.as_deref().and_then(|id| {
                        s.output_devices
                            .iter()
                            .find(|d| d.id == id)
                            .map(|d| d.name.clone())
                    })
                })
                .unwrap_or_else(|| {
                    if snapshot.is_some() {
                        lang.text(Message::AutoDefaultSpeaker).into()
                    } else {
                        lang.text(Message::WaitingRemoteDevices).into()
                    }
                });

            let mut options = Vec::new();
            let none_addr = dev_addr_str.clone();
            options.push(
                SelectOption::new("remote-out-none", lang.text(Message::DisableRemotePlayback))
                    .selected(active_out_id.is_none())
                    .on_select(cx.listener(move |this, _, _, cx| {
                        if let Ok(addr) = none_addr.parse() {
                            this.audio.set_remote_output_device(addr, None);
                        }
                        this.close_select_animated(cx);
                    })),
            );
            if let Some(snap) = snapshot {
                for dev in &snap.output_devices {
                    let opt_id = dev.id.clone();
                    let opt_addr = dev_addr_str.clone();
                    let tag = if dev.is_virtual {
                        lang.text(Message::VirtualMicTag)
                    } else if dev.is_default {
                        lang.text(Message::DefaultTag)
                    } else {
                        ""
                    };
                    options.push(
                        SelectOption::new(
                            format!("remote-out-{}", dev.id),
                            format!("{}{tag}", dev.name),
                        )
                        .selected(active_out_id.as_deref() == Some(dev.id.as_str()))
                        .on_select(cx.listener(move |this, _, _, cx| {
                            if let Ok(addr) = opt_addr.parse() {
                                this.audio
                                    .set_remote_output_device(addr, Some(opt_id.clone()));
                            }
                            this.close_select_animated(cx);
                        })),
                    );
                }
            }

            let mute_addr = dev_addr_str.clone();
            panel = panel.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_raised)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section_header(
                        Icon::WifiHigh,
                        lang.text(Message::RemotePlaybackTarget),
                        theme,
                    ))
                    .child(
                        Select::new(output_select_id, trigger_label)
                            .language(self.ui.language)
                            .label(lang.text(Message::RemoteOutputDevice))
                            .open(output_open && remote_allowed)
                            .open_progress(self.ui.select_progress(output_select_id))
                            .on_toggle(cx.listener(move |this, _, _, cx| {
                                this.toggle_select_animated(output_select_id, cx);
                            }))
                            .options(options)
                            .render(theme),
                    )
                    .child(
                        div()
                            .p_2p5()
                            .rounded(px(radius::LG))
                            .bg(theme.surface_base)
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_primary)
                                    .child(lang.text(Message::RemotePlaybackMute)),
                            )
                            .child(
                                Switch::new(
                                    "toggle-remote-playback-mute",
                                    lang.text(Message::RemotePlaybackMute),
                                    remote_muted,
                                )
                                .show_state_text(true)
                                .language(lang)
                                .active_color(theme.rose_500)
                                .disabled(!dev_online || !remote_allowed)
                                .on_toggle(cx.listener(move |this, _, _, cx| {
                                    if let Ok(addr) = mute_addr.parse() {
                                        this.audio.set_remote_playback_muted(addr, !remote_muted);
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            ),
                    ),
            );
        }

        // 4. Remote Input Hardware & Quality Controls (only when Input Track is in the Mixer)
        if input_active {
            if is_mobile_peer || !remote_input_devices.is_empty() {
                let selected_input_id = snapshot.and_then(|s| s.selected_input_device_id.clone());
                let input_select_id = "select-remote-input-device";
                let input_open = self.ui.open_select_id.as_deref() == Some(input_select_id);
                let input_trigger = selected_input_id
                    .as_deref()
                    .and_then(|id| {
                        remote_input_devices
                            .iter()
                            .find(|d| d.id == id)
                            .map(|d| d.name.clone())
                    })
                    .unwrap_or_else(|| {
                        if remote_input_devices.is_empty() {
                            lang.text(Message::DefaultMicRefresh).into()
                        } else {
                            lang.text(Message::FollowDefaultMic).into()
                        }
                    });

                let mut input_options: Vec<SelectOption> = Vec::new();
                let default_input_addr = dev_addr_str.clone();
                let default_input_dev_id = dev_id.clone();
                input_options.push(
                    SelectOption::new("remote-in-default", lang.text(Message::FollowDefaultMic))
                        .selected(selected_input_id.is_none())
                        .on_select(cx.listener(move |this, _, _, cx| {
                            if let Some(snap) =
                                this.ui.remote_peer_states.get_mut(&default_input_dev_id)
                            {
                                snap.selected_input_device_id = None;
                            }
                            if let Ok(addr) = default_input_addr.parse() {
                                this.audio.set_remote_input_device(addr, None);
                            }
                            this.close_select_animated(cx);
                        })),
                );
                for (idx, mic) in remote_input_devices.iter().enumerate() {
                    let opt_id = mic.id.clone();
                    let opt_addr = dev_addr_str.clone();
                    let opt_dev_id = dev_id.clone();
                    let tag = if mic.is_default {
                        lang.text(Message::DefaultTag)
                    } else {
                        ""
                    };
                    input_options.push(
                        SelectOption::new(format!("remote-in-{idx}"), format!("{}{tag}", mic.name))
                            .selected(selected_input_id.as_deref() == Some(mic.id.as_str()))
                            .on_select(cx.listener(move |this, _, _, cx| {
                                if let Some(snap) = this.ui.remote_peer_states.get_mut(&opt_dev_id)
                                {
                                    snap.selected_input_device_id = Some(opt_id.clone());
                                }
                                if let Ok(addr) = opt_addr.parse() {
                                    this.audio
                                        .set_remote_input_device(addr, Some(opt_id.clone()));
                                }
                                this.close_select_animated(cx);
                            })),
                    );
                }

                panel = panel.child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded(px(radius::XL))
                        .bg(theme.surface_raised)
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(section_header(
                            Icon::DeviceMobile,
                            lang.text(Message::MobileMic),
                            theme,
                        ))
                        .child(
                            Select::new(input_select_id, input_trigger)
                                .language(self.ui.language)
                                .label(lang.text(Message::MicInputDevice))
                                .open(input_open)
                                .open_progress(self.ui.select_progress(input_select_id))
                                .on_toggle(cx.listener(move |this, _, _, cx| {
                                    if dev_online && remote_allowed {
                                        this.toggle_select_animated(input_select_id, cx);
                                    }
                                }))
                                .options(input_options)
                                .render(theme),
                        ),
                );
            }

            let apps = snapshot
                .map(|s| s.capturable_apps.clone())
                .unwrap_or_default();
            let remote_kbps = snapshot.map(|s| s.stream_bitrate_kbps).unwrap_or(128);
            let remote_is_hires = remote_kbps == relay_protocol::media::HIRES_PCM24_BITRATE_KBPS;
            let remote_quality_label = if remote_is_hires {
                "Hi-Res 24-bit · 2.30 Mbps".to_string()
            } else if remote_kbps == 0 {
                lang.text(Message::LosslessPcm).to_string()
            } else {
                format!("Opus {remote_kbps} kbps")
            };
            let hires_addr_s = dev_addr_str.clone();
            let hires_dev_id = dev_id.clone();
            panel =
                panel.child(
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
                                        .child(lang.text(Message::RemoteStreamQuality)),
                                )
                                .child(
                                    div()
                                        .font_family(typography::FONT_MONO)
                                        .text_size(px(typography::MICRO))
                                        .text_color(if remote_is_hires {
                                            theme.amber_400
                                        } else {
                                            theme.cyan_400
                                        })
                                        .child(remote_quality_label),
                                ),
                        )
                        .child(
                            ButtonGroup::new(
                                "remote-stream-bitrate-group",
                                lang.text(Message::RemoteBitrateControl),
                            )
                            .language(self.ui.language)
                            .items(AUDIO_BITRATE_OPTIONS_KBPS.into_iter().map(
                                |(kbps, label, _)| {
                                    let target_addr_s = dev_addr_str.clone();
                                    let target_dev_id = dev_id.clone();
                                    ButtonGroupItem::new(
                                        format!("remote-bitrate-{kbps}"),
                                        lang.display_label(label),
                                    )
                                    .active(remote_kbps == kbps)
                                    .disabled(!dev_online || !remote_allowed)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(snap) =
                                                this.ui.remote_peer_states.get_mut(&target_dev_id)
                                            {
                                                snap.stream_bitrate_kbps = kbps;
                                            }
                                            if let Ok(addr) = target_addr_s.parse() {
                                                this.audio.set_remote_stream_bitrate(addr, kbps);
                                            }
                                            cx.notify();
                                        },
                                    ))
                                },
                            ))
                            .render(theme),
                        )
                        .child(
                            div()
                                .w_full()
                                .px(px(8.0))
                                .py(px(6.0))
                                .rounded(px(radius::LG))
                                .bg(if remote_is_hires {
                                    theme.surface_selected
                                } else {
                                    theme.surface_base
                                })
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
                                        .reading_order(lang)
                                        .items_center()
                                        .gap_2()
                                        .child(icons::render(
                                            Icon::HiResBadge,
                                            18.0,
                                            if remote_is_hires {
                                                theme.amber_400
                                            } else {
                                                theme.text_muted
                                            },
                                        ))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .text_size(px(typography::MICRO))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(if remote_is_hires {
                                                    theme.text_white
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .truncate()
                                                .child(lang.text(Message::HiResRemote)),
                                        ),
                                )
                                .child(
                                    Switch::new(
                                        "remote-hires-pcm24-switch",
                                        lang.text(Message::ToggleRemoteHiRes),
                                        remote_is_hires,
                                    )
                                    .active_color(theme.amber_400)
                                    .disabled(!dev_online || !remote_allowed)
                                    .on_toggle(cx.listener(move |this, _, _, cx| {
                                        let next_kbps = if remote_is_hires {
                                            0
                                        } else {
                                            relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
                                        };
                                        if let Some(snap) =
                                            this.ui.remote_peer_states.get_mut(&hires_dev_id)
                                        {
                                            snap.stream_bitrate_kbps = next_kbps;
                                        }
                                        if let Ok(addr) = hires_addr_s.parse() {
                                            this.audio.set_remote_stream_bitrate(addr, next_kbps);
                                        }
                                        cx.notify();
                                    }))
                                    .render(theme),
                                ),
                        ),
                );
            // Remote Sender-Side Voice Denoise Control (executes on the controlled sender peer)
            let remote_denoise_level =
                DenoiseLevel::from_u8(snapshot.map(|s| s.denoise_level).unwrap_or(0));
            panel = panel.child(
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
                            .child(section_header(
                                Icon::SlidersHorizontal,
                                lang.text(Message::RemoteDenoise),
                                theme,
                            ))
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if remote_denoise_level == DenoiseLevel::Off {
                                        theme.text_muted
                                    } else {
                                        theme.cyan_400
                                    })
                                    .child(format!(
                                        "{} · {}",
                                        lang.display_label(remote_denoise_level.label()),
                                        lang.text(Message::RemoteExecuted)
                                    )),
                            ),
                    )
                    .child(
                        ButtonGroup::new(
                            "remote-denoise-group",
                            lang.text(Message::RemoteDenoiseGroup),
                        )
                        .language(self.ui.language)
                        .items(DenoiseLevel::ALL.into_iter().map(|level| {
                            let denoise_addr_s = dev_addr_str.clone();
                            let denoise_dev_id = dev_id.clone();
                            ButtonGroupItem::new(
                                format!("remote-denoise-{}", level.as_u8()),
                                lang.display_label(level.label()),
                            )
                            .active(remote_denoise_level == level)
                            .disabled(!dev_online || !remote_allowed)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(snap) =
                                        this.ui.remote_peer_states.get_mut(&denoise_dev_id)
                                    {
                                        snap.denoise_level = level.as_u8();
                                    }
                                    if !this.ui.force_controller_denoise {
                                        let track_id = format!("dev-{denoise_dev_id}");
                                        if let Some(t) = this.ui.track_mut(&track_id) {
                                            t.denoise = level;
                                        }
                                    }
                                    if let Ok(addr) = denoise_addr_s.parse() {
                                        this.audio.set_remote_denoise_level(addr, level.as_u8());
                                    }
                                    cx.notify();
                                },
                            ))
                        }))
                        .render(theme),
                    )
                    .child(
                        div()
                            .text_size(px(typography::MICRO))
                            .text_color(theme.text_muted)
                            .child(lang.text(Message::RemoteDenoiseHint)),
                    ),
            );
            if !is_mobile_peer || !apps.is_empty() {
                panel = panel.child(
                    div()
                        .w_full()
                        .p_3()
                        .rounded(px(radius::XL))
                        .bg(theme.surface_raised)
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(section_header(
                            Icon::MusicNotes,
                            lang.text(Message::RemoteCaptureSources),
                            theme,
                        ))
                        .when(apps.is_empty(), |col| {
                            col.child(
                                div()
                                    .p_2p5()
                                    .rounded(px(radius::LG))
                                    .bg(theme.surface_base)
                                    .text_size(px(typography::XXS))
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::NoRemoteApps)),
                            )
                        })
                        .when(!apps.is_empty(), |col| {
                            col.child(div().w_full().flex().flex_col().gap_1p5().children(
                                apps.into_iter().map(|app| {
                                    let proc_name = app.process_name.clone();
                                    let toggle_addr = dev_addr_str.clone();
                                    let is_active = app.active;
                                    div()
                                        .id(format!("remote-app-{}", app.process_name))
                                        .role(Role::Button)
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .rounded(px(radius::LG))
                                        .bg(if is_active {
                                            theme.surface_selected
                                        } else {
                                            theme.surface_base
                                        })
                                        .hover(move |style| style.bg(theme.surface_hover))
                                        .cursor_pointer()
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if remote_allowed && let Ok(addr) = toggle_addr.parse()
                                            {
                                                this.audio.toggle_remote_capture_app(
                                                    addr,
                                                    proc_name.clone(),
                                                );
                                            }
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .flex_1()
                                                .flex()
                                                .reading_order(lang)
                                                .items_center()
                                                .gap_2()
                                                .child(icons::render(
                                                    Icon::MusicNotes,
                                                    14.0,
                                                    if is_active {
                                                        theme.emerald_400
                                                    } else {
                                                        theme.text_dim
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .text_size(px(typography::XS))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(theme.text_white)
                                                        .truncate()
                                                        .child(app.display_name),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(6.0))
                                                .py(px(2.0))
                                                .rounded(px(radius::MD))
                                                .bg(if is_active {
                                                    theme.emerald_tint_bg
                                                } else {
                                                    theme.surface_control
                                                })
                                                .text_size(px(typography::MICRO))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if is_active {
                                                    theme.emerald_400
                                                } else {
                                                    theme.text_muted
                                                })
                                                .child(if is_active {
                                                    lang.text(Message::Capturing)
                                                } else {
                                                    lang.text(Message::ClickToCapture)
                                                }),
                                        )
                                }),
                            ))
                        })
                        .child(
                            div()
                                .text_size(px(typography::MICRO))
                                .text_color(theme.text_dim)
                                .child(lang.text(Message::RemoteMixHint)),
                        ),
                );
            }
        }

        panel
    }

    fn render_track_inspector(
        &self,
        source_id: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = self.ui.language;
        let Some(track) = self.ui.track(&source_id) else {
            return div()
                .p_3()
                .rounded(px(radius::XL))
                .bg(theme.surface_raised)
                .text_size(px(typography::XS))
                .text_color(theme.text_muted)
                .child(lang.text(Message::SelectTrackHint));
        };

        let chan_open = self.ui.open_select_id.as_deref() == Some("select-channel-mode");

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .p_3()
                    .rounded(px(radius::XL))
                    .bg(theme.surface_selected)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_white)
                            .child(format!(
                                "{} · {}",
                                track.device_name,
                                self.ui.language.display_label(&track.source_label)
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(typography::XXS))
                            .text_color(theme.cyan_400)
                            .child(format!(
                                "{}{}",
                                lang.text(Message::OutputRoutePrefix),
                                lang.display_label(track.route.label())
                            )),
                    ),
            )
            // Voice Denoise ButtonGroup:
            // - For remote device tracks, defaults to remote-controlling the sender peer (zero local load).
            // - When "控制端强制启用本地降噪" is enabled in Settings, runs locally on this controller.
            .when(
                source_id.starts_with("dev-") || self.ui.force_controller_denoise,
                |col| {
                    let remote_peer_id = source_id.strip_prefix("dev-").map(str::to_string);
                    let force_local = self.ui.force_controller_denoise;
                    let title = if force_local {
                        lang.text(Message::ForcedDenoiseTitle)
                    } else {
                        lang.text(Message::RemoteDenoise)
                    };
                    let mode_badge = if force_local {
                        format!(
                            "{} · {}",
                            lang.display_label(track.denoise.label()),
                            lang.text(Message::LocalExecuted)
                        )
                    } else {
                        format!(
                            "{} · {}",
                            lang.display_label(track.denoise.label()),
                            lang.text(Message::RemoteExecuted)
                        )
                    };
                    let hint = if force_local {
                        lang.text(Message::ForcedDenoiseHint)
                    } else {
                        lang.text(Message::TrackDenoiseHint)
                    };
                    col.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .reading_order(lang)
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(typography::XXS))
                                            .text_color(theme.text_muted)
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if track.denoise == DenoiseLevel::Off {
                                                theme.text_muted
                                            } else {
                                                theme.cyan_400
                                            })
                                            .child(mode_badge),
                                    ),
                            )
                            .child(
                                ButtonGroup::new(
                                    "track-denoise-group",
                                    lang.text(Message::DenoiseLevel),
                                )
                                .language(self.ui.language)
                                .items(DenoiseLevel::ALL.into_iter().map(|level| {
                                    let id_clone = source_id.clone();
                                    let peer_id_clone = remote_peer_id.clone();
                                    ButtonGroupItem::new(
                                        format!("denoise-{}", level.as_u8()),
                                        lang.display_label(level.label()),
                                    )
                                    .active(track.denoise == level)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if let Some(t) = this.ui.track_mut(&id_clone) {
                                                t.denoise = level;
                                            }
                                            if this.ui.force_controller_denoise {
                                                this.audio.sync_playback_controls(&this.ui);
                                            } else if let Some(peer_id) = peer_id_clone.as_deref() {
                                                if let Some(snap) =
                                                    this.ui.remote_peer_states.get_mut(peer_id)
                                                {
                                                    snap.denoise_level = level.as_u8();
                                                }
                                                if let Some(dev) =
                                                    this.devices.iter().find(|d| d.id == peer_id)
                                                    && let Ok(addr) = dev.address.parse()
                                                {
                                                    this.audio.set_remote_denoise_level(
                                                        addr,
                                                        level.as_u8(),
                                                    );
                                                }
                                            }
                                            cx.notify();
                                        },
                                    ))
                                }))
                                .render(theme),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_muted)
                                    .child(hint),
                            ),
                    )
                },
            )
            // Channel Mode & Sync Offset Select dropdowns
            .child(
                Select::new(
                    "select-channel-mode",
                    lang.display_label(track.channel_mode.label()),
                )
                .language(self.ui.language)
                .label(lang.text(Message::ChannelMapping))
                .open(chan_open)
                .open_progress(self.ui.select_progress("select-channel-mode"))
                .on_toggle(cx.listener(|this, _, _, cx| {
                    this.toggle_select_animated("select-channel-mode", cx);
                }))
                .options(
                    [ChannelMode::Stereo, ChannelMode::MonoSum]
                        .into_iter()
                        .map(|mode| {
                            let id_clone = source_id.clone();
                            SelectOption::new(
                                format!("chan-{}", mode.label()),
                                lang.display_label(mode.label()),
                            )
                            .selected(track.channel_mode == mode)
                            .on_select(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(t) = this.ui.track_mut(&id_clone) {
                                        t.channel_mode = mode;
                                    }
                                    this.close_select_animated(cx);
                                },
                            ))
                        }),
                )
                .render(theme),
            )
    }

    /// Pushes current PC video stage parameters (lens, resolution, FPS, mirror, ISP zoom)
    /// to the active mobile video peer so heavy preprocessing runs on mobile hardware ISP.
    pub(crate) fn push_remote_video_config(&self) {
        let target_dev = self
            .ui
            .video_telemetry
            .peer_device_id
            .as_deref()
            .and_then(|id| self.devices.iter().find(|d| d.id == id))
            .or_else(|| {
                self.selected_device_id
                    .as_deref()
                    .and_then(|id| self.devices.iter().find(|d| d.id == id && d.is_online))
            })
            .or_else(|| self.devices.iter().find(|d| d.is_online && d.has_camera));
        let Some(dev) = target_dev else {
            return;
        };
        let Ok(addr) = dev.address.parse() else {
            return;
        };
        let (width, height) = match self.ui.resolution_index {
            0 => (1280, 720),
            _ => (1920, 1080),
        };
        let fps = match self.ui.fps_index {
            1 => 60,
            _ => 30,
        };
        let bitrate_kbps = match (height, fps) {
            (720, 60) => 4_500,
            (720, _) => 3_000,
            (_, 60) => 8_000,
            _ => 5_000,
        };
        let config = relay_protocol::control::RemoteVideoConfig {
            width,
            height,
            fps,
            bitrate_kbps,
            lens_index: u8::try_from(self.ui.lens_index).ok(),
            mirrored: Some(self.ui.flip_h),
            zoom_tenths: Some(self.ui.zoom_tenths),
            stabilization: Some(true),
        };
        self.audio.set_remote_video_config(addr, config);
    }

    fn render_video_inspector(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let lang = self.ui.language;
        let lens_open = self.ui.open_select_id.as_deref() == Some("select-lens");
        let res_open = self.ui.open_select_id.as_deref() == Some("select-resolution");
        let fps_open = self.ui.open_select_id.as_deref() == Some("select-fps");
        let codec_open = self.ui.open_select_id.as_deref() == Some("select-codec");

        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                Select::new("select-lens", lang.display_label(self.ui.lens_label()))
                    .language(self.ui.language)
                    .label(lang.text(Message::PhoneLens))
                    .open(lens_open)
                    .open_progress(self.ui.select_progress("select-lens"))
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.toggle_select_animated("select-lens", cx);
                    }))
                    .options(LENS_OPTIONS.into_iter().enumerate().map(|(idx, label)| {
                        SelectOption::new(format!("lens-{idx}"), lang.display_label(label))
                            .selected(self.ui.lens_index == idx)
                            .on_select(cx.listener(move |this, _, _, cx| {
                                this.ui.lens_index = idx;
                                this.push_remote_video_config();
                                this.close_select_animated(cx);
                            }))
                    }))
                    .render(theme),
            )
            .child(
                Select::new("select-resolution", self.ui.resolution_label())
                    .language(self.ui.language)
                    .label(lang.text(Message::OutputResolution))
                    .open(res_open)
                    .open_progress(self.ui.select_progress("select-resolution"))
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.toggle_select_animated("select-resolution", cx);
                    }))
                    .options(
                        RESOLUTION_OPTIONS
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (_, label))| {
                                SelectOption::new(format!("res-{idx}"), label)
                                    .selected(self.ui.resolution_index == idx)
                                    .on_select(cx.listener(move |this, _, _, cx| {
                                        this.ui.resolution_index = idx;
                                        this.push_remote_video_config();
                                        this.close_select_animated(cx);
                                    }))
                            }),
                    )
                    .render(theme),
            )
            .child(
                Select::new("select-fps", lang.display_label(self.ui.fps_label()))
                    .language(self.ui.language)
                    .label(lang.text(Message::TargetFrameRate))
                    .open(fps_open)
                    .open_progress(self.ui.select_progress("select-fps"))
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.toggle_select_animated("select-fps", cx);
                    }))
                    .options(
                        FPS_OPTIONS
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (_, label))| {
                                SelectOption::new(format!("fps-{idx}"), lang.display_label(label))
                                    .selected(self.ui.fps_index == idx)
                                    .on_select(cx.listener(move |this, _, _, cx| {
                                        this.ui.fps_index = idx;
                                        this.push_remote_video_config();
                                        this.close_select_animated(cx);
                                    }))
                            }),
                    )
                    .render(theme),
            )
            .child(
                Select::new("select-codec", lang.display_label(self.ui.codec_label()))
                    .language(self.ui.language)
                    .label(lang.text(Message::CodecFormat))
                    .open(codec_open)
                    .open_progress(self.ui.select_progress("select-codec"))
                    .on_toggle(cx.listener(|this, _, _, cx| {
                        this.toggle_select_animated("select-codec", cx);
                    }))
                    .options(
                        CODEC_OPTIONS
                            .into_iter()
                            .enumerate()
                            .map(|(idx, (_, label))| {
                                SelectOption::new(format!("codec-{idx}"), lang.display_label(label))
                                    .selected(self.ui.codec_index == idx)
                                    .on_select(cx.listener(move |this, _, _, cx| {
                                        this.ui.codec_index = idx;
                                        this.close_select_animated(cx);
                                    }))
                            }),
                    )
                    .render(theme),
            )
    }

    /// Real-time link telemetry card with latency sparkline chart, avg/max latency,
    /// jitter/playback buffer depth, packet loss count, and live bitrate.
    fn render_remote_telemetry_card(
        &self,
        peer_id: &str,
        active: bool,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = self.ui.language;
        let peer_t = self.ui.peer_stream_telemetry.get(peer_id);
        let current_ms = if active {
            peer_t.and_then(|t| t.latency_ms)
        } else {
            None
        };
        let (avg_text, max_text, max_scale_ms) =
            if active && let Some((avg, max)) = peer_t.and_then(|t| t.latency_stats()) {
                (format!("{avg} ms"), format!("{max} ms"), max.max(20))
            } else {
                ("—".into(), "—".into(), 20)
            };
        let current_text = current_ms
            .map(|ms| format!("{ms} ms"))
            .unwrap_or_else(|| "—".into());
        let current_color = match current_ms {
            Some(ms) if ms <= 20 => theme.emerald_400,
            Some(ms) if ms <= 60 => theme.amber_400,
            Some(_) => theme.rose_400,
            None => theme.text_dim,
        };

        let jitter_buf_text = if active {
            peer_t
                .and_then(|t| t.buffer_depth_ms)
                .map(|ms| format!("{ms} ms"))
                .unwrap_or_else(|| "0 ms".into())
        } else {
            "—".into()
        };
        let playback_buf_text = if active {
            format!("{} ms", self.ui.pipeline_debug.playback_ring_fill_ms)
        } else {
            "—".into()
        };
        let loss_count = if active {
            peer_t.map(|t| t.packets_dropped).unwrap_or(0)
        } else {
            0
        };
        let loss_text = if active {
            format!(
                "{loss_count} ({})",
                peer_t
                    .map(|t| t.packet_loss_text())
                    .unwrap_or_else(|| "—".into())
            )
        } else {
            "—".into()
        };
        let loss_color = if active && loss_count > 0 {
            theme.rose_400
        } else if active {
            theme.emerald_400
        } else {
            theme.text_dim
        };
        let bitrate_text = if active {
            peer_t
                .map(|t| t.bitrate_text())
                .unwrap_or_else(|| "—".into())
        } else {
            "—".into()
        };

        let samples: Vec<u32> = if active {
            peer_t
                .map(|t| t.latency_history_ms.iter().copied().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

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
                    .child(section_header(
                        Icon::WifiHigh,
                        lang.text(Message::LiveLinkLatency),
                        theme,
                    ))
                    .child(
                        div()
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::BOLD)
                            .text_color(current_color)
                            .child(current_text),
                    ),
            )
            // Latency waveform bar chart
            .child(
                div()
                    .w_full()
                    .h(px(52.0))
                    .px(px(6.0))
                    .py(px(6.0))
                    .rounded(px(radius::LG))
                    .bg(theme.input_bg)
                    .flex()
                    .items_end()
                    .gap(px(2.0))
                    .when(samples.is_empty(), |box_el| {
                        box_el.items_center().justify_center().child(
                            div()
                                .text_size(px(typography::MICRO))
                                .text_color(theme.text_dim)
                                .child(lang.text(Message::WaitingLatencyWave)),
                        )
                    })
                    .when(!samples.is_empty(), |box_el| {
                        box_el.children(samples.into_iter().map(|ms| {
                            let ratio = (ms as f32 / max_scale_ms as f32).clamp(0.12, 1.0);
                            let bar_h = (ratio * 40.0).max(4.0);
                            let bar_color = if ms <= 20 {
                                theme.emerald_400
                            } else if ms <= 60 {
                                theme.amber_400
                            } else {
                                theme.rose_400
                            };
                            div().flex_1().h(px(bar_h)).rounded(px(2.0)).bg(bar_color)
                        }))
                    }),
            )
            // 3x2 compact metric tiles
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap_1p5()
                            .child(telemetry_metric_tile(
                                lang.text(Message::AverageLatency),
                                avg_text,
                                theme.text_white,
                                theme,
                            ))
                            .child(telemetry_metric_tile(
                                lang.text(Message::MaxLatency),
                                max_text,
                                theme.amber_400,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap_1p5()
                            .child(telemetry_metric_tile(
                                lang.text(Message::JitterBuffer),
                                jitter_buf_text,
                                theme.cyan_400,
                                theme,
                            ))
                            .child(telemetry_metric_tile(
                                lang.text(Message::PlaybackBuffer),
                                playback_buf_text,
                                theme.cyan_400,
                                theme,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .gap_1p5()
                            .child(telemetry_metric_tile(
                                lang.text(Message::LossConcealment),
                                loss_text,
                                loss_color,
                                theme,
                            ))
                            .child(telemetry_metric_tile(
                                lang.text(Message::LiveBitrate),
                                bitrate_text,
                                theme.text_primary,
                                theme,
                            )),
                    ),
            )
            // Built-in acoustic Pulse Ping latency calibration bar
            .child({
                let ping_running = matches!(
                    self.ui.latency_ping_status,
                    crate::view_model::LatencyPingStatus::Running
                );
                let (ping_text, ping_color) = match &self.ui.latency_ping_status {
                    crate::view_model::LatencyPingStatus::Idle => {
                        (lang.text(Message::PingIdleHint).to_string(), theme.text_dim)
                    }
                    crate::view_model::LatencyPingStatus::Running => (
                        lang.text(Message::PingRunningHint).to_string(),
                        theme.cyan_400,
                    ),
                    crate::view_model::LatencyPingStatus::Measured {
                        latency_ms,
                        confidence,
                    } => (
                        lang.measured_latency(*latency_ms, *confidence),
                        theme.emerald_400,
                    ),
                    crate::view_model::LatencyPingStatus::Failed(msg) => {
                        (lang.notice(msg), theme.amber_400)
                    }
                };
                div()
                    .w_full()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(radius::LG))
                    .bg(theme.input_bg)
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(px(typography::MICRO))
                            .text_color(ping_color)
                            .child(ping_text),
                    )
                    .child(
                        Button::new(
                            "remote-latency-ping-btn",
                            if ping_running {
                                lang.text(Message::Calibrating)
                            } else {
                                lang.text(Message::CalibrateLatency)
                            },
                        )
                        .variant(if ping_running {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Tinted
                        })
                        .size(ButtonSize::Xs)
                        .disabled(ping_running)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.audio.start_latency_ping(&mut this.ui);
                            cx.notify();
                        }))
                        .render(theme),
                    )
            })
    }
}

fn telemetry_metric_tile(
    label: &'static str,
    value: String,
    value_color: Rgba,
    theme: Theme,
) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .px(px(8.0))
        .py(px(6.0))
        .rounded(px(radius::LG))
        .bg(theme.input_bg)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(typography::MICRO))
                .text_color(theme.text_muted)
                .truncate()
                .child(label),
        )
        .child(
            div()
                .font_family(typography::FONT_MONO)
                .text_size(px(typography::XXS))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .truncate()
                .child(value),
        )
}

fn section_header(icon: Icon, title: &'static str, theme: Theme) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(icons::render(icon, 14.0, theme.cyan_400))
        .child(
            div()
                .text_size(px(typography::XS))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child(title),
        )
}

#[allow(clippy::too_many_arguments)]
fn virtual_device_card(
    title: &'static str,
    subtitle: String,
    enabled: bool,
    icon_bg: Rgba,
    icon_color: Rgba,
    switch_el: gpui::Div,
    theme: Theme,
) -> gpui::Div {
    div()
        .p_3()
        .rounded(px(radius::XL))
        .bg(theme.surface_raised)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .size(px(32.0))
                        .rounded(px(radius::LG))
                        .bg(icon_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icons::render(Icon::WifiHigh, 15.0, icon_color)),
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
                                .text_size(px(typography::XS))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_white)
                                .truncate()
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(typography::XXS))
                                .text_color(if enabled {
                                    theme.emerald_400
                                } else {
                                    theme.text_dim
                                })
                                .truncate()
                                .child(subtitle),
                        ),
                ),
        )
        .child(switch_el)
}
