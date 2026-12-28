#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_bridge;
mod cast_window;
mod components;
mod device_sidebar;
mod discovery_bridge;
mod icons;
mod inspector;
mod localization;
mod pairing_bridge;
mod pairing_modal;
mod settings;
mod settings_modal;
mod status_bar;
mod theme;
mod titlebar;
mod video_bridge;
mod view_model;
mod workspace;

use std::{
    f32::consts::TAU,
    time::{Duration, Instant},
};

use audio_bridge::AudioBridge;
use cast_window::{CastWindowAction, CastWindowState, CastWindowView};
use components::{
    direction::Directional,
    overlay::{MODAL_PRIORITY, POPOVER_PRIORITY, at_priority},
    resizable::{ResizableHandle, ResizableOrientation, ResizableState},
};
use device_sidebar::DeviceCardView;
use discovery_bridge::DiscoveryBridge;
use gpui::{
    App, Bounds, BoxShadow, Context, Entity, FocusHandle, Global, KeyBinding, MouseButton,
    MouseMoveEvent, MouseUpEvent, QuitMode, Role, Window, WindowBackgroundAppearance, WindowBounds,
    WindowOptions, actions, div, hsla, point, prelude::*, px, size,
};
use localization::LanguageChoice;
use pairing_bridge::PairingBridge;
use relay_core::{SessionSnapshot, pairing::PairingTarget, video::VideoPresentationMode};
use relay_protocol::{control::TallyState, discovery::DeviceId};
use relay_transport::JsonPairedDeviceStore;
use settings::{
    AppSettings, GeneralSettings, JsonSettingsStore, MixerSettings, SavedCaptureApp,
    SavedDeviceTrack, VideoUserSettings, WindowLayoutSettings,
};
use theme::{AppThemePreset, Theme, layout, typography};
use video_bridge::VideoBridge;
use view_model::{LayoutBreakpoint, MediaUiState};

actions!(
    airrelay,
    [
        NextFocus,
        PreviousFocus,
        DismissPanels,
        ZoomIn,
        ZoomOut,
        ZoomReset
    ]
);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResizeTarget {
    Sidebar,
    Inspector,
    #[allow(dead_code, reason = "reserved for vertical split layouts")]
    MixerHeight,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveResize {
    pub target: ResizeTarget,
    pub start_pos: f32,
    pub start_size: f32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum FaderTarget {
    Track(String),
    MasterBus,
}

/// Minimum vertical pointer movement (px) before a fader drag begins, preventing accidental clicks
/// from jumping volume.
const FADER_DRAG_THRESHOLD_PX: f32 = 3.0;

#[derive(Clone, Debug)]
pub(crate) struct ActiveFaderDrag {
    pub target: FaderTarget,
    pub travel_height: f32,
    pub start_y: f32,
    pub start_gain: u8,
    pub dragging: bool,
}

impl ActiveFaderDrag {
    /// Updates drag state from pointer `y` and returns `Some(next_gain)` only once the pointer
    /// has moved past `FADER_DRAG_THRESHOLD_PX` (drag-only, no click-to-jump).
    fn drag_gain_at_y(&mut self, y: f32) -> Option<u8> {
        if !self.dragging {
            if (y - self.start_y).abs() < FADER_DRAG_THRESHOLD_PX {
                return None;
            }
            self.dragging = true;
        }
        let delta_gain = ((self.start_y - y) / self.travel_height.max(1.0)) * 150.0;
        Some(
            (f32::from(self.start_gain) + delta_gain)
                .round()
                .clamp(0.0, 150.0) as u8,
        )
    }
}

#[cfg(test)]
mod fader_drag_tests {
    use super::{ActiveFaderDrag, FaderTarget};

    #[test]
    fn fader_ignores_click_and_adjusts_proportionally_on_drag() {
        for height in [76.0, 160.0, 520.0] {
            let mut drag = ActiveFaderDrag {
                target: FaderTarget::MasterBus,
                travel_height: height,
                start_y: 200.0,
                start_gain: 75,
                dragging: false,
            };
            // Click / sub-threshold micro-jitter must NOT change volume.
            assert_eq!(drag.drag_gain_at_y(200.0), None);
            assert_eq!(drag.drag_gain_at_y(202.0), None);
            // Dragging up half the track adds +75 -> 150; dragging down half subtracts 75 -> 0.
            assert_eq!(drag.drag_gain_at_y(200.0 - height / 2.0), Some(150));
            assert_eq!(drag.drag_gain_at_y(200.0 + height / 2.0), Some(0));
        }
    }
}

pub(crate) struct DesktopView {
    focus_handle: FocusHandle,
    #[allow(
        dead_code,
        reason = "core session snapshot wired for upcoming transport adapters"
    )]
    pub(crate) session: SessionSnapshot,
    pub(crate) discovery: DiscoveryBridge,
    pub(crate) pairing: PairingBridge,
    pub(crate) audio: AudioBridge,
    pub(crate) video: VideoBridge,
    pub(crate) ui: MediaUiState,
    pub(crate) devices: Vec<DeviceCardView>,
    pub(crate) selected_device_id: Option<String>,
    pub(crate) active_video_device_id: Option<String>,
    pub(crate) cast_window_state: std::sync::Arc<std::sync::Mutex<CastWindowState>>,
    cast_frame_seq: u64,
    pub(crate) sidebar_override: Option<bool>,
    pub(crate) inspector_override: Option<bool>,
    pub(crate) sidebar_size: ResizableState,
    pub(crate) inspector_size: ResizableState,
    pub(crate) mixer_height: ResizableState,
    pub(crate) mixer_scroll_handle: gpui::ScrollHandle,
    pub(crate) active_resize: Option<ActiveResize>,
    pub(crate) active_fader_drag: Option<ActiveFaderDrag>,
    last_static_probe_at: Option<Instant>,
    last_sent_tally: std::collections::HashMap<String, TallyState>,
    last_sent_video_sub: std::collections::HashMap<String, (std::net::SocketAddr, bool)>,
    synced_mixer_input_peers: std::collections::HashSet<String>,
    last_video_dropped_frames: u64,
    last_pli_sent_at: Option<Instant>,
    capture_drawer_anim_gen: u64,
    select_anim_gen: u64,
    sidebar_anim_gen: u64,
    sidebar_expand_progress: f32,
    last_breakpoint: LayoutBreakpoint,
    settings_store: JsonSettingsStore,
    last_saved_settings: AppSettings,
    settings_dirty_since: Option<Instant>,
    saved_capture_apps: Vec<SavedCaptureApp>,
    saved_device_tracks: Vec<SavedDeviceTrack>,
    restored_capture_apps_once: bool,
    window_x: Option<f32>,
    window_y: Option<f32>,
    window_width: f32,
    window_height: f32,
    window_maximized: bool,
    pub(crate) hovered_window_control: Option<&'static str>,
    pub(crate) last_virtual_mic_ids: Vec<String>,
    pub(crate) last_local_speaker_ids: Vec<String>,
    pub(crate) last_remote_stream_ids: Vec<String>,
}

