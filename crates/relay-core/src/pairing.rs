//! First-time device pairing state machine (Bluetooth-style 6-digit numeric comparison).
//!
//! `relay-core` owns the pairing lifecycle, expiration, and paired-device registry
//! without depending on OS randomness, system clocks, sockets, or UI frameworks.

use std::net::SocketAddr;

use relay_protocol::{
    discovery::{DeviceId, DeviceKind},
    pairing::{PairingCode, PairingId, PairingSignal, PeerFingerprint},
};

/// Candidate peer entering first-time pairing.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairingTarget {
    pub device_id: DeviceId,
    pub device_name: String,
    pub device_kind: DeviceKind,
    pub address: String,
    pub transport_badge: String,
    pub has_camera: bool,
}

/// Active first-time pairing attempt waiting for visual numeric comparison confirmation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingPairing {
    pub pairing_id: PairingId,
    pub target: PairingTarget,
    pub code: PairingCode,
    pub local_confirmed: bool,
    pub remote_confirmed: bool,
    pub started_at_ms: u64,
    pub expires_at_ms: u64,
}

impl PendingPairing {
    pub fn is_expired(&self, now_ms: u64) -> bool {
        now_ms >= self.expires_at_ms
    }

    pub fn remaining_seconds(&self, now_ms: u64) -> u64 {
        let remaining_ms = self.expires_at_ms.saturating_sub(now_ms);
        remaining_ms.div_ceil(1_000)
    }
}

/// Persisted-in-session record of a user-confirmed paired device.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PairedDeviceRecord {
    pub device_id: DeviceId,
    pub device_name: String,
    pub device_kind: DeviceKind,
    pub custom_name: Option<String>,
    pub address: String,
    pub transport_badge: String,
    pub has_camera: bool,
    pub fingerprint: PeerFingerprint,
    pub paired_at_ms: u64,
}

impl PairedDeviceRecord {
    pub fn display_name(&self) -> &str {
        self.custom_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.device_name)
    }
}

/// Last user-visible outcome of a pairing attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PairingOutcome {
    Paired {
        device_id: DeviceId,
        device_name: String,
    },
    Rejected {
        device_name: String,
        reason: String,
    },
    Expired {
        device_name: String,
    },
}

/// Core state machine enforcing first-time numeric comparison pairing and revocation.
#[derive(Clone, Debug, Default)]
pub struct PairingStateMachine {
    active: Option<PendingPairing>,
    pending_remote_fingerprint: Option<PeerFingerprint>,
    paired: Vec<PairedDeviceRecord>,
    last_outcome: Option<PairingOutcome>,
}

impl PairingStateMachine {
    pub fn is_paired(&self, device_id: &DeviceId) -> bool {
        self.paired.iter().any(|rec| &rec.device_id == device_id)
    }

    pub fn active(&self) -> Option<&PendingPairing> {
        self.active.as_ref()
    }

    pub fn paired_devices(&self) -> &[PairedDeviceRecord] {
        &self.paired
    }

    /// Hydrates previously persisted paired devices on startup, deduplicating by `device_id`.
    pub fn load_paired_devices(&mut self, records: Vec<PairedDeviceRecord>) {
        self.paired.clear();
        for record in records {
            self.paired
                .retain(|existing| existing.device_id != record.device_id);
            self.paired.push(record);
        }
    }

    pub fn last_outcome(&self) -> Option<&PairingOutcome> {
        self.last_outcome.as_ref()
    }

    pub fn clear_outcome(&mut self) {
        self.last_outcome = None;
    }

    /// Starts a new first-time pairing attempt with a freshly generated 6-digit code.
    pub fn begin_pairing(
        &mut self,
        target: PairingTarget,
        pairing_id: PairingId,
        code: PairingCode,
        now_ms: u64,
        ttl_ms: u64,
    ) -> &PendingPairing {
        self.last_outcome = None;
        self.pending_remote_fingerprint = None;
        self.active = Some(PendingPairing {
            pairing_id,
            target,
            code,
            local_confirmed: false,
            remote_confirmed: false,
            started_at_ms: now_ms,
            expires_at_ms: now_ms.saturating_add(ttl_ms),
        });
        self.active.as_ref().expect("active pairing was just set")
    }

