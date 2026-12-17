//! Low-frequency audio telemetry aggregation, mixer control synchronization, and UI ViewModel projection.

use std::time::Instant;

use relay_core::audio::{AudioConnectionStatus, AudioPlaybackSink, AudioTelemetryUpdate};

use crate::view_model::{AudioPipelineDebug, AudioSourceKind, MediaUiState};

use super::{
    ActiveMultiAppMixer, AudioBridge, METER_SILENCE_FLOOR, OUTBOUND_LIVENESS_TIMEOUT,
    TELEMETRY_STALE_TIMEOUT,
};

impl AudioBridge {
    /// Applies UI master/monitoring, solo, mono-sum, streaming bitrate, and per-app gain/mute controls atomically.
    pub fn sync_playback_controls(&self, ui: &MediaUiState) {
        if let Some(transport) = self.transport.as_ref() {
            transport.set_target_bitrate_bps(u32::from(ui.master_bus.stream_bitrate_kbps) * 1_000);
            transport.set_encrypted_transport(ui.encrypted_transport);
        }
        if let Some(mixer) = self.active_mixer.as_ref() {
            mixer.sync_controls(ui);
        }
        self.remote_peer_mixer.sync_from_ui(ui);
        let buffer_ms = ui.master_bus.output_buffer_ms;
        if let Ok(list) = self.master_sinks_slot.try_lock() {
            for (_, sink) in list.iter() {
                sink.set_prebuffer_ms(buffer_ms);
            }
        }
        let Some(playback) = self.playback.as_ref() else {
            return;
        };
        let any_solo = ui.any_solo();
        let any_monitoring = ui
            .mixer_tracks
            .iter()
            .any(|t| t.monitoring && !t.muted && (!any_solo || t.solo));
        let should_mute = !any_monitoring || ui.master_bus.muted;
        let master_gain = f32::from(ui.master_bus.gain) / 100.0;
        playback.set_prebuffer_ms(buffer_ms);
        playback.set_muted(should_mute);
        playback.set_gain(master_gain);
    }

    /// Polls rate-limited audio telemetry and projects real levels/metrics into `MediaUiState`.
    /// Returns `true` if any visible audio state changed.
    pub fn poll_and_project(&mut self, ui: &mut MediaUiState) -> bool {
        let mut changed = self.poll_and_handle_remote_control(ui);

        if let Some(mixer) = self.active_mixer.as_ref() {
            for track in &mut ui.mixer_tracks {
                if let Some(lvl) = mixer.level_for(&track.source_id)
                    && (track.base_level_l - lvl).abs() > METER_SILENCE_FLOOR
                {
                    track.base_level_l = lvl;
                    track.base_level_r = lvl;
                    changed = true;
                }
            }
        }

        let (cap_frames, cap_disc, cap_drop, mix_out) = self
            .active_mixer
            .as_ref()
            .map(ActiveMultiAppMixer::debug_totals)
            .unwrap_or((0, 0, 0, 0));
        let (pb_fill_ms, pb_underrun, pb_rebuf, pb_over) = self
            .master_sinks_slot
            .try_lock()
            .ok()
            .map(|list| {
                let mut fill = 0u32;
                let mut und = 0u64;
                let mut rebuf = 0u64;
                let mut over = 0u64;
                for (_, sink) in list.iter() {
                    let s = sink.debug_stats();
                    fill = fill.max(s.ring_fill_ms);
                    und += s.underrun_samples;
                    rebuf += s.rebuffer_count;
                    over += s.overflow_count;
                }
                (fill, und, rebuf, over)
            })
            .unwrap_or((0, 0, 0, 0));
        let stream_dbg = self
            .transport
            .as_ref()
            .map(|t| t.debug_stats())
            .unwrap_or_default();
        let remote_mix_dbg = self.remote_peer_mixer.debug_stats();
        let next_debug = AudioPipelineDebug {
            capture_frames: cap_frames,
            capture_discontinuities: cap_disc,
            capture_dropped: cap_drop,
            mixer_frames_out: mix_out,
            playback_ring_fill_ms: pb_fill_ms,
            playback_underrun_samples: pb_underrun,
            playback_rebuffer_count: pb_rebuf,
            playback_overflow_count: pb_over,
            remote_mix_fill_ms: remote_mix_dbg.fill_ms,
            remote_mix_underruns: remote_mix_dbg.underruns,
            remote_mix_trims: remote_mix_dbg.trims,
            remote_mix_overflows: remote_mix_dbg.overflows,
            tx_clipped_samples: stream_dbg.tx_clipped_samples,
            rx_clipped_samples: stream_dbg.rx_clipped_samples,
            decode_errors: stream_dbg.decode_errors,
            plc_frames: stream_dbg.plc_frames,
            out_of_order_drops: stream_dbg.out_of_order_drops,
        };
        if ui.pipeline_debug != next_debug {
            ui.pipeline_debug = next_debug;
            if ui.show_diagnostics_popover
                || ui.inspector_panel_tab == crate::view_model::InspectorPanelTab::RemoteDevice
            {
                changed = true;
            }
        }
        if let Ok(mut guard) = self.ping_result_slot.try_lock()
            && let Some(status) = guard.take()
        {
            ui.latency_ping_status = status;
            changed = true;
        }

        let Some(transport) = self.transport.as_ref() else {
            return changed;
        };
        self.pending_telemetry.clear();
        transport.poll_telemetry(&mut self.pending_telemetry);

        let now = Instant::now();
        let updates: Vec<AudioTelemetryUpdate> = self.pending_telemetry.drain(..).collect();
        if self.apply_telemetry_updates(updates, now, ui) {
            changed = true;
        }
        changed
    }

