//! Application orchestration bridge between `relay-core` pairing state machine,
//! `relay-transport` OS CSPRNG code generator & TCP pairing signaling, and `MediaUiState`.
//!
//! GPUI components never generate random codes, open sockets, or mutate pairing credentials.

use std::{net::SocketAddr, path::PathBuf, time::Instant};

use relay_core::pairing::{
    PairedDeviceRecord, PairedDeviceStore, PairingCodeGenerator, PairingOutcome,
    PairingStateMachine, PairingTarget, PairingTransportEvent, PairingTransportPort,
};
use relay_protocol::{
    ProtocolVersion,
    discovery::{DEFAULT_SERVICE_PORT, DeviceId, DeviceKind},
    pairing::{DEFAULT_PAIRING_TTL_MS, PairingSignal, PeerFingerprint},
};
use relay_transport::{
    JsonPairedDeviceStore, LanPairingTransport, SystemPairingCodeGenerator,
    detect_local_transport_hint,
};

use crate::view_model::{ActivePairingView, MediaUiState};

/// Result of a non-blocking pairing transport poll tick.
#[derive(Default)]
pub struct PairingPollResult {
    pub changed: bool,
    pub newly_paired: Vec<PairedDeviceRecord>,
    pub remote_unpaired_ids: Vec<String>,
}

/// Application-layer coordinator for bidirectional first-time numeric comparison pairing.
pub struct PairingBridge {
    local_device_id: DeviceId,
    local_device_name: String,
    service_port: u16,
    state: PairingStateMachine,
    generator: SystemPairingCodeGenerator,
    transport: Option<LanPairingTransport>,
    store: Option<JsonPairedDeviceStore>,
    pending_events: Vec<PairingTransportEvent>,
    epoch: Instant,
}

impl PairingBridge {
    /// Starts the local TCP pairing listener on `preferred_port` (falling back across nearby ports)
    /// with optional persistent JSON device storage.
    pub fn start_with_identity_port_and_store(
        local_device_id: DeviceId,
        local_device_name: String,
        preferred_port: u16,
        store: Option<JsonPairedDeviceStore>,
    ) -> Self {
        let desired_port = if preferred_port >= 1024 {
            preferred_port
        } else {
            DEFAULT_SERVICE_PORT
        };
        let (transport, service_port) = match LanPairingTransport::bind_available(desired_port) {
            Ok(t) => {
                let port = t.listen_port();
                (Some(t), port)
            }
            Err(_) => (None, desired_port),
        };

        let mut state = PairingStateMachine::default();
        if let Some(store_ref) = store.as_ref()
            && let Ok(records) = store_ref.load()
        {
            state.load_paired_devices(records);
        }

        Self {
            local_device_id,
            local_device_name,
            service_port,
            state,
            generator: SystemPairingCodeGenerator::new(),
            transport,
            store,
            pending_events: Vec::with_capacity(16),
            epoch: Instant::now(),
        }
    }

    #[cfg(test)]
    pub fn start_with_identity(local_device_id: DeviceId, local_device_name: String) -> Self {
        Self::start_with_identity_port_and_store(
            local_device_id,
            local_device_name,
            DEFAULT_SERVICE_PORT,
            None,
        )
    }

    pub fn service_port(&self) -> u16 {
        self.service_port
    }

    pub fn local_device_id(&self) -> &DeviceId {
        &self.local_device_id
    }

    pub fn local_device_name(&self) -> &str {
        &self.local_device_name
    }

    pub fn paired_devices(&self) -> &[PairedDeviceRecord] {
        self.state.paired_devices()
    }

