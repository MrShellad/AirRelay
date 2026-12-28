//! Whitelisted Windows application audio capture, native icon caching, and live multi-app mixer rebuild.

use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};

use gpui::{Image, ImageFormat};
use relay_core::audio::{AudioCaptureTarget, AudioProcessEntry};

use crate::view_model::{AudioSourceEntry, AudioSourceKind, MediaUiState, MixerTab};

use super::{ActiveMultiAppMixer, AudioBridge};

impl AudioBridge {
    /// Rebuilds the live multi-app WASAPI capture + mixer pipeline whenever `selected_apps` changes.
    pub(super) fn rebuild_live_mixer(&mut self, ui: &mut MediaUiState) {
        if let Some(mut prev) = self.active_mixer.take() {
            prev.stop();
        }
        self.mixer_active.store(false, Ordering::Release);
        if self.selected_apps.is_empty() {
            if !self.sending_targets.is_empty() {
                self.stop_sending(ui);
            }
            if self.test_tone_enabled.load(Ordering::Acquire) {
                self.spawn_standalone_test_tone();
            }
            return;
        }
        // Stop standalone test tone thread because the live mixer now sums it on the single 1.0x clock.
        if let Some(stop) = self.standalone_tone_stop.take() {
            stop.store(true, Ordering::Release);
        }
        self.remote_peer_mixer.drain_reset_all();
        match ActiveMultiAppMixer::start(
            &self.selected_apps,
            ui,
            Arc::clone(&self.quic_tx_slots),
            Arc::clone(&self.master_sinks_slot),
            Arc::clone(&self.native_vmic_sink),
            self.playback.clone(),
            Arc::clone(&self.remote_peer_mixer),
            Arc::clone(&self.test_tone_enabled),
            Arc::clone(&self.ping_trigger),
            Arc::clone(&self.outbound_denoise_level),
        ) {
            Ok(mixer) => {
                self.active_mixer = Some(mixer);
                self.mixer_active.store(true, Ordering::Release);
                ui.audio_error = None;
            }
            Err(err) => {
                ui.audio_error = Some(err);
            }
        }
    }

    /// Applies a background-scanned application list and caches decoded native PNG icons
    /// for O(1) rendering without ever blocking the UI thread.
    pub fn apply_refreshed_applications(
        &mut self,
        apps: Vec<AudioProcessEntry>,
        ui: &mut MediaUiState,
    ) {
        let mut next_icons = HashMap::with_capacity(apps.len());
        for app in &apps {
            if let Some(existing) = self.native_icons.get(&app.pid) {
                next_icons.insert(app.pid, Arc::clone(existing));
            } else if let Some(png_bytes) = app.icon_png.clone() {
                next_icons.insert(
                    app.pid,
                    Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes)),
                );
            }
        }
        for target in &self.selected_apps {
            if let AudioCaptureTarget::Application { pid, .. } = target
                && !next_icons.contains_key(pid)
                && let Some(existing) = self.native_icons.get(pid)
            {
                next_icons.insert(*pid, Arc::clone(existing));
            }
        }
        self.native_icons = next_icons;
        ui.capturable_apps = apps;
    }

    pub fn native_icon_for_pid(&self, pid: u32) -> Option<Arc<Image>> {
        self.native_icons.get(&pid).cloned()
    }

    /// Toggles an application audio source: clicking once adds it to capture + mixer,
    /// clicking again cancels capture and removes its mixer track.
    pub fn toggle_capture_app(&mut self, pid: u32, app_name: String, ui: &mut MediaUiState) {
        let source_id = format!("app-{pid}");
        if let Some(pos) = self.selected_apps.iter().position(
            |target| matches!(target, AudioCaptureTarget::Application { pid: p, .. } if *p == pid),
        ) {
            self.selected_apps.remove(pos);
            ui.remove_audio_source(&source_id);
        } else {
            self.selected_apps.push(AudioCaptureTarget::Application {
                pid,
                app_name: app_name.clone(),
            });
            if !ui.audio_sources.iter().any(|s| s.source_id == source_id) {
                ui.audio_sources.push(AudioSourceEntry {
                    source_id: source_id.clone(),
                    device_name: app_name,
                    source_label: "应用音源".into(),
                    kind: AudioSourceKind::DesktopLoopback,
                    base_level_l: 0.0,
                    base_level_r: 0.0,
                });
            }
            ui.add_audio_source_by_id(&source_id);
            ui.active_mixer_tab = MixerTab::Apps;
        }

        ui.selected_capture_apps = self.selected_apps.clone();
        ui.audio_error = None;
        self.rebuild_live_mixer(ui);
    }
}
