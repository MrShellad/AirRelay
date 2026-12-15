//! Persistent desktop user configuration and window layout store.
//!
//! Stores non-secret UI layout (window bounds, maximized state, resizable panel
//! dimensions, sidebar/inspector toggles) and user preferences (mixer tab, master bus,
//! video controls, per-app capture list & volume/mute) in versioned JSON using atomic
//! write-then-rename.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    localization::LanguageChoice,
    theme::{AppThemePreset, layout},
    view_model::{
        CODEC_OPTIONS, FPS_OPTIONS, LENS_OPTIONS, MixerTab, OutputRoutesFilter, RESOLUTION_OPTIONS,
        SidebarTab,
    },
};

const CURRENT_SCHEMA_VERSION: u32 = 1;
const MAX_SAVED_WINDOW_EXTENT: f32 = 10_000.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub general: GeneralSettings,
    #[serde(default)]
    pub window: WindowLayoutSettings,
    #[serde(default)]
    pub mixer: MixerSettings,
    #[serde(default)]
    pub video: VideoUserSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            general: GeneralSettings::default(),
            window: WindowLayoutSettings::default(),
            mixer: MixerSettings::default(),
            video: VideoUserSettings::default(),
        }
    }
}

/// Host-level general preferences managed inside the Settings modal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GeneralSettings {
    /// Custom display name broadcast over LAN (`""` uses system hostname).
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub launch_at_startup: bool,
    #[serde(default = "default_theme_name")]
    pub theme: String,
    #[serde(default = "default_language_choice")]
    pub language: String,
    /// Installed UI font family name (`""` uses system default `Segoe UI`).
    #[serde(default)]
    pub font_family: String,
    #[serde(default = "default_service_port")]
    pub service_port: u16,
    #[serde(default = "default_true")]
    pub allow_remote_control: bool,
    #[serde(default = "default_ui_scale_pct")]
    pub ui_scale_pct: u16,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    /// Optional QUIC TLS 1.3 encryption for outbound LAN audio (`false` = fast plain LAN UDP).
    #[serde(default)]
    pub encrypted_transport: bool,
    /// When `false` (default), denoise executes strictly on the controlled sender peer and this
    /// host only acts as a remote switch. When `true`, this controller also runs local denoise DSP.
    #[serde(default)]
    pub force_controller_denoise: bool,
    /// Per-device custom refined icon overrides (`device_id` -> `"pc" | "mac" | "phone" | "pad"`).
    #[serde(default)]
    pub device_icon_overrides: BTreeMap<String, String>,
    /// Virtual microphone backend preference (`"auto" | "native_driver" | "third_party_bridge"`).
    #[serde(default = "default_virtual_mic_backend")]
    pub virtual_mic_backend: String,
    /// Whether the user has dismissed (or completed) the first-launch VB-Cable setup guide.
    #[serde(default)]
    pub vbcable_guide_dismissed: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            device_name: String::new(),
            launch_at_startup: false,
            theme: default_theme_name(),
            language: default_language_choice(),
            font_family: String::new(),
            service_port: default_service_port(),
            allow_remote_control: true,
            ui_scale_pct: default_ui_scale_pct(),
            close_to_tray: true,
            encrypted_transport: false,
            force_controller_denoise: false,
            device_icon_overrides: BTreeMap::new(),
            virtual_mic_backend: default_virtual_mic_backend(),
            vbcable_guide_dismissed: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowLayoutSettings {
    #[serde(default)]
    pub x: Option<f32>,
    #[serde(default)]
    pub y: Option<f32>,
    #[serde(default = "default_window_width")]
    pub width: f32,
    #[serde(default = "default_window_height")]
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    #[serde(default = "default_mixer_height")]
    pub mixer_height: f32,
    #[serde(default)]
    pub sidebar_override: Option<bool>,
    #[serde(default)]
    pub inspector_override: Option<bool>,
    #[serde(default)]
    pub show_video_stage: bool,
}