    /// Refreshes the active pairing attempt with a new pairing ID, new random code, and fresh TTL.
    pub fn regenerate_code(
        &mut self,
        new_pairing_id: PairingId,
        new_code: PairingCode,
        now_ms: u64,
        ttl_ms: u64,
    ) -> Option<&PendingPairing> {
        let target = self.active.as_ref()?.target.clone();
        Some(self.begin_pairing(target, new_pairing_id, new_code, now_ms, ttl_ms))
    }

    /// Records local user confirmation ("数字一致，确认配对").
    /// Completes pairing only when the remote side has also confirmed.
    pub fn confirm_local(
        &mut self,
        pairing_id: PairingId,
        now_ms: u64,
    ) -> Option<PairedDeviceRecord> {
        let active = self.active.as_mut()?;
        if active.pairing_id != pairing_id {
            return None;
        }
        if active.is_expired(now_ms) {
            let name = active.target.device_name.clone();
            self.active = None;
            self.pending_remote_fingerprint = None;
            self.last_outcome = Some(PairingOutcome::Expired { device_name: name });
            return None;
        }
        active.local_confirmed = true;
        if active.remote_confirmed {
            let fingerprint = self.pending_remote_fingerprint.take()?;
            return Some(self.finalize_active(fingerprint, now_ms));
        }
        None
    }

    /// Updates the active pairing target's canonical metadata when the remote peer reveals its
    /// identity, OS kind, and active transport in `PairingSignal::Decision`.
    pub fn resolve_active_peer_metadata(
        &mut self,
        pairing_id: PairingId,
        actual_id: Option<DeviceId>,
        actual_name: Option<String>,
        actual_kind: DeviceKind,
        actual_transport_badge: Option<String>,
    ) {
        if let Some(active) = self.active.as_mut()
            && active.pairing_id == pairing_id
        {
            if let Some(id) = actual_id
                && active.target.device_id != id
            {
                active.target.device_id = id;
            }
            if let Some(name) = actual_name
                && !name.trim().is_empty()
            {
                active.target.device_name = name;
            }
            if actual_kind != DeviceKind::Unknown {
                active.target.device_kind = actual_kind;
            }
            if let Some(badge) = actual_transport_badge
                && !badge.trim().is_empty()
            {
                active.target.transport_badge = badge;
            }
        }
    }

    /// Records remote peer confirmation carrying its verified transport identity fingerprint.
    /// Completes pairing if the local user has already confirmed.
    pub fn confirm_remote(
        &mut self,
        pairing_id: PairingId,
        fingerprint: PeerFingerprint,
        now_ms: u64,
    ) -> Option<PairedDeviceRecord> {
        let active = self.active.as_mut()?;
        if active.pairing_id != pairing_id || active.is_expired(now_ms) {
            return None;
        }
        active.remote_confirmed = true;
        if active.local_confirmed {
            return Some(self.finalize_active(fingerprint, now_ms));
        }
        self.pending_remote_fingerprint = Some(fingerprint);
        None
    }

    /// Completes pairing after local numeric comparison confirmation when operating
    /// prior to a live remote transport handshake.
    pub fn complete_local_verification(
        &mut self,
        pairing_id: PairingId,
        fingerprint: PeerFingerprint,
        now_ms: u64,
    ) -> Option<PairedDeviceRecord> {
        let active = self.active.as_mut()?;
        if active.pairing_id != pairing_id {
            return None;
        }
        if active.is_expired(now_ms) {
            let name = active.target.device_name.clone();
            self.active = None;
            self.pending_remote_fingerprint = None;
            self.last_outcome = Some(PairingOutcome::Expired { device_name: name });
            return None;
        }
        active.local_confirmed = true;
        active.remote_confirmed = true;
        Some(self.finalize_active(fingerprint, now_ms))
    }

    /// Rejects and cancels the active pairing attempt (e.g. digits did not match).
    pub fn reject(&mut self, pairing_id: PairingId, reason: impl Into<String>) -> bool {
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        if active.pairing_id != pairing_id {
            return false;
        }
        let device_name = active.target.device_name.clone();
        self.active = None;
        self.pending_remote_fingerprint = None;
        self.last_outcome = Some(PairingOutcome::Rejected {
            device_name,
            reason: reason.into(),
        });
        true
    }

