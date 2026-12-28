//! Remote Output Route selection, Master Bus remote gating, and QUIC outbound audio streaming.

use std::{net::SocketAddr, sync::mpsc};

use relay_core::audio::AudioConnectionStatus;

use crate::view_model::MediaUiState;

use super::{AudioBridge, MIXED_FRAME_QUEUE_CAPACITY};

impl AudioBridge {
    /// Returns whether `device_id` is currently selected/armed in Output Routes.
    pub fn is_sending_to(&self, device_id: &str) -> bool {
        self.selected_remote_targets.contains_key(device_id)
    }

    /// Hot-migrates a paired device's target address when mDNS discovers a new IP after a
    /// network switch, re-targeting any active outbound QUIC stream without user intervention.
    pub fn update_remote_target_address(
        &mut self,
        device_id: &str,
        new_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) {
        if let Some(slot) = self.selected_remote_targets.get_mut(device_id) {
            *slot = new_addr;
        }
        if let Some(&old_addr) = self.sending_targets.get(device_id)
            && old_addr != new_addr
        {
            self.activate_remote_stream_for_internal(device_id, new_addr, ui, true);
        }
    }

    /// Selects/adds `device_id` as a remote Output Track in Output Routes without
    /// immediately enabling it (user enables via the route's enable button, and Master Bus
    /// `remote_enabled` gates actual QUIC streaming).
    pub fn start_sending_to(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) {
        if !ui.paired_device_ids.iter().any(|id| id == device_id) {
            ui.audio_connection_status = AudioConnectionStatus::RejectedUnpaired;
            ui.audio_error = Some("未配对设备已拦截：仅允许向已配对设备推送音频".into());
            return;
        }

        self.selected_remote_targets
            .insert(device_id.to_string(), target_addr);
        if !ui
            .audio_streaming_target_ids
            .iter()
            .any(|id| id == device_id)
        {
            ui.audio_streaming_target_ids.push(device_id.to_string());
        }
        ui.audio_error = None;
    }

    /// Removes `device_id` from Selected Output Routes only if it is currently disabled
    /// (must be turned off via its enable button before clicking the device to deselect).
    pub fn deselect_remote_output_route(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if ui.is_remote_output_enabled(device_id) {
            return;
        }
        self.selected_remote_targets.remove(device_id);
        ui.audio_streaming_target_ids.retain(|id| id != device_id);
        ui.audio_error = None;
    }

    /// Enables or disables a remote Output Track while preserving its membership in
    /// Selected Output Routes when disabled.
    pub fn set_remote_output_route_enabled(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        enabled: bool,
        ui: &mut MediaUiState,
    ) {
        self.set_remote_output_route_enabled_internal(device_id, target_addr, enabled, ui, true);
    }

    pub(super) fn set_remote_output_route_enabled_internal(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        enabled: bool,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        if enabled {
            if !ui.paired_device_ids.iter().any(|id| id == device_id) {
                ui.audio_connection_status = AudioConnectionStatus::RejectedUnpaired;
                ui.audio_error = Some("未配对设备已拦截：仅允许向已配对设备推送音频".into());
                return;
            }
            self.selected_remote_targets
                .insert(device_id.to_string(), target_addr);
            if !ui
                .audio_streaming_target_ids
                .iter()
                .any(|id| id == device_id)
            {
                ui.audio_streaming_target_ids.push(device_id.to_string());
            }
            ui.enabled_remote_output_device_ids
                .insert(device_id.to_string());
            ui.audio_error = None;
            if ui.master_bus.remote_enabled {
                self.activate_remote_stream_for_internal(device_id, target_addr, ui, notify_peer);
            }
        } else {
            ui.enabled_remote_output_device_ids.remove(device_id);
            self.deactivate_remote_stream_for_internal(device_id, ui, notify_peer);
        }
    }

    /// Starts the actual QUIC outbound stream to `device_id` and notifies the peer `want_peer_play = true`.
    pub(super) fn activate_remote_stream_for(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
    ) -> bool {
        self.activate_remote_stream_for_internal(device_id, target_addr, ui, true)
    }

