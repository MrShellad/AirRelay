//! Left Multi-Device & Audio Source Pool + side-by-side "添加设备" Popover content
//! (LAN auto-discovery list on the left, QR code pairing block on the right).

use gpui::{
    Context, FontWeight, IntoElement, MouseButton, MouseDownEvent, Rgba, Role, Styled, div, img,
    prelude::*,
};
use relay_core::{
    audio::{AudioAppCategory, AudioCaptureTarget},
    pairing::{PairedDeviceRecord, PairingTarget},
};
use relay_protocol::discovery::{DeviceId, DeviceKind};

use crate::{
    DesktopView,
    components::{
        button::{Button, ButtonSize, ButtonVariant},
        button_group::{ButtonGroup, ButtonGroupItem},
        direction::Directional,
        input::{Input, apply_key_to_text},
        input_group::InputGroup,
        tooltip::{AnchoredTooltipExt, Tooltip, TooltipTone},
    },
    icons::{self, Icon},
    localization::Message,
    theme::{Theme, layout, radius, sp as px, typography},
    view_model::{
        AudioSourceEntry, AudioSourceKind, DeviceContextMenuState, DiscoveredDevice,
        InspectorPanelTab, InspectorTarget, PendingRemoveDevice, PendingRenameDevice, SidebarTab,
    },
};

#[derive(Clone)]
pub struct DeviceCardView {
    pub id: String,
    pub name: String,
    pub device_kind: DeviceKind,
    pub address: String,
    pub transport_badge: String,
    pub connection_label: String,
    pub latency_ms: Option<u32>,
    pub audio_source_id: String,
    pub has_camera: bool,
    pub is_online: bool,
}

impl DesktopView {
    pub(crate) fn project_discovery_into_ui(&mut self) {
        let added_ids: Vec<String> = self.devices.iter().map(|d| d.id.clone()).collect();
        self.discovery.project_into(&mut self.ui, &added_ids);
    }

    pub(crate) fn trigger_lan_scan(&mut self, cx: &mut Context<Self>) {
        let added_ids: Vec<String> = self.devices.iter().map(|d| d.id.clone()).collect();
        self.discovery.trigger_scan(&mut self.ui, &added_ids);
        cx.notify();
    }

    pub(crate) fn add_paired_device(&mut self, record: &PairedDeviceRecord) {
        self.upsert_paired_device(record, true);
        self.project_discovery_into_ui();
    }

    pub(crate) fn hydrate_persisted_device(&mut self, record: &PairedDeviceRecord) {
        self.upsert_paired_device(record, false);
    }

    fn upsert_paired_device(&mut self, record: &PairedDeviceRecord, is_online: bool) {
        let id = record.device_id.as_str().to_string();
        let display_name = record.display_name().to_string();
        if let Some(existing) = self.devices.iter_mut().find(|d| d.id == id) {
            existing.name = display_name.clone();
            if record.device_kind != DeviceKind::Unknown {
                existing.device_kind = record.device_kind;
            }
            existing.address = record.address.clone();
            existing.transport_badge = record.transport_badge.clone();
            existing.connection_label = format!("{} · {}", record.transport_badge, record.address);
            existing.has_camera = record.has_camera;
            existing.is_online = is_online;
            self.ui
                .rename_audio_source_device(&existing.audio_source_id, &display_name);
            return;
        }
        let audio_source_id = format!("{id}-mic");
        self.devices.push(DeviceCardView {
            id,
            name: display_name.clone(),
            device_kind: record.device_kind,
            address: record.address.clone(),
            transport_badge: record.transport_badge.clone(),
            connection_label: format!("{} · {}", record.transport_badge, record.address),
            latency_ms: None,
            audio_source_id: audio_source_id.clone(),
            has_camera: record.has_camera,
            is_online,
        });
        if !self
            .ui
            .audio_sources
            .iter()
            .any(|s| s.source_id == audio_source_id)
        {
            self.ui.audio_sources.push(AudioSourceEntry {
                source_id: audio_source_id,
                device_name: display_name,
                source_label: "输入轨".into(),
                kind: AudioSourceKind::PhoneMicrophone,
                base_level_l: 0.0,
                base_level_r: 0.0,
            });
        }
        self.project_discovery_into_ui();
    }

    /// Pure liveness evaluation combining mDNS discovery, active inbound/outbound audio streams,
    /// active inbound video stream, live remote-control snapshot, and manual-connect devices.
    pub(crate) fn sync_device_online_states(&mut self) -> bool {
        let mut changed = false;
        let mut migrated_addrs: Vec<(String, std::net::SocketAddr)> = Vec::new();
        for device in &mut self.devices {
            let live_mdns = self
                .discovery
                .live_peers()
                .iter()
                .find(|p| p.device_id.as_str() == device.id)
                .cloned();
            let receiving_audio = self.ui.is_receiving_audio_from(&device.id);
            let sending_audio = self.ui.is_outbound_audio_connected_to(&device.id);
            let receiving_video = self.ui.video_telemetry.active
                && self.ui.video_telemetry.peer_device_id.as_deref() == Some(device.id.as_str());
            let probe_alive = self
                .ui
                .is_peer_probe_alive(&device.id, std::time::Duration::from_secs(12));

            let next_online = compute_device_online(
                live_mdns.is_some(),
                receiving_audio,
                sending_audio,
                receiving_video,
                probe_alive,
            );

            if let Some(live) = live_mdns {
                let live_addr = live.address.to_string();
                let live_badge = live.transport_hint.badge_label();
                let live_has_camera = live.capabilities.can_send_video();
                let display_name = self
                    .pairing
                    .sync_discovered_metadata(
                        &device.id,
                        &live.name,
                        live.device_kind,
                        &live_addr,
                        live_badge,
                        live_has_camera,
                    )
                    .unwrap_or(live.name);
                if device.address != live_addr {
                    migrated_addrs.push((device.id.clone(), live.address));
                }
                if device.name != display_name
                    || device.address != live_addr
                    || device.latency_ms != live.latency_ms
                {
                    changed = true;
                }
                device.name = display_name.clone();
                if live.device_kind != DeviceKind::Unknown {
                    device.device_kind = live.device_kind;
                }
                device.address = live_addr.clone();
                device.transport_badge = live_badge.into();
                device.connection_label = format!("{live_badge} · {live_addr}");
                device.latency_ms = live.latency_ms;
                device.has_camera = live_has_camera;
                self.ui
                    .rename_audio_source_device(&device.audio_source_id, &display_name);
            } else if next_online {
                let measured_latency =
                    if (receiving_audio || sending_audio) && self.ui.live_latency_ms.is_some() {
                        self.ui.live_latency_ms
                    } else {
                        self.ui.peer_probe_rtt_ms.get(&device.id).copied()
                    };
                if measured_latency.is_some() && device.latency_ms != measured_latency {
                    device.latency_ms = measured_latency;
                    changed = true;
                }
            } else if device.latency_ms.is_some() {
                device.latency_ms = None;
                changed = true;
            }

            if device.is_online != next_online {
                device.is_online = next_online;
                changed = true;
            }
        }
        for (dev_id, new_addr) in migrated_addrs {
            self.audio
                .update_remote_target_address(&dev_id, new_addr, &mut self.ui);
            self.synced_mixer_input_peers.remove(&dev_id);
            self.last_sent_video_sub.remove(&dev_id);
        }
        changed
    }

    pub(crate) fn sync_paired_devices_with_discovery(&mut self) {
        let _ = self.sync_device_online_states();
    }

    pub(crate) fn remove_device(&mut self, device_id: &str, cx: &mut Context<Self>) {
        self.remove_device_card_only(device_id);
        self.pairing.revoke_pairing(device_id, &mut self.ui);
        let paired_ids = self.ui.paired_device_ids.clone();
        self.audio.sync_allowed_peers(&paired_ids, &mut self.ui);
        self.video.sync_allowed_peers(&paired_ids);
        self.project_discovery_into_ui();
        cx.notify();
    }

    pub(crate) fn apply_remote_unpaired(&mut self, device_id: &str) {
        self.remove_device_card_only(device_id);
        self.project_discovery_into_ui();
    }

    fn remove_device_card_only(&mut self, device_id: &str) {
        if self.audio.is_sending_to(device_id) {
            self.audio.stop_sending_to(device_id, &mut self.ui);
        }
        if let Some(pos) = self.devices.iter().position(|d| d.id == device_id) {
            let removed = self.devices.remove(pos);
            self.ui.remove_audio_source(&removed.audio_source_id);
            self.ui.remote_peer_states.remove(device_id);
            if self.selected_device_id.as_deref() == Some(device_id) {
                self.selected_device_id = None;
            }
        }
    }

    pub(crate) fn commit_rename_device(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.ui.pending_rename_device.take() else {
            return;
        };
        self.ui
            .device_icon_overrides
            .insert(pending.device_id.clone(), pending.icon_kind);
        if let Some(display_name) =
            self.pairing
                .rename_device(&pending.device_id, &pending.draft_name, &mut self.ui)
            && let Some(card) = self.devices.iter_mut().find(|d| d.id == pending.device_id)
        {
            card.name = display_name.clone();
            self.ui
                .rename_audio_source_device(&card.audio_source_id, &display_name);
        }
        self.ui.focused_input_id = None;
        cx.notify();
    }