impl DesktopView {
    fn new(
        window: &mut Window,
        settings_store: JsonSettingsStore,
        initial_settings: AppSettings,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        window.set_window_title("AirRelay");
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                cx.set_reduce_motion(relay_windows::prefers_reduced_motion());
            }
        })
        .detach();

        let initial_breakpoint =
            LayoutBreakpoint::from_width(f32::from(window.viewport_size().width));
        let system_host_name = discovery_bridge::detect_host_name();
        let host_name = if initial_settings.general.device_name.trim().is_empty() {
            system_host_name
        } else {
            initial_settings.general.device_name.trim().to_string()
        };
        let launch_at_startup = relay_windows::is_launch_at_startup_enabled();
        let store = JsonPairedDeviceStore::new(pairing_bridge::default_paired_devices_path());
        let device_id = store
            .load_or_create_local_device_id(&host_name)
            .unwrap_or_else(|_| discovery_bridge::build_local_device_id(&host_name));
        let mut pairing = PairingBridge::start_with_identity_port_and_store(
            device_id.clone(),
            host_name.clone(),
            initial_settings.general.service_port,
            Some(store),
        );
        let persisted_records = pairing.paired_devices().to_vec();
        let allowed_peers: Vec<DeviceId> = persisted_records
            .iter()
            .map(|rec| rec.device_id.clone())
            .collect();
        let discovery = DiscoveryBridge::start_with_identity(
            device_id.clone(),
            host_name,
            pairing.service_port(),
        );
        let audio = AudioBridge::start(pairing.service_port(), device_id, allowed_peers.clone());
        let video = VideoBridge::start(
            pairing.service_port(),
            allowed_peers,
            &initial_settings.video.video_decoder_adapter,
        );
        audio.set_encrypted_transport(initial_settings.general.encrypted_transport);
        let language_choice = LanguageChoice::from_str_lossy(&initial_settings.general.language);
        let mut ui = MediaUiState {
            active_sidebar_tab: initial_settings.mixer.parsed_sidebar_tab(),
            active_mixer_tab: initial_settings.mixer.parsed_tab(),
            master_bus: view_model::MasterBusState {
                gain: initial_settings.mixer.master_gain,
                muted: initial_settings.mixer.master_muted,
                local_enabled: initial_settings.mixer.master_local_enabled,
                remote_enabled: initial_settings.mixer.master_remote_enabled,
                limiter_enabled: initial_settings.mixer.master_limiter_enabled,
                sample_rate_khz: initial_settings.mixer.master_sample_rate_khz,
                stream_bitrate_kbps: initial_settings.mixer.master_stream_bitrate_kbps,
                output_buffer_ms: initial_settings.mixer.master_output_buffer_ms,
                sync_offset_ms: initial_settings.mixer.master_sync_offset_ms,
            },
            vmic_enabled: initial_settings.mixer.vmic_enabled,
            vcam_enabled: initial_settings.mixer.vcam_enabled,
            master_output_device_ids: initial_settings.mixer.master_output_device_ids.clone(),
            enabled_local_output_device_ids: initial_settings
                .mixer
                .enabled_local_output_device_ids
                .iter()
                .cloned()
                .collect(),
            output_routes_filter: initial_settings.mixer.parsed_output_routes_filter(),
            show_video_stage: initial_settings.window.show_video_stage,
            video_presentation_mode: if initial_settings.window.show_video_stage {
                VideoPresentationMode::Pip
            } else {
                VideoPresentationMode::Hidden
            },
            cast_scale_mode: relay_core::video::CastScaleMode::Fit,
            rotation_deg: initial_settings.video.rotation_deg,
            flip_h: initial_settings.video.flip_h,
            flip_v: initial_settings.video.flip_v,
            show_grid: initial_settings.video.show_grid,
            brightness: initial_settings.video.brightness,
            contrast: initial_settings.video.contrast,
            zoom_tenths: initial_settings.video.zoom_tenths,
            lens_index: initial_settings.video.lens_index,
            resolution_index: initial_settings.video.resolution_index,
            fps_index: initial_settings.video.fps_index,
            codec_index: initial_settings.video.codec_index,
            video_decoder_adapter: initial_settings.video.video_decoder_adapter.clone(),
            video_pip_position: view_model::VideoPipPosition::from_str_lossy(
                &initial_settings.video.video_pip_position,
            ),
            allow_remote_control: initial_settings.general.allow_remote_control,
            encrypted_transport: initial_settings.general.encrypted_transport,
            force_controller_denoise: initial_settings.general.force_controller_denoise,
            virtual_mic_backend: relay_core::virtual_mic::VirtualMicBackendKind::from_str_lossy(
                &initial_settings.general.virtual_mic_backend,
            ),
            vbcable_guide_dismissed: initial_settings.general.vbcable_guide_dismissed,
            device_icon_overrides: initial_settings
                .general
                .device_icon_overrides
                .iter()
                .filter_map(|(id, raw)| {
                    crate::view_model::DeviceIconKind::from_str_opt(raw)
                        .map(|kind| (id.clone(), kind))
                })
                .collect(),
            theme_preset: AppThemePreset::from_str_lossy(&initial_settings.general.theme),
            language_choice,
            language: language_choice.resolve(),
            font_family: initial_settings.general.font_family.clone(),
            ui_scale_pct: initial_settings.general.ui_scale_pct,
            launch_at_startup,
            close_to_tray: initial_settings.general.close_to_tray,
            custom_device_name: initial_settings.general.device_name.clone(),
            preferred_service_port: initial_settings.general.service_port,
            port_draft_input: initial_settings.general.service_port.to_string(),
            video_listen_port: video.listen_port(),
            ..MediaUiState::default()
        };
        pairing.project_into(&mut ui);
        discovery.project_into(&mut ui, &[]);

        cx.spawn(async move |this, cx| {
            let mut fast_video_tick = false;
            loop {
                let tick_ms = if fast_video_tick { 16 } else { 50 };
                cx.background_executor()
                    .timer(Duration::from_millis(tick_ms))
                    .await;
                let keep_running = this.update(cx, |view, cx| {
                    let added_ids: Vec<String> =
                        view.devices.iter().map(|d| d.id.clone()).collect();
                    let discovery_changed =
                        view.discovery.poll_and_project(&mut view.ui, &added_ids);
                    if discovery_changed {
                        view.sync_paired_devices_with_discovery();
                    }
                    let poll = view.pairing.poll_and_project(&mut view.ui);
                    let mut devices_changed = false;
                    for record in poll.newly_paired {
                        view.add_paired_device(&record);
                        devices_changed = true;
                    }
                    for removed_id in poll.remote_unpaired_ids {
                        view.apply_remote_unpaired(&removed_id);
                        devices_changed = true;
                    }
                    if devices_changed {
                        view.project_discovery_into_ui();
                    }
                    if poll.changed {
                        let paired_ids = view.ui.paired_device_ids.clone();
                        view.audio.sync_allowed_peers(&paired_ids, &mut view.ui);
                        view.video.sync_allowed_peers(&paired_ids);
                    }
                    view.audio.sync_playback_controls(&view.ui);
                    let probed = view.maybe_probe_static_peers();
                    let audio_changed = view.audio.poll_and_project(&mut view.ui);
                    let video_changed = view.video.poll_and_project(&mut view.ui);
                    let online_changed = if discovery_changed
                        || poll.changed
                        || audio_changed
                        || video_changed
                        || probed
                    {
                        view.sync_device_online_states()
                    } else {
                        false
                    };
                    let cast_actions_changed = view.sync_cast_window(video_changed, cx);
                    view.sync_mixer_device_input_activation();
                    view.sync_peer_tally_states();
                    view.sync_video_subscription_and_pli();
                    fast_video_tick = view.ui.video_telemetry.active
                        && (view.ui.vcam_enabled || view.ui.video_presentation_mode.is_visible());
                    view.maybe_schedule_settings_save(cx);
                    let wave_animating = view.ui.active_sidebar_tab
                        == view_model::SidebarTab::AppSources
                        && view.ui.any_app_source_playing();
                    if wave_animating {
                        view.ui.wave_phase = (view.ui.wave_phase + 0.32) % TAU;
                    }
                    if view.ui.is_scanning {
                        view.ui.scan_angle_rad = (view.ui.scan_angle_rad + 0.35) % TAU;
                        cx.notify();
                    } else if view.ui.scan_angle_rad != 0.0 {
                        view.ui.scan_angle_rad = 0.0;
                        cx.notify();
                    } else if wave_animating
                        || discovery_changed
                        || poll.changed
                        || audio_changed
                        || video_changed
                        || online_changed
                        || cast_actions_changed
                    {
                        cx.notify();
                    }
                });
                if keep_running.is_err() {
                    return;
                }
            }
        })
        .detach();

        let mut sidebar_size = ResizableState::new(
            layout::SIDEBAR_WIDTH,
            layout::SIDEBAR_MIN_WIDTH,
            layout::SIDEBAR_MAX_WIDTH,
        );
        sidebar_size.set_size(initial_settings.window.sidebar_width);
        let mut inspector_size = ResizableState::new(
            layout::INSPECTOR_WIDTH,
            layout::INSPECTOR_MIN_WIDTH,
            layout::INSPECTOR_MAX_WIDTH,
        );
        inspector_size.set_size(initial_settings.window.inspector_width);
        let mut mixer_height = ResizableState::new(300.0, 200.0, 460.0);
        mixer_height.set_size(initial_settings.window.mixer_height);

        let saved_selected_device = initial_settings.mixer.selected_device_id.clone();
        let saved_capture_apps = initial_settings.mixer.saved_apps.clone();
        let saved_device_tracks = initial_settings.mixer.saved_device_tracks.clone();
        let window_x = initial_settings.window.x;
        let window_y = initial_settings.window.y;
        let window_width = initial_settings.window.width;
        let window_height = initial_settings.window.height;
        let window_maximized = initial_settings.window.maximized;
        let sidebar_override = initial_settings.window.sidebar_override;
        let inspector_override = initial_settings.window.inspector_override;

        let saved_selected_remote_outputs = initial_settings
            .mixer
            .selected_remote_output_device_ids
            .clone();
        let saved_enabled_remote_outputs = initial_settings
            .mixer
            .enabled_remote_output_device_ids
            .clone();
        let mut view = Self {
            focus_handle,
            session: SessionSnapshot::default(),
            discovery,
            pairing,
            audio,
            video,
            ui,
            devices: Vec::new(),
            selected_device_id: None,
            active_video_device_id: None,
            cast_window_state: std::sync::Arc::new(std::sync::Mutex::new(
                CastWindowState::default(),
            )),
            cast_frame_seq: 0,
            sidebar_override,
            inspector_override,
            sidebar_size,
            inspector_size,
            mixer_height,
            mixer_scroll_handle: gpui::ScrollHandle::new(),
            active_resize: None,
            active_fader_drag: None,
            last_static_probe_at: None,
            last_sent_tally: std::collections::HashMap::new(),
            last_sent_video_sub: std::collections::HashMap::new(),
            synced_mixer_input_peers: std::collections::HashSet::new(),
            last_video_dropped_frames: 0,
            last_pli_sent_at: None,
            capture_drawer_anim_gen: 0,
            select_anim_gen: 0,
            sidebar_anim_gen: 0,
            sidebar_expand_progress: if sidebar_override
                .unwrap_or(initial_breakpoint == LayoutBreakpoint::Wide)
            {
                1.0
            } else {
                0.0
            },
            last_breakpoint: initial_breakpoint,
            settings_store,
            last_saved_settings: initial_settings,
            settings_dirty_since: None,
            saved_capture_apps,
            saved_device_tracks,
            restored_capture_apps_once: false,
            window_x,
            window_y,
            window_width,
            window_height,
            window_maximized,
            hovered_window_control: None,
            last_virtual_mic_ids: Vec::new(),
            last_local_speaker_ids: Vec::new(),
            last_remote_stream_ids: Vec::new(),
        };
        for record in &persisted_records {
            view.hydrate_persisted_device(record);
        }
        view.project_discovery_into_ui();
        view.restore_saved_device_tracks();
        for dev_id in &saved_selected_remote_outputs {
            if let Some(addr) = view
                .devices
                .iter()
                .find(|d| &d.id == dev_id)
                .and_then(|d| d.address.parse().ok())
            {
                view.audio.start_sending_to(dev_id, addr, &mut view.ui);
            }
        }
        for dev_id in &saved_enabled_remote_outputs {
            if view.ui.is_streaming_to(dev_id) {
                view.ui
                    .enabled_remote_output_device_ids
                    .insert(dev_id.clone());
            }
        }
        if let Some(saved_id) = saved_selected_device
            && view.devices.iter().any(|dev| dev.id == saved_id)
        {
            view.selected_device_id = Some(saved_id);
        }
        // Pre-warm whitelisted app list + native icons and output devices off the UI thread.
        view.refresh_capturable_apps_async(cx);
        view.refresh_output_devices_async(cx);
        view
    }

    /// Scans active Windows render endpoints on a background thread.
    pub(crate) fn refresh_output_devices_async(&self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let devices = bg
                .spawn(async { relay_windows::list_audio_output_devices() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.audio
                    .apply_refreshed_output_devices(devices, &mut view.ui);
                cx.notify();
            });
        })
        .detach();
    }

    /// Scans whitelisted running apps and extracts native icons on a background thread.
    pub(crate) fn refresh_capturable_apps_async(&self, cx: &mut Context<Self>) {
        let bg = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let apps = bg
                .spawn(async { relay_windows::list_capturable_applications() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.audio.apply_refreshed_applications(apps, &mut view.ui);
                view.restore_saved_capture_apps_if_needed();
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_saved_device_tracks(&mut self) {
        let saved_list = self.saved_device_tracks.clone();
        for saved in saved_list {
            if !saved.active {
                continue;
            }
            let source_id = format!("{}-mic", saved.device_id);
            if !self
                .ui
                .audio_sources
                .iter()
                .any(|src| src.source_id == source_id)
            {
                continue;
            }
            self.ui.add_audio_source_by_id(&source_id);
            if let Some(track) = self.ui.track_mut(&source_id) {
                track.gain = saved.gain.min(150);
                track.muted = saved.muted;
                track.solo = saved.solo;
                track.monitoring = saved.monitoring;
                track.route.virtual_mic = saved.route_virtual_mic;
                track.route.phone_output = saved.route_phone_output;
            }
        }
    }

    fn restore_saved_capture_apps_if_needed(&mut self) {
        if self.restored_capture_apps_once {
            return;
        }
        self.restored_capture_apps_once = true;
        if self.saved_capture_apps.is_empty() {
            return;
        }
        let prev_tab = self.ui.active_mixer_tab;
        let saved_list = self.saved_capture_apps.clone();
        for saved in saved_list {
            if !saved.active {
                continue;
            }
            let matched = self
                .ui
                .capturable_apps
                .iter()
                .find(|entry| entry.exe_name.eq_ignore_ascii_case(&saved.exe_name))
                .map(|entry| (entry.pid, entry.app_name.clone()));
            if let Some((pid, app_name)) = matched {
                self.audio.toggle_capture_app(pid, app_name, &mut self.ui);
                let source_id = format!("app-{pid}");
                if let Some(track) = self.ui.track_mut(&source_id) {
                    track.gain = saved.gain.min(150);
                    track.muted = saved.muted;
                    track.solo = saved.solo;
                    track.monitoring = saved.monitoring;
                    track.route.virtual_mic = saved.route_virtual_mic;
                    track.route.phone_output = saved.route_phone_output;
                }
            }
        }
        self.ui.active_mixer_tab = prev_tab;
        if self.ui.master_bus.remote_enabled
            && !self.ui.enabled_remote_output_device_ids.is_empty()
            && !self.ui.selected_capture_apps.is_empty()
        {
            self.audio.set_remote_master_enabled(true, &mut self.ui);
        }
    }

    fn capture_window_bounds(&mut self, bounds: WindowBounds) {
        match bounds {
            WindowBounds::Windowed(b) => {
                self.window_x = Some(f32::from(b.origin.x));
                self.window_y = Some(f32::from(b.origin.y));
                self.window_width = f32::from(b.size.width).max(layout::WINDOW_MIN_WIDTH);
                self.window_height = f32::from(b.size.height).max(layout::WINDOW_MIN_HEIGHT);
                self.window_maximized = false;
            }
            WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => {
                self.window_x = Some(f32::from(b.origin.x));
                self.window_y = Some(f32::from(b.origin.y));
                self.window_width = f32::from(b.size.width).max(layout::WINDOW_MIN_WIDTH);
                self.window_height = f32::from(b.size.height).max(layout::WINDOW_MIN_HEIGHT);
                self.window_maximized = true;
            }
        }
    }

    fn build_settings_snapshot(&self) -> AppSettings {
        let mut merged_apps = self.saved_capture_apps.clone();
        if self.restored_capture_apps_once {
            for app in &self.ui.capturable_apps {
                let exe_key = app.exe_name.to_ascii_lowercase();
                let source_id = format!("app-{}", app.pid);
                if let Some(track) = self
                    .ui
                    .mixer_tracks
                    .iter()
                    .find(|t| t.source_id == source_id)
                {
                    if let Some(existing) = merged_apps.iter_mut().find(|s| s.exe_name == exe_key) {
                        existing.gain = track.gain;
                        existing.muted = track.muted;
                        existing.solo = track.solo;
                        existing.monitoring = track.monitoring;
                        existing.route_virtual_mic = track.route.virtual_mic;
                        existing.route_phone_output = track.route.phone_output;
                        existing.active = true;
                    } else {
                        merged_apps.push(SavedCaptureApp {
                            exe_name: exe_key,
                            gain: track.gain,
                            muted: track.muted,
                            solo: track.solo,
                            monitoring: track.monitoring,
                            route_virtual_mic: track.route.virtual_mic,
                            route_phone_output: track.route.phone_output,
                            active: true,
                        });
                    }
                } else if let Some(existing) =
                    merged_apps.iter_mut().find(|s| s.exe_name == exe_key)
                {
                    existing.active = false;
                }
            }
        }

        let mut merged_device_tracks = self.saved_device_tracks.clone();
        for dev in &self.devices {
            let source_id = format!("{}-mic", dev.id);
            if let Some(track) = self
                .ui
                .mixer_tracks
                .iter()
                .find(|t| t.source_id == source_id)
            {
                if let Some(existing) = merged_device_tracks
                    .iter_mut()
                    .find(|s| s.device_id == dev.id)
                {
                    existing.gain = track.gain;
                    existing.muted = track.muted;
                    existing.solo = track.solo;
                    existing.monitoring = track.monitoring;
                    existing.route_virtual_mic = track.route.virtual_mic;
                    existing.route_phone_output = track.route.phone_output;
                    existing.active = true;
                } else {
                    merged_device_tracks.push(SavedDeviceTrack {
                        device_id: dev.id.clone(),
                        gain: track.gain,
                        muted: track.muted,
                        solo: track.solo,
                        monitoring: track.monitoring,
                        route_virtual_mic: track.route.virtual_mic,
                        route_phone_output: track.route.phone_output,
                        active: true,
                    });
                }
            } else if let Some(existing) = merged_device_tracks
                .iter_mut()
                .find(|s| s.device_id == dev.id)
            {
                existing.active = false;
            }
        }

        AppSettings {
            schema_version: self.last_saved_settings.schema_version,
            general: GeneralSettings {
                device_name: self.ui.custom_device_name.trim().to_string(),
                launch_at_startup: self.ui.launch_at_startup,
                theme: self.ui.theme_preset.as_str().to_string(),
                language: self.ui.language_choice.as_str().to_string(),
                font_family: self.ui.font_family.clone(),
                service_port: self.ui.preferred_service_port,
                allow_remote_control: self.ui.allow_remote_control,
                ui_scale_pct: self.ui.ui_scale_pct,
                close_to_tray: self.ui.close_to_tray,
                encrypted_transport: self.ui.encrypted_transport,
                force_controller_denoise: self.ui.force_controller_denoise,
                virtual_mic_backend: self.ui.virtual_mic_backend.as_str().to_string(),
                vbcable_guide_dismissed: self.ui.vbcable_guide_dismissed,
                device_icon_overrides: self
                    .ui
                    .device_icon_overrides
                    .iter()
                    .map(|(id, kind)| (id.clone(), kind.as_str().to_string()))
                    .collect(),
            },
            window: WindowLayoutSettings {
                x: self.window_x,
                y: self.window_y,
                width: self.window_width,
                height: self.window_height,
                maximized: self.window_maximized,
                sidebar_width: self.sidebar_size.size_dp,
                inspector_width: self.inspector_size.size_dp,
                mixer_height: self.mixer_height.size_dp,
                sidebar_override: self.sidebar_override,
                inspector_override: self.inspector_override,
                show_video_stage: self.ui.show_video_stage,
            },
            mixer: MixerSettings {
                active_tab: MixerSettings::tab_as_str(self.ui.active_mixer_tab),
                master_gain: self.ui.master_bus.gain,
                master_muted: self.ui.master_bus.muted,
                master_local_enabled: self.ui.master_bus.local_enabled,
                master_remote_enabled: self.ui.master_bus.remote_enabled,
                master_limiter_enabled: self.ui.master_bus.limiter_enabled,
                master_sample_rate_khz: self.ui.master_bus.sample_rate_khz,
                master_stream_bitrate_kbps: self.ui.master_bus.stream_bitrate_kbps,
                master_output_buffer_ms: self.ui.master_bus.output_buffer_ms,
                master_sync_offset_ms: self.ui.master_bus.sync_offset_ms,
                vmic_enabled: self.ui.vmic_enabled,
                vcam_enabled: self.ui.vcam_enabled,
                selected_device_id: self.selected_device_id.clone(),
                master_output_device_id: None,
                master_output_device_ids: self.ui.master_output_device_ids.clone(),
                enabled_local_output_device_ids: {
                    let mut ids: Vec<String> = self
                        .ui
                        .enabled_local_output_device_ids
                        .iter()
                        .cloned()
                        .collect();
                    ids.sort();
                    ids
                },
                selected_remote_output_device_ids: self.ui.audio_streaming_target_ids.clone(),
                enabled_remote_output_device_ids: {
                    let mut ids: Vec<String> = self
                        .ui
                        .enabled_remote_output_device_ids
                        .iter()
                        .cloned()
                        .collect();
                    ids.sort();
                    ids
                },
                output_routes_filter: MixerSettings::output_routes_filter_as_str(
                    self.ui.output_routes_filter,
                ),
                sidebar_tab: MixerSettings::sidebar_tab_as_str(self.ui.active_sidebar_tab),
                saved_apps: merged_apps,
                saved_device_tracks: merged_device_tracks,
            },
            video: VideoUserSettings {
                rotation_deg: self.ui.rotation_deg,
                flip_h: self.ui.flip_h,
                flip_v: self.ui.flip_v,
                show_grid: self.ui.show_grid,
                brightness: self.ui.brightness,
                contrast: self.ui.contrast,
                zoom_tenths: self.ui.zoom_tenths,
                lens_index: self.ui.lens_index,
                resolution_index: self.ui.resolution_index,
                fps_index: self.ui.fps_index,
                codec_index: self.ui.codec_index,
                video_decoder_adapter: self.ui.video_decoder_adapter.clone(),
                video_pip_position: self.ui.video_pip_position.as_str().to_string(),
            },
        }
    }

    fn maybe_schedule_settings_save(&mut self, cx: &mut Context<Self>) {
        if self.active_resize.is_some() || self.active_fader_drag.is_some() {
            return;
        }
        let current = self.build_settings_snapshot();
        if current == self.last_saved_settings {
            self.settings_dirty_since = None;
            return;
        }
        let now = Instant::now();
        let dirty_since = *self.settings_dirty_since.get_or_insert(now);
        if now.duration_since(dirty_since) < Duration::from_millis(400) {
            return;
        }
        self.saved_capture_apps = current.mixer.saved_apps.clone();
        self.last_saved_settings = current.clone();
        self.settings_dirty_since = None;
        let store = self.settings_store.clone();
        cx.background_executor()
            .spawn(async move {
                let _ = store.save(&current);
            })
            .detach();
    }

    /// Smoothly animates the left sidebar between collapsed (56px rail) and expanded states.
    pub(crate) fn set_sidebar_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        self.sidebar_override = Some(expanded);
        if expanded && self.last_breakpoint == LayoutBreakpoint::Compact {
            self.inspector_override = Some(false);
        }
        self.sidebar_anim_gen = self.sidebar_anim_gen.wrapping_add(1);
        let gen_id = self.sidebar_anim_gen;
        let start_val = self.sidebar_expand_progress;
        let target_val = if expanded { 1.0f32 } else { 0.0f32 };
        let duration = Duration::from_millis(180);
        let started_at = Instant::now();

        cx.spawn(async move |this, cx| {
            loop {
                let t =
                    (started_at.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - t).powi(3);
                let current = start_val + (target_val - start_val) * eased;

                let keep_going = this.update(cx, |view, cx| {
                    if view.sidebar_anim_gen != gen_id {
                        return false;
                    }
                    view.sidebar_expand_progress = if t >= 1.0 { target_val } else { current };
                    cx.notify();
                    t < 1.0
                });

                match keep_going {
                    Ok(true) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                    }
                    _ => break,
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Smoothly animates the pull-down capture drawer at ~60 FPS using cubic ease-out.
    pub(crate) fn set_capture_drawer_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.ui.show_capture_source_popover == open {
            return;
        }
        self.ui.show_capture_source_popover = open;
        if open {
            self.refresh_capturable_apps_async(cx);
        }

        self.capture_drawer_anim_gen = self.capture_drawer_anim_gen.wrapping_add(1);
        let gen_id = self.capture_drawer_anim_gen;
        let start_val = self.ui.capture_drawer_progress;
        let target_val = if open { 1.0f32 } else { 0.0f32 };
        let duration = Duration::from_millis(180);
        let started_at = Instant::now();

        cx.spawn(async move |this, cx| {
            loop {
                let t =
                    (started_at.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - t).powi(3);
                let current = start_val + (target_val - start_val) * eased;

                let keep_going = this.update(cx, |view, cx| {
                    if view.capture_drawer_anim_gen != gen_id {
                        return false;
                    }
                    view.ui.capture_drawer_progress = if t >= 1.0 { target_val } else { current };
                    cx.notify();
                    t < 1.0
                });

                match keep_going {
                    Ok(true) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                    }
                    _ => return,
                }
            }
        })
        .detach();
    }

    /// Toggles a [`Select`] dropdown with smooth ~60 FPS open (`ease-out`, 160 ms)
    /// and close (`ease-in`, 120 ms) animations.
    pub(crate) fn toggle_select_animated(&mut self, select_id: &str, cx: &mut Context<Self>) {
        if self.ui.open_select_id.as_deref() == Some(select_id) {
            self.close_select_animated(cx);
            return;
        }
        let start_val = if self.ui.rendered_select_id.as_deref() == Some(select_id) {
            self.ui.select_open_progress
        } else {
            0.0
        };
        self.ui.open_select_id = Some(select_id.to_string());
        self.ui.rendered_select_id = Some(select_id.to_string());
        self.ui.select_open_progress = start_val;
        self.animate_select_progress(start_val, 1.0, Duration::from_millis(160), true, cx);
    }

    /// Smoothly collapses the currently open [`Select`] dropdown and unmounts it once finished.
    pub(crate) fn close_select_animated(&mut self, cx: &mut Context<Self>) {
        if self.ui.open_select_id.is_none() && self.ui.rendered_select_id.is_none() {
            return;
        }
        self.ui.open_select_id = None;
        let start_val = self.ui.select_open_progress;
        if self.ui.rendered_select_id.is_none() || start_val <= 0.005 {
            self.select_anim_gen = self.select_anim_gen.wrapping_add(1);
            self.ui.close_select_immediate();
            cx.notify();
            return;
        }
        self.animate_select_progress(start_val, 0.0, Duration::from_millis(120), false, cx);
    }

    fn animate_select_progress(
        &mut self,
        start_val: f32,
        target_val: f32,
        duration: Duration,
        ease_out: bool,
        cx: &mut Context<Self>,
    ) {
        self.select_anim_gen = self.select_anim_gen.wrapping_add(1);
        let gen_id = self.select_anim_gen;
        let started_at = Instant::now();
        cx.notify();

        cx.spawn(async move |this, cx| {
            loop {
                let t =
                    (started_at.elapsed().as_secs_f32() / duration.as_secs_f32()).clamp(0.0, 1.0);
                let eased = if ease_out {
                    1.0 - (1.0 - t).powi(3)
                } else {
                    t.powi(3)
                };
                let current = start_val + (target_val - start_val) * eased;

                let keep_going = this.update(cx, |view, cx| {
                    if view.select_anim_gen != gen_id {
                        return false;
                    }
                    if t >= 1.0 {
                        view.ui.select_open_progress = target_val;
                        if target_val <= 0.0 && view.ui.open_select_id.is_none() {
                            view.ui.rendered_select_id = None;
                        }
                    } else {
                        view.ui.select_open_progress = current;
                    }
                    cx.notify();
                    t < 1.0
                });

                match keep_going {
                    Ok(true) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await;
                    }
                    _ => return,
                }
            }
        })
        .detach();
    }

    /// Periodically probes persisted paired devices not currently seen via mDNS using
    /// non-blocking unicast QUIC `QueryState` (NDI Access Manager-style static peer liveness).
    /// Returns `true` when a probe cycle was triggered so TTL-based offline transitions refresh.
    pub(crate) fn maybe_probe_static_peers(&mut self) -> bool {
        const STATIC_PROBE_INTERVAL: Duration = Duration::from_secs(5);
        if self
            .last_static_probe_at
            .is_some_and(|t| t.elapsed() < STATIC_PROBE_INTERVAL)
        {
            return false;
        }
        self.last_static_probe_at = Some(Instant::now());

        let mdns_ids: std::collections::HashSet<&str> = self
            .discovery
            .live_peers()
            .iter()
            .map(|p| p.device_id.as_str())
            .collect();
        let probe_addrs: Vec<std::net::SocketAddr> = self
            .devices
            .iter()
            .filter(|d| !mdns_ids.contains(d.id.as_str()))
            .filter_map(|d| d.address.parse().ok())
            .collect();
        for addr in probe_addrs {
            self.audio.probe_static_peer(addr);
        }
        true
    }

    /// Computes and pushes NDI-inspired `TallyState` (`on_program` / `on_preview`) to each
    /// online paired peer strictly based on actual inbound media activity and active routing.
    pub(crate) fn sync_peer_tally_states(&mut self) {
        let any_solo = self.ui.any_solo();
        let video_live = self.ui.video_telemetry.active;
        let video_peer_id = self.ui.video_telemetry.peer_device_id.as_deref();
        let has_remote_targets = !self.ui.audio_streaming_target_ids.is_empty();

        let mut updates: Vec<(String, std::net::SocketAddr, TallyState)> = Vec::new();
        for dev in &self.devices {
            if !dev.is_online {
                self.last_sent_tally.remove(&dev.id);
                continue;
            }
            let receiving_audio = self.ui.is_receiving_audio_from(&dev.id);
            let track = self.ui.track(&dev.audio_source_id);
            let track_routed_to_output = track.is_some_and(|t| {
                let local_out = t.route.virtual_mic && !self.ui.master_bus.muted;
                let remote_out = t.route.phone_output && has_remote_targets;
                !t.muted && (!any_solo || t.solo) && (local_out || remote_out)
            });
            let track_monitoring = track.is_some_and(|t| !t.muted && t.monitoring);
            let receiving_video = video_live && video_peer_id == Some(dev.id.as_str());

            let desired = compute_peer_tally(
                receiving_audio,
                track_routed_to_output,
                track_monitoring,
                receiving_video,
                self.ui.show_video_stage,
                self.ui.vcam_enabled,
            );
            if self.last_sent_tally.get(&dev.id).copied() != Some(desired)
                && let Ok(addr) = dev.address.parse()
            {
                updates.push((dev.id.clone(), addr, desired));
            }
        }

        for (dev_id, addr, tally) in updates {
            self.last_sent_tally.insert(dev_id, tally);
            self.audio.send_tally(addr, tally);
        }
    }

    /// Keeps mixer membership and remote audio capture consistent: whenever a paired device
    /// is online AND already has its Input Track in the local mixer (e.g., restored at startup
    /// or reconnected after being offline), automatically activates its remote audio capture.
    pub(crate) fn sync_mixer_device_input_activation(&mut self) {
        let mut to_activate: Vec<(String, std::net::SocketAddr)> = Vec::new();
        for dev in &self.devices {
            let in_mixer = self.ui.has_track(&dev.audio_source_id);
            if !dev.is_online || !in_mixer {
                self.synced_mixer_input_peers.remove(&dev.id);
                continue;
            }
            if !self.synced_mixer_input_peers.contains(&dev.id)
                && let Ok(addr) = dev.address.parse()
            {
                to_activate.push((dev.id.clone(), addr));
            }
        }
        for (dev_id, addr) in to_activate {
            self.synced_mixer_input_peers.insert(dev_id.clone());
            self.audio
                .ensure_device_input_capture_active(&dev_id, addr, &self.ui);
        }
    }

    /// Drives NDI Zero-Idle video subscription (`SetVideoSubscription`) and rate-limited
    /// PLI keyframe recovery (`RequestKeyframe`) when preview opens or UDP frames drop.
    pub(crate) fn sync_video_subscription_and_pli(&mut self) {
        const PLI_MIN_INTERVAL: Duration = Duration::from_millis(500);

        let stage_consuming = self.ui.video_presentation_mode.is_visible()
            || (self.ui.vcam_enabled && self.active_video_device_id.is_some());
        let active_video_peer = self.ui.video_telemetry.peer_device_id.as_deref();
        let preferred_peer = self
            .active_video_device_id
            .as_deref()
            .or(active_video_peer)
            .or_else(|| {
                // A paused sender cannot identify itself with a frame when the stage reopens.
                let mut candidates = self
                    .devices
                    .iter()
                    .filter(|dev| dev.is_online && dev.has_camera);
                let candidate = candidates.next()?;
                candidates.next().is_none().then_some(candidate.id.as_str())
            });

        let mut sub_updates: Vec<(String, std::net::SocketAddr, bool)> = Vec::new();
        for dev in &self.devices {
            if !dev.is_online {
                self.last_sent_video_sub.remove(&dev.id);
                continue;
            }
            let is_video_source = dev.has_camera || active_video_peer == Some(dev.id.as_str());
            if !is_video_source {
                continue;
            }
            let want_active = stage_consuming && preferred_peer == Some(dev.id.as_str());
            if let Ok(addr) = dev.address.parse()
                && self.last_sent_video_sub.get(&dev.id).copied() != Some((addr, want_active))
            {
                sub_updates.push((dev.id.clone(), addr, want_active));
            }
        }
        for (dev_id, addr, active) in sub_updates {
            if !self.audio.send_video_subscription(addr, active) {
                continue;
            }
            self.last_sent_video_sub.insert(dev_id, (addr, active));
            if active && self.audio.request_video_keyframe(addr) {
                self.last_pli_sent_at = Some(Instant::now());
            }
        }

        // Automatic PLI on UDP packet/frame drops while actively viewing video.
        let current_dropped = self
            .ui
            .video_telemetry
            .frames_dropped
            .saturating_add(self.ui.video_telemetry.queue_dropped)
            .saturating_add(self.ui.video_telemetry.decode_errors);
        if !stage_consuming || current_dropped < self.last_video_dropped_frames {
            self.last_video_dropped_frames = current_dropped;
        } else if stage_consuming
            && self.ui.video_telemetry.active
            && current_dropped > self.last_video_dropped_frames
        {
            let cooldown_ok = self
                .last_pli_sent_at
                .is_none_or(|t| t.elapsed() >= PLI_MIN_INTERVAL);
            if cooldown_ok
                && let Some(peer_id) = active_video_peer
                && let Some(dev) = self.devices.iter().find(|d| d.id == peer_id && d.is_online)
                && let Ok(addr) = dev.address.parse()
                && self.audio.request_video_keyframe(addr)
            {
                self.last_video_dropped_frames = current_dropped;
                self.last_pli_sent_at = Some(Instant::now());
            }
        }
    }

    /// Switches mutually exclusive video preview presentation (`Hidden` / `Pip` / `StandaloneWindow`).
    /// Virtual camera output continues uninterrupted in the background regardless of this mode.
    pub(crate) fn set_video_presentation_mode(
        &mut self,
        mode: VideoPresentationMode,
        cx: &mut Context<Self>,
    ) {
        self.ui.video_presentation_mode = mode;
        self.ui.show_video_stage = mode.is_visible();
        if mode != VideoPresentationMode::Pip {
            self.ui.show_pip_position_picker = false;
        }

        if mode == VideoPresentationMode::StandaloneWindow {
            let already_open = self
                .cast_window_state
                .lock()
                .map(|g| g.is_open)
                .unwrap_or(false);
            self.push_cast_window_snapshot(true);
            if !already_open {
                let state = std::sync::Arc::clone(&self.cast_window_state);
                let is_portrait = self.ui.video_telemetry.height > self.ui.video_telemetry.width
                    && self.ui.video_telemetry.width > 0;
                let win_size = if is_portrait {
                    size(px(480.0), px(840.0))
                } else {
                    size(px(960.0), px(540.0))
                };
                let bounds = Bounds::centered(None, win_size, cx);
                let _ = cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        window_min_size: Some(size(px(360.0), px(240.0))),
                        window_background: WindowBackgroundAppearance::Opaque,
                        ..Default::default()
                    },
                    |window, cx| {
                        window.set_window_title("AirRelay 投屏");
                        cx.new(|cx| CastWindowView::new(state, window, cx))
                    },
                );
            }
        } else if let Ok(mut guard) = self.cast_window_state.lock() {
            guard.is_open = false;
            guard.current_image = None;
        }
    }

    fn push_cast_window_snapshot(&mut self, mark_open: bool) {
        let device_name = self
            .ui
            .video_telemetry
            .peer_device_id
            .as_deref()
            .or(self.active_video_device_id.as_deref())
            .and_then(|id| self.devices.iter().find(|d| d.id == id))
            .map(|d| d.name.clone())
            .unwrap_or_default();
        self.cast_frame_seq = self.cast_frame_seq.wrapping_add(1);
        if let Ok(mut guard) = self.cast_window_state.lock() {
            if mark_open {
                guard.is_open = true;
            }
            guard.theme = Theme::for_preset(self.ui.theme_preset);
            guard.device_name = device_name;
            guard.telemetry = self.ui.video_telemetry.clone();
            guard.vcam_enabled = self.ui.vcam_enabled;
            guard.scale_mode = self.ui.cast_scale_mode;
            guard.rotation_deg = self.ui.rotation_deg;
            guard.flip_h = self.ui.flip_h;
            guard.frame_seq = self.cast_frame_seq;
            guard.current_image = if self.ui.vcam_enabled {
                self.video.current_image()
            } else {
                None
            };
        }
    }

    fn sync_cast_window(&mut self, video_changed: bool, cx: &mut Context<Self>) -> bool {
        let actions = self
            .cast_window_state
            .lock()
            .map(|mut g| g.drain_actions())
            .unwrap_or_default();
        let changed = !actions.is_empty();
        for action in actions {
            match action {
                CastWindowAction::DockToPip => {
                    self.set_video_presentation_mode(VideoPresentationMode::Pip, cx);
                }
                CastWindowAction::Rotate90 => {
                    self.ui.rotation_deg = (self.ui.rotation_deg + 90) % 360;
                }
                CastWindowAction::ToggleFlipH => {
                    self.ui.flip_h = !self.ui.flip_h;
                    self.push_remote_video_config();
                }
                CastWindowAction::CycleScaleMode => {
                    self.ui.cast_scale_mode = self.ui.cast_scale_mode.next();
                }
                CastWindowAction::ClosedByUser => {
                    if self.ui.video_presentation_mode == VideoPresentationMode::StandaloneWindow {
                        self.set_video_presentation_mode(VideoPresentationMode::Hidden, cx);
                    }
                }
            }
        }
        if self.ui.video_presentation_mode == VideoPresentationMode::StandaloneWindow
            && (video_changed || changed)
        {
            self.push_cast_window_snapshot(false);
        }
        changed
    }

    pub(crate) fn effective_sidebar_visible(&self) -> bool {
        self.sidebar_override
            .unwrap_or(self.last_breakpoint == LayoutBreakpoint::Wide)
    }

    pub(crate) fn effective_inspector_visible(&self) -> bool {
        self.inspector_override
            .unwrap_or(self.last_breakpoint != LayoutBreakpoint::Compact)
    }

    fn dismiss_overlays(&mut self) {
        if self.ui.active_pairing.is_some() {
            self.pairing.reject_active(
                self.ui.language.text(localization::Message::PairCancelled),
                &mut self.ui,
            );
        }
        self.ui.device_context_menu = None;
        self.ui.active_device_properties_id = None;
        self.ui.pending_remove_device = None;
        self.ui.pending_rename_device = None;
        self.ui.show_add_device_popover = false;
        self.ui.show_capture_source_popover = false;
        self.ui.capture_drawer_progress = 0.0;
        self.ui.show_add_track_popover = false;
        self.ui.show_camera_drawer = false;
        self.ui.show_diagnostics_popover = false;
        self.ui.show_settings_modal = false;
        self.select_anim_gen = self.select_anim_gen.wrapping_add(1);
        self.ui.close_select_immediate();
        self.ui.focused_input_id = None;
        if self.last_breakpoint == LayoutBreakpoint::Compact {
            self.sidebar_override = Some(false);
        }
        if self.last_breakpoint != LayoutBreakpoint::Wide {
            self.inspector_override = Some(false);
        }
    }

    pub(crate) fn begin_device_pairing(&mut self, target: PairingTarget, cx: &mut Context<Self>) {
        self.ui.show_add_device_popover = false;
        self.pairing.begin_pairing(target, &mut self.ui);
        cx.notify();
    }

    pub(crate) fn begin_manual_address_pairing(&mut self, address: String, cx: &mut Context<Self>) {
        let trimmed = address.trim();
        let address = if let Ok(sock) = trimmed.parse::<std::net::SocketAddr>() {
            sock.to_string()
        } else if let Ok(ip) = trimmed.parse::<std::net::IpAddr>() {
            std::net::SocketAddr::new(ip, relay_protocol::discovery::DEFAULT_SERVICE_PORT)
                .to_string()
        } else {
            trimmed.to_string()
        };
        let normalized: String = address
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect();
        let device_id_str = format!("manual-{}", normalized.trim_matches('-'));
        if let Some(existing) = self
            .pairing
            .paired_devices()
            .iter()
            .find(|rec| rec.device_id.as_str() == device_id_str)
            .cloned()
        {
            self.ui.show_add_device_popover = false;
            self.add_paired_device(&existing);
            cx.notify();
            return;
        }
        let Ok(device_id) = DeviceId::new(device_id_str) else {
            return;
        };
        let target = PairingTarget {
            device_id,
            device_name: format!("手动设备 ({address})"),
            device_kind: relay_protocol::discovery::DeviceKind::Unknown,
            address,
            transport_badge: "直连".into(),
            has_camera: false,
        };
        self.begin_device_pairing(target, cx);
    }

    pub(crate) fn confirm_active_pairing(&mut self, cx: &mut Context<Self>) {
        if let Some(record) = self.pairing.confirm_active(&mut self.ui) {
            self.add_paired_device(&record);
            let paired_ids = self.ui.paired_device_ids.clone();
            self.audio.sync_allowed_peers(&paired_ids, &mut self.ui);
            self.video.sync_allowed_peers(&paired_ids);
        }
        cx.notify();
    }

    pub(crate) fn reject_active_pairing(&mut self, reason: &str, cx: &mut Context<Self>) {
        self.pairing.reject_active(reason, &mut self.ui);
        cx.notify();
    }

    fn update_fader_drag(&mut self, y: f32) -> bool {
        let Some(drag) = self.active_fader_drag.as_mut() else {
            return false;
        };
        let Some(next_gain) = drag.drag_gain_at_y(y) else {
            return false;
        };
        let target = drag.target.clone();
        match target {
            FaderTarget::Track(source_id) => {
                if let Some(track) = self.ui.track_mut(&source_id) {
                    track.gain = next_gain;
                    if next_gain > 0 {
                        track.muted = false;
                    }
                }
            }
            FaderTarget::MasterBus => {
                self.ui.master_bus.gain = next_gain;
                if next_gain > 0 {
                    self.ui.master_bus.muted = false;
                }
                self.audio.sync_playback_controls(&self.ui);
            }
        }
        true
    }

    fn handle_mouse_move(&mut self, event: &MouseMoveEvent) -> bool {
        if self.update_fader_drag(f32::from(event.position.y)) {
            return true;
        }
        let Some(drag) = self.active_resize else {
            return false;
        };
        match drag.target {
            ResizeTarget::Sidebar => {
                let delta = (f32::from(event.position.x) - drag.start_pos)
                    * self.ui.language.horizontal_sign();
                self.sidebar_size.set_size(drag.start_size + delta);
            }
            ResizeTarget::Inspector => {
                let delta = (drag.start_pos - f32::from(event.position.x))
                    * self.ui.language.horizontal_sign();
                self.inspector_size.set_size(drag.start_size + delta);
            }
            ResizeTarget::MixerHeight => {
                let delta = drag.start_pos - f32::from(event.position.y);
                self.mixer_height.set_size(drag.start_size + delta);
            }
        }
        true
    }
}