    /// Returns `true` when at least one local application capture OR remote device Input Track
    /// is present in the mixer, allowing Device A → PC Mixer → Device B forwarding without
    /// requiring a local Windows app to be selected.
    fn has_any_outbound_source(&self, ui: &MediaUiState) -> bool {
        !self.selected_apps.is_empty()
            || ui
                .mixer_tracks
                .iter()
                .any(|t| t.kind == crate::view_model::AudioSourceKind::PhoneMicrophone)
    }

    pub(super) fn activate_remote_stream_for_internal(
        &mut self,
        device_id: &str,
        target_addr: SocketAddr,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) -> bool {
        // Idempotent guard: never tear down & recreate an already-active identical stream
        // (avoids spurious mute/unmute flicker and bidirectional ApplyRole ping-pong).
        if self.sending_targets.get(device_id) == Some(&target_addr) {
            return true;
        }
        if self.sending_targets.contains_key(device_id) {
            self.deactivate_remote_stream_for_internal(device_id, ui, false);
        }

        if !self.has_any_outbound_source(ui) {
            ui.audio_error = Some("请先添加应用音源或设备输入轨，再开启远端推流".into());
            ui.show_capture_source_popover = true;
            return false;
        }

        if self.transport.is_none() {
            ui.audio_error = Some("QUIC 音频传输端口未就绪".into());
            return false;
        }

        if !self.selected_apps.is_empty() && self.active_mixer.is_none() {
            self.rebuild_live_mixer(ui);
            if self.active_mixer.is_none() {
                return false;
            }
        }

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(MIXED_FRAME_QUEUE_CAPACITY);
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.retain(|(id, _, _)| id != device_id);
            guard.push((device_id.to_string(), target_addr, tx));
        }

        if let Some(transport) = self.transport.as_ref()
            && let Err(err) = transport.start_sending_to(target_addr, rx)
        {
            if let Ok(mut guard) = self.quic_tx_slots.lock() {
                guard.retain(|(id, _, _)| id != device_id);
            }
            ui.audio_error = Some(err.to_string());
            return false;
        }

