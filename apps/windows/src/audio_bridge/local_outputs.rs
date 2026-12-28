//! Local Windows audio output device selection, WASAPI render sinks, and virtual microphone backend sync.

use std::sync::Arc;

use relay_core::{
    audio::AudioOutputDeviceEntry,
    virtual_mic::{VirtualMicBackendKind, VirtualMicSink},
};
use relay_windows::{NativeDriverVirtualMicSink, WasapiAudioPlayback, probe_virtual_mic_status};

use crate::view_model::MediaUiState;

use super::AudioBridge;

impl AudioBridge {
    /// Updates available Windows render output devices scanned on a background thread
    /// and opens any enabled output selections that are currently connected.
    pub fn apply_refreshed_output_devices(
        &mut self,
        devices: Vec<AudioOutputDeviceEntry>,
        ui: &mut MediaUiState,
    ) {
        ui.output_devices = devices;
        let desired: Vec<String> = ui
            .master_output_device_ids
            .iter()
            .filter(|id| ui.enabled_local_output_device_ids.contains(*id))
            .cloned()
            .collect();
        for id in desired {
            let is_present = ui.output_devices.iter().any(|d| d.id == id);
            let already_open = self
                .master_sinks_slot
                .lock()
                .map(|list| list.iter().any(|(open_id, _)| open_id == &id))
                .unwrap_or(false);
            if is_present && !already_open {
                self.open_master_output_sink(id, ui);
            }
        }
        self.sync_virtual_mic_backend(ui);

        // First-launch VB-Cable detection & auto-attach closure.
        let has_virtual_cable = ui.virtual_mic_status.bridge_device_count > 0;
        if has_virtual_cable {
            if ui.show_vbcable_guide_modal {
                ui.show_vbcable_guide_modal = false;
                ui.vbcable_guide_dismissed = true;
                let any_vmic_enabled = ui
                    .output_devices
                    .iter()
                    .any(|d| d.is_virtual && ui.is_local_output_enabled(&d.id));
                if !any_vmic_enabled
                    && let Some(first_vmic_id) = ui
                        .output_devices
                        .iter()
                        .find(|d| d.is_virtual)
                        .map(|d| d.id.clone())
                {
                    self.select_local_output_device(first_vmic_id.clone(), ui);
                    self.set_local_output_device_enabled(first_vmic_id, true, ui);
                }
                ui.settings_notice = Some("已检测到虚拟声卡并自动接入虚拟麦克风".into());
            }
        } else if !ui.vbcable_probe_completed && !ui.vbcable_guide_dismissed {
            ui.show_vbcable_guide_modal = true;
        }
        ui.vbcable_probe_completed = true;
    }

    /// Re-probes host virtual microphone drivers (native SysVAD IPC + third-party virtual cables),
    /// activates or releases the native IPC sink according to `ui.virtual_mic_backend`, and
    /// projects an immutable `VirtualMicStatusSnapshot` into `MediaUiState`.
    pub fn sync_virtual_mic_backend(&self, ui: &mut MediaUiState) {
        let effective_pref = if crate::view_model::SHOW_NATIVE_VMIC_UI {
            ui.virtual_mic_backend
        } else {
            VirtualMicBackendKind::ThirdPartyBridge
        };
        let wants_native = matches!(
            effective_pref,
            VirtualMicBackendKind::Auto | VirtualMicBackendKind::NativeDriver
        );
        if let Ok(mut slot) = self.native_vmic_sink.lock() {
            if wants_native {
                if slot.is_none()
                    && let Ok(native) = NativeDriverVirtualMicSink::open_default()
                {
                    *slot = Some(Arc::new(native));
                }
            } else if let Some(prev) = slot.take() {
                prev.stop();
            }
        }

        let active_bridge_names: Vec<String> = ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual && ui.is_local_output_enabled(&d.id))
            .map(|d| d.name.clone())
            .collect();

