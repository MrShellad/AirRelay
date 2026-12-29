//! LAN/Bonjour peer discovery table, pairing state transitions, and paired-device persistence.

#![forbid(unsafe_code)]

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
};

use relay_core::pairing::{
    PairedDeviceStore, PairingCodeGenerator, PairingTarget, PairingTransportPort,
};
use relay_protocol::{
    ProtocolVersion,
    discovery::{
        DEFAULT_SERVICE_PORT, DeviceId, DeviceKind, DiscoveryAnnouncement, PeerCapabilities,
        TransportHint,
    },
    pairing::{DEFAULT_PAIRING_TTL_MS, PairingSignal},
};

use crate::engine::IosAudioEngine;

#[derive(Clone, Debug)]
pub(crate) struct DiscoveredPeerRecord {
    pub(crate) device_id: DeviceId,
    pub(crate) device_name: String,
    pub(crate) device_kind: DeviceKind,
    pub(crate) address: SocketAddr,
    pub(crate) transport_hint: TransportHint,
    pub(crate) protocol_version: ProtocolVersion,
    pub(crate) app_version: Option<String>,
    pub(crate) compatible: bool,
    pub(crate) capabilities: PeerCapabilities,
}

impl IosAudioEngine {
    pub(crate) fn persist_paired_devices(&self) {
        if let Some(store) = self.store.as_ref() {
            let _ = store.save(self.pairing_state.paired_devices());
        }
    }

    pub(crate) fn sync_allowed_peers(&self) {
        let allowed = self
            .pairing_state
            .paired_devices()
            .iter()
            .map(|rec| rec.device_id.as_str().to_string());
        self.audio_transport.set_allowed_peers(allowed);
    }