    fn add_discovered_device(&mut self, candidate: &DiscoveredDevice) {
        if !candidate.compatible || self.devices.iter().any(|d| d.id == candidate.id) {
            return;
        }
        let audio_source_id = format!("{}-mic", candidate.id);
        self.devices.push(DeviceCardView {
            id: candidate.id.clone(),
            name: candidate.name.clone(),
            device_kind: candidate.device_kind,
            address: candidate.address.clone(),
            transport_badge: candidate.transport_badge.clone(),
            connection_label: format!("{} · {}", candidate.transport_badge, candidate.address),
            latency_ms: candidate.latency_ms,
            audio_source_id: audio_source_id.clone(),
            has_camera: candidate.has_camera,
            is_online: true,
        });
        if !self
            .ui
            .audio_sources
            .iter()
            .any(|s| s.source_id == audio_source_id)
        {
            self.ui.audio_sources.push(AudioSourceEntry {
                source_id: audio_source_id,
                device_name: candidate.name.clone(),
                source_label: "输入轨".into(),
                kind: AudioSourceKind::PhoneMicrophone,
                base_level_l: 0.0,
                base_level_r: 0.0,
            });
        }
        self.project_discovery_into_ui();
    }

    pub(crate) fn render_device_sidebar(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let device_count = self.devices.len();
        let selected_count = self.ui.selected_capture_apps.len();
        let active_tab = self.ui.active_sidebar_tab;
        let lang = self.ui.language;

        let tab_switcher = div().w_full().px_3().child(
            ButtonGroup::new("sidebar-tab-group", lang.text(Message::SidebarTabs))
                .language(self.ui.language)
                .surface_active_style()
                .animated_selection()
                .item(
                    ButtonGroupItem::new(
                        "sidebar-tab-devices",
                        format!("{} ({device_count})", lang.text(Message::Devices)),
                    )
                    .active(active_tab == SidebarTab::Devices)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.active_sidebar_tab = SidebarTab::Devices;
                        cx.notify();
                    })),
                )
                .item(
                    ButtonGroupItem::new(
                        "sidebar-tab-apps",
                        format!("{} ({selected_count})", lang.text(Message::AppSources)),
                    )
                    .active(active_tab == SidebarTab::AppSources)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.active_sidebar_tab = SidebarTab::AppSources;
                        if this.ui.capturable_apps.is_empty() {
                            this.refresh_capturable_apps_async(cx);
                        }
                        cx.notify();
                    })),
                )
                .render(theme),
        );

        let device_list = div()
            .id("device-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .px_3()
                    .pt(px(4.0))
                    .pb(px(52.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(self.devices.is_empty(), |list| {
                        list.child(
                            div()
                                .p_4()
                                .rounded(px(radius::XL))
                                .bg(theme.surface_raised)
                                .shadow(theme.shadow_card())
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_3()
                                .child(
                                    div()
                                        .size(px(36.0))
                                        .rounded(px(radius::FULL))
                                        .bg(theme.blue_tint_bg)
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .justify_center()
                                        .child(icons::render(
                                            Icon::DeviceMobile,
                                            18.0,
                                            theme.cyan_400,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_size(px(typography::XS))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_white)
                                                .child(lang.text(Message::NoPairedDevices)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(typography::XXS))
                                                .text_color(theme.text_muted)
                                                .text_center()
                                                .child(lang.text(Message::NoPairedDevicesHint)),
                                        ),
                                )
                                .child(
                                    Button::new(
                                        "sidebar-empty-add-device",
                                        lang.text(Message::AddDevice),
                                    )
                                    .variant(ButtonVariant::Tinted)
                                    .size(ButtonSize::Sm)
                                    .full_width(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.show_add_device_popover = true;
                                        this.trigger_lan_scan(cx);
                                    }))
                                    .render(theme),
                                ),
                        )
                    })
                    .children(
                        self.devices
                            .iter()
                            .map(|device| self.render_device_card(device, theme, cx)),
                    ),
            );

        let app_sources_panel = self.render_app_sources_tab(theme, cx);

        div()
            .id("device-sidebar")
            .relative()
            .w(px(self.sidebar_size.size_dp))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .pt_3()
            .pb_0()
            .px_0()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .gap_2()
            .child(tab_switcher)
            .when(active_tab == SidebarTab::Devices, |col| {
                col.child(device_list)
            })
            .when(active_tab == SidebarTab::AppSources, |col| {
                col.child(app_sources_panel)
            })
            .child(
                // Full-width floating pill bar at the bottom (no reserved background strip;
                // list cards scroll cleanly to the very bottom edge underneath it).
                div()
                    .id("collapse-sidebar-btn")
                    .occlude()
                    .role(Role::Button)
                    .aria_label(lang.text(Message::CollapseSidebar))
                    .focusable()
                    .tab_stop(true)
                    .absolute()
                    .left(px(12.0))
                    .right(px(12.0))
                    .bottom(px(10.0))
                    .h(px(32.0))
                    .rounded(px(radius::XL))
                    .bg(theme.surface_control)
                    .shadow(theme.shadow_floating())
                    .hover(move |s| s.bg(theme.surface_hover))
                    .focus_visible(move |s| s.bg(theme.focus_surface))
                    .cursor_pointer()
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_size(px(typography::XS))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.text_primary)
                    .whitespace_nowrap()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.set_sidebar_expanded(false, cx);
                    }))
                    .child(icons::render_rotated(
                        Icon::PlayFill,
                        10.0,
                        theme.text_secondary,
                        if lang.is_rtl() {
                            0.0
                        } else {
                            std::f32::consts::PI
                        },
                    ))
                    .child(lang.text(Message::CollapseSidebar)),
            )
    }

    /// Compact narrow icon rail shown when the device sidebar is collapsed.
    /// Places the expand button at the bottom-center (exact same x/y coordinate as the expanded
    /// sidebar's collapse button) for zero-jump toggle muscle memory.
    pub(crate) fn render_collapsed_device_rail(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        div()
            .id("collapsed-device-rail")
            .relative()
            .w(px(56.0))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .pt_3()
            .pb_0()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .id("collapsed-device-rail-list")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .pt(px(4.0))
                    .pb(px(52.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2p5()
                    .children(self.devices.iter().map(|device| {
                        let source_id = device.audio_source_id.clone();
                        let in_mixer = self.ui.track(&source_id).is_some();
                        let is_online = device.is_online;
                        let icon = icons::for_device_icon(self.ui.resolved_device_icon(
                            &device.id,
                            device.device_kind,
                            &device.name,
                        ));
                        let dev_id = device.id.clone();
                        let dev_addr = device.address.clone();
                        let source_id_click = source_id.clone();

                        let (bg, fg, status_text, tone) = if !is_online {
                            (
                                theme.surface_muted,
                                theme.text_dim,
                                lang.text(Message::Offline),
                                TooltipTone::Neutral,
                            )
                        } else if in_mixer {
                            (
                                theme.emerald_tint_bg,
                                theme.emerald_500,
                                lang.text(Message::AddedToMix),
                                TooltipTone::Success,
                            )
                        } else {
                            (
                                theme.surface_raised,
                                theme.text_primary,
                                lang.text(Message::OnlineAddToMix),
                                TooltipTone::Info,
                            )
                        };

                        div()
                            .id(format!("rail-dev-{}", device.id))
                            .role(Role::Button)
                            .aria_label(format!("{}（{}）", device.name, status_text))
                            .size(px(38.0))
                            .flex_shrink_0()
                            .rounded(px(radius::LG))
                            .bg(bg)
                            .when(is_online && !in_mixer, |el| el.shadow(theme.shadow_card()))
                            .when(is_online && in_mixer, |el| {
                                el.shadow(theme.glow(theme.emerald_500, 6.0, 0.24))
                            })
                            .when(is_online, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| {
                                        s.bg(if in_mixer {
                                            theme.emerald_tint_bg
                                        } else {
                                            theme.surface_hover
                                        })
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_device_id = Some(dev_id.clone());
                                        this.ui.active_mixer_tab =
                                            crate::view_model::MixerTab::Devices;
                                        if this.ui.track(&source_id_click).is_some() {
                                            this.ui.inspector_target =
                                                crate::view_model::InspectorTarget::Track(
                                                    source_id_click.clone(),
                                                );
                                        } else {
                                            this.audio.enable_device_input_track(
                                                &dev_id,
                                                dev_addr.parse().ok(),
                                                &mut this.ui,
                                            );
                                        }
                                        cx.notify();
                                    }))
                            })
                            .when(!is_online, |el| el.cursor_default())
                            .anchored_tooltip(
                                Tooltip::state(device.name.clone(), status_text, tone),
                                theme,
                            )
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icons::render(icon, 18.0, fg))
                    })),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(10.0))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("expand-sidebar-rail-btn")
                            .occlude()
                            .role(Role::Button)
                            .aria_label(lang.text(Message::ExpandSidebar))
                            .focusable()
                            .tab_stop(true)
                            .w(px(38.0))
                            .h(px(32.0))
                            .rounded(px(radius::XL))
                            .bg(theme.surface_control)
                            .shadow(theme.shadow_floating())
                            .hover(move |s| s.bg(theme.surface_hover))
                            .focus_visible(move |s| s.bg(theme.focus_surface))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.set_sidebar_expanded(true, cx);
                            }))
                            .child(icons::render_rotated(
                                Icon::PlayFill,
                                10.0,
                                theme.text_secondary,
                                if lang.is_rtl() {
                                    std::f32::consts::PI
                                } else {
                                    0.0
                                },
                            )),
                    ),
            )
    }

    /// Flat second-tab list for managing per-application audio capture sources:
    /// selected apps are highlighted and sorted to the top; apps currently producing audio
    /// display a subtle fixed-cycle background waveform micro-animation.
    fn render_app_sources_tab(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = self.ui.language;
        struct FlatAppRow {
            pid: u32,
            app_name: String,
            category: AudioAppCategory,
            selected: bool,
        }

        let mut rows: Vec<FlatAppRow> = self
            .ui
            .capturable_apps
            .iter()
            .map(|app| FlatAppRow {
                pid: app.pid,
                app_name: app.app_name.clone(),
                category: app.category,
                selected: self.ui.is_app_capture_selected(app.pid),
            })
            .collect();

        for target in &self.ui.selected_capture_apps {
            let AudioCaptureTarget::Application { pid, app_name } = target else {
                continue;
            };
            if !rows.iter().any(|r| r.pid == *pid) {
                rows.push(FlatAppRow {
                    pid: *pid,
                    app_name: app_name.clone(),
                    category: AudioAppCategory::Music,
                    selected: true,
                });
            }
        }

        // Stable sort: selected apps float to the top while preserving original order.
        rows.sort_by_key(|r| !r.selected);

        let total_count = rows.len();
        let selected_count = self.ui.selected_capture_apps.len();
        let wave_phase = self.ui.wave_phase;

        div()
            .id("app-sources-scroll")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .px_4()
                    .pt(px(10.0))
                    .pb_4()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w_full()
                            .px(px(2.0))
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(if selected_count > 0 {
                                        format!(
                                            "{}{selected_count} / {total_count}{}",
                                            lang.text(Message::SelectedAppsPrefix),
                                            lang.text(Message::SelectedAppsSuffix)
                                        )
                                    } else {
                                        format!(
                                            "{}{total_count}{}",
                                            lang.text(Message::DetectedAppsPrefix),
                                            lang.text(Message::DetectedAppsSuffix)
                                        )
                                    }),
                            )
                            .child(
                                Button::icon_only(
                                    "refresh-capturable-apps",
                                    Icon::Refresh,
                                    lang.text(Message::RefreshMediaApps),
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_capturable_apps_async(cx);
                                }))
                                .render(theme),
                            ),
                    )
                    .when_some(self.ui.audio_error.clone(), |col, err| {
                        col.child(
                            div()
                                .w_full()
                                .px_3()
                                .py_2()
                                .rounded(px(radius::LG))
                                .bg(theme.rose_tint_bg)
                                .text_size(px(typography::MICRO))
                                .text_color(theme.rose_400)
                                .child(lang.notice(&err)),
                        )
                    })
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .w_full()
                                .p_4()
                                .rounded(px(radius::XL))
                                .bg(theme.surface_raised)
                                .shadow(theme.shadow_card())
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_2()
                                .child(icons::render(Icon::MusicNotes, 18.0, theme.text_dim))
                                .child(
                                    div()
                                        .text_size(px(typography::XXS))
                                        .text_color(theme.text_muted)
                                        .text_center()
                                        .child(lang.text(Message::NoMediaApps)),
                                ),
                        )
                    })
                    .children(rows.into_iter().map(|app| {
                        let pid = app.pid;
                        let selected = app.selected;
                        let app_name = app.app_name;
                        let click_app_name = app_name.clone();
                        let has_audio = selected && self.ui.is_app_pid_playing(pid);
                        let icon = icons::for_audio_app_category(app.category);
                        let (icon_fg, icon_bg) = category_colors(app.category, theme);
                        let native_icon = self.audio.native_icon_for_pid(pid);
                        let row_hover_bg = if selected {
                            theme.surface_selected
                        } else {
                            theme.surface_card_hover
                        };

                        div()
                            .id(format!("capture-app-{pid}"))
                            .relative()
                            .role(Role::Button)
                            .aria_label(if selected {
                                format!("{}{app_name}", lang.text(Message::CancelCapturePrefix))
                            } else {
                                format!("{}{app_name}", lang.text(Message::AddCapturePrefix))
                            })
                            .focusable()
                            .tab_stop(true)
                            .w_full()
                            .px(px(10.0))
                            .py(px(9.0))
                            .rounded(px(radius::XL))
                            .bg(if selected {
                                theme.surface_selected
                            } else {
                                theme.surface_raised
                            })
                            .shadow(if selected {
                                theme.shadow_card_selected()
                            } else {
                                theme.shadow_card()
                            })
                            .hover(move |style| style.bg(row_hover_bg))
                            .focus_visible(move |style| style.bg(theme.focus_surface))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.audio.toggle_capture_app(
                                    pid,
                                    click_app_name.clone(),
                                    &mut this.ui,
                                );
                                cx.notify();
                            }))
                            .when(has_audio, |row| {
                                row.child(render_app_waveform_backdrop(wave_phase, pid, theme))
                            })
                            .child(
                                div()
                                    .relative()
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
                                                    .size(px(28.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(radius::concentric(
                                                        radius::XL,
                                                        6.0,
                                                    )))
                                                    .bg(if native_icon.is_some() {
                                                        theme.surface_control
                                                    } else {
                                                        icon_bg
                                                    })
                                                    .flex()
                                                    .reading_order(lang)
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(
                                                        native_icon.clone(),
                                                        |tile, icon_img| {
                                                            tile.child(
                                                                img(icon_img)
                                                                    .size(px(17.0))
                                                                    .rounded(px(3.0)),
                                                            )
                                                        },
                                                    )
                                                    .when(native_icon.is_none(), |tile| {
                                                        tile.child(icons::render(
                                                            icon, 14.0, icon_fg,
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(if selected {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(theme.text_white)
                                                    .truncate()
                                                    .child(app_name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(radius::MD))
                                            .bg(if selected {
                                                theme.emerald_tint_bg
                                            } else {
                                                theme.segmented_track
                                            })
                                            .flex()
                                            .reading_order(lang)
                                            .items_center()
                                            .gap(px(4.0))
                                            .when(has_audio, |badge| {
                                                badge.child(
                                                    div()
                                                        .size(px(5.0))
                                                        .rounded(px(radius::FULL))
                                                        .bg(theme.emerald_400)
                                                        .shadow(theme.glow(
                                                            theme.emerald_400,
                                                            6.0,
                                                            0.55,
                                                        )),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(if selected {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::NORMAL
                                                    })
                                                    .text_color(if selected {
                                                        theme.emerald_400
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(if has_audio {
                                                        lang.text(Message::Playing)
                                                    } else if selected {
                                                        lang.text(Message::Captured)
                                                    } else {
                                                        lang.display_label(app.category.label())
                                                    }),
                                            ),
                                    ),
                            )
                    })),
            )
    }

    fn render_device_card(
        &self,
        device: &DeviceCardView,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let lang = self.ui.language;
        let is_video_active = device.has_camera
            && self.active_video_device_id.as_deref() == Some(device.id.as_str())
            && self.ui.show_video_stage;
        let is_receiving_audio = self.ui.is_receiving_audio_from(&device.id);
        let is_receiving_video = self.ui.video_telemetry.active
            && self.ui.video_telemetry.peer_device_id.as_deref() == Some(device.id.as_str());
        let is_output_active = self.ui.is_streaming_to(&device.id);
        let in_mixer = self.ui.has_track(&device.audio_source_id);
        let active_streams = usize::from(is_video_active || is_receiving_video)
            + usize::from(in_mixer || is_receiving_audio)
            + usize::from(is_output_active);
        let id = device.id.clone();
        let input_device_id = device.id.clone();
        let input_device_addr = device.address.clone();
        let output_device_id = device.id.clone();
        let output_device_addr = device.address.clone();

        let status_summary = if !device.is_online {
            lang.text(Message::OfflineReconnecting).into()
        } else if active_streams > 0 {
            format!(
                "{}{active_streams}{}",
                lang.text(Message::OnlineActivePrefix),
                lang.text(Message::OnlineActiveSuffix)
            )
        } else {
            lang.text(Message::OnlineStandby).into()
        };
        let status_color = if !device.is_online {
            theme.rose_400
        } else if active_streams > 0 {
            theme.emerald_400
        } else {
            theme.text_secondary
        };
        let dot_color = if !device.is_online {
            theme.rose_400
        } else if active_streams > 0 {
            theme.emerald_400
        } else {
            theme.cyan_400
        };

        let icon_bg = if !device.is_online {
            theme.segmented_track
        } else if active_streams > 0 {
            theme.blue_tint_bg
        } else {
            theme.surface_control
        };
        let icon_color = if !device.is_online {
            theme.text_dim
        } else if active_streams > 0 {
            theme.blue_300
        } else {
            theme.text_primary
        };

        let is_output_selected = self.ui.is_streaming_to(&device.id);
        let is_output_enabled = self.ui.is_remote_output_enabled(&device.id);
        let is_output_live = is_output_enabled && self.ui.master_bus.remote_enabled;

        let device_health = self
            .ui
            .peer_metadata
            .get(&device.id)
            .and_then(|meta| meta.health);
        let battery_badge = device_health.and_then(|h| {
            h.battery_percent.map(|pct| {
                let text = if h.is_charging {
                    format!("{}{pct}%", lang.text(Message::Charging))
                } else {
                    format!("{}{pct}%", lang.text(Message::Battery))
                };
                let color = if pct <= 15 {
                    theme.rose_400
                } else if pct <= 25 {
                    theme.amber_400
                } else {
                    theme.emerald_400
                };
                (text, color)
            })
        });
        let thermal_warning = device_health
            .filter(|h| h.thermal_state.is_elevated())
            .map(|h| lang.display_label(h.thermal_state.label()));

        let (latency_text, latency_color) = format_device_latency(device.latency_ms, theme);
        let ctx_device_id = device.id.clone();
        let ctx_device_name = device.name.clone();
        let select_device_id = device.id.clone();
        let select_device_addr = device.address.clone();
        let is_selected_remote = self.selected_device_id.as_deref() == Some(device.id.as_str())
            && self.ui.inspector_panel_tab == InspectorPanelTab::RemoteDevice;

        let card_bg = if is_selected_remote || active_streams > 0 {
            theme.surface_selected
        } else if !device.is_online {
            theme.surface_muted
        } else {
            theme.surface_raised
        };
        let card_inner_radius = radius::concentric(radius::XL, 6.0);
        let show_action_row = device.is_online || in_mixer || is_output_active;

        let card_hover_bg = if is_selected_remote || active_streams > 0 {
            theme.surface_selected
        } else if !device.is_online {
            theme.surface_control
        } else {
            theme.surface_card_hover
        };

        div()
            .id(format!("device-card-{}", device.id))
            .p_3()
            .rounded(px(radius::XL))
            .bg(card_bg)
            .when(device.is_online, |card| {
                card.shadow(if is_selected_remote || active_streams > 0 {
                    theme.shadow_card_selected()
                } else {
                    theme.shadow_card()
                })
            })
            .hover(move |style| style.bg(card_hover_bg))
            .cursor_pointer()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_device_id = Some(select_device_id.clone());
                this.ui.inspector_panel_tab = InspectorPanelTab::RemoteDevice;
                this.inspector_override = Some(true);
                if let Ok(addr) = select_device_addr.parse() {
                    this.audio.query_remote_peer_state(addr);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let pos_x = f32::from(event.position.x).max(8.0);
                    let pos_y = (f32::from(event.position.y) - layout::TOOLBAR_HEIGHT).max(8.0);
                    this.ui.show_add_device_popover = false;
                    this.ui.device_context_menu = Some(DeviceContextMenuState {
                        device_id: ctx_device_id.clone(),
                        device_name: ctx_device_name.clone(),
                        pos_x,
                        pos_y,
                    });
                    cx.notify();
                }),
            )
            .child(
                div().flex().items_start().justify_between().gap_2().child(
                    div()
                        .flex()
                        .reading_order(lang)
                        .items_center()
                        .gap(px(10.0))
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .size(px(38.0))
                                .flex_shrink_0()
                                .rounded(px(radius::LG))
                                .bg(icon_bg)
                                .flex()
                                .reading_order(lang)
                                .items_center()
                                .justify_center()
                                .child(icons::render(
                                    icons::for_device_icon(self.ui.resolved_device_icon(
                                        &device.id,
                                        device.device_kind,
                                        &device.name,
                                    )),
                                    19.0,
                                    icon_color,
                                )),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .h(px(38.0))
                                .flex()
                                .flex_col()
                                .justify_between()
                                .py(px(1.0))
                                .child(
                                    div()
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_size(px(typography::SM))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(if device.is_online {
                                                    theme.text_white
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .truncate()
                                                .child(device.name.clone()),
                                        )
                                        .when(in_mixer || is_receiving_audio, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.emerald_tint_bg)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.emerald_400)
                                                    .child(lang.text(Message::InputTrack)),
                                            )
                                        })
                                        .when(is_output_active, |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.cyan_tint_bg)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.cyan_400)
                                                    .child(lang.text(Message::OutputTrack)),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .reading_order(lang)
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(typography::XXS))
                                        .text_color(status_color)
                                        .child(
                                            div()
                                                .size(px(6.0))
                                                .rounded(px(radius::FULL))
                                                .bg(dot_color)
                                                .when(device.is_online, |dot| {
                                                    dot.shadow(theme.glow(dot_color, 7.0, 0.55))
                                                }),
                                        )
                                        .child(status_summary)
                                        .when_some(battery_badge, |row, (text, color)| {
                                            row.child(
                                                div()
                                                    .ml_1()
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(color)
                                                    .child(text),
                                            )
                                        })
                                        .when_some(thermal_warning, |row, label| {
                                            row.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(theme.rose_tint_bg)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.rose_400)
                                                    .child(label),
                                            )
                                        }),
                                ),
                        ),
                ),
            )
            .when(show_action_row, |card| {
                card.child(
                    div()
                        .flex()
                        .reading_order(lang)
                        .items_center()
                        .gap_1p5()
                        .child(
                            Button::new(
                                format!("pool-input-track-{}", device.id),
                                lang.text(Message::InputTrack),
                            )
                            .icon(if in_mixer {
                                Icon::MicrophoneFill
                            } else {
                                Icon::Microphone
                            })
                            .variant(if in_mixer {
                                ButtonVariant::SuccessTinted
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .full_width(true)
                            .disabled(!device.is_online && !in_mixer)
                            .tooltip(Tooltip::state(
                                lang.text(Message::InputTrack),
                                if in_mixer {
                                    lang.text(Message::Added)
                                } else {
                                    lang.text(Message::NotAdded)
                                },
                                if in_mixer {
                                    TooltipTone::Success
                                } else {
                                    TooltipTone::Neutral
                                },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let addr = input_device_addr.parse().ok();
                                if this.ui.has_track(&format!("{input_device_id}-mic")) {
                                    this.audio.disable_device_input_track(
                                        &input_device_id,
                                        addr,
                                        &mut this.ui,
                                    );
                                } else {
                                    this.audio.enable_device_input_track(
                                        &input_device_id,
                                        addr,
                                        &mut this.ui,
                                    );
                                }
                                cx.notify();
                            }))
                            .render(theme),
                        )
                        .child(
                            Button::new(
                                format!("pool-output-track-{}", device.id),
                                lang.text(Message::OutputTrack),
                            )
                            .icon(if is_output_selected {
                                Icon::SpeakerHighFill
                            } else {
                                Icon::SpeakerHigh
                            })
                            .variant(if is_output_live {
                                ButtonVariant::Tinted
                            } else if is_output_selected {
                                ButtonVariant::Selected
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .full_width(true)
                            .disabled(!device.is_online && !is_output_selected)
                            .tooltip(Tooltip::state(
                                lang.text(Message::OutputTrack),
                                if is_output_live {
                                    lang.text(Message::StreamingLive)
                                } else if is_output_selected {
                                    lang.text(Message::ReadyToStream)
                                } else {
                                    lang.text(Message::NotAdded)
                                },
                                if is_output_live {
                                    TooltipTone::Info
                                } else {
                                    TooltipTone::Neutral
                                },
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.audio.is_sending_to(&output_device_id)
                                    || this.ui.is_streaming_to(&output_device_id)
                                    || this.ui.is_remote_output_enabled(&output_device_id)
                                {
                                    this.audio.stop_sending_to(&output_device_id, &mut this.ui);
                                } else if let Ok(addr) = output_device_addr.parse() {
                                    this.audio.start_sending_to(
                                        &output_device_id,
                                        addr,
                                        &mut this.ui,
                                    );
                                }
                                cx.notify();
                            }))
                            .render(theme),
                        )
                        .when(device.has_camera, |row| {
                            let cam_dev_id = id.clone();
                            let video_on = is_video_active || is_receiving_video;
                            row.child(
                                Button::new(
                                    format!("pool-cam-{}", device.id),
                                    lang.text(Message::VideoTrack),
                                )
                                .icon(if video_on {
                                    Icon::MonitorPlayFill
                                } else {
                                    Icon::MonitorPlay
                                })
                                .variant(if video_on {
                                    ButtonVariant::Tinted
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .size(ButtonSize::Sm)
                                .full_width(true)
                                .disabled(!device.is_online)
                                .tooltip(Tooltip::state(
                                    lang.text(Message::VideoTrack),
                                    if video_on {
                                        lang.text(Message::VideoPreviewing)
                                    } else {
                                        lang.text(Message::SetAsVideo)
                                    },
                                    if video_on {
                                        TooltipTone::Info
                                    } else {
                                        TooltipTone::Neutral
                                    },
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let is_same_device = this.active_video_device_id.as_deref()
                                        == Some(cam_dev_id.as_str());
                                    if is_same_device && this.ui.video_presentation_mode.is_visible() {
                                        this.active_video_device_id = None;
                                        this.set_video_presentation_mode(
                                            relay_core::video::VideoPresentationMode::Hidden,
                                            cx,
                                        );
                                    } else {
                                        this.active_video_device_id = Some(cam_dev_id.clone());
                                        this.ui.inspector_target = InspectorTarget::VideoStage;
                                        if !this.ui.video_presentation_mode.is_visible() {
                                            this.set_video_presentation_mode(
                                                relay_core::video::VideoPresentationMode::StandaloneWindow,
                                                cx,
                                            );
                                        }
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                            )
                        }),
                )
            })
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(card_inner_radius))
                    .bg(theme.segmented_track)
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .font_family(typography::FONT_MONO)
                    .text_size(px(typography::MICRO))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_1p5()
                            .text_color(if device.is_online {
                                theme.text_secondary
                            } else {
                                theme.text_muted
                            })
                            .child(icons::render(
                                icons::for_transport_badge(&device.transport_badge),
                                11.0,
                                if device.is_online {
                                    theme.cyan_400
                                } else {
                                    theme.text_dim
                                },
                            ))
                            .child(div().truncate().child(format!(
                                "{} · {}",
                                lang.display_label(&device.transport_badge),
                                device.address
                            ))),
                    )
                    .child(
                        div()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(latency_color)
                            .child(latency_text),
                    ),
            )
    }

    /// Side-by-side content for the "添加与连接设备" Popover:
    /// Left = auto-discovered LAN device list + inline manual IP connection,
    /// Right = QR code pairing block.
    pub(crate) fn render_add_device_popover_body(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lang = self.ui.language;
        let manual_input_focused =
            self.ui.focused_input_id.as_deref() == Some("manual-address-input");
        let manual_connect_card = div()
            .w_full()
            .p(px(10.0))
            .rounded(px(radius::XL))
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                InputGroup::new(
                    Input::new("manual-address-input", self.ui.manual_address.clone())
                        .language(lang)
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
                .label(lang.text(Message::ManualDirectConnect))
                .prefix("ws://")
                .error(self.ui.manual_address_error.clone())
                .trailing(
                    Button::new("manual-connect-submit", lang.text(Message::Connect))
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
            );

        let lan_column = div()
            .flex_1()
            .min_w_0()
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
                            .text_color(theme.text_secondary)
                            .child(if self.ui.is_scanning {
                                lang.text(Message::ScanningLan)
                            } else {
                                lang.text(Message::AutoDiscoverLan)
                            }),
                    )
                    .child(
                        Button::icon_only(
                            "popover-scan-devices",
                            Icon::Refresh,
                            lang.text(Message::RescanLan),
                        )
                        .variant(if self.ui.is_scanning {
                            ButtonVariant::Tinted
                        } else {
                            ButtonVariant::Secondary
                        })
                        .size(ButtonSize::Xs)
                        .icon_rotation(self.ui.scan_angle_rad)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.trigger_lan_scan(cx);
                        }))
                        .render(theme),
                    ),
            )
            .when_some(self.ui.discovery_error.clone(), |col, err_text| {
                col.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(radius::LG))
                        .bg(theme.rose_tint_bg)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(typography::XXS))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.rose_400)
                                .child(err_text),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .when(
                        self.ui.discovered_devices.is_empty() && self.ui.discovery_error.is_none(),
                        |list| {
                            list.child(
                                div()
                                    .p_3()
                                    .rounded(px(radius::LG))
                                    .bg(theme.surface_base)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(typography::XS))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(theme.text_secondary)
                                            .child(if self.ui.all_discovered_already_added {
                                                lang.text(Message::AllFoundAdded)
                                            } else if self.ui.is_scanning {
                                                lang.text(Message::SearchingLan)
                                            } else {
                                                lang.text(Message::NoNewLanDevice)
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(typography::MICRO))
                                            .text_color(theme.text_dim)
                                            .child(lang.text(Message::LanDiscoveryHint)),
                                    ),
                            )
                        },
                    )
                    .children(self.ui.discovered_devices.iter().map(|candidate| {
                        let already_added = false;
                        let already_paired = self.ui.is_device_paired(&candidate.id);
                        let incompatible = !candidate.compatible;
                        let (lat_text, lat_color) =
                            format_device_latency(candidate.latency_ms, theme);
                        let candidate_clone = candidate.clone();
                        div()
                            .p(px(10.0))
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
                                    .reading_order(lang)
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .size(px(34.0))
                                            .flex_shrink_0()
                                            .rounded(px(radius::MD))
                                            .bg(theme.surface_raised)
                                            .flex()
                                            .reading_order(lang)
                                            .items_center()
                                            .justify_center()
                                            .child(icons::render(
                                                icons::for_device_icon(
                                                    crate::view_model::DeviceIconKind::infer(
                                                        candidate.device_kind,
                                                        &candidate.name,
                                                    ),
                                                ),
                                                17.0,
                                                if incompatible {
                                                    theme.amber_400
                                                } else {
                                                    theme.cyan_400
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .h(px(34.0))
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .py(px(1.0))
                                            .child(
                                                div()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_white)
                                                    .truncate()
                                                    .child(candidate.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .reading_order(lang)
                                                    .items_center()
                                                    .gap_2()
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .child(
                                                        div()
                                                            .text_color(theme.text_muted)
                                                            .truncate()
                                                            .child(candidate.address.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .whitespace_nowrap()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(lat_color)
                                                            .child(lat_text),
                                                    ),
                                            ),
                                    ),
                            )
                            .child(
                                Button::new(
                                    format!("add-discovered-{}", candidate.id),
                                    if incompatible {
                                        lang.text(Message::ProtocolIncompatible)
                                    } else if already_added {
                                        lang.text(Message::Added)
                                    } else if already_paired {
                                        lang.text(Message::Add)
                                    } else {
                                        lang.text(Message::FirstPair)
                                    },
                                )
                                .variant(if incompatible {
                                    ButtonVariant::Secondary
                                } else if already_added {
                                    ButtonVariant::SuccessTinted
                                } else {
                                    ButtonVariant::Primary
                                })
                                .size(ButtonSize::Xs)
                                .disabled(already_added || incompatible)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.pairing.is_paired(&candidate_clone.id) {
                                        this.add_discovered_device(&candidate_clone);
                                        cx.notify();
                                    } else if let Ok(device_id) =
                                        DeviceId::new(candidate_clone.id.clone())
                                    {
                                        this.begin_device_pairing(
                                            PairingTarget {
                                                device_id,
                                                device_name: candidate_clone.name.clone(),
                                                device_kind: candidate_clone.device_kind,
                                                address: candidate_clone.address.clone(),
                                                transport_badge: candidate_clone
                                                    .transport_badge
                                                    .clone(),
                                                has_camera: candidate_clone.has_camera,
                                            },
                                            cx,
                                        );
                                    }
                                }))
                                .render(theme),
                            )
                    })),
            )
            .when_some(self.ui.pairing_notice.clone(), |col, notice| {
                col.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(radius::MD))
                        .bg(theme.surface_base)
                        .text_size(px(typography::MICRO))
                        .text_color(theme.text_secondary)
                        .child(lang.notice(&notice)),
                )
            })
            .child(div().mt_auto().child(manual_connect_card));

        let qr_column = div()
            .w(px(196.0))
            .flex_shrink_0()
            .p_3()
            .rounded(px(radius::XL))
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .w_full()
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child(lang.text(Message::ScanQrToAdd)),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(theme.cyan_tint_bg)
                            .text_size(px(typography::MICRO))
                            .text_color(theme.cyan_400)
                            .child(lang.text(Message::NoSetup)),
                    ),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(radius::XL))
                    .bg(theme.text_white)
                    .flex()
                    .reading_order(lang)
                    .items_center()
                    .justify_center()
                    .child(if let Some(addr) = self.ui.local_address_text() {
                        let qr_payload = format!(
                            "airrelay://pair?v=1&id={}&name={}&addr={}",
                            self.pairing.local_device_id().as_str(),
                            self.pairing.local_device_name(),
                            addr
                        );
                        render_qr_code(&qr_payload, 132.0, theme.canvas, theme.text_white)
                    } else {
                        div()
                            .size(px(132.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .child(icons::render(Icon::QrCode, 40.0, theme.text_dim))
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .text_color(theme.text_dim)
                                    .child(lang.text(Message::WaitingLanIp)),
                            )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .px_2()
                    .py(px(5.0))
                    .rounded(px(radius::MD))
                    .bg(theme.chrome)
                    .font_family(typography::FONT_MONO)
                    .text_size(px(typography::MICRO))
                    .text_color(theme.cyan_400)
                    .text_center()
                    .child(
                        self.ui
                            .local_address_text()
                            .unwrap_or_else(|| lang.text(Message::WaitingLanConnection).into()),
                    ),
            );

        div()
            .w_full()
            .flex()
            .items_stretch()
            .gap_3()
            .child(lan_column)
            .child(qr_column)
    }

    /// Right-click context menu for a device card in the left source pool.
    pub(crate) fn render_device_context_menu(
        &self,
        menu: &DeviceContextMenuState,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        let device_id = menu.device_id.clone();
        let device_name = menu.device_name.clone();
        let props_device_id = menu.device_id.clone();
        let rename_device_id = menu.device_id.clone();
        let rename_device_name = menu.device_name.clone();

        div()
            .id("device-context-menu-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.ui.device_context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.ui.device_context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("device-context-menu")
                    .role(Role::Menu)
                    .aria_label(format!(
                        "{}{}",
                        menu.device_name,
                        lang.text(Message::DeviceActionsSuffix)
                    ))
                    .absolute()
                    .left(gpui::px(menu.pos_x))
                    .top(gpui::px(menu.pos_y))
                    .w(px(164.0))
                    .p(px(6.0))
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_mouse_down(MouseButton::Right, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .id("ctx-menu-device-properties")
                            .role(Role::MenuItem)
                            .aria_label(lang.text(Message::DeviceProperties))
                            .focusable()
                            .tab_stop(true)
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(radius::LG))
                            .bg(theme.popover_bg)
                            .hover(move |style| style.bg(theme.surface_hover))
                            .focus_visible(move |style| style.bg(theme.focus_surface))
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .whitespace_nowrap()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.device_context_menu = None;
                                this.ui.active_device_properties_id = Some(props_device_id.clone());
                                if let Some(dev) =
                                    this.devices.iter().find(|d| d.id == props_device_id)
                                    && let Ok(addr) = dev.address.parse()
                                {
                                    this.audio.query_remote_peer_state(addr);
                                }
                                cx.notify();
                            }))
                            .child(icons::render(Icon::SlidersHorizontal, 14.0, theme.blue_400))
                            .child(lang.text(Message::DeviceProperties)),
                    )
                    .child(
                        div()
                            .id("ctx-menu-rename-device")
                            .role(Role::MenuItem)
                            .aria_label(lang.text(Message::RenameDevice))
                            .focusable()
                            .tab_stop(true)
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(radius::LG))
                            .bg(theme.popover_bg)
                            .hover(move |style| style.bg(theme.surface_hover))
                            .focus_visible(move |style| style.bg(theme.focus_surface))
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.device_context_menu = None;
                                this.ui.focused_input_id = Some("rename-device-input".into());
                                let dev_kind = this
                                    .devices
                                    .iter()
                                    .find(|d| d.id == rename_device_id)
                                    .map(|d| d.device_kind)
                                    .unwrap_or(relay_protocol::discovery::DeviceKind::Unknown);
                                let icon_kind = this.ui.resolved_device_icon(
                                    &rename_device_id,
                                    dev_kind,
                                    &rename_device_name,
                                );
                                this.ui.pending_rename_device = Some(PendingRenameDevice {
                                    device_id: rename_device_id.clone(),
                                    original_name: rename_device_name.clone(),
                                    draft_name: rename_device_name.clone(),
                                    icon_kind,
                                });
                                cx.notify();
                            }))
                            .child(icons::render(Icon::DeviceMobile, 14.0, theme.cyan_400))
                            .child(lang.text(Message::RenameDevice)),
                    )
                    .child(
                        div()
                            .id("ctx-menu-remove-device")
                            .role(Role::MenuItem)
                            .aria_label(lang.text(Message::RemoveDevice))
                            .focusable()
                            .tab_stop(true)
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(radius::LG))
                            .bg(theme.popover_bg)
                            .hover(move |style| style.bg(theme.rose_tint_bg))
                            .focus_visible(move |style| style.bg(theme.focus_surface))
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.rose_400)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.device_context_menu = None;
                                this.ui.pending_remove_device = Some(PendingRemoveDevice {
                                    device_id: device_id.clone(),
                                    device_name: device_name.clone(),
                                });
                                cx.notify();
                            }))
                            .child(icons::render(Icon::Close, 14.0, theme.rose_400))
                            .child(lang.text(Message::RemoveDevice)),
                    ),
            )
    }

    /// Secondary confirmation modal before removing and unpairing a device.
    pub(crate) fn render_remove_device_modal(
        &self,
        pending: &PendingRemoveDevice,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        let device_id = pending.device_id.clone();

        div()
            .id("remove-device-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .reading_order(lang)
            .items_center()
            .justify_center()
            .p_4()
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.pending_remove_device = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("remove-device-modal-dialog")
                    .role(Role::Dialog)
                    .aria_label(format!(
                        "{}{}",
                        lang.text(Message::ConfirmRemovePrefix),
                        pending.device_name
                    ))
                    .w(px(336.0))
                    .max_w_full()
                    .p_5()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .size(px(44.0))
                            .rounded(px(radius::FULL))
                            .bg(theme.rose_tint_bg)
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .justify_center()
                            .child(icons::render(Icon::DeviceMobile, 20.0, theme.rose_400)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .max_w_full()
                                    .text_size(px(typography::BASE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .text_center()
                                    .truncate()
                                    .child(format!(
                                        "{}{}{}",
                                        lang.text(Message::RemoveQuestionPrefix),
                                        pending.device_name,
                                        lang.text(Message::RemoveQuestionSuffix)
                                    )),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child(lang.text(Message::RemoveWarning)),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("remove-device-cancel", lang.text(Message::Cancel))
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Md)
                                    .full_width(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.pending_remove_device = None;
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("remove-device-confirm", lang.text(Message::Remove))
                                    .variant(ButtonVariant::Danger)
                                    .size(ButtonSize::Md)
                                    .full_width(true)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.ui.pending_remove_device = None;
                                        this.remove_device(&device_id, cx);
                                    }))
                                    .render(theme),
                            ),
                    ),
            )
    }

    /// Rename modal for assigning a custom display alias to a paired device.
    pub(crate) fn render_rename_device_modal(
        &self,
        pending: &PendingRenameDevice,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        let input_focused = self.ui.focused_input_id.as_deref() == Some("rename-device-input");

        div()
            .id("rename-device-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .reading_order(lang)
            .items_center()
            .justify_center()
            .p_4()
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.pending_rename_device = None;
                this.ui.focused_input_id = None;
                cx.notify();
            }))
            .child(
                div()
                    .id("rename-device-modal-dialog")
                    .role(Role::Dialog)
                    .aria_label(format!(
                        "{} {}",
                        lang.text(Message::RenameDevice),
                        pending.original_name
                    ))
                    .w(px(336.0))
                    .max_w_full()
                    .p_5()
                    .rounded(px(radius::XL))
                    .bg(theme.popover_bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .on_click(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(typography::BASE))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_white)
                                    .text_center()
                                    .child(lang.text(Message::RenameDevice)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child(lang.text(Message::RenameHint)),
                            ),
                    )
                    .child(
                        div().w_full().child(
                            Input::new("rename-device-input", pending.draft_name.clone())
                                .language(lang)
                                .placeholder(lang.text(Message::RenamePlaceholder))
                                .focused(input_focused)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.ui.focused_input_id = Some("rename-device-input".into());
                                    cx.notify();
                                }))
                                .on_key_down(cx.listener(
                                    |this, event: &gpui::KeyDownEvent, _, cx| {
                                        if event.keystroke.key == "enter" {
                                            this.commit_rename_device(cx);
                                            return;
                                        }
                                        if let Some(rename) = this.ui.pending_rename_device.as_mut()
                                            && apply_key_to_text(&mut rename.draft_name, event)
                                        {
                                            cx.notify();
                                        }
                                    },
                                ))
                                .on_clear(cx.listener(|this, _, _, cx| {
                                    if let Some(rename) = this.ui.pending_rename_device.as_mut() {
                                        rename.draft_name.clear();
                                    }
                                    cx.notify();
                                }))
                                .render(theme),
                        ),
                    )
                    // Device icon type selector (PC / Mac / 手机 / Pad)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child(lang.text(Message::DeviceIcon)),
                            )
                            .child(
                                div().w_full().grid().grid_cols(4).gap_1p5().children(
                                    crate::view_model::DeviceIconKind::ALL.into_iter().map(
                                        |kind| {
                                            let selected = pending.icon_kind == kind;
                                            div()
                                                .id(format!("rename-device-icon-{}", kind.as_str()))
                                                .role(Role::Button)
                                                .aria_label(lang.display_label(kind.label()))
                                                .py_2()
                                                .rounded(px(radius::LG))
                                                .bg(if selected {
                                                    theme.blue_600
                                                } else {
                                                    theme.surface_control
                                                })
                                                .when(!selected, |el| {
                                                    el.hover(move |s| s.bg(theme.surface_hover))
                                                })
                                                .cursor_pointer()
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .justify_center()
                                                .gap_1()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(rename) =
                                                        this.ui.pending_rename_device.as_mut()
                                                    {
                                                        rename.icon_kind = kind;
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(icons::render(
                                                    icons::for_device_icon(kind),
                                                    18.0,
                                                    if selected {
                                                        theme.text_on_accent
                                                    } else {
                                                        theme.text_primary
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .text_size(px(typography::MICRO))
                                                        .font_weight(if selected {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::MEDIUM
                                                        })
                                                        .text_color(if selected {
                                                            theme.text_on_accent
                                                        } else {
                                                            theme.text_secondary
                                                        })
                                                        .child(lang.display_label(kind.label())),
                                                )
                                        },
                                    ),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .reading_order(lang)
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("rename-device-cancel", lang.text(Message::Cancel))
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Md)
                                    .full_width(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.pending_rename_device = None;
                                        this.ui.focused_input_id = None;
                                        cx.notify();
                                    }))
                                    .render(theme),
                            )
                            .child(
                                Button::new("rename-device-save", lang.text(Message::Save))
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Md)
                                    .full_width(true)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.commit_rename_device(cx);
                                    }))
                                    .render(theme),
                            ),
                    ),
            )
    }

    /// Concise HUD modal displaying bidirectional link & live network telemetry for a single paired device.
    pub(crate) fn render_device_properties_modal(
        &self,
        device_id: &str,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lang = self.ui.language;
        let Some(device) = self.devices.iter().find(|d| d.id == device_id) else {
            return div().id("device-properties-empty").into_any_element();
        };

        let in_mixer = self.ui.has_track(&device.audio_source_id);
        let is_receiving_audio = self
            .ui
            .incoming_audio_peers
            .iter()
            .any(|id| id == &device.id);
        let is_output_selected = self
            .ui
            .audio_streaming_target_ids
            .iter()
            .any(|id| id == &device.id);
        let is_output_live = is_output_selected
            && self.ui.is_remote_output_enabled(&device.id)
            && self.ui.master_bus.remote_enabled
            && !self.ui.master_bus.muted;
        let is_audio_active = is_receiving_audio || is_output_live;
        let is_receiving_video = self.ui.video_telemetry.active
            && self.ui.video_telemetry.peer_device_id.as_deref() == Some(device.id.as_str());

        let snapshot = self.ui.remote_peer_states.get(&device.id);
        let metadata = self.ui.peer_metadata.get(&device.id);
        let refresh_addr = device.address.clone();

        let icon_kind = self
            .ui
            .resolved_device_icon(&device.id, device.device_kind, &device.name);
        let icon = icons::for_device_icon(icon_kind);
        let accent = if device.is_online {
            theme.emerald_400
        } else {
            theme.text_muted
        };

        // Format codec/bitrate spec consistently for both inbound and outbound cards.
        let format_audio_spec = |kbps: u16| -> (&'static str, Rgba) {
            match kbps {
                2304 => ("Hi-Res 24b", theme.amber_400),
                0 => ("PCM 16b · 48k", theme.emerald_400),
                64 => ("Opus 64k · 48k", theme.cyan_400),
                128 => ("Opus 128k · 48k", theme.cyan_400),
                192 => ("Opus 192k · 48k", theme.cyan_400),
                320 => ("Opus 320k · 48k", theme.cyan_400),
                _ => ("Opus · 48k", theme.cyan_400),
            }
        };

        // Inbound status & peer audio spec (inside Inbound card to avoid ambiguity)
        let (in_status, in_color, in_bg) = if is_receiving_audio {
            ("接收中", theme.emerald_400, theme.emerald_tint_bg)
        } else if in_mixer {
            ("已加入", theme.cyan_400, theme.cyan_tint_bg)
        } else {
            ("未启用", theme.text_muted, theme.surface_base)
        };
        let (in_spec_label, in_spec_color) = match snapshot.map(|s| s.stream_bitrate_kbps) {
            Some(kbps) => format_audio_spec(kbps),
            None => ("等待同步", theme.text_muted),
        };

        // Outbound status & local outbound audio spec (inside Outbound card)
        let (out_status, out_color, out_bg) = if is_output_live {
            ("推流中", theme.blue_400, theme.blue_tint_bg)
        } else if is_output_selected {
            ("待推流", theme.cyan_400, theme.cyan_tint_bg)
        } else {
            ("未启用", theme.text_muted, theme.surface_base)
        };
        let (out_spec_label, out_spec_color) =
            format_audio_spec(self.ui.master_bus.stream_bitrate_kbps);

        // Use isolated per-device stream telemetry so concurrent devices never clobber each other.
        let peer_telemetry = self.ui.peer_stream_telemetry.get(&device.id);
        let probe_rtt_ms = device
            .latency_ms
            .or_else(|| self.ui.peer_probe_rtt_ms.get(&device.id).copied());
        let live_ms = if is_audio_active {
            peer_telemetry.and_then(|t| t.latency_ms).or(probe_rtt_ms)
        } else {
            probe_rtt_ms
        };
        let (latency_val, latency_color) = match live_ms {
            Some(ms) if ms <= 20 => (format!("{ms} ms"), theme.emerald_400),
            Some(ms) if ms <= 60 => (format!("{ms} ms"), theme.amber_400),
            Some(ms) => (format!("{ms} ms"), theme.rose_400),
            None => ("—".to_string(), theme.text_muted),
        };
        let (avg_max_badge, max_scale_ms) = if is_audio_active
            && let Some((avg, max)) = peer_telemetry.and_then(|t| t.latency_stats())
        {
            (Some(format!("均 {avg} · 峰 {max} ms")), max.max(20))
        } else {
            (None, 20)
        };
        let samples: Vec<u32> = if is_audio_active {
            peer_telemetry
                .map(|t| t.latency_history_ms.iter().copied().collect())
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // Per-device live micro-metrics
        let bitrate_text = if is_audio_active {
            peer_telemetry
                .map(|t| t.bitrate_text())
                .unwrap_or_else(|| "—".to_string())
        } else {
            "—".to_string()
        };
        let jitter_text = if is_audio_active {
            peer_telemetry
                .and_then(|t| t.buffer_depth_ms)
                .map(|ms| format!("{ms} ms"))
                .unwrap_or_else(|| "0 ms".to_string())
        } else {
            "—".to_string()
        };
        let loss_count = if is_audio_active {
            peer_telemetry.map(|t| t.packets_dropped).unwrap_or(0)
        } else {
            0
        };
        let (loss_text, loss_color) = if is_audio_active {
            let color = if loss_count > 0 {
                theme.rose_400
            } else {
                theme.emerald_400
            };
            (
                peer_telemetry
                    .map(|t| t.packet_loss_text())
                    .unwrap_or_else(|| "—".to_string()),
                color,
            )
        } else {
            ("—".to_string(), theme.text_muted)
        };
        let (video_val, video_color) = if is_receiving_video {
            let res = if self.ui.video_telemetry.height > 0 {
                format!("{}p", self.ui.video_telemetry.height)
            } else {
                "实时".to_string()
            };
            (
                format!("{res}·{:.0}fps", self.ui.video_telemetry.fps),
                theme.blue_400,
            )
        } else if device.has_camera {
            ("待机".to_string(), theme.text_secondary)
        } else {
            ("仅音频".to_string(), theme.text_muted)
        };

        let device_health = metadata.and_then(|m| m.health);
        let battery_pill = device_health.and_then(|h| {
            h.battery_percent.map(|pct| {
                let text = if h.is_charging {
                    format!("充电 {pct}%")
                } else {
                    format!("电量 {pct}%")
                };
                let color = if pct <= 20 && !h.is_charging {
                    theme.rose_400
                } else if h.is_charging {
                    theme.emerald_400
                } else {
                    theme.text_secondary
                };
                (text, color)
            })
        });
        let thermal_pill = device_health
            .filter(|h| h.thermal_state.is_elevated())
            .map(|h| self.ui.language.display_label(h.thermal_state.label()));

        let remote_ctrl_badge = snapshot.map(|s| {
            if s.allow_remote_control {
                ("可遥控", theme.emerald_400)
            } else {
                ("仅只读", theme.text_muted)
            }
        });

        let short_id = if device.id.len() > 14 {
            format!("{}…{}", &device.id[..8], &device.id[device.id.len() - 4..])
        } else {
            device.id.clone()
        };

        let hud_metric = |label: &'static str, value: String, value_color: Rgba| {
            div()
                .flex_1()
                .min_w_0()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(radius::LG))
                .bg(theme.surface_base)
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(typography::MICRO))
                        .text_color(theme.text_muted)
                        .whitespace_nowrap()
                        .child(label),
                )
                .child(
                    div()
                        .font_family(typography::FONT_MONO)
                        .text_size(px(typography::XS))
                        .font_weight(FontWeight::BOLD)
                        .text_color(value_color)
                        .whitespace_nowrap()
                        .truncate()
                        .child(value),
                )
        };

        div()
            .id("device-properties-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.ui.active_device_properties_id = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("device-properties-hud")
                    .role(Role::Dialog)
                    .aria_label(format!("{} 属性", device.name))
                    .w(px(468.0))
                    .p(px(18.0))
                    .rounded(px(radius::XXL))
                    .bg(theme.popover_bg)
                    .shadow(theme.shadow_floating())
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // 1. Header: device icon + name + status pills + sync + close
                    .child(
                        div()
                            .w_full()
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
                                    .gap_3()
                                    .child(
                                        div()
                                            .size(px(42.0))
                                            .flex_shrink_0()
                                            .rounded(px(radius::XL))
                                            .bg(if device.is_online {
                                                theme.emerald_tint_bg
                                            } else {
                                                theme.surface_base
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icons::render(icon, 20.0, accent)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(typography::BASE))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_white)
                                                    .whitespace_nowrap()
                                                    .truncate()
                                                    .child(device.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(radius::FULL))
                                                            .bg(if device.is_online {
                                                                theme.emerald_tint_bg
                                                            } else {
                                                                theme.surface_base
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .gap_1()
                                                            .text_size(px(typography::MICRO))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(accent)
                                                            .whitespace_nowrap()
                                                            .child(
                                                                div()
                                                                    .size(px(6.0))
                                                                    .rounded(px(radius::FULL))
                                                                    .bg(accent),
                                                            )
                                                            .child(if device.is_online {
                                                                "在线"
                                                            } else {
                                                                "离线"
                                                            }),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(7.0))
                                                            .py(px(2.0))
                                                            .rounded(px(radius::FULL))
                                                            .bg(theme.surface_base)
                                                            .text_size(px(typography::MICRO))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(theme.text_secondary)
                                                            .whitespace_nowrap()
                                                            .child(device.transport_badge.clone()),
                                                    )
                                                    .when_some(
                                                        battery_pill,
                                                        |row, (text, color)| {
                                                            row.child(
                                                                div()
                                                                    .px(px(7.0))
                                                                    .py(px(2.0))
                                                                    .rounded(px(radius::FULL))
                                                                    .bg(theme.surface_base)
                                                                    .font_family(
                                                                        typography::FONT_MONO,
                                                                    )
                                                                    .text_size(px(
                                                                        typography::MICRO,
                                                                    ))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(color)
                                                                    .whitespace_nowrap()
                                                                    .child(text),
                                                            )
                                                        },
                                                    )
                                                    .when_some(thermal_pill, |row, label| {
                                                        row.child(
                                                            div()
                                                                .px(px(7.0))
                                                                .py(px(2.0))
                                                                .rounded(px(radius::FULL))
                                                                .bg(theme.rose_tint_bg)
                                                                .text_size(px(typography::MICRO))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(theme.rose_400)
                                                                .whitespace_nowrap()
                                                                .child(label),
                                                        )
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Button::icon_only(
                                            "device-properties-sync",
                                            Icon::Refresh,
                                            "同步状态",
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .disabled(!device.is_online)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Ok(addr) = refresh_addr.parse() {
                                                this.audio.query_remote_peer_state(addr);
                                            }
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    )
                                    .child(
                                        Button::icon_only(
                                            "device-properties-close",
                                            Icon::Close,
                                            "关闭",
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.active_device_properties_id = None;
                                            cx.notify();
                                        }))
                                        .render(theme),
                                    ),
                            ),
                    )
                    // 2. Bidirectional Link Cards (audio specs scoped per direction)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_stretch()
                            .gap_2()
                            // Inbound Card (Device -> This PC)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(12.0))
                                    .py(px(10.0))
                                    .rounded(px(radius::XL))
                                    .bg(in_bg)
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(icons::render(
                                                        if in_mixer || is_receiving_audio {
                                                            Icon::MicrophoneFill
                                                        } else {
                                                            Icon::Microphone
                                                        },
                                                        15.0,
                                                        in_color,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(typography::XS))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.text_primary)
                                                            .whitespace_nowrap()
                                                            .child(lang.text(Message::InputLink)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(in_color)
                                                    .whitespace_nowrap()
                                                    .child(in_status),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .whitespace_nowrap()
                                                    .child(lang.text(Message::FromDevice)),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(radius::SM))
                                                    .bg(theme.surface_base)
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(in_spec_color)
                                                    .whitespace_nowrap()
                                                    .child(in_spec_label),
                                            ),
                                    ),
                            )
                            // Outbound Card (This PC -> Device)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(12.0))
                                    .py(px(10.0))
                                    .rounded(px(radius::XL))
                                    .bg(out_bg)
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(icons::render(
                                                        if is_output_selected {
                                                            Icon::SpeakerHighFill
                                                        } else {
                                                            Icon::SpeakerHigh
                                                        },
                                                        15.0,
                                                        out_color,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_size(px(typography::XS))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(theme.text_primary)
                                                            .whitespace_nowrap()
                                                            .child(lang.text(Message::OutputLink)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(out_color)
                                                    .whitespace_nowrap()
                                                    .child(out_status),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_size(px(typography::MICRO))
                                                    .text_color(theme.text_muted)
                                                    .whitespace_nowrap()
                                                    .child(lang.text(Message::ToDevice)),
                                            )
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(radius::SM))
                                                    .bg(theme.surface_base)
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::MICRO))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(out_spec_color)
                                                    .whitespace_nowrap()
                                                    .child(out_spec_label),
                                            ),
                                    ),
                            ),
                    )
                    // 3. Real-Time Latency Waveform & Network Telemetry HUD
                    .child(
                        div()
                            .w_full()
                            .p(px(12.0))
                            .rounded(px(radius::XL))
                            .bg(theme.surface_raised)
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(icons::render(
                                                Icon::WifiHigh,
                                                14.0,
                                                theme.cyan_400,
                                            ))
                                            .child(
                                                div()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(theme.text_primary)
                                                    .whitespace_nowrap()
                                                    .child(lang.text(Message::LatencyHistory)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .when_some(avg_max_badge, |row, text| {
                                                row.child(
                                                    div()
                                                        .font_family(typography::FONT_MONO)
                                                        .text_size(px(typography::MICRO))
                                                        .text_color(theme.text_muted)
                                                        .whitespace_nowrap()
                                                        .child(text),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .font_family(typography::FONT_MONO)
                                                    .text_size(px(typography::SM))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(latency_color)
                                                    .whitespace_nowrap()
                                                    .child(latency_val),
                                            ),
                                    ),
                            )
                            // Reused live latency sparkline bar chart
                            .child(
                                div()
                                    .w_full()
                                    .h(px(40.0))
                                    .px(px(6.0))
                                    .py(px(5.0))
                                    .rounded(px(radius::LG))
                                    .bg(theme.input_bg)
                                    .flex()
                                    .items_end()
                                    .gap(px(2.0))
                                    .when(samples.is_empty(), |box_el| {
                                        let idle_hint = if !device.is_online {
                                            "设备离线 · 暂无链路数据"
                                        } else if is_audio_active {
                                            "正在采集实时延迟样本…"
                                        } else {
                                            "音频空闲 · 推流后显示实时延迟波形"
                                        };
                                        box_el.items_center().justify_center().child(
                                            div()
                                                .text_size(px(typography::MICRO))
                                                .text_color(theme.text_dim)
                                                .whitespace_nowrap()
                                                .child(idle_hint),
                                        )
                                    })
                                    .when(!samples.is_empty(), |box_el| {
                                        box_el.children(samples.into_iter().map(|ms| {
                                            let ratio =
                                                (ms as f32 / max_scale_ms as f32).clamp(0.14, 1.0);
                                            let bar_h = (ratio * 30.0).max(4.0);
                                            let bar_color = if ms <= 20 {
                                                theme.emerald_400
                                            } else if ms <= 60 {
                                                theme.amber_400
                                            } else {
                                                theme.rose_400
                                            };
                                            div()
                                                .flex_1()
                                                .h(px(bar_h))
                                                .rounded(px(2.0))
                                                .bg(bar_color)
                                        }))
                                    }),
                            )
                            // 4-column micro-telemetry strip
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_stretch()
                                    .gap_1p5()
                                    .child(hud_metric(
                                        "实时码率",
                                        bitrate_text,
                                        if is_audio_active {
                                            theme.text_white
                                        } else {
                                            theme.text_muted
                                        },
                                    ))
                                    .child(hud_metric(
                                        "抖动缓冲",
                                        jitter_text,
                                        if is_audio_active {
                                            theme.cyan_400
                                        } else {
                                            theme.text_muted
                                        },
                                    ))
                                    .child(hud_metric(
                                        lang.text(Message::PacketLoss),
                                        loss_text,
                                        loss_color,
                                    ))
                                    .child(hud_metric(
                                        lang.text(Message::VideoTrack),
                                        video_val,
                                        video_color,
                                    )),
                            ),
                    )
                    // 4. Compact Endpoint, Remote Permission & Identity Strip
                    .child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(radius::LG))
                            .bg(theme.segmented_track)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .font_family(typography::FONT_MONO)
                            .text_size(px(typography::MICRO))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .text_color(theme.text_secondary)
                                    .whitespace_nowrap()
                                    .truncate()
                                    .child(icons::render(
                                        icons::for_transport_badge(&device.transport_badge),
                                        12.0,
                                        theme.cyan_400,
                                    ))
                                    .child(device.address.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when_some(remote_ctrl_badge, |row, (text, color)| {
                                        row.child(
                                            div()
                                                .px(px(6.0))
                                                .py(px(1.0))
                                                .rounded(px(radius::SM))
                                                .bg(theme.surface_base)
                                                .text_color(color)
                                                .whitespace_nowrap()
                                                .child(text),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_color(theme.text_muted)
                                            .whitespace_nowrap()
                                            .child(format!("ID {short_id}")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

/// Semantic foreground + surface tint pair for each whitelisted audio app category.
fn category_colors(category: AudioAppCategory, theme: Theme) -> (Rgba, Rgba) {
    match category {
        AudioAppCategory::Music => (theme.emerald_400, theme.emerald_tint_bg),
        AudioAppCategory::Browser => (theme.blue_400, theme.blue_tint_bg),
        AudioAppCategory::Video => (theme.cyan_400, theme.cyan_tint_bg),
        AudioAppCategory::Communication => (theme.blue_300, theme.blue_tint_bg),
        AudioAppCategory::Creative => (theme.amber_400, theme.surface_control),
    }
}

/// Renders a real scannable QR code matrix using horizontal run-length merged spans.
fn render_qr_code(payload: &str, size_px: f32, dark_color: Rgba, bg_color: Rgba) -> gpui::Div {
    let Ok(code) = qrcode::QrCode::new(payload.as_bytes()) else {
        return div().size(px(size_px)).bg(bg_color);
    };
    let width = code.width();
    if width == 0 {
        return div().size(px(size_px)).bg(bg_color);
    }
    let cell = size_px / width as f32;
    let colors = code.to_colors();

    let mut container = div().relative().size(px(size_px)).bg(bg_color);
    for y in 0..width {
        let mut x = 0;
        while x < width {
            if colors[y * width + x] == qrcode::Color::Dark {
                let start = x;
                while x < width && colors[y * width + x] == qrcode::Color::Dark {
                    x += 1;
                }
                let run_len = (x - start) as f32;
                container = container.child(
                    div()
                        .absolute()
                        .left(px(start as f32 * cell))
                        .top(px(y as f32 * cell))
                        .w(px(run_len * cell + 0.35))
                        .h(px(cell + 0.35))
                        .bg(dark_color),
                );
            } else {
                x += 1;
            }
        }
    }
    container
}

/// Formats end-to-end latency with semantic color thresholds:
/// `<= 20 ms` emerald (optimal), `21..=60 ms` amber (moderate), `> 60 ms` rose (high).
pub(crate) fn format_device_latency(latency_ms: Option<u32>, theme: Theme) -> (String, Rgba) {
    match latency_ms {
        Some(ms) if ms <= 20 => (format!("{ms} ms"), theme.emerald_400),
        Some(ms) if ms <= 60 => (format!("{ms} ms"), theme.amber_400),
        Some(ms) => (format!("{ms} ms"), theme.rose_400),
        None => ("—".into(), theme.text_dim),
    }
}

/// Evaluates whether a paired device is live based on mDNS, active media streams, or remote control.
const fn compute_device_online(
    in_mdns: bool,
    receiving_audio: bool,
    sending_audio: bool,
    receiving_video: bool,
    probe_alive: bool,
) -> bool {
    in_mdns || receiving_audio || sending_audio || receiving_video || probe_alive
}

/// Renders a subtle fixed-cycle background waveform micro-animation behind an app row
/// when that application is actively producing audio.
fn render_app_waveform_backdrop(wave_phase: f32, pid: u32, theme: Theme) -> gpui::Div {
    const BAR_COUNT: usize = 20;
    let seed = (pid % 17) as f32 * 0.41;
    let mut bar_color = theme.emerald_400;
    bar_color.a = if theme.is_light { 0.13 } else { 0.15 };

    div()
        .absolute()
        .inset_0()
        .rounded(px(radius::XL))
        .overflow_hidden()
        .px_3()
        .py(px(6.0))
        .flex()
        .items_center()
        .justify_between()
        .children((0..BAR_COUNT).map(|i| {
            let t = i as f32 / (BAR_COUNT - 1) as f32;
            // Smooth bell-curve envelope tapering near left/right card edges
            let envelope = (t * std::f32::consts::PI).sin().powf(0.85);
            let h1 = (wave_phase + i as f32 * 0.58 + seed).sin() * 0.5 + 0.5;
            let h2 = (wave_phase * 1.65 - i as f32 * 0.37 + seed * 1.3).cos() * 0.5 + 0.5;
            let amp = (0.18 + 0.82 * (h1 * 0.62 + h2 * 0.38)) * envelope;
            let bar_height_px = (5.0 + amp * 22.0).clamp(4.0, 27.0);

            div()
                .w(px(3.0))
                .h(px(bar_height_px))
                .rounded(px(radius::FULL))
                .bg(bar_color)
        }))
}

#[cfg(test)]
mod tests {
    use super::{compute_device_online, format_device_latency};
    use crate::theme::Theme;

    #[test]
    fn device_remains_online_when_streaming_even_without_mdns() {
        assert!(!compute_device_online(false, false, false, false, false));
        assert!(compute_device_online(false, true, false, false, false));
        assert!(compute_device_online(false, false, true, false, false));
        assert!(compute_device_online(false, false, false, true, false));
        assert!(compute_device_online(false, false, false, false, true));
        assert!(compute_device_online(true, false, false, false, false));
    }

    #[test]
    fn latency_colors_follow_thresholds() {
        let theme = Theme::lanlink_dark();
        assert_eq!(
            format_device_latency(Some(16), theme),
            ("16 ms".into(), theme.emerald_400)
        );
        assert_eq!(
            format_device_latency(Some(38), theme),
            ("38 ms".into(), theme.amber_400)
        );
        assert_eq!(
            format_device_latency(Some(85), theme),
            ("85 ms".into(), theme.rose_400)
        );
        assert_eq!(
            format_device_latency(None, theme),
            ("—".into(), theme.text_dim)
        );
    }
}