    /// Advances monotonic time and expires the active pairing attempt when its TTL elapses.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let Some(active) = self.active.as_ref() else {
            return false;
        };
        if !active.is_expired(now_ms) {
            return false;
        }
        let device_name = active.target.device_name.clone();
        self.active = None;
        self.pending_remote_fingerprint = None;
        self.last_outcome = Some(PairingOutcome::Expired { device_name });
        true
    }

    /// Revokes an existing pairing record so subsequent connections require fresh pairing.
    /// Returns the removed record so the caller can notify the remote peer if reachable.
    pub fn revoke_pairing(&mut self, device_id: &DeviceId) -> Option<PairedDeviceRecord> {
        if self
            .active
            .as_ref()
            .is_some_and(|a| &a.target.device_id == device_id)
        {
            self.active = None;
            self.pending_remote_fingerprint = None;
        }
        if matches!(
            &self.last_outcome,
            Some(PairingOutcome::Paired {
                device_id: outcome_id,
                ..
            }) if outcome_id == device_id
        ) {
            self.last_outcome = None;
        }
        let pos = self
            .paired
            .iter()
            .position(|rec| &rec.device_id == device_id)?;
        Some(self.paired.remove(pos))
    }

    /// Sets or clears a user-chosen display alias for a paired device.
    pub fn rename_paired_device(
        &mut self,
        device_id: &DeviceId,
        alias: Option<String>,
    ) -> Option<&PairedDeviceRecord> {
        let rec = self
            .paired
            .iter_mut()
            .find(|rec| &rec.device_id == device_id)?;
        let normalized = alias
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != &rec.device_name);
        rec.custom_name = normalized;
        Some(rec)
    }

    /// Updates a paired device's latest discovered network metadata without touching its alias.
    /// Returns `true` when any persisted field changed.
    pub fn update_paired_metadata(
        &mut self,
        device_id: &DeviceId,
        device_name: &str,
        device_kind: DeviceKind,
        address: &str,
        transport_badge: &str,
        has_camera: bool,
    ) -> bool {
        let Some(rec) = self
            .paired
            .iter_mut()
            .find(|rec| &rec.device_id == device_id)
        else {
            return false;
        };
        let mut changed = false;
        if !device_name.is_empty() && rec.device_name != device_name {
            rec.device_name = device_name.to_string();
            changed = true;
        }
        if device_kind != DeviceKind::Unknown && rec.device_kind != device_kind {
            rec.device_kind = device_kind;
            changed = true;
        }
        if !address.is_empty() && rec.address != address {
            rec.address = address.to_string();
            changed = true;
        }
        if !transport_badge.is_empty() && rec.transport_badge != transport_badge {
            rec.transport_badge = transport_badge.to_string();
            changed = true;
        }
        if rec.has_camera != has_camera {
            rec.has_camera = has_camera;
            changed = true;
        }
        changed
    }

    fn finalize_active(&mut self, fingerprint: PeerFingerprint, now_ms: u64) -> PairedDeviceRecord {
        let active = self
            .active
            .take()
            .expect("finalize_active requires an active pairing");
        self.pending_remote_fingerprint = None;
        let existing_custom_name = self
            .paired
            .iter()
            .find(|existing| existing.device_id == active.target.device_id)
            .and_then(|existing| existing.custom_name.clone());
        let record = PairedDeviceRecord {
            device_id: active.target.device_id.clone(),
            device_name: active.target.device_name.clone(),
            device_kind: active.target.device_kind,
            custom_name: existing_custom_name,
            address: active.target.address,
            transport_badge: active.target.transport_badge,
            has_camera: active.target.has_camera,
            fingerprint,
            paired_at_ms: now_ms,
        };
        self.paired
            .retain(|existing| existing.device_id != record.device_id);
        self.paired.push(record.clone());
        self.last_outcome = Some(PairingOutcome::Paired {
            device_id: record.device_id.clone(),
            device_name: record.device_name.clone(),
        });
        record
    }
}

/// Core-defined port for generating unpredictable 6-digit pairing codes and unique attempt IDs.
pub trait PairingCodeGenerator: Send {
    fn next_pairing_id(&mut self) -> PairingId;
    fn generate_code(&mut self) -> PairingCode;
}