impl Default for WindowLayoutSettings {
    fn default() -> Self {
        Self {
            x: None,
            y: None,
            width: default_window_width(),
            height: default_window_height(),
            maximized: false,
            sidebar_width: default_sidebar_width(),
            inspector_width: default_inspector_width(),
            mixer_height: default_mixer_height(),
            sidebar_override: None,
            inspector_override: None,
            show_video_stage: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MixerSettings {
    #[serde(default = "default_mixer_tab")]
    pub active_tab: String,
    #[serde(default = "default_gain")]
    pub master_gain: u8,
    #[serde(default)]
    pub master_muted: bool,
    #[serde(default = "default_true")]
    pub master_local_enabled: bool,
    #[serde(default)]
    pub master_remote_enabled: bool,
    #[serde(default = "default_true")]
    pub master_limiter_enabled: bool,
    #[serde(default = "default_sample_rate_khz")]
    pub master_sample_rate_khz: u16,
    #[serde(default = "default_stream_bitrate_kbps")]
    pub master_stream_bitrate_kbps: u16,
    #[serde(default = "default_output_buffer_ms")]
    pub master_output_buffer_ms: u16,
    #[serde(default)]
    pub master_sync_offset_ms: i16,
    #[serde(default = "default_true")]
    pub vmic_enabled: bool,
    #[serde(default = "default_true")]
    pub vcam_enabled: bool,
    #[serde(default)]
    pub selected_device_id: Option<String>,
    #[serde(default, skip_serializing)]
    pub master_output_device_id: Option<String>,
    #[serde(default)]
    pub master_output_device_ids: Vec<String>,
    #[serde(default)]
    pub enabled_local_output_device_ids: Vec<String>,
    #[serde(default)]
    pub selected_remote_output_device_ids: Vec<String>,
    #[serde(default)]
    pub enabled_remote_output_device_ids: Vec<String>,
    #[serde(default)]
    pub output_routes_filter: String,
    #[serde(default)]
    pub sidebar_tab: String,
    #[serde(default)]
    pub saved_apps: Vec<SavedCaptureApp>,
    #[serde(default)]
    pub saved_device_tracks: Vec<SavedDeviceTrack>,
}

impl Default for MixerSettings {
    fn default() -> Self {
        Self {
            active_tab: default_mixer_tab(),
            master_gain: default_gain(),
            master_muted: false,
            master_local_enabled: true,
            master_remote_enabled: false,
            master_limiter_enabled: true,
            master_sample_rate_khz: default_sample_rate_khz(),
            master_stream_bitrate_kbps: default_stream_bitrate_kbps(),
            master_output_buffer_ms: default_output_buffer_ms(),
            master_sync_offset_ms: 0,
            vmic_enabled: true,
            vcam_enabled: true,
            selected_device_id: None,
            master_output_device_id: None,
            master_output_device_ids: Vec::new(),
            enabled_local_output_device_ids: Vec::new(),
            selected_remote_output_device_ids: Vec::new(),
            enabled_remote_output_device_ids: Vec::new(),
            output_routes_filter: String::new(),
            sidebar_tab: String::new(),
            saved_apps: Vec::new(),
            saved_device_tracks: Vec::new(),
        }
    }
}

impl MixerSettings {
    pub fn parsed_tab(&self) -> MixerTab {
        match self.active_tab.as_str() {
            "apps" => MixerTab::Apps,
            _ => MixerTab::Devices,
        }
    }

    pub fn tab_as_str(tab: MixerTab) -> String {
        match tab {
            MixerTab::Devices => "devices".into(),
            MixerTab::Apps => "apps".into(),
        }
    }

    pub fn parsed_output_routes_filter(&self) -> OutputRoutesFilter {
        match self.output_routes_filter.as_str() {
            "virtual_mic" => OutputRoutesFilter::VirtualMic,
            "local_audio" => OutputRoutesFilter::LocalAudio,
            "paired_devices" => OutputRoutesFilter::PairedDevices,
            _ => OutputRoutesFilter::Selected,
        }
    }

    pub fn output_routes_filter_as_str(filter: OutputRoutesFilter) -> String {
        match filter {
            OutputRoutesFilter::Selected => "selected".into(),
            OutputRoutesFilter::VirtualMic => "virtual_mic".into(),
            OutputRoutesFilter::LocalAudio => "local_audio".into(),
            OutputRoutesFilter::PairedDevices => "paired_devices".into(),
        }
    }

    pub fn parsed_sidebar_tab(&self) -> SidebarTab {
        match self.sidebar_tab.as_str() {
            "apps" => SidebarTab::AppSources,
            _ => SidebarTab::Devices,
        }
    }

    pub fn sidebar_tab_as_str(tab: SidebarTab) -> String {
        match tab {
            SidebarTab::Devices => "devices".into(),
            SidebarTab::AppSources => "apps".into(),
        }
    }
}

/// Saved per-application capture & mixer track preference keyed by lowercase executable name.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedCaptureApp {
    pub exe_name: String,
    #[serde(default = "default_gain")]
    pub gain: u8,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub monitoring: bool,
    #[serde(default = "default_true")]
    pub route_virtual_mic: bool,
    #[serde(default = "default_true")]
    pub route_phone_output: bool,
    #[serde(default = "default_true")]
    pub active: bool,
}

/// Saved per-paired-device mixer track preference keyed by canonical `device_id`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SavedDeviceTrack {
    pub device_id: String,
    #[serde(default = "default_gain")]
    pub gain: u8,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default)]
    pub monitoring: bool,
    #[serde(default = "default_true")]
    pub route_virtual_mic: bool,
    #[serde(default)]
    pub route_phone_output: bool,
    #[serde(default = "default_true")]
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoUserSettings {
    #[serde(default)]
    pub rotation_deg: u16,
    #[serde(default)]
    pub flip_h: bool,
    #[serde(default)]
    pub flip_v: bool,
    #[serde(default = "default_true")]
    pub show_grid: bool,
    #[serde(default = "default_hundred")]
    pub brightness: u16,
    #[serde(default = "default_hundred")]
    pub contrast: u16,
    #[serde(default = "default_ten")]
    pub zoom_tenths: u16,
    #[serde(default)]
    pub lens_index: usize,
    #[serde(default = "default_one")]
    pub resolution_index: usize,
    #[serde(default = "default_one")]
    pub fps_index: usize,
    #[serde(default)]
    pub codec_index: usize,
    #[serde(default = "default_video_decoder_adapter")]
    pub video_decoder_adapter: String,
    #[serde(default = "default_video_pip_position")]
    pub video_pip_position: String,
}