    pub(crate) fn bonjour_txt_records(&self) -> HashMap<String, String> {
        let announcement = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: self.local_device_id.clone(),
            device_name: self.local_device_name.clone(),
            device_kind: self.local_device_kind,
            listen_port: self.service_port,
            capabilities: PeerCapabilities::AUDIO_SEND
                .with(PeerCapabilities::AUDIO_RECV)
                .with(PeerCapabilities::VIDEO_SEND),
            transport_hint: self.transport_hint,
        };
        announcement
            .to_txt_records()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    }

    /// Parses Bonjour TXT metadata via `relay-protocol` and updates the discovered LAN peer table.
    pub fn upsert_discovered_peer(
        &mut self,
        host_ip: &str,
        port: u16,
        txt_records: &HashMap<String, String>,
    ) -> Result<(), String> {
        let ip: IpAddr = host_ip
            .trim()
            .parse()
            .map_err(|_| format!("无效的局域网 IP 地址：{host_ip}"))?;
        let announcement = DiscoveryAnnouncement::from_txt_records(
            port,
            txt_records.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        )
        .map_err(|err| format!("mDNS TXT 元数据无效：{err}"))?;

        if announcement.device_id == self.local_device_id {
            return Ok(());
        }

        let address = SocketAddr::new(ip, announcement.listen_port);
        let compatible = ProtocolVersion::CURRENT.is_compatible_with(announcement.protocol_version);

        let peer_id_str = announcement.device_id.as_str().to_string();
        // Never downgrade a previously resolved IPv4 LAN address to an IPv6-only mDNS update,
        // because Android/router IPv6 routing often rejects direct LAN IPv6 TCP with ENETUNREACH.
        let effective_addr = if ip.is_ipv6()
            && let Some(existing) = self.discovered.get(&peer_id_str)
            && existing.address.is_ipv4()
        {
            SocketAddr::new(existing.address.ip(), announcement.listen_port)
        } else {
            address
        };

        // Keep paired device IP/port fresh when Bonjour resolves an updated LAN endpoint.
        if self.pairing_state.update_paired_metadata(
            &announcement.device_id,
            &announcement.device_name,
            announcement.device_kind,
            &effective_addr.to_string(),
            announcement.transport_hint.badge_label(),
            announcement.capabilities.can_send_video(),
        ) {
            self.persist_paired_devices();
        }

        let app_version = txt_records
            .get("av")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());

        let is_newly_discovered_or_moved = self
            .discovered
            .get(&peer_id_str)
            .map(|existing| existing.address != effective_addr)
            .unwrap_or(true);
        let is_paired = self.pairing_state.is_paired(&announcement.device_id);

        self.discovered.insert(
            peer_id_str.clone(),
            DiscoveredPeerRecord {
                device_id: announcement.device_id,
                device_name: announcement.device_name,
                device_kind: announcement.device_kind,
                address: effective_addr,
                transport_hint: announcement.transport_hint,
                protocol_version: announcement.protocol_version,
                app_version,
                compatible,
                capabilities: announcement.capabilities,
            },
        );
        if is_paired && is_newly_discovered_or_moved {
            self.push_local_state_to_peer(effective_addr);
        }
        // Hot-migrate an active outbound mic stream when Bonjour discovers a new IP for the
        // target PC after a Wi-Fi / hotspot switch (prevents sticking to the stale IP forever).
        if self.streaming_target_device_id.as_deref() == Some(peer_id_str.as_str())
            && self.streaming_target_addr != Some(effective_addr)
        {
            let _ = self.start_mic_stream(&peer_id_str);
        }
        Ok(())
    }

    pub fn remove_discovered_peer(&mut self, device_id: &str) {
        self.discovered.remove(device_id.trim());
    }

    /// Starts first-time numeric comparison pairing with a Bonjour-discovered peer.
    pub fn begin_pairing(&mut self, device_id: &str) -> Result<(), String> {
        let Some(peer) = self.discovered.get(device_id.trim()).cloned() else {
            let msg = "未找到该局域网设备，请先刷新发现列表".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        if !peer.compatible {
            let msg = "对端协议主版本不兼容，请升级两端 AirRelay".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let target = PairingTarget {
            device_id: peer.device_id,
            device_name: peer.device_name,
            device_kind: peer.device_kind,
            address: peer.address.to_string(),
            transport_badge: peer.transport_hint.badge_label().to_string(),
            has_camera: peer.capabilities.can_send_video(),
        };
        self.begin_pairing_target(target, peer.address)
    }

    /// Starts first-time pairing directly against a user-entered `ip:port` (or `ip`, defaulting to 8899).
    pub fn begin_manual_pairing(&mut self, raw_address: &str) -> Result<(), String> {
        let trimmed = raw_address.trim();
        let addr: SocketAddr = if let Ok(parsed) = trimmed.parse::<SocketAddr>() {
            parsed
        } else if let Ok(ip) = trimmed.parse::<IpAddr>() {
            SocketAddr::new(ip, DEFAULT_SERVICE_PORT)
        } else {
            let msg = format!("地址格式无效（示例 192.168.1.10:8899）：{trimmed}");
            self.last_error = Some(msg.clone());
            return Err(msg);
        };

        let synthetic_id = format!(
            "manual-{}-{}",
            addr.ip().to_string().replace(['.', ':'], "-"),
            addr.port()
        );
        let device_id =
            DeviceId::new(synthetic_id).map_err(|err| format!("生成手动目标标识失败：{err}"))?;
        let target = PairingTarget {
            device_id,
            device_name: format!("PC ({})", addr.ip()),
            device_kind: DeviceKind::WindowsDesktop,
            address: addr.to_string(),
            transport_badge: self.transport_hint.badge_label().to_string(),
            has_camera: false,
        };
        self.begin_pairing_target(target, addr)
    }

    fn begin_pairing_target(
        &mut self,
        target: PairingTarget,
        target_addr: SocketAddr,
    ) -> Result<(), String> {
        let pairing_id = self.code_generator.next_pairing_id();
        let code = self.code_generator.generate_code();
        let now_ms = self.now_ms();

        self.pairing_state
            .begin_pairing(target, pairing_id, code, now_ms, DEFAULT_PAIRING_TTL_MS);

        let signal = PairingSignal::Request {
            protocol_major: ProtocolVersion::CURRENT.major,
            protocol_minor: ProtocolVersion::CURRENT.minor,
            pairing_id: pairing_id.0,
            initiator_id: self.local_device_id.as_str().to_string(),
            initiator_name: self.local_device_name.clone(),
            initiator_kind: self.local_device_kind.as_txt_value().to_string(),
            initiator_service_port: self.service_port,
            transport_badge: self.transport_hint.badge_label().to_string(),
            has_camera: false,
            code_digits: code.as_u32(),
        };

        self.pairing_transport
            .send_signal(target_addr, signal)
            .map_err(|err| {
                let msg = format!("发送配对请求失败：{err}");
                self.last_error = Some(msg.clone());
                msg
            })?;

        self.last_error = None;
        Ok(())
    }

    /// Confirms the active 6-digit pairing code locally and notifies the remote PC.
    pub fn confirm_pairing(&mut self) -> Result<(), String> {
        let Some(active) = self.pairing_state.active().cloned() else {
            let msg = "当前没有待确认的配对请求".to_string();
            self.last_error = Some(msg.clone());
            return Err(msg);
        };
        let target_addr: SocketAddr = active.target.address.parse().map_err(|_| {
            let msg = "对端配对地址无效".to_string();
            self.last_error = Some(msg.clone());
            msg
        })?;

        let my_fp = format!(
            "verified:{}:{}",
            self.local_device_id.as_str(),
            active.pairing_id.0
        );
        self.pairing_transport
            .send_signal(
                target_addr,
                PairingSignal::Decision {
                    pairing_id: active.pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: self.local_device_kind.as_txt_value().to_string(),
                    sender_transport_badge: Some(self.transport_hint.badge_label().to_string()),
                    accepted: true,
                    fingerprint: Some(my_fp),
                },
            )
            .map_err(|err| {
                let msg = format!("发送配对确认失败：{err}");
                self.last_error = Some(msg.clone());
                msg
            })?;

        let now_ms = self.now_ms();
        if self
            .pairing_state
            .confirm_local(active.pairing_id, now_ms)
            .is_some()
        {
            self.persist_paired_devices();
            self.sync_allowed_peers();
        }
        self.last_error = None;
        Ok(())
    }

    /// Rejects or cancels the active pairing attempt and notifies the remote PC.
    pub fn reject_pairing(&mut self) {
        let Some(active) = self.pairing_state.active().cloned() else {
            return;
        };
        if let Ok(target_addr) = active.target.address.parse::<SocketAddr>() {
            let _ = self.pairing_transport.send_signal(
                target_addr,
                PairingSignal::Decision {
                    pairing_id: active.pairing_id.0,
                    sender_id: self.local_device_id.as_str().to_string(),
                    sender_name: Some(self.local_device_name.clone()),
                    sender_kind: self.local_device_kind.as_txt_value().to_string(),
                    sender_transport_badge: None,
                    accepted: false,
                    fingerprint: None,
                },
            );
        }
        self.pairing_state.reject(active.pairing_id, "已取消配对");
    }

    /// Revokes a paired PC, stops streaming to it if active, and persists the update.
    pub fn revoke_pairing(&mut self, device_id: &str) -> Result<(), String> {
        let id = DeviceId::new(device_id).map_err(|err| format!("无效的设备 ID：{err}"))?;
        if let Some(removed) = self.pairing_state.revoke_pairing(&id) {
            self.remote_video_control.receiver_states.remove(device_id);
            if self.streaming_target_device_id.as_deref() == Some(id.as_str()) {
                self.stop_mic_stream();
            }
            if let Ok(addr) = removed.address.parse::<SocketAddr>() {
                let _ = self.pairing_transport.send_signal(
                    addr,
                    PairingSignal::Unpaired {
                        sender_id: self.local_device_id.as_str().to_string(),
                    },
                );
            }
            self.persist_paired_devices();
            self.sync_allowed_peers();
        }
        self.last_error = None;
        Ok(())
    }
}