impl Drop for DesktopView {
    fn drop(&mut self) {
        let current = self.build_settings_snapshot();
        if current != self.last_saved_settings {
            let _ = self.settings_store.save(&current);
        }
    }
}

impl Render for DesktopView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = self.ui.language;
        self.capture_window_bounds(window.window_bounds());
        let ui_scale = (f32::from(self.ui.ui_scale_pct) / 100.0).clamp(0.9, 1.5);
        window.set_rem_size(px(16.0 * ui_scale));
        let viewport_width = f32::from(window.viewport_size().width) / ui_scale;
        let breakpoint = LayoutBreakpoint::from_width(viewport_width);
        if breakpoint != self.last_breakpoint {
            self.last_breakpoint = breakpoint;
            self.sidebar_override = None;
            self.inspector_override = None;
        }

        let mut sidebar_visible = self.effective_sidebar_visible();
        let inspector_visible = self.effective_inspector_visible();
        if breakpoint == LayoutBreakpoint::Compact && sidebar_visible && inspector_visible {
            sidebar_visible = false;
        }

        let theme = Theme::for_preset(self.ui.theme_preset);

        let sidebar_dragging = self
            .active_resize
            .is_some_and(|r| r.target == ResizeTarget::Sidebar);
        let inspector_dragging = self
            .active_resize
            .is_some_and(|r| r.target == ResizeTarget::Inspector);

        let sidebar_docked = breakpoint == LayoutBreakpoint::Wide && sidebar_visible;
        let sidebar_drawer = breakpoint != LayoutBreakpoint::Wide && sidebar_visible;
        self.video.drain_stale_images(window);
        let inspector_docked = breakpoint != LayoutBreakpoint::Compact && inspector_visible;
        let inspector_drawer = breakpoint == LayoutBreakpoint::Compact && inspector_visible;
        let any_drawer_open = sidebar_drawer || inspector_drawer;

        div()
            .id("airrelay-root")
            .relative()
            .role(Role::Application)
            .aria_label("AirRelay")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &NextFocus, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &PreviousFocus, window, cx| window.focus_prev(cx)))
            .on_action(cx.listener(|this, _: &DismissPanels, _, cx| {
                this.dismiss_overlays();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| {
                this.ui.ui_scale_pct = (this.ui.ui_scale_pct + 10).min(150);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| {
                this.ui.ui_scale_pct = this.ui.ui_scale_pct.saturating_sub(10).max(90);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| {
                this.ui.ui_scale_pct = 115;
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.ui.show_capture_source_popover {
                        this.set_capture_drawer_open(false, cx);
                    }
                    if this.ui.open_select_id.is_some() {
                        this.close_select_animated(cx);
                    }
                    if this.ui.show_add_track_popover {
                        this.ui.show_add_track_popover = false;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    if this.ui.show_add_track_popover {
                        this.ui.show_add_track_popover = false;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if this.handle_mouse_move(event) {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let cleared_resize = this.active_resize.take().is_some();
                    let cleared_fader = this.active_fader_drag.take().is_some();
                    if cleared_resize || cleared_fader {
                        cx.notify();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme.text_primary)
            .when(language.is_rtl(), |view| view.text_right())
            .font_family(if self.ui.font_family.trim().is_empty() {
                typography::FONT_SANS.to_string()
            } else {
                self.ui.font_family.clone()
            })
            .child(self.render_titlebar(theme, viewport_width, breakpoint, inspector_visible, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .reading_order(language)
                    .when(
                        breakpoint == LayoutBreakpoint::Wide
                            && (sidebar_docked || self.sidebar_expand_progress > 0.01),
                        |view| {
                            let p = self.sidebar_expand_progress.clamp(0.0, 1.0);
                            let animated_w = 56.0 + (self.sidebar_size.size_dp - 56.0) * p;
                            view.child(
                                div()
                                    .w(px(animated_w))
                                    .h_full()
                                    .min_h_0()
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .child(self.render_device_sidebar(theme, cx)),
                            )
                            .when(sidebar_docked && p >= 0.99, |row| {
                                row.child(
                                    ResizableHandle::new(
                                        "resize-sidebar",
                                        self.ui.language.text(localization::Message::ResizeSidebar),
                                        ResizableOrientation::Horizontal,
                                    )
                                    .active(sidebar_dragging)
                                    .on_mouse_down(cx.listener(
                                        |this, event: &gpui::MouseDownEvent, _, cx| {
                                            if event.click_count == 2 {
                                                this.sidebar_size.reset();
                                                this.active_resize = None;
                                            } else {
                                                this.active_resize = Some(ActiveResize {
                                                    target: ResizeTarget::Sidebar,
                                                    start_pos: f32::from(event.position.x),
                                                    start_size: this.sidebar_size.size_dp,
                                                });
                                            }
                                            cx.notify();
                                        },
                                    ))
                                    .render(theme),
                                )
                            })
                        },
                    )
                    .when(
                        breakpoint != LayoutBreakpoint::Wide
                            || (!sidebar_docked && self.sidebar_expand_progress <= 0.01),
                        |view| view.child(self.render_collapsed_device_rail(theme, cx)),
                    )
                    .child(self.render_workspace(theme, cx))
                    .when(inspector_docked, |view| {
                        view.child(
                            ResizableHandle::new(
                                "resize-inspector",
                                self.ui
                                    .language
                                    .text(localization::Message::ResizeInspector),
                                ResizableOrientation::Horizontal,
                            )
                            .active(inspector_dragging)
                            .on_mouse_down(cx.listener(
                                |this, event: &gpui::MouseDownEvent, _, cx| {
                                    if event.click_count == 2 {
                                        this.inspector_size.reset();
                                        this.active_resize = None;
                                    } else {
                                        this.active_resize = Some(ActiveResize {
                                            target: ResizeTarget::Inspector,
                                            start_pos: f32::from(event.position.x),
                                            start_size: this.inspector_size.size_dp,
                                        });
                                    }
                                    cx.notify();
                                },
                            ))
                            .render(theme),
                        )
                        .child(self.render_inspector(theme, cx))
                    })
                    .when(any_drawer_open, |view| {
                        view.child(
                            div()
                                .id("drawer-backdrop")
                                .occlude()
                                .absolute()
                                .inset_0()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.last_breakpoint != LayoutBreakpoint::Wide {
                                        this.sidebar_override = Some(false);
                                    }
                                    if this.last_breakpoint == LayoutBreakpoint::Compact {
                                        this.inspector_override = Some(false);
                                    }
                                    cx.notify();
                                })),
                        )
                    })
                    .when(sidebar_drawer, |view| {
                        let shadow_alpha = if self.ui.theme_preset == AppThemePreset::StudioLight {
                            0.14
                        } else {
                            0.42
                        };
                        view.child(
                            div()
                                .id("left-sidebar-drawer")
                                .occlude()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .inline_start(language)
                                .h_full()
                                .flex()
                                .flex_col()
                                .shadow(vec![
                                    BoxShadow {
                                        color: hsla(0.0, 0.0, 0.0, shadow_alpha),
                                        offset: point(
                                            px(8.0 * language.horizontal_sign()),
                                            px(0.0),
                                        ),
                                        blur_radius: px(24.0),
                                        spread_radius: px(0.0),
                                        inset: false,
                                    },
                                    BoxShadow {
                                        color: hsla(0.0, 0.0, 0.0, shadow_alpha * 0.5),
                                        offset: point(
                                            px(2.0 * language.horizontal_sign()),
                                            px(0.0),
                                        ),
                                        blur_radius: px(6.0),
                                        spread_radius: px(0.0),
                                        inset: false,
                                    },
                                ])
                                .child(self.render_device_sidebar(theme, cx)),
                        )
                    })
                    .when(inspector_drawer, |view| {
                        let shadow_alpha = if self.ui.theme_preset == AppThemePreset::StudioLight {
                            0.14
                        } else {
                            0.42
                        };
                        view.child(
                            div()
                                .id("right-inspector-drawer")
                                .occlude()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .inline_end(language)
                                .h_full()
                                .flex()
                                .flex_col()
                                .shadow(vec![
                                    BoxShadow {
                                        color: hsla(0.0, 0.0, 0.0, shadow_alpha),
                                        offset: point(
                                            px(-8.0 * language.horizontal_sign()),
                                            px(0.0),
                                        ),
                                        blur_radius: px(24.0),
                                        spread_radius: px(0.0),
                                        inset: false,
                                    },
                                    BoxShadow {
                                        color: hsla(0.0, 0.0, 0.0, shadow_alpha * 0.5),
                                        offset: point(
                                            px(-2.0 * language.horizontal_sign()),
                                            px(0.0),
                                        ),
                                        blur_radius: px(6.0),
                                        spread_radius: px(0.0),
                                        inset: false,
                                    },
                                ])
                                .child(self.render_inspector(theme, cx)),
                        )
                    })
                    .when_some(self.ui.device_context_menu.clone(), |view, menu| {
                        view.child(at_priority(
                            self.render_device_context_menu(&menu, theme, cx),
                            POPOVER_PRIORITY,
                        ))
                    })
                    .when_some(
                        self.ui.active_device_properties_id.clone(),
                        |view, dev_id| {
                            view.child(at_priority(
                                self.render_device_properties_modal(&dev_id, theme, cx),
                                MODAL_PRIORITY,
                            ))
                        },
                    )
                    .when_some(self.ui.pending_remove_device.clone(), |view, pending| {
                        view.child(at_priority(
                            self.render_remove_device_modal(&pending, theme, cx),
                            MODAL_PRIORITY,
                        ))
                    })
                    .when_some(self.ui.pending_rename_device.clone(), |view, pending| {
                        view.child(at_priority(
                            self.render_rename_device_modal(&pending, theme, cx),
                            MODAL_PRIORITY,
                        ))
                    })
                    .when_some(self.ui.active_pairing.clone(), |view, active_pairing| {
                        view.child(at_priority(
                            self.render_pairing_modal(&active_pairing, theme, cx),
                            MODAL_PRIORITY,
                        ))
                    })
                    .when(self.ui.show_vbcable_guide_modal, |view| {
                        view.child(at_priority(
                            self.render_vbcable_guide_modal(theme, cx),
                            MODAL_PRIORITY,
                        ))
                    })
                    .when(self.ui.show_settings_modal, |view| {
                        view.child(at_priority(
                            self.render_settings_modal(theme, cx),
                            MODAL_PRIORITY,
                        ))
                    }),
            )
            .child(self.render_status_bar(theme, cx))
            .when(self.ui.show_diagnostics_popover, |root| {
                root.child(at_priority(
                    self.render_diagnostics_popover(theme, cx),
                    POPOVER_PRIORITY,
                ))
            })
    }
}

struct TrayAppHost {
    view: Option<Entity<DesktopView>>,
    tray: Option<relay_windows::WindowsTray>,
}

impl Global for TrayAppHost {}

fn open_main_window_options(
    x: Option<f32>,
    y: Option<f32>,
    width: f32,
    height: f32,
    maximized: bool,
    cx: &App,
) -> WindowOptions {
    let saved_size = size(px(width), px(height));
    let bounds = match (x, y) {
        (Some(px_x), Some(px_y)) => Bounds::new(point(px(px_x), px(px_y)), saved_size),
        _ => Bounds::centered(None, saved_size, cx),
    };
    let window_bounds = if maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(size(
            px(layout::WINDOW_MIN_WIDTH),
            px(layout::WINDOW_MIN_HEIGHT),
        )),
        titlebar: None,
        window_background: WindowBackgroundAppearance::Blurred,
        ..Default::default()
    }
}

fn main() {
    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            cx.set_reduce_motion(relay_windows::prefers_reduced_motion());
            let tray = relay_windows::WindowsTray::create(titlebar::app_logo_png_bytes()).ok();
            cx.set_global(TrayAppHost { view: None, tray });

            cx.on_window_closed(|cx, _window_id| {
                if cx.windows().is_empty() {
                    let keep_in_tray = cx.try_global::<TrayAppHost>().is_some_and(|host| {
                        host.tray.is_some()
                            && host
                                .view
                                .as_ref()
                                .is_some_and(|v| v.read(cx).ui.close_to_tray)
                    });
                    if !keep_in_tray {
                        if cx.has_global::<TrayAppHost>() {
                            cx.global_mut::<TrayAppHost>().tray = None;
                        }
                        cx.quit();
                    }
                }
            })
            .detach();
            cx.bind_keys([
                KeyBinding::new("tab", NextFocus, None),
                KeyBinding::new("shift-tab", PreviousFocus, None),
                KeyBinding::new("escape", DismissPanels, None),
                KeyBinding::new("ctrl-=", ZoomIn, None),
                KeyBinding::new("ctrl-+", ZoomIn, None),
                KeyBinding::new("ctrl--", ZoomOut, None),
                KeyBinding::new("ctrl-0", ZoomReset, None),
            ]);
            let settings_store = JsonSettingsStore::new(settings::default_settings_path());
            let initial_settings = settings_store.load_or_default();
            let options = open_main_window_options(
                initial_settings.window.x,
                initial_settings.window.y,
                initial_settings.window.width,
                initial_settings.window.height,
                initial_settings.window.maximized,
                cx,
            );
            let handle = cx
                .open_window(options, |window, cx| {
                    cx.new(|cx| DesktopView::new(window, settings_store, initial_settings, cx))
                })
                .expect("failed to open desktop window");

            if let Ok(view_entity) = handle.entity(cx)
                && cx.has_global::<TrayAppHost>()
            {
                cx.global_mut::<TrayAppHost>().view = Some(view_entity);
            }

            // Poll system tray clicks & context menu events on the UI executor without blocking.
            cx.spawn(async move |cx| {
                let mut actions = Vec::with_capacity(4);
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    let should_exit = cx.update(|cx| {
                        actions.clear();
                        if let Some(host) = cx.try_global::<TrayAppHost>()
                            && let Some(tray) = host.tray.as_ref()
                        {
                            tray.poll_actions(&mut actions);
                        }
                        for action in actions.drain(..) {
                            match action {
                                relay_windows::TrayAction::ShowWindow => {
                                    if let Some(existing) = cx.windows().first().copied() {
                                        let _ = existing.update(cx, |_, window, _| {
                                            window.activate_window();
                                        });
                                        cx.activate(true);
                                    } else if let Some(view) =
                                        cx.try_global::<TrayAppHost>().and_then(|h| h.view.clone())
                                    {
                                        let (x, y, w, h, max, scale_pct) = {
                                            let v = view.read(cx);
                                            (
                                                v.window_x,
                                                v.window_y,
                                                v.window_width,
                                                v.window_height,
                                                v.window_maximized,
                                                v.ui.ui_scale_pct,
                                            )
                                        };
                                        let opts = open_main_window_options(x, y, w, h, max, cx);
                                        let _ = cx.open_window(opts, move |window, cx| {
                                            window.set_window_title("AirRelay");
                                            window.set_rem_size(px(
                                                16.0 * (f32::from(scale_pct) / 100.0)
                                            ));
                                            let focus = view.read(cx).focus_handle.clone();
                                            window.focus(&focus, cx);
                                            view
                                        });
                                        cx.activate(true);
                                    }
                                }
                                relay_windows::TrayAction::Quit => {
                                    if cx.has_global::<TrayAppHost>() {
                                        cx.global_mut::<TrayAppHost>().tray = None;
                                    }
                                    cx.quit();
                                    return true;
                                }
                            }
                        }
                        false
                    });
                    if should_exit {
                        return;
                    }
                }
            })
            .detach();

            cx.activate(true);
        });
}

/// Computes NDI-style tally feedback for a paired source peer strictly from actual inbound
/// media activity and active mixer/stage routing (pushing PC audio *to* a speaker peer or
/// merely having an idle/unfed track in the mixer never triggers ON AIR).
fn compute_peer_tally(
    receiving_audio_from_peer: bool,
    track_routed_to_output: bool,
    track_monitoring: bool,
    receiving_video_from_peer: bool,
    video_stage_visible: bool,
    vcam_enabled: bool,
) -> TallyState {
    let audio_on_program = receiving_audio_from_peer && track_routed_to_output;
    let video_on_program = receiving_video_from_peer && video_stage_visible && vcam_enabled;
    let on_program = audio_on_program || video_on_program;

    let audio_on_preview = !on_program && receiving_audio_from_peer && track_monitoring;
    let video_on_preview =
        !on_program && receiving_video_from_peer && video_stage_visible && !vcam_enabled;
    let on_preview = audio_on_preview || video_on_preview;

    TallyState {
        on_program,
        on_preview,
    }
}

#[cfg(test)]
mod tally_tests {
    use relay_protocol::control::TallyState;

    use super::compute_peer_tally;

    #[test]
    fn tally_requires_actual_inbound_media_and_ignores_idle_tracks() {
        // Track exists and is routed, but peer is NOT actually streaming audio -> Standby
        assert_eq!(
            compute_peer_tally(false, true, true, false, true, true),
            TallyState::default()
        );
        // Peer is streaming audio and routed to active output -> ON AIR (Program)
        assert_eq!(
            compute_peer_tally(true, true, false, false, false, false),
            TallyState {
                on_program: true,
                on_preview: false,
            }
        );
        // Peer is streaming audio, not routed to master output, only locally monitored -> PREVIEW
        assert_eq!(
            compute_peer_tally(true, false, true, false, false, false),
            TallyState {
                on_program: false,
                on_preview: true,
            }
        );
        // Peer is streaming video while stage visible & vcam enabled -> ON AIR
        assert_eq!(
            compute_peer_tally(false, false, false, true, true, true),
            TallyState {
                on_program: true,
                on_preview: false,
            }
        );
        // Peer is streaming video while stage hidden -> Standby
        assert_eq!(
            compute_peer_tally(false, false, false, true, false, true),
            TallyState::default()
        );
    }
}