    fn persist_paired_devices(&self) {
        if let Some(store) = self.store.as_ref() {
            let _ = store.save(self.state.paired_devices());
        }
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    pub fn is_paired(&self, device_id: &str) -> bool {
        DeviceId::new(device_id)
            .map(|id| self.state.is_paired(&id))
            .unwrap_or(false)
    }

    /// Initiates a first-time pairing attempt, displays the 6-digit code locally, and
    /// transmits the pairing request over LAN TCP so the remote peer pops up the same code.
    pub fn begin_pairing(&mut self, target: PairingTarget, ui: &mut MediaUiState) {
        let pairing_id = self.generator.next_pairing_id();
        let code = self.generator.generate_code();
        let now_ms = self.now_ms();
        let target_addr: Option<SocketAddr> = target.address.parse().ok();

        self.state.begin_pairing(
            target.clone(),
            pairing_id,
            code,
            now_ms,
            DEFAULT_PAIRING_TTL_MS,
        );

        if let (Some(transport), Some(addr)) = (self.transport.as_ref(), target_addr) {
            let local_transport_badge = detect_local_transport_hint().badge_label().to_string();
            let signal = PairingSignal::Request {
                protocol_major: ProtocolVersion::CURRENT.major,
                protocol_minor: ProtocolVersion::CURRENT.minor,
                pairing_id: pairing_id.0,
                initiator_id: self.local_device_id.as_str().to_string(),
                initiator_name: self.local_device_name.clone(),
                initiator_kind: DeviceKind::WindowsDesktop.as_txt_value().to_string(),
                initiator_service_port: self.service_port,
                transport_badge: local_transport_badge,
                has_camera: false,
                code_digits: code.as_u32(),
            };
            let _ = transport.send_signal(addr, signal);
        }

        self.project_into(ui);
    }

    /// Records local acceptance ("接受") and sends the decision to the remote peer.
    /// Completes immediately if the remote peer has already accepted.
    pub fn confirm_active(&mut self, ui: &mut MediaUiState) -> Option<PairedDeviceRecord> {
        let active = self.state.active()?.clone();
        let pairing_id = active.pairing_id;
        let now_ms = self.now_ms();
        let my_fp = format!(
            "verified:{}:{}",
            self.local_device_id.as_str(),
            pairing_id.0
        );

        if let (Some(transport), Ok(addr)) = (
            self.transport.as_ref(),
            active.target.address.parse::<SocketAddr>(),
        ) {
            let local_transport_badge = detect_local_transport_hint().badge_label().to_string();
            let _ = transport.send_signal(
                addr,
                PairingSignal::Decision {
                    pairing_id: pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: DeviceKind::WindowsDesktop.as_txt_value().to_string(),
                    sender_transport_badge: Some(local_transport_badge),
                    accepted: true,
                    fingerprint: Some(my_fp),
                },
            );
            let record = self.state.confirm_local(pairing_id, now_ms);
            if record.is_some() {
                self.persist_paired_devices();
            }
            self.project_into(ui);
            record
        } else {
            self.state
                .reject(pairing_id, "对方地址无效或配对通道未就绪，需双方在线确认");
            self.project_into(ui);
            None
        }
    }

    /// Rejects the active pairing attempt ("拒绝") and notifies the remote peer so its modal closes.
    pub fn reject_active(&mut self, reason: &str, ui: &mut MediaUiState) {
        let Some(active) = self.state.active().cloned() else {
            return;
        };
        if let (Some(transport), Ok(addr)) = (
            self.transport.as_ref(),
            active.target.address.parse::<SocketAddr>(),
        ) {
            let _ = transport.send_signal(
                addr,
                PairingSignal::Decision {
                    pairing_id: active.pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: DeviceKind::WindowsDesktop.as_txt_value().to_string(),
                    sender_transport_badge: None,
                    accepted: false,
                    fingerprint: None,
                },
            );
        }
        self.state.reject(active.pairing_id, reason);
        self.project_into(ui);
    }

    /// Revokes an existing pairing record, notifies the remote peer if reachable, and persists.
    pub fn revoke_pairing(&mut self, device_id: &str, ui: &mut MediaUiState) {
        if let Ok(id) = DeviceId::new(device_id)
            && let Some(removed) = self.state.revoke_pairing(&id)
        {
            if let (Some(transport), Ok(addr)) = (
                self.transport.as_ref(),
                removed.address.parse::<SocketAddr>(),
            ) {
                let _ = transport.send_signal(
                    addr,
                    PairingSignal::Unpaired {
                        sender_id: self.local_device_id.as_str().to_string(),
                    },
                );
            }
            self.persist_paired_devices();
            self.project_into(ui);
        }
    }

    /// Renames a paired device (or clears alias when empty) and persists to JSON.
    /// Returns the resulting display name.
    pub fn rename_device(
        &mut self,
        device_id: &str,
        alias: &str,
        ui: &mut MediaUiState,
    ) -> Option<String> {
        let id = DeviceId::new(device_id).ok()?;
        let display_name = self
            .state
            .rename_paired_device(&id, Some(alias.to_string()))?
            .display_name()
            .to_string();
        self.persist_paired_devices();
        self.project_into(ui);
        Some(display_name)
    }

    /// Syncs a paired device's latest discovered IP/port/name into persistent storage while
    /// preserving any user-chosen custom alias. Returns the authoritative display name.
    pub fn sync_discovered_metadata(
        &mut self,
        device_id: &str,
        device_name: &str,
        device_kind: DeviceKind,
        address: &str,
        transport_badge: &str,
        has_camera: bool,
    ) -> Option<String> {
        let id = DeviceId::new(device_id).ok()?;
        if self.state.update_paired_metadata(
            &id,
            device_name,
            device_kind,
            address,
            transport_badge,
            has_camera,
        ) {
            self.persist_paired_devices();
        }
        self.state
            .paired_devices()
            .iter()
            .find(|rec| rec.device_id == id)
            .map(|rec| rec.display_name().to_string())
    }

    /// Polls incoming LAN pairing requests/decisions/unpair notices without blocking UI.
    pub fn poll_and_project(&mut self, ui: &mut MediaUiState) -> PairingPollResult {
        let now_ms = self.now_ms();
        let mut result = PairingPollResult {
            changed: self.state.tick(now_ms),
            newly_paired: Vec::new(),
            remote_unpaired_ids: Vec::new(),
        };

        if let Some(transport) = self.transport.as_ref() {
            self.pending_events.clear();
            transport.poll_events(&mut self.pending_events);
            for event in self.pending_events.drain(..) {
                result.changed = true;
                match event {
                    PairingTransportEvent::IncomingRequest {
                        pairing_id,
                        target,
                        code,
                    } => {
                        self.state.begin_pairing(
                            target,
                            pairing_id,
                            code,
                            now_ms,
                            DEFAULT_PAIRING_TTL_MS,
                        );
                    }
                    PairingTransportEvent::RemoteDecision {
                        pairing_id,
                        sender_id,
                        sender_name,
                        sender_kind,
                        sender_transport_badge,
                        accepted,
                        fingerprint,
                    } => {
                        self.state.resolve_active_peer_metadata(
                            pairing_id,
                            sender_id,
                            sender_name,
                            sender_kind,
                            sender_transport_badge,
                        );
                        if accepted {
                            let fp = fingerprint.unwrap_or_else(|| {
                                PeerFingerprint::new(format!("remote-verified:{}", pairing_id.0))
                                    .expect("static fingerprint is valid")
                            });
                            if let Some(record) = self.state.confirm_remote(pairing_id, fp, now_ms)
                            {
                                result.newly_paired.push(record);
                            }
                        } else {
                            self.state.reject(pairing_id, "对方已拒绝配对");
                        }
                    }
                    PairingTransportEvent::RemoteUnpaired { device_id } => {
                        if let Some(removed) = self.state.revoke_pairing(&device_id) {
                            result
                                .remote_unpaired_ids
                                .push(device_id.as_str().to_string());
                            ui.pairing_notice =
                                Some(format!("{} 已取消配对并从列表移除", removed.display_name()));
                        }
                    }
                    PairingTransportEvent::DeliveryFailed { pairing_id, reason } => {
                        self.state.reject(pairing_id, reason);
                        ui.show_add_device_popover = true;
                    }
                }
            }
        }

        if !result.newly_paired.is_empty() || !result.remote_unpaired_ids.is_empty() {
            self.persist_paired_devices();
        }
        if result.changed {
            let preserve_unpair_notice = !result.remote_unpaired_ids.is_empty();
            let notice = ui.pairing_notice.clone();
            self.project_into(ui);
            if preserve_unpair_notice {
                ui.pairing_notice = notice;
            }
        }
        result
    }

    /// Projects core pairing state into `MediaUiState`.
    pub fn project_into(&mut self, ui: &mut MediaUiState) {
        ui.active_pairing = self.state.active().map(|pending| ActivePairingView {
            device_name: pending.target.device_name.clone(),
            grouped_code: pending.code.display_grouped(),
            waiting_for_peer: pending.local_confirmed && !pending.remote_confirmed,
        });

        ui.paired_device_ids = self
            .state
            .paired_devices()
            .iter()
            .map(|rec| rec.device_id.as_str().to_string())
            .collect();

        ui.pairing_notice = match self.state.last_outcome() {
            Some(PairingOutcome::Paired { device_name, .. }) => {
                Some(format!("已完成与 {device_name} 的配对并加入来源池"))
            }
            Some(PairingOutcome::Rejected {
                device_name,
                reason,
            }) => Some(format!("与 {device_name} 的配对未完成：{reason}")),
            Some(PairingOutcome::Expired { device_name }) => {
                Some(format!("与 {device_name} 的配对请求已超时"))
            }
            None => None,
        };
    }
}

impl Drop for PairingBridge {
    fn drop(&mut self) {
        if let Some(transport) = self.transport.as_ref() {
            transport.stop();
        }
    }
}

/// Resolves the default user-scoped JSON store path (`%APPDATA%\AirRelay\paired_devices.json`).
/// Can be overridden via `AIRRELAY_DATA_DIR` for isolated multi-instance testing.
pub(crate) fn default_paired_devices_path() -> PathBuf {
    if let Ok(custom) = std::env::var("AIRRELAY_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("paired_devices.json");
        }
    }
    let base = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("AirRelay").join("paired_devices.json")
}