fn default_video_decoder_adapter() -> String {
    "auto".into()
}

fn default_video_pip_position() -> String {
    "bottom-right".into()
}

impl Default for VideoUserSettings {
    fn default() -> Self {
        Self {
            rotation_deg: 0,
            flip_h: false,
            flip_v: false,
            show_grid: true,
            brightness: 100,
            contrast: 100,
            zoom_tenths: 10,
            lens_index: 0,
            resolution_index: 1,
            fps_index: 1,
            codec_index: 0,
            video_decoder_adapter: default_video_decoder_adapter(),
            video_pip_position: default_video_pip_position(),
        }
    }
}

impl AppSettings {
    /// Clamps and sanitizes any out-of-range values loaded from disk.
    pub fn sanitize(mut self) -> Self {
        self.schema_version = CURRENT_SCHEMA_VERSION;
        self.general.device_name = self.general.device_name.trim().chars().take(48).collect();
        self.general.theme = AppThemePreset::from_str_lossy(&self.general.theme)
            .as_str()
            .to_string();
        self.general.language = LanguageChoice::from_str_lossy(&self.general.language)
            .as_str()
            .to_string();
        self.general.font_family = self.general.font_family.trim().chars().take(64).collect();
        if self.general.service_port != 0 && self.general.service_port < 1024 {
            self.general.service_port = default_service_port();
        }
        self.general.ui_scale_pct = self.general.ui_scale_pct.clamp(90, 150);
        self.window.width = sanitize_dim(
            self.window.width,
            layout::WINDOW_MIN_WIDTH,
            MAX_SAVED_WINDOW_EXTENT,
            layout::WINDOW_DEFAULT_WIDTH,
        );
        self.window.height = sanitize_dim(
            self.window.height,
            layout::WINDOW_MIN_HEIGHT,
            MAX_SAVED_WINDOW_EXTENT,
            layout::WINDOW_DEFAULT_HEIGHT,
        );
        self.window.x = self.window.x.filter(|v| {
            v.is_finite() && *v > -MAX_SAVED_WINDOW_EXTENT && *v < MAX_SAVED_WINDOW_EXTENT
        });
        self.window.y = self.window.y.filter(|v| {
            v.is_finite() && *v > -MAX_SAVED_WINDOW_EXTENT && *v < MAX_SAVED_WINDOW_EXTENT
        });
        self.window.sidebar_width = sanitize_dim(
            self.window.sidebar_width,
            layout::SIDEBAR_MIN_WIDTH,
            layout::SIDEBAR_MAX_WIDTH,
            layout::SIDEBAR_WIDTH,
        );
        self.window.inspector_width = sanitize_dim(
            self.window.inspector_width,
            layout::INSPECTOR_MIN_WIDTH,
            layout::INSPECTOR_MAX_WIDTH,
            layout::INSPECTOR_WIDTH,
        );
        self.window.mixer_height = sanitize_dim(self.window.mixer_height, 200.0, 460.0, 300.0);

        if self.mixer.master_output_device_ids.is_empty()
            && let Some(legacy_id) = self.mixer.master_output_device_id.take()
            && !legacy_id.trim().is_empty()
        {
            self.mixer.master_output_device_ids.push(legacy_id);
        }
        self.mixer.master_output_device_id = None;
        self.mixer.master_output_device_ids =
            dedup_non_empty(self.mixer.master_output_device_ids.clone());
        self.mixer.enabled_local_output_device_ids =
            dedup_non_empty(self.mixer.enabled_local_output_device_ids.clone());
        self.mixer
            .enabled_local_output_device_ids
            .retain(|id| self.mixer.master_output_device_ids.contains(id));
        self.mixer.enabled_local_output_device_ids.sort();
        self.mixer.selected_remote_output_device_ids =
            dedup_non_empty(self.mixer.selected_remote_output_device_ids.clone());
        self.mixer.enabled_remote_output_device_ids =
            dedup_non_empty(self.mixer.enabled_remote_output_device_ids.clone());
        self.mixer
            .enabled_remote_output_device_ids
            .retain(|id| self.mixer.selected_remote_output_device_ids.contains(id));
        self.mixer.enabled_remote_output_device_ids.sort();

        self.mixer.master_gain = self.mixer.master_gain.min(150);
        if self.mixer.master_sample_rate_khz != 44 && self.mixer.master_sample_rate_khz != 48 {
            self.mixer.master_sample_rate_khz = 48;
        }
        if !matches!(
            self.mixer.master_stream_bitrate_kbps,
            0 | 64 | 128 | 192 | 320 | relay_protocol::media::HIRES_PCM24_BITRATE_KBPS
        ) {
            self.mixer.master_stream_bitrate_kbps = default_stream_bitrate_kbps();
        }
        self.mixer.master_output_buffer_ms = self.mixer.master_output_buffer_ms.clamp(10, 60);
        self.mixer.master_sync_offset_ms = self.mixer.master_sync_offset_ms.clamp(-100, 200);
        for app in &mut self.mixer.saved_apps {
            app.exe_name = app.exe_name.trim().to_ascii_lowercase();
            app.gain = app.gain.min(150);
        }
        self.mixer.saved_apps.retain(|app| !app.exe_name.is_empty());
        for dev in &mut self.mixer.saved_device_tracks {
            dev.device_id = dev.device_id.trim().to_string();
            dev.gain = dev.gain.min(150);
        }
        self.mixer
            .saved_device_tracks
            .retain(|dev| !dev.device_id.is_empty());

        self.video.rotation_deg = (self.video.rotation_deg / 90 * 90) % 360;
        self.video.brightness = self.video.brightness.clamp(20, 200);
        self.video.contrast = self.video.contrast.clamp(20, 200);
        self.video.zoom_tenths = self.video.zoom_tenths.clamp(10, 30);
        self.video.lens_index = self.video.lens_index.min(LENS_OPTIONS.len() - 1);
        self.video.resolution_index = self
            .video
            .resolution_index
            .min(RESOLUTION_OPTIONS.len() - 1);
        self.video.fps_index = self.video.fps_index.min(FPS_OPTIONS.len() - 1);
        self.video.codec_index = self.video.codec_index.min(CODEC_OPTIONS.len() - 1);
        self
    }
}