        self.sending_targets
            .insert(device_id.to_string(), target_addr);
        if notify_peer {
            let want_peer_send = Self::should_peer_keep_sending(ui, device_id);
            self.sync_remote_track_directions(target_addr, want_peer_send, true);
        }
        ui.audio_error = None;
        true
    }

    /// Stops the actual QUIC outbound stream to `device_id` without removing it from Output Routes.
    pub(super) fn deactivate_remote_stream_for_internal(
        &mut self,
        device_id: &str,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.retain(|(id, _, _)| id != device_id);
        }
        self.outbound_peer_last_seen.remove(device_id);
        ui.connected_outbound_audio_peers
            .retain(|id| id != device_id);
        if let Some(addr) = self.sending_targets.remove(device_id) {
            if let Some(transport) = self.transport.as_ref() {
                transport.stop_sending_to(addr);
            }
            if notify_peer {
                let want_peer_send = Self::should_peer_keep_sending(ui, device_id);
                self.sync_remote_track_directions(addr, want_peer_send, false);
            }
        }
        if self.sending_targets.is_empty() {
            ui.inbound_tally = relay_protocol::control::TallyState::default();
            if ui.incoming_audio_peers.is_empty() {
                ui.audio_connection_status = AudioConnectionStatus::Idle;
            }
        }
    }

    /// Master Bus remote switch: starts or stops actual QUIC streaming to all enabled
    /// Output Routes without altering which remote devices are selected or enabled.
    pub fn set_remote_master_enabled(&mut self, enabled: bool, ui: &mut MediaUiState) {
        if enabled {
            let targets: Vec<(String, SocketAddr)> = self
                .selected_remote_targets
                .iter()
                .filter(|(id, _)| ui.enabled_remote_output_device_ids.contains(*id))
                .map(|(id, addr)| (id.clone(), *addr))
                .collect();
            if targets.is_empty() {
                ui.master_bus.remote_enabled = true;
                ui.audio_error = None;
                return;
            }
            if !self.has_any_outbound_source(ui) {
                ui.master_bus.remote_enabled = false;
                ui.audio_error = Some("请先添加应用音源或设备输入轨，再开启远端推流".into());
                ui.show_capture_source_popover = true;
                return;
            }
            ui.master_bus.remote_enabled = true;
            for (dev_id, addr) in targets {
                self.activate_remote_stream_for(&dev_id, addr, ui);
            }
        } else {
            ui.master_bus.remote_enabled = false;
            if let Ok(mut guard) = self.quic_tx_slots.lock() {
                guard.clear();
            }
            if let Some(transport) = self.transport.as_ref() {
                transport.stop_sending();
            }
            self.outbound_peer_last_seen.clear();
            ui.connected_outbound_audio_peers.clear();
            let stopped_targets: Vec<(String, SocketAddr)> = self.sending_targets.drain().collect();
            for (dev_id, addr) in stopped_targets {
                let want_peer_send = Self::should_peer_keep_sending(ui, &dev_id);
                self.sync_remote_track_directions(addr, want_peer_send, false);
            }
            ui.inbound_tally = relay_protocol::control::TallyState::default();
            if ui.incoming_audio_peers.is_empty() {
                ui.audio_connection_status = AudioConnectionStatus::Idle;
            }
        }
    }

    /// Removes a single paired device from Output Routes and stops its active outbound stream if any.
    pub fn stop_sending_to(&mut self, device_id: &str, ui: &mut MediaUiState) {
        self.stop_sending_to_internal(device_id, ui, true);
    }

    pub(super) fn stop_sending_to_internal(
        &mut self,
        device_id: &str,
        ui: &mut MediaUiState,
        notify_peer: bool,
    ) {
        self.selected_remote_targets.remove(device_id);
        ui.audio_streaming_target_ids.retain(|id| id != device_id);
        ui.enabled_remote_output_device_ids.remove(device_id);
        self.deactivate_remote_stream_for_internal(device_id, ui, notify_peer);
    }

    /// Clears all selected remote Output Routes and stops all active outbound QUIC streams.
    pub fn stop_sending(&mut self, ui: &mut MediaUiState) {
        self.selected_remote_targets.clear();
        ui.audio_streaming_target_ids.clear();
        ui.enabled_remote_output_device_ids.clear();
        if let Ok(mut guard) = self.quic_tx_slots.lock() {
            guard.clear();
        }
        if let Some(transport) = self.transport.as_ref() {
            transport.stop_sending();
        }
        self.outbound_peer_last_seen.clear();
        ui.connected_outbound_audio_peers.clear();
        let stopped_targets: Vec<(String, SocketAddr)> = self.sending_targets.drain().collect();
        for (dev_id, addr) in stopped_targets {
            let want_peer_send = Self::should_peer_keep_sending(ui, &dev_id);
            self.sync_remote_track_directions(addr, want_peer_send, false);
        }
        ui.inbound_tally = relay_protocol::control::TallyState::default();
        if ui.incoming_audio_peers.is_empty() {
            ui.audio_connection_status = AudioConnectionStatus::Idle;
        }
    }

    /// Returns `true` only when `device_id` is both present as an Input Track in the local
    /// mixer AND actively streaming audio to this PC. Output Route actions (PC → Peer) use
    /// this unified predicate so starting/pausing outbound playback never re-opens a remote
    /// peer's microphone that the user has turned off.
    pub(super) fn should_peer_keep_sending(ui: &MediaUiState, device_id: &str) -> bool {
        let source_id = format!("{device_id}-mic");
        if !ui.has_track(&source_id) {
            return false;
        }
        if let Some(snap) = ui.remote_peer_states.get(device_id) {
            let peer_is_sending = snap.mic_enabled
                || snap.sending_to_device_id.is_some()
                || !snap.sending_to_device_ids.is_empty();
            if !peer_is_sending {
                return false;
            }
        }
        ui.is_receiving_audio_from(device_id)
    }
}