#[cfg(test)]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use relay_core::pairing::PairingTarget;
    use relay_protocol::discovery::{DeviceId, DeviceKind};

    use super::PairingBridge;
    use crate::view_model::MediaUiState;

    #[test]
    fn two_bridges_pair_bidirectionally_with_identical_six_digit_code() {
        let mut bridge_a =
            PairingBridge::start_with_identity(DeviceId::new("win-a").unwrap(), "PC A".into());
        let mut bridge_b =
            PairingBridge::start_with_identity(DeviceId::new("win-b").unwrap(), "PC B".into());
        let mut ui_a = MediaUiState::default();
        let mut ui_b = MediaUiState::default();

        let target_b = PairingTarget {
            device_id: DeviceId::new("win-b").unwrap(),
            device_name: "PC B".into(),
            device_kind: DeviceKind::WindowsDesktop,
            address: format!("127.0.0.1:{}", bridge_b.service_port()),
            transport_badge: "有线局域网".into(),
            has_camera: false,
        };

        bridge_a.begin_pairing(target_b, &mut ui_a);
        let code_a = ui_a
            .active_pairing
            .as_ref()
            .expect("A should show modal")
            .grouped_code
            .clone();

        // Poll B until incoming pairing request arrives with the exact same 6-digit code.
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && ui_b.active_pairing.is_none() {
            let _ = bridge_b.poll_and_project(&mut ui_b);
            thread::sleep(Duration::from_millis(20));
        }
        let code_b = ui_b
            .active_pairing
            .as_ref()
            .expect("B should pop up modal with matching code")
            .grouped_code
            .clone();
        assert_eq!(code_a, code_b);

        // A accepts first -> waits for B.
        assert!(bridge_a.confirm_active(&mut ui_a).is_none());
        assert!(ui_a.active_pairing.as_ref().unwrap().waiting_for_peer);

        // B accepts as well; whichever arrives second (local confirm or A's RemoteDecision) completes B.
        let mut b_paired = bridge_b.confirm_active(&mut ui_b);
        let b_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < b_deadline && b_paired.is_none() {
            let mut poll = bridge_b.poll_and_project(&mut ui_b);
            if let Some(rec) = poll.newly_paired.pop() {
                b_paired = Some(rec);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(b_paired.is_some());
        assert!(ui_b.active_pairing.is_none());
        assert!(bridge_b.is_paired("win-a"));

        // Poll A so A receives B's acceptance -> A completes too.
        let a_deadline = Instant::now() + Duration::from_secs(2);
        let mut a_paired = Vec::new();
        while Instant::now() < a_deadline && a_paired.is_empty() {
            let poll = bridge_a.poll_and_project(&mut ui_a);
            a_paired.extend(poll.newly_paired);
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(a_paired.len(), 1);
        assert!(ui_a.active_pairing.is_none());
        assert!(bridge_a.is_paired("win-b"));

        // A revokes pairing -> B receives RemoteUnpaired and revokes A too.
        bridge_a.revoke_pairing("win-b", &mut ui_a);
        assert!(!bridge_a.is_paired("win-b"));

        let unpair_deadline = Instant::now() + Duration::from_secs(2);
        let mut b_unpaired = Vec::new();
        while Instant::now() < unpair_deadline && b_unpaired.is_empty() {
            let poll = bridge_b.poll_and_project(&mut ui_b);
            b_unpaired.extend(poll.remote_unpaired_ids);
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(b_unpaired, vec!["win-a".to_string()]);
        assert!(!bridge_b.is_paired("win-a"));
    }

    #[test]
    fn two_pcs_manual_pair_stream_opus_and_revoke_end_to_end() {
        use std::{
            net::{IpAddr, Ipv4Addr, SocketAddr},
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
                mpsc,
            },
        };

        use relay_core::audio::{AudioConnectionStatus, AudioPlaybackSink};
        use relay_protocol::media::{AudioCodec, DEFAULT_CHANNELS, PCM_SAMPLES_PER_CHANNEL};
        use relay_transport::QuinnAudioTransport;

        struct CountingSink(AtomicUsize);
        impl AudioPlaybackSink for CountingSink {
            fn push_interleaved_stereo(&self, samples: &[f32]) -> bool {
                self.0.fetch_add(samples.len(), Ordering::Relaxed);
                true
            }
            fn set_gain(&self, _gain: f32) {}
            fn set_muted(&self, _muted: bool) {}
        }

        let id_a = DeviceId::new("win-a-real").unwrap();
        let id_b = DeviceId::new("win-b-real").unwrap();
        let mut bridge_a = PairingBridge::start_with_identity(id_a.clone(), "PC A".into());
        let mut bridge_b = PairingBridge::start_with_identity(id_b.clone(), "PC B".into());
        let mut ui_a = MediaUiState::default();
        let mut ui_b = MediaUiState::default();

        // 1. PC A initiates pairing via manual IP:Port with a placeholder manual-* DeviceId.
        let manual_target = PairingTarget {
            device_id: DeviceId::new("manual-127-0-0-1").unwrap(),
            device_name: "手动设备".into(),
            device_kind: DeviceKind::Unknown,
            address: format!("127.0.0.1:{}", bridge_b.service_port()),
            transport_badge: "手动直连".into(),
            has_camera: false,
        };
        bridge_a.begin_pairing(manual_target, &mut ui_a);

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && ui_b.active_pairing.is_none() {
            bridge_b.poll_and_project(&mut ui_b);
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            ui_a.active_pairing.as_ref().unwrap().grouped_code,
            ui_b.active_pairing.as_ref().unwrap().grouped_code
        );

        let _ = bridge_a.confirm_active(&mut ui_a);
        let _ = bridge_b.confirm_active(&mut ui_b);
        let pair_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < pair_deadline
            && (!bridge_a.is_paired("win-b-real") || !bridge_b.is_paired("win-a-real"))
        {
            bridge_a.poll_and_project(&mut ui_a);
            bridge_b.poll_and_project(&mut ui_b);
            thread::sleep(Duration::from_millis(20));
        }
        // PC A must have resolved PC B's canonical DeviceId ("win-b-real") from Decision!
        assert!(bridge_a.is_paired("win-b-real"));
        assert!(bridge_b.is_paired("win-a-real"));

        // 2. Start QUIC audio endpoints seeded with each side's paired allowlist and stream Opus.
        let sink_b = Arc::new(CountingSink(AtomicUsize::new(0)));
        let audio_a = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            id_a,
            bridge_a
                .paired_devices()
                .iter()
                .map(|r| r.device_id.clone())
                .collect(),
            None,
        )
        .expect("audio A");
        let audio_b = QuinnAudioTransport::start_on(
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
            id_b,
            bridge_b
                .paired_devices()
                .iter()
                .map(|r| r.device_id.clone())
                .collect(),
            Some(Arc::clone(&sink_b) as Arc<dyn AudioPlaybackSink>),
        )
        .expect("audio B");

        let (tx, rx) = mpsc::sync_channel::<Vec<f32>>(32);
        audio_a
            .start_sending(audio_b.local_addr(), rx)
            .expect("start_sending");
        let frame_len = PCM_SAMPLES_PER_CHANNEL * usize::from(DEFAULT_CHANNELS);
        for _ in 0..15 {
            let _ = tx.send(vec![0.35f32; frame_len]);
            thread::sleep(Duration::from_millis(5));
        }

        let mut b_telemetry = Vec::new();
        let stream_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < stream_deadline {
            audio_b.poll_telemetry(&mut b_telemetry);
            if b_telemetry.iter().any(|u| {
                u.is_incoming
                    && u.peer_device_id.as_deref() == Some("win-a-real")
                    && u.status
                        == AudioConnectionStatus::Connected {
                            codec: AudioCodec::Opus,
                        }
            }) && sink_b.0.load(Ordering::Relaxed) >= frame_len * 5
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(sink_b.0.load(Ordering::Relaxed) >= frame_len * 5);
        assert!(b_telemetry.iter().any(|u| {
            u.is_incoming
                && u.peer_device_id.as_deref() == Some("win-a-real")
                && u.status
                    == AudioConnectionStatus::Connected {
                        codec: AudioCodec::Opus,
                    }
        }));
        audio_a.stop_sending();

        // 3. PC A unpairs PC B -> PC B syncs allowlist -> subsequent audio stream is rejected.
        bridge_a.revoke_pairing("win-b-real", &mut ui_a);
        let revoke_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < revoke_deadline && bridge_b.is_paired("win-a-real") {
            bridge_b.poll_and_project(&mut ui_b);
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!bridge_b.is_paired("win-a-real"));
        audio_b.set_allowed_peers(
            bridge_b
                .paired_devices()
                .iter()
                .map(|r| r.device_id.as_str().to_string()),
        );

        let (tx2, rx2) = mpsc::sync_channel::<Vec<f32>>(8);
        audio_a
            .start_sending(audio_b.local_addr(), rx2)
            .expect("retry sending after unpair");
        let _ = tx2.send(vec![0.35f32; frame_len]);
        let mut a_telemetry = Vec::new();
        let reject_deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < reject_deadline {
            audio_a.poll_telemetry(&mut a_telemetry);
            if a_telemetry
                .iter()
                .any(|u| u.status == AudioConnectionStatus::RejectedUnpaired)
            {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            a_telemetry
                .iter()
                .any(|u| u.status == AudioConnectionStatus::RejectedUnpaired),
            "unpaired PC A must be rejected on subsequent audio attempt"
        );

        audio_a.stop();
        audio_b.stop();
    }
}