/// Atomic JSON file store for `AppSettings`.
#[derive(Clone, Debug)]
pub struct JsonSettingsStore {
    path: PathBuf,
}

impl JsonSettingsStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load_or_default(&self) -> AppSettings {
        match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str::<AppSettings>(&text)
                .map(AppSettings::sanitize)
                .unwrap_or_default(),
            Err(_) => AppSettings::default(),
        }
    }

    pub fn save(&self, settings: &AppSettings) -> io::Result<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let serialized = serde_json::to_string_pretty(settings)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
        let tmp_path = temp_path_for(&self.path);

        let mut file = File::create(&tmp_path)?;
        file.write_all(serialized.as_bytes())?;
        file.sync_all()?;
        drop(file);

        fs::rename(&tmp_path, &self.path)?;
        Ok(())
    }
}

/// Exports a privacy-safe diagnostic JSON snapshot (`NFR-04`: contains only metadata & network
/// metrics, never raw media or credentials) to `%APPDATA%\AirRelay\diagnostics\`.
pub fn export_diagnostics_json(payload: &serde_json::Value) -> io::Result<PathBuf> {
    let dir = default_settings_path()
        .parent()
        .map(|p| p.join("diagnostics"))
        .unwrap_or_else(|| std::env::temp_dir().join("AirRelay").join("diagnostics"));
    fs::create_dir_all(&dir)?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!("airrelay-diag-{ts}.json"));
    let serialized = serde_json::to_string_pretty(payload)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    let mut file = File::create(&path)?;
    file.write_all(serialized.as_bytes())?;
    file.sync_all()?;
    Ok(path)
}