    pub(super) fn apply_telemetry_updates(
        &mut self,
        updates: Vec<AudioTelemetryUpdate>,
        now: Instant,
        ui: &mut MediaUiState,
    ) -> bool {
        let mut changed = false;
        let mut need_sync_controls = false;

        if !updates.is_empty() {
            self.last_telemetry_at = Some(now);
            changed = true;

            for update in updates {
                ui.audio_connection_status = update.status;
                if update.status == AudioConnectionStatus::RejectedUnpaired {
                    ui.audio_error = Some("对方未认可配对凭据，媒体流已被拦截".into());
                    let rejected_id = self
                        .sending_targets
                        .iter()
                        .find(|(_, addr)| **addr == update.peer_addr)
                        .map(|(id, _)| id.clone());
                    if let Some(id) = rejected_id {
                        self.stop_sending_to(&id, ui);
                    }
                }

                if !update.is_incoming {
                    let target_id = self
                        .sending_targets
                        .iter()
                        .find(|(_, addr)| **addr == update.peer_addr)
                        .map(|(id, _)| id.clone());
                    if let Some(peer_id) = target_id {
                        match update.status {
                            AudioConnectionStatus::Connected { .. }
                                if update.metrics.latency_ms.is_some() =>
                            {
                                self.outbound_peer_last_seen.insert(peer_id, now);
                            }
                            AudioConnectionStatus::Reconnecting { .. }
                            | AudioConnectionStatus::Connecting
                            | AudioConnectionStatus::RejectedUnpaired
                            | AudioConnectionStatus::Idle => {
                                self.outbound_peer_last_seen.remove(&peer_id);
                            }
                            _ => {}
                        }
                    }
                }

                if matches!(update.status, AudioConnectionStatus::Connected { .. }) {
                    ui.live_latency_ms = update.metrics.latency_ms;
                    if let Some(ms) = update.metrics.latency_ms {
                        ui.push_latency_sample(ms);
                    }
                    ui.live_bitrate_bps = update.metrics.bitrate_bps;
                    ui.live_packet_loss_ratio = update.metrics.packet_loss_ratio;
                    ui.live_buffer_depth_ms = update.metrics.buffer_depth_ms;
                    ui.live_packets_sent = update.metrics.packets_sent;
                    ui.live_packets_received = update.metrics.packets_received;
                    ui.live_packets_dropped = update.metrics.packets_dropped;

                    if update.is_incoming
                        && let Some(peer_id) = update.peer_device_id.as_deref()
                    {
                        self.incoming_peer_last_seen
                            .insert(peer_id.to_string(), now);
                        let in_disable_grace = self
                            .input_disable_grace
                            .get(peer_id)
                            .is_some_and(|deadline| now < *deadline);
                        if in_disable_grace {
                            self.auto_added_incoming_peers.insert(peer_id.to_string());
                        }
                        let source_id = format!("{peer_id}-mic");
                        if !ui.has_track(&source_id)
                            && self.auto_added_incoming_peers.insert(peer_id.to_string())
                            && ui.ensure_audio_source_track_silent(&source_id)
                        {
                            need_sync_controls = true;
                        }
                        for track in &mut ui.mixer_tracks {
                            if track.kind == AudioSourceKind::PhoneMicrophone
                                && track.source_id == source_id
                            {
                                track.base_level_l = update.level_l;
                                track.base_level_r = update.level_r;
                            }
                        }
                    }
                }
            }
        }

        // Expire each incoming peer independently so simultaneous devices never clobber each other.
        let mut expired_peers = Vec::new();
        self.incoming_peer_last_seen.retain(|peer_id, last_seen| {
            if now.saturating_duration_since(*last_seen) >= TELEMETRY_STALE_TIMEOUT {
                expired_peers.push(peer_id.clone());
                false
            } else {
                true
            }
        });
        if !expired_peers.is_empty() {
            for peer_id in &expired_peers {
                self.auto_added_incoming_peers.remove(peer_id);
                let source_id = format!("{peer_id}-mic");
                for track in &mut ui.mixer_tracks {
                    if track.kind == AudioSourceKind::PhoneMicrophone
                        && track.source_id == source_id
                    {
                        track.base_level_l = 0.0;
                        track.base_level_r = 0.0;
                    }
                }
            }
            changed = true;
        }
        self.input_disable_grace
            .retain(|_, deadline| now < *deadline);

        let mut active_peers: Vec<String> = self.incoming_peer_last_seen.keys().cloned().collect();
        active_peers.sort();
        if ui.incoming_audio_peers != active_peers {
            ui.incoming_audio_peers = active_peers;
            changed = true;
        }

        self.outbound_peer_last_seen.retain(|peer_id, last_seen| {
            self.sending_targets.contains_key(peer_id)
                && now.saturating_duration_since(*last_seen) < OUTBOUND_LIVENESS_TIMEOUT
        });
        let mut active_outbound: Vec<String> =
            self.outbound_peer_last_seen.keys().cloned().collect();
        active_outbound.sort();
        if ui.connected_outbound_audio_peers != active_outbound {
            ui.connected_outbound_audio_peers = active_outbound;
            changed = true;
        }

        if need_sync_controls {
            self.sync_playback_controls(ui);
        }

        // Clear aggregate live telemetry only when ALL streams (incoming + outbound) go silent.
        if let Some(last) = self.last_telemetry_at
            && now.saturating_duration_since(last) >= TELEMETRY_STALE_TIMEOUT
            && self.incoming_peer_last_seen.is_empty()
            && self.outbound_peer_last_seen.is_empty()
        {
            self.last_telemetry_at = None;
            ui.live_latency_ms = None;
            ui.latency_history_ms.clear();
            ui.live_bitrate_bps = None;
            ui.live_packet_loss_ratio = None;
            ui.live_buffer_depth_ms = None;
            return true;
        }

        changed
    }
}
