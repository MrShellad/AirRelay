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
        input::{Input, apply_key_to_text},
        popover::{Popover, PopoverPlacement},
    },
    icons::{self, Icon},
    theme::{Theme, layout, radius, sp as px, typography},
    view_model::{
        AudioSourceEntry, AudioSourceKind, DeviceContextMenuState, DiscoveredDevice,
        InspectorPanelTab, InspectorTarget, PendingRemoveDevice, PendingRenameDevice,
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
        let initial_online = record.device_id.as_str().starts_with("manual-");
        self.upsert_paired_device(record, initial_online);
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
                source_label: "设备音频".into(),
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
        let audio_connected = matches!(
            self.ui.audio_connection_status,
            relay_core::audio::AudioConnectionStatus::Connected { .. }
        );
        for device in &mut self.devices {
            let live_mdns = self
                .discovery
                .live_peers()
                .iter()
                .find(|p| p.device_id.as_str() == device.id)
                .cloned();
            let receiving_audio = self.ui.is_receiving_audio_from(&device.id);
            let sending_audio = audio_connected && self.ui.is_streaming_to(&device.id);
            let receiving_video = self.ui.video_telemetry.active
                && self.ui.video_telemetry.peer_device_id.as_deref() == Some(device.id.as_str());
            let has_remote_snapshot = self.ui.remote_peer_states.contains_key(&device.id);
            let is_manual = device.id.starts_with("manual-");

            let next_online = compute_device_online(
                live_mdns.is_some(),
                receiving_audio,
                sending_audio,
                receiving_video,
                has_remote_snapshot,
                is_manual,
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
                if (receiving_audio || sending_audio)
                    && self.ui.live_latency_ms.is_some()
                    && device.latency_ms != self.ui.live_latency_ms
                {
                    device.latency_ms = self.ui.live_latency_ms;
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
            self.ui.desired_remote_roles.remove(device_id);
            if self.selected_device_id.as_deref() == Some(device_id) {
                self.selected_device_id = None;
            }
        }
    }

    pub(crate) fn commit_rename_device(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.ui.pending_rename_device.take() else {
            return;
        };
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
                source_label: "设备音频".into(),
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
        let filter_lower = self.ui.device_filter.trim().to_lowercase();
        let filtered_devices: Vec<&DeviceCardView> = self
            .devices
            .iter()
            .filter(|d| {
                filter_lower.is_empty()
                    || d.name.to_lowercase().contains(&filter_lower)
                    || d.transport_badge.to_lowercase().contains(&filter_lower)
                    || d.connection_label.to_lowercase().contains(&filter_lower)
            })
            .collect();
        let count = filtered_devices.len();
        let filter_focused = self.ui.focused_input_id.as_deref() == Some("device-filter-input");
        let has_active_filter = !self.ui.device_filter.trim().is_empty();

        let search_popover = Popover::new("device-search-popover")
            .title("搜索设备或来源")
            .placement(PopoverPlacement::BottomStart)
            .on_close(cx.listener(|this, _, _, cx| {
                this.ui.show_device_search_popover = false;
                cx.notify();
            }))
            .child(
                Input::new("device-filter-input", self.ui.device_filter.clone())
                    .placeholder("输入设备名或连接方式...")
                    .leading_icon(Icon::Search)
                    .focused(filter_focused)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.focused_input_id = Some("device-filter-input".into());
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|this, event, _, cx| {
                        if apply_key_to_text(&mut this.ui.device_filter, event) {
                            cx.notify();
                        }
                    }))
                    .on_clear(cx.listener(|this, _, _, cx| {
                        this.ui.device_filter.clear();
                        cx.notify();
                    }))
                    .render(theme),
            );

        let header = div()
            .relative()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icons::render(Icon::DeviceMobile, 14.0, theme.cyan_400))
                    .child(
                        div()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child(format!("设备与来源池 ({count})")),
                    ),
            )
            .child(
                Button::icon_only("device-search-toggle", Icon::Search, "搜索设备或音频源")
                    .variant(if self.ui.show_device_search_popover || has_active_filter {
                        ButtonVariant::Selected
                    } else {
                        ButtonVariant::Secondary
                    })
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.show_device_search_popover = !this.ui.show_device_search_popover;
                        if this.ui.show_device_search_popover {
                            this.ui.focused_input_id = Some("device-filter-input".into());
                        }
                        cx.notify();
                    }))
                    .render(theme),
            )
            .when(self.ui.show_device_search_popover, |row| {
                row.child(search_popover.render(theme))
            });

        let selected_count = self.ui.selected_capture_apps.len();
        let drawer_progress = self.ui.capture_drawer_progress;
        let drawer_visible = drawer_progress > 0.01;
        let capture_header_title = if selected_count > 0 {
            format!("采集应用音源 ({selected_count})")
        } else {
            "采集应用音源".into()
        };

        let capture_drawer = div()
            .id("capture-source-drawer")
            .w_full()
            .max_h(px(268.0 * drawer_progress))
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .mt_1()
                    .p_2()
                    .rounded(px(radius::LG))
                    .bg(theme.chrome)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .w_full()
                            .px(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(px(typography::MICRO))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.text_muted)
                                    .child("点击添加，再点取消采集"),
                            )
                            .child(
                                Button::icon_only(
                                    "refresh-capturable-apps",
                                    Icon::Refresh,
                                    "刷新运行中的白名单软件",
                                )
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Xs)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.refresh_capturable_apps_async(cx);
                                }))
                                .render(theme),
                            ),
                    )
                    .child(
                        div()
                            .id("capturable-apps-list")
                            .w_full()
                            .max_h(px(210.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .when(self.ui.capturable_apps.is_empty(), |list| {
                                list.child(
                                    div()
                                        .w_full()
                                        .p_3()
                                        .rounded(px(radius::LG))
                                        .bg(theme.surface_base)
                                        .text_size(px(typography::XXS))
                                        .text_color(theme.text_muted)
                                        .text_center()
                                        .child("未检测到已打开的音乐或媒体软件"),
                                )
                            })
                            .children(self.ui.capturable_apps.iter().map(|app| {
                                let selected = self.ui.is_app_capture_selected(app.pid);
                                let pid = app.pid;
                                let app_name = app.app_name.clone();
                                let icon = icons::for_audio_app_category(app.category);
                                let (icon_fg, icon_bg) = category_colors(app.category, theme);
                                let native_icon = self.audio.native_icon_for_pid(pid);

                                div()
                                    .id(format!("capture-app-{pid}"))
                                    .role(Role::Button)
                                    .aria_label(if selected {
                                        format!("取消采集 {}", app.app_name)
                                    } else {
                                        format!("添加采集 {}", app.app_name)
                                    })
                                    .focusable()
                                    .tab_stop(true)
                                    .w_full()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .rounded(px(radius::LG))
                                    .bg(if selected {
                                        theme.surface_selected
                                    } else {
                                        theme.surface_base
                                    })
                                    .hover(move |style| style.bg(theme.surface_hover))
                                    .focus_visible(move |style| style.bg(theme.focus_surface))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.audio.toggle_capture_app(
                                            pid,
                                            app_name.clone(),
                                            &mut this.ui,
                                        );
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .size(px(24.0))
                                                    .flex_shrink_0()
                                                    .rounded(px(radius::MD))
                                                    .bg(if native_icon.is_some() {
                                                        theme.surface_raised
                                                    } else {
                                                        icon_bg
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when_some(
                                                        native_icon.clone(),
                                                        |tile, icon_img| {
                                                            tile.child(
                                                                img(icon_img)
                                                                    .size(px(16.0))
                                                                    .rounded(px(3.0)),
                                                            )
                                                        },
                                                    )
                                                    .when(native_icon.is_none(), |tile| {
                                                        tile.child(icons::render(
                                                            icon, 13.0, icon_fg,
                                                        ))
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex_1()
                                                    .text_size(px(typography::XS))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(theme.text_white)
                                                    .truncate()
                                                    .child(app.app_name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(6.0))
                                            .py(px(2.0))
                                            .rounded(px(radius::MD))
                                            .bg(if selected {
                                                theme.emerald_tint_bg
                                            } else {
                                                theme.chrome
                                            })
                                            .text_size(px(typography::MICRO))
                                            .font_weight(if selected {
                                                FontWeight::SEMIBOLD
                                            } else {
                                                FontWeight::NORMAL
                                            })
                                            .text_color(if selected {
                                                theme.emerald_400
                                            } else {
                                                icon_fg
                                            })
                                            .child(if selected {
                                                "已采集"
                                            } else {
                                                app.category.label()
                                            }),
                                    )
                            })),
                    ),
            );

        let capture_source_bar = div()
            .id("capture-source-card")
            .w_full()
            .p(px(10.0))
            .rounded(px(radius::XL))
            .bg(theme.surface_raised)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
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
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_muted)
                            .child(capture_header_title),
                    )
                    .child(
                        Button::new(
                            "open-capture-source-picker",
                            if self.ui.show_capture_source_popover {
                                "收起"
                            } else {
                                "添加音源"
                            },
                        )
                        .variant(if self.ui.show_capture_source_popover {
                            ButtonVariant::Selected
                        } else {
                            ButtonVariant::Tinted
                        })
                        .size(ButtonSize::Xs)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let next = !this.ui.show_capture_source_popover;
                            this.set_capture_drawer_open(next, cx);
                        }))
                        .render(theme),
                    ),
            )
            .when(self.ui.selected_capture_apps.is_empty(), |card| {
                card.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(icons::render(Icon::MusicNotes, 14.0, theme.text_dim))
                        .child(
                            div()
                                .text_size(px(typography::XS))
                                .text_color(theme.text_muted)
                                .child("未选择应用音源"),
                        ),
                )
            })
            .when(!self.ui.selected_capture_apps.is_empty(), |card| {
                card.child(div().w_full().flex().flex_wrap().gap(px(6.0)).children(
                    self.ui.selected_capture_apps.iter().filter_map(|target| {
                        let AudioCaptureTarget::Application { pid, app_name } = target else {
                            return None;
                        };
                        let pid_val = *pid;
                        let name_for_click = app_name.clone();
                        let native_icon = self.audio.native_icon_for_pid(pid_val);
                        Some(
                            div()
                                .id(format!("selected-app-chip-{pid_val}"))
                                .role(Role::Button)
                                .aria_label(format!("点击取消采集 {app_name}"))
                                .px(px(8.0))
                                .py(px(4.0))
                                .rounded(px(radius::MD))
                                .bg(theme.surface_base)
                                .hover(move |style| style.bg(theme.surface_hover))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.audio.toggle_capture_app(
                                        pid_val,
                                        name_for_click.clone(),
                                        &mut this.ui,
                                    );
                                    cx.notify();
                                }))
                                .when_some(native_icon.clone(), |chip, icon_img| {
                                    chip.child(img(icon_img).size(px(14.0)).rounded(px(3.0)))
                                })
                                .when(native_icon.is_none(), |chip| {
                                    chip.child(icons::render(
                                        Icon::MusicNotes,
                                        13.0,
                                        theme.emerald_400,
                                    ))
                                })
                                .child(
                                    div()
                                        .text_size(px(typography::XXS))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.text_white)
                                        .child(app_name.clone()),
                                ),
                        )
                    }),
                ))
            })
            .when_some(self.ui.audio_error.clone(), |col, err| {
                col.child(
                    div()
                        .text_size(px(typography::MICRO))
                        .text_color(theme.rose_400)
                        .child(err),
                )
            })
            .when(drawer_visible, |card| card.child(capture_drawer));

        let device_list = div()
            .id("device-list")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(self.devices.is_empty(), |list| {
                        list.child(
                            div()
                                .p_4()
                                .rounded(px(radius::XL))
                                .bg(theme.surface_raised)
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
                                                .child("暂无已配对设备"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(typography::XXS))
                                                .text_color(theme.text_muted)
                                                .text_center()
                                                .child("扫描同局域网设备并完成配对后将显示在此处"),
                                        ),
                                )
                                .child(
                                    Button::new("sidebar-empty-add-device", "+ 添加设备")
                                        .variant(ButtonVariant::Tinted)
                                        .size(ButtonSize::Sm)
                                        .full_width(true)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.show_add_device_popover = true;
                                            this.ui.show_manual_connect_popover = false;
                                            this.trigger_lan_scan(cx);
                                        }))
                                        .render(theme),
                                ),
                        )
                    })
                    .when(
                        !self.devices.is_empty() && filtered_devices.is_empty(),
                        |list| {
                            list.child(
                                div()
                                    .p_4()
                                    .rounded(px(radius::XL))
                                    .bg(theme.surface_raised)
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child("没有匹配的设备或音频源"),
                            )
                        },
                    )
                    .children(
                        filtered_devices
                            .into_iter()
                            .map(|device| self.render_device_card(device, theme, cx)),
                    ),
            );

        div()
            .id("device-sidebar")
            .w(px(self.sidebar_size.size_dp))
            .h_full()
            .min_h_0()
            .overflow_hidden()
            .p_4()
            .bg(theme.surface_base)
            .flex()
            .flex_col()
            .gap_3()
            .child(header)
            .child(capture_source_bar)
            .child(device_list)
    }

    fn render_device_card(
        &self,
        device: &DeviceCardView,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let is_video_active =
            device.has_camera && self.selected_device_id.as_deref() == Some(device.id.as_str());
        let is_receiving_audio = self.ui.is_receiving_audio_from(&device.id);
        let is_receiving_video = self.ui.video_telemetry.active
            && self.ui.video_telemetry.peer_device_id.as_deref() == Some(device.id.as_str());
        let is_pushing_audio = self.ui.is_streaming_to(&device.id);
        let in_mixer = self.ui.has_track(&device.audio_source_id);
        let active_streams = usize::from(is_video_active || is_receiving_video)
            + usize::from(in_mixer || is_receiving_audio)
            + usize::from(is_pushing_audio);
        let id = device.id.clone();
        let push_device_id = device.id.clone();
        let push_device_addr = device.address.clone();
        let source_id_for_mix = device.audio_source_id.clone();

        let status_summary = if !device.is_online {
            "离线 · 等待重连".into()
        } else if active_streams > 0 {
            format!("在线 · {active_streams} 路流活跃")
        } else {
            "在线 · 待机".into()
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

        let icon_bg = if active_streams > 0 {
            theme.blue_tint_bg
        } else {
            theme.surface_control
        };
        let icon_color = if active_streams > 0 {
            theme.blue_300
        } else {
            theme.text_primary
        };

        let audio_btn_label = match (device.has_camera, in_mixer) {
            (true, true) => "麦克风 · 已混音",
            (true, false) => "+ 麦克风",
            (false, true) => "系统混音 · 已加入",
            (false, false) => "+ 系统混音",
        };

        let (latency_text, latency_color) = format_device_latency(device.latency_ms, theme);
        let ctx_device_id = device.id.clone();
        let ctx_device_name = device.name.clone();
        let select_device_id = device.id.clone();
        let select_device_addr = device.address.clone();
        let is_selected_remote = self.selected_device_id.as_deref() == Some(device.id.as_str())
            && self.ui.inspector_panel_tab == InspectorPanelTab::RemoteDevice;

        let card_bg = if is_selected_remote || active_streams > 0 {
            theme.surface_selected
        } else {
            theme.surface_raised
        };

        div()
            .id(format!("device-card-{}", device.id))
            .p_3()
            .rounded(px(radius::XL))
            .bg(card_bg)
            .hover(move |style| style.bg(theme.surface_hover))
            .cursor_pointer()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected_device_id = Some(select_device_id.clone());
                this.ui.inspector_panel_tab = InspectorPanelTab::RemoteDevice;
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
                    this.ui.show_manual_connect_popover = false;
                    this.ui.show_device_search_popover = false;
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
                                .items_center()
                                .justify_center()
                                .child(icons::render(
                                    icons::for_device_kind(device.device_kind),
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
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_size(px(typography::SM))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(theme.text_white)
                                                .truncate()
                                                .child(device.name.clone()),
                                        )
                                        .when(self.ui.is_receiving_audio_from(&device.id), |row| {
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
                                                    .child("接收音频中"),
                                            )
                                        })
                                        .when(is_pushing_audio, |row| {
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
                                                    .child("临时喇叭"),
                                            )
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_size(px(typography::XXS))
                                        .text_color(status_color)
                                        .child(
                                            div()
                                                .size(px(6.0))
                                                .rounded(px(radius::FULL))
                                                .bg(dot_color),
                                        )
                                        .child(status_summary),
                                ),
                        ),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Button::new(format!("pool-audio-{}", device.id), audio_btn_label)
                            .variant(if in_mixer {
                                ButtonVariant::SuccessTinted
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .full_width(true)
                            .disabled(!device.is_online)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.add_audio_source_by_id(&source_id_for_mix);
                                cx.notify();
                            }))
                            .render(theme),
                    )
                    .child(
                        Button::new(
                            format!("pool-push-audio-{}", device.id),
                            if is_pushing_audio {
                                "停止推流"
                            } else {
                                "推送声音"
                            },
                        )
                        .variant(if is_pushing_audio {
                            ButtonVariant::Danger
                        } else {
                            ButtonVariant::Tinted
                        })
                        .size(ButtonSize::Sm)
                        .full_width(true)
                        .disabled(!device.is_online && !is_pushing_audio)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.audio.is_sending_to(&push_device_id) {
                                this.audio.stop_sending_to(&push_device_id, &mut this.ui);
                            } else if let Ok(addr) = push_device_addr.parse() {
                                this.audio
                                    .start_sending_to(&push_device_id, addr, &mut this.ui);
                                if this.ui.show_capture_source_popover
                                    && this.ui.capture_drawer_progress < 0.99
                                {
                                    this.ui.show_capture_source_popover = false;
                                    this.set_capture_drawer_open(true, cx);
                                }
                            }
                            cx.notify();
                        }))
                        .render(theme),
                    )
                    .when(device.has_camera, |row| {
                        let cam_dev_id = id.clone();
                        row.child(
                            Button::new(
                                format!("pool-cam-{}", device.id),
                                if is_video_active {
                                    "画面 · 预览中"
                                } else {
                                    "设为画面"
                                },
                            )
                            .variant(if is_video_active {
                                ButtonVariant::Tinted
                            } else {
                                ButtonVariant::Secondary
                            })
                            .size(ButtonSize::Sm)
                            .full_width(true)
                            .disabled(!device.is_online)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_device_id = Some(cam_dev_id.clone());
                                this.ui.inspector_target = InspectorTarget::VideoStage;
                                cx.notify();
                            }))
                            .render(theme),
                        )
                    }),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(radius::LG))
                    .bg(theme.chrome)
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
                            .gap_1()
                            .text_color(theme.text_primary)
                            .child(icons::render(
                                icons::for_transport_badge(&device.transport_badge),
                                11.0,
                                theme.cyan_400,
                            ))
                            .child(div().truncate().child(device.connection_label.clone())),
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

    /// Side-by-side content for the "添加设备" Popover:
    /// Left = auto-discovered LAN device list, Right = QR code pairing block.
    pub(crate) fn render_add_device_popover_body(
        &self,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let lan_column =
            div()
                .flex_1()
                .min_w_0()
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
                                .text_color(theme.text_secondary)
                                .child(if self.ui.is_scanning {
                                    "正在扫描局域网..."
                                } else {
                                    "自动发现局域网设备"
                                }),
                        )
                        .child(
                            Button::icon_only(
                                "popover-scan-devices",
                                Icon::Refresh,
                                "重新扫描局域网设备",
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
                            )
                            .child(
                                Button::new("discovery-error-manual-fallback", "改用手动地址连接")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Xs)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ui.show_add_device_popover = false;
                                        this.ui.show_manual_connect_popover = true;
                                        this.ui.focused_input_id =
                                            Some("manual-address-input".into());
                                        cx.notify();
                                    }))
                                    .render(theme),
                            ),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .when(
                            self.ui.discovered_devices.is_empty()
                                && self.ui.discovery_error.is_none(),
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
                                                    "局域网内发现的设备均已添加"
                                                } else if self.ui.is_scanning {
                                                    "正在同网段搜寻 AirRelay 设备..."
                                                } else {
                                                    "暂未发现新的同网段 AirRelay 设备"
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(typography::MICRO))
                                                .text_color(theme.text_dim)
                                                .child("请确认手机与电脑处于同一 Wi-Fi 或已开启 USB 网络共享，组播受限时可改用手动地址连接。"),
                                        )
                                        .child(
                                            Button::new(
                                                "discovery-empty-manual-fallback",
                                                "手动输入地址连接",
                                            )
                                            .variant(ButtonVariant::Secondary)
                                            .size(ButtonSize::Xs)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.ui.show_add_device_popover = false;
                                                this.ui.show_manual_connect_popover = true;
                                                this.ui.focused_input_id =
                                                    Some("manual-address-input".into());
                                                cx.notify();
                                            }))
                                            .render(theme),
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
                                                .size(px(34.0))
                                                .flex_shrink_0()
                                                .rounded(px(radius::MD))
                                                .bg(theme.surface_raised)
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(icons::render(
                                                    icons::for_device_kind(candidate.device_kind),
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
                                            "协议不兼容"
                                        } else if already_added {
                                            "已添加"
                                        } else if already_paired {
                                            "+ 添加"
                                        } else {
                                            "首次配对"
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
                            .child(notice),
                    )
                })
                .child(
                    div()
                        .mt_auto()
                        .text_size(px(typography::MICRO))
                        .text_color(theme.text_dim)
                        .child("加入后设备将出现在左侧来源池，不会自动串音。"),
                );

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
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("扫码添加"),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(theme.cyan_tint_bg)
                            .text_size(px(typography::MICRO))
                            .text_color(theme.cyan_400)
                            .child("免配置"),
                    ),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(radius::XL))
                    .bg(theme.text_white)
                    .flex()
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
                                    .child("等待局域网 IP"),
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
                            .unwrap_or_else(|| "等待局域网连接".into()),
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
        let device_id = menu.device_id.clone();
        let device_name = menu.device_name.clone();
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
                    .aria_label(format!("{} 操作菜单", menu.device_name))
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
                            .id("ctx-menu-rename-device")
                            .role(Role::MenuItem)
                            .aria_label("重命名设备")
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
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .text_size(px(typography::XS))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.ui.device_context_menu = None;
                                this.ui.focused_input_id = Some("rename-device-input".into());
                                this.ui.pending_rename_device = Some(PendingRenameDevice {
                                    device_id: rename_device_id.clone(),
                                    original_name: rename_device_name.clone(),
                                    draft_name: rename_device_name.clone(),
                                });
                                cx.notify();
                            }))
                            .child(icons::render(Icon::DeviceMobile, 14.0, theme.cyan_400))
                            .child("重命名设备"),
                    )
                    .child(
                        div()
                            .id("ctx-menu-remove-device")
                            .role(Role::MenuItem)
                            .aria_label("移除设备")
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
                            .child("移除设备"),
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
        let device_id = pending.device_id.clone();

        div()
            .id("remove-device-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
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
                    .aria_label(format!("确认移除设备 {}", pending.device_name))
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
                                    .child(format!("移除 “{}”？", pending.device_name)),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child("移除后将取消配对，下次连接需要重新确认"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("remove-device-cancel", "取消")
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
                                Button::new("remove-device-confirm", "移除")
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
        let input_focused = self.ui.focused_input_id.as_deref() == Some("rename-device-input");

        div()
            .id("rename-device-modal-backdrop")
            .occlude()
            .absolute()
            .inset_0()
            .bg(theme.modal_backdrop)
            .flex()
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
                    .aria_label(format!("重命名设备 {}", pending.original_name))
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
                                    .child("重命名设备"),
                            )
                            .child(
                                div()
                                    .text_size(px(typography::XS))
                                    .text_color(theme.text_muted)
                                    .text_center()
                                    .child("留空将恢复设备原始名称"),
                            ),
                    )
                    .child(
                        div().w_full().child(
                            Input::new("rename-device-input", pending.draft_name.clone())
                                .placeholder("输入设备备注名...")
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
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("rename-device-cancel", "取消")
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
                                Button::new("rename-device-save", "保存")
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
    has_remote_snapshot: bool,
    is_manual: bool,
) -> bool {
    in_mdns
        || receiving_audio
        || sending_audio
        || receiving_video
        || has_remote_snapshot
        || is_manual
}

#[cfg(test)]
mod tests {
    use super::{compute_device_online, format_device_latency};
    use crate::theme::Theme;

    #[test]
    fn device_remains_online_when_streaming_even_without_mdns() {
        assert!(!compute_device_online(
            false, false, false, false, false, false
        ));
        assert!(compute_device_online(
            false, true, false, false, false, false
        ));
        assert!(compute_device_online(
            false, false, true, false, false, false
        ));
        assert!(compute_device_online(
            false, false, false, true, false, false
        ));
        assert!(compute_device_online(
            false, false, false, false, true, false
        ));
        assert!(compute_device_online(
            true, false, false, false, false, false
        ));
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