        let active_native = self
            .native_vmic_sink
            .lock()
            .ok()
            .and_then(|slot| slot.clone());
        ui.virtual_mic_status = probe_virtual_mic_status(
            effective_pref,
            &ui.output_devices,
            active_native.as_deref().map(|s| s as &dyn VirtualMicSink),
            &active_bridge_names,
        );
    }

    /// Adds a Windows audio output device to the Selected Output Routes list without
    /// immediately enabling its playback sink.
    pub fn select_local_output_device(&mut self, device_id: String, ui: &mut MediaUiState) {
        if !ui.master_output_device_ids.contains(&device_id) {
            ui.master_output_device_ids.push(device_id);
        }
        ui.audio_error = None;
    }

    /// Removes a Windows audio output device from the Selected Output Routes list only if
    /// it is currently disabled (must be turned off via its enable toggle first).
    pub fn deselect_local_output_device(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if ui.is_local_output_enabled(device_id) {
            return;
        }
        ui.master_output_device_ids.retain(|id| id != device_id);
        ui.audio_error = None;
    }

    /// Enables or disables a local Windows audio output device while preserving its
    /// membership in the Selected Output Routes list when disabled.
    pub fn set_local_output_device_enabled(
        &mut self,
        device_id: String,
        enabled: bool,
        ui: &mut MediaUiState,
    ) {
        if enabled {
            if !ui.master_output_device_ids.contains(&device_id) {
                ui.master_output_device_ids.push(device_id.clone());
            }
            let already_open = self
                .master_sinks_slot
                .lock()
                .map(|list| list.iter().any(|(open_id, _)| open_id == &device_id))
                .unwrap_or(false);
            if already_open {
                ui.enabled_local_output_device_ids.insert(device_id);
                ui.audio_error = None;
            } else {
                self.open_master_output_sink(device_id, ui);
            }
        } else {
            let removed_sink = self.master_sinks_slot.lock().ok().and_then(|mut list| {
                list.iter()
                    .position(|(id, _)| id == &device_id)
                    .map(|idx| list.remove(idx).1)
            });
            if let Some(sink) = removed_sink {
                sink.stop();
            }
            ui.enabled_local_output_device_ids.remove(&device_id);
            ui.audio_error = None;
        }
    }

    /// Toggles a Windows audio output device on/off in the multi-output Master Bus.
    pub fn toggle_master_output_device(&mut self, device_id: String, ui: &mut MediaUiState) {
        if ui.master_output_device_ids.contains(&device_id) {
            self.set_local_output_device_enabled(device_id.clone(), false, ui);
            ui.master_output_device_ids.retain(|id| id != &device_id);
            return;
        }
        self.set_local_output_device_enabled(device_id, true, ui);
    }

    /// Stops and clears active local Master Bus output sinks belonging to a specific category
    /// (`virtual_only = true` clears virtual microphones; `false` clears physical speakers/headphones).
    pub fn clear_master_output_devices_by_virtual(
        &mut self,
        virtual_only: bool,
        ui: &mut MediaUiState,
    ) {
        let target_ids: Vec<String> = ui
            .output_devices
            .iter()
            .filter(|d| d.is_virtual == virtual_only)
            .map(|d| d.id.clone())
            .collect();
        if let Ok(mut list) = self.master_sinks_slot.lock() {
            let mut idx = 0;
            while idx < list.len() {
                if target_ids.contains(&list[idx].0) {
                    let (_, sink) = list.remove(idx);
                    sink.stop();
                } else {
                    idx += 1;
                }
            }
        }
        ui.master_output_device_ids
            .retain(|id| !target_ids.contains(id));
        ui.enabled_local_output_device_ids
            .retain(|id| !target_ids.contains(id));
        ui.audio_error = None;
    }

    fn open_master_output_sink(&mut self, device_id: String, ui: &mut MediaUiState) {
        match WasapiAudioPlayback::start_on_device(Some(&device_id)) {
            Ok(sink) => {
                if let Ok(mut list) = self.master_sinks_slot.lock() {
                    list.push((device_id.clone(), Arc::new(sink)));
                }
                if !ui.master_output_device_ids.contains(&device_id) {
                    ui.master_output_device_ids.push(device_id.clone());
                }
                ui.enabled_local_output_device_ids.insert(device_id);
                ui.audio_error = None;
            }
            Err(err) => {
                ui.enabled_local_output_device_ids.remove(&device_id);
                ui.audio_error = Some(format!("无法打开输出音频设备：{err}"));
            }
        }
    }

    pub(super) fn set_single_output_device(
        &mut self,
        device_id: Option<String>,
        ui: &mut MediaUiState,
    ) {
        if let Ok(mut list) = self.master_sinks_slot.lock() {
            for (_, sink) in list.drain(..) {
                sink.stop();
            }
        }
        ui.master_output_device_ids.clear();
        if let Some(id) = device_id {
            ui.vmic_enabled = true;
            self.open_master_output_sink(id, ui);
        }
    }

    pub(super) fn ensure_default_playback_output_open(&mut self, ui: &mut MediaUiState) {
        ui.vmic_enabled = true;
        if !ui.master_output_device_ids.is_empty() {
            return;
        }
        let preferred = ui
            .output_devices
            .iter()
            .find(|d| d.is_default && !d.is_virtual)
            .or_else(|| ui.output_devices.iter().find(|d| !d.is_virtual))
            .or_else(|| ui.output_devices.first())
            .map(|d| d.id.clone());
        if let Some(id) = preferred {
            self.open_master_output_sink(id, ui);
        }
    }
}