/// Resolves `%APPDATA%\AirRelay\settings.json`, respecting `AIRRELAY_DATA_DIR`.
pub fn default_settings_path() -> PathBuf {
    if let Ok(custom) = std::env::var("AIRRELAY_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("settings.json");
        }
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("AirRelay").join("settings.json")
}

fn dedup_non_empty(ids: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let trimmed = id.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn temp_path_for(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("settings.json");
    let tmp_name = format!("{file_name}.tmp.{}", std::process::id());
    path.with_file_name(tmp_name)
}

fn sanitize_dim(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

fn default_theme_name() -> String {
    AppThemePreset::ObsidianDark.as_str().to_string()
}

fn default_language_choice() -> String {
    LanguageChoice::SimplifiedChinese.as_str().to_string()
}

fn default_service_port() -> u16 {
    relay_protocol::discovery::DEFAULT_SERVICE_PORT
}

fn default_ui_scale_pct() -> u16 {
    115
}

fn default_virtual_mic_backend() -> String {
    relay_core::virtual_mic::VirtualMicBackendKind::Auto
        .as_str()
        .to_string()
}

fn default_window_width() -> f32 {
    layout::WINDOW_DEFAULT_WIDTH
}

fn default_window_height() -> f32 {
    layout::WINDOW_DEFAULT_HEIGHT
}

fn default_sidebar_width() -> f32 {
    layout::SIDEBAR_WIDTH
}

fn default_inspector_width() -> f32 {
    layout::INSPECTOR_WIDTH
}

fn default_mixer_height() -> f32 {
    300.0
}

fn default_mixer_tab() -> String {
    "devices".into()
}

fn default_gain() -> u8 {
    100
}

fn default_sample_rate_khz() -> u16 {
    48
}

fn default_stream_bitrate_kbps() -> u16 {
    128
}

fn default_output_buffer_ms() -> u16 {
    20
}

fn default_true() -> bool {
    true
}

fn default_hundred() -> u16 {
    100
}

fn default_ten() -> u16 {
    10
}

fn default_one() -> usize {
    1
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{AppSettings, JsonSettingsStore, SavedCaptureApp};

    fn unique_test_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir()
            .join(format!(
                "airrelay-settings-test-{}-{tag}",
                std::process::id()
            ))
            .join("settings.json")
    }

    #[test]
    fn missing_file_returns_defaults_and_save_round_trips() {
        let path = unique_test_path("roundtrip");
        let _ = fs::remove_file(&path);
        let store = JsonSettingsStore::new(&path);

        let initial = store.load_or_default();
        assert_eq!(initial, AppSettings::default());

        let mut custom = initial;
        custom.window.x = Some(120.0);
        custom.general.language = "en-US".into();
        custom.window.y = Some(80.0);
        custom.window.width = 1480.0;
        custom.window.height = 920.0;
        custom.window.sidebar_width = 310.0;
        custom.window.inspector_width = 340.0;
        custom.window.mixer_height = 280.0;
        custom.mixer.active_tab = "apps".into();
        custom.mixer.master_gain = 85;
        custom.mixer.master_muted = true;
        custom.mixer.saved_apps.push(SavedCaptureApp {
            exe_name: "Spotify.exe".into(),
            gain: 67,
            muted: false,
            solo: false,
            monitoring: false,
            route_virtual_mic: true,
            route_phone_output: false,
            active: true,
        });
        custom
            .mixer
            .saved_device_tracks
            .push(super::SavedDeviceTrack {
                device_id: "win-peer-1".into(),
                gain: 112,
                muted: false,
                solo: false,
                monitoring: true,
                route_virtual_mic: true,
                route_phone_output: true,
                active: true,
            });

        store.save(&custom).expect("save succeeds");
        let loaded = store.load_or_default();
        assert_eq!(loaded.window.x, Some(120.0));
        assert_eq!(loaded.general.language, "en-US");
        assert_eq!(loaded.window.width, 1480.0);
        assert_eq!(loaded.window.sidebar_width, 310.0);
        assert_eq!(loaded.window.mixer_height, 280.0);
        assert_eq!(loaded.mixer.active_tab, "apps");
        assert_eq!(loaded.mixer.master_gain, 85);
        assert!(loaded.mixer.master_muted);
        assert_eq!(loaded.mixer.saved_apps.len(), 1);
        assert_eq!(loaded.mixer.saved_apps[0].exe_name, "spotify.exe");
        assert_eq!(loaded.mixer.saved_apps[0].gain, 67);
        assert!(!loaded.mixer.saved_apps[0].route_phone_output);
        assert_eq!(loaded.mixer.saved_device_tracks.len(), 1);
        assert_eq!(loaded.mixer.saved_device_tracks[0].device_id, "win-peer-1");
        assert_eq!(loaded.mixer.saved_device_tracks[0].gain, 112);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn clamps_invalid_values_and_ignores_unknown_fields() {
        let path = unique_test_path("sanitize");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{
                "schema_version": 99,
                "future_flag": true,
                "window": { "width": 100.0, "height": 50.0, "sidebar_width": 999.0 },
                "mixer": { "master_gain": 250, "master_sample_rate_khz": 12 },
                "video": { "lens_index": 99, "brightness": 500 }
            }"#,
        )
        .unwrap();

        let store = JsonSettingsStore::new(&path);
        let loaded = store.load_or_default();
        assert_eq!(loaded.general.language, "zh-CN");
        assert_eq!(loaded.window.width, crate::theme::layout::WINDOW_MIN_WIDTH);
        assert_eq!(
            loaded.window.height,
            crate::theme::layout::WINDOW_MIN_HEIGHT
        );
        assert_eq!(
            loaded.window.sidebar_width,
            super::layout::SIDEBAR_MAX_WIDTH
        );
        assert_eq!(loaded.mixer.master_gain, 150);
        assert_eq!(loaded.mixer.master_sample_rate_khz, 48);
        assert_eq!(loaded.video.brightness, 200);
        assert_eq!(loaded.video.lens_index, 3);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