/// Incoming or delivery events emitted by a pairing signaling transport adapter.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PairingTransportEvent {
    IncomingRequest {
        pairing_id: PairingId,
        target: PairingTarget,
        code: PairingCode,
    },
    RemoteDecision {
        pairing_id: PairingId,
        sender_id: Option<DeviceId>,
        sender_name: Option<String>,
        sender_kind: DeviceKind,
        sender_transport_badge: Option<String>,
        accepted: bool,
        fingerprint: Option<PeerFingerprint>,
    },
    RemoteUnpaired {
        device_id: DeviceId,
    },
    DeliveryFailed {
        pairing_id: PairingId,
        reason: String,
    },
}

/// Core-defined port for exchanging pairing requests and accept/reject decisions over the LAN.
pub trait PairingTransportPort: Send {
    type Error: std::error::Error + Send + Sync + 'static;

    fn send_signal(
        &self,
        target_addr: SocketAddr,
        signal: PairingSignal,
    ) -> Result<(), Self::Error>;
    fn poll_events(&self, out: &mut Vec<PairingTransportEvent>);
    fn stop(&self);
}

/// Core-defined port for persisting non-secret paired device metadata across restarts.
/// Implementations live in outer adapter crates; private keys belong in platform secure storage.
pub trait PairedDeviceStore: Send {
    type Error: std::error::Error + Send + Sync + 'static;

    fn load(&self) -> Result<Vec<PairedDeviceRecord>, Self::Error>;
    fn save(&self, records: &[PairedDeviceRecord]) -> Result<(), Self::Error>;
}

#[cfg(test)]
mod tests {
    use relay_protocol::{
        discovery::{DeviceId, DeviceKind},
        pairing::{DEFAULT_PAIRING_TTL_MS, PairingCode, PairingId, PeerFingerprint},
    };

    use super::{PairingOutcome, PairingStateMachine, PairingTarget};

    fn sample_target() -> PairingTarget {
        PairingTarget {
            device_id: DeviceId::new("pixel-9").unwrap(),
            device_name: "Pixel 9 Pro".into(),
            device_kind: DeviceKind::AndroidPhone,
            address: "192.168.1.42:8899".into(),
            transport_badge: "Wi-Fi".into(),
            has_camera: true,
        }
    }

    #[test]
    fn two_sided_confirmation_pairs_device_and_revocation_clears_it() {
        let mut sm = PairingStateMachine::default();
        let target = sample_target();
        let code = PairingCode::from_digits(482_917).unwrap();
        let fp = PeerFingerprint::new("sha256:pixel9-test").unwrap();

        sm.begin_pairing(
            target.clone(),
            PairingId(1),
            code,
            1_000,
            DEFAULT_PAIRING_TTL_MS,
        );
        assert!(!sm.is_paired(&target.device_id));
        assert!(sm.confirm_local(PairingId(1), 2_000).is_none());
        assert!(!sm.is_paired(&target.device_id));

        // Stale pairing ID must be ignored.
        assert!(
            sm.confirm_remote(PairingId(99), fp.clone(), 2_500)
                .is_none()
        );

        let record = sm
            .confirm_remote(PairingId(1), fp, 3_000)
            .expect("both sides confirmed");
        assert_eq!(record.device_id, target.device_id);
        assert!(sm.is_paired(&target.device_id));
        assert!(sm.active().is_none());

        assert!(sm.revoke_pairing(&target.device_id).is_some());
        assert!(!sm.is_paired(&target.device_id));
    }

    #[test]
    fn expired_or_rejected_pairing_cannot_be_confirmed() {
        let mut sm = PairingStateMachine::default();
        let target = sample_target();
        let code = PairingCode::from_digits(123_456).unwrap();
        let fp = PeerFingerprint::new("sha256:pixel9-test").unwrap();

        sm.begin_pairing(target.clone(), PairingId(2), code, 10_000, 60_000);
        assert!(sm.tick(70_000));
        assert!(sm.active().is_none());
        assert!(matches!(
            sm.last_outcome(),
            Some(PairingOutcome::Expired { .. })
        ));
        assert!(
            sm.complete_local_verification(PairingId(2), fp, 70_001)
                .is_none()
        );
        assert!(!sm.is_paired(&target.device_id));

        sm.begin_pairing(target.clone(), PairingId(3), code, 80_000, 60_000);
        assert!(sm.reject(PairingId(3), "数字不一致"));
        assert!(matches!(
            sm.last_outcome(),
            Some(PairingOutcome::Rejected { .. })
        ));
        assert!(!sm.is_paired(&target.device_id));
    }
}
