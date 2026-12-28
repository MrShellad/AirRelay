//! Shared, platform-independent pairing vocabulary (Bluetooth-style numeric comparison).
//!
//! Security boundary:
//! - `PairingCode` is used strictly for out-of-band human visual confirmation on both devices.
//! - It is NEVER used as an encryption key, and its `Debug` implementation redacts the digits
//!   so diagnostic logs cannot accidentally leak active pairing codes.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Default validity window for a first-time pairing verification code.
pub const DEFAULT_PAIRING_TTL_MS: u64 = 60_000;

/// Maximum UTF-8 byte length for a peer identity fingerprint.
pub const MAX_FINGERPRINT_BYTES: usize = 128;

/// Unique identifier for a single pairing attempt so stale confirmations cannot replay.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PairingId(pub u64);

/// Six-digit numeric comparison code (`000 000`..=`999 999`), modeled after Bluetooth SSP.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PairingCode(u32);

impl PairingCode {
    pub const MAX_VALUE: u32 = 999_999;

    pub fn from_digits(value: u32) -> Result<Self, PairingValidationError> {
        if value > Self::MAX_VALUE {
            return Err(PairingValidationError::InvalidField("pairing_code"));
        }
        Ok(Self(value))
    }

    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Formats the 6-digit code in two readable 3-digit groups (e.g. `"482 917"`).
    /// Intended strictly for user-facing pairing UI, never for logs.
    pub fn display_grouped(self) -> String {
        format!("{:03} {:03}", self.0 / 1_000, self.0 % 1_000)
    }

    /// Returns the six individual ASCII digits for tile-based UI presentation.
    pub fn digit_chars(self) -> [char; 6] {
        let mut digits = ['0'; 6];
        let mut n = self.0;
        for slot in digits.iter_mut().rev() {
            *slot = char::from(b'0' + (n % 10) as u8);
            n /= 10;
        }
        digits
    }
}

impl fmt::Debug for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PairingCode(******)")
    }
}

/// Opaque peer identity fingerprint saved after user-confirmed pairing.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct PeerFingerprint(String);

impl PeerFingerprint {
    pub fn new(raw: impl Into<String>) -> Result<Self, PairingValidationError> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() || trimmed.len() > MAX_FINGERPRINT_BYTES {
            return Err(PairingValidationError::InvalidField("peer_fingerprint"));
        }
        Ok(Self(trimmed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Validation errors for pairing domain primitives.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PairingValidationError {
    InvalidField(&'static str),
}

/// Wire payload exchanged between two LAN peers during first-time numeric comparison pairing.
/// Serialized with standard `serde` codecs (never logged with `code_digits`).
#[derive(Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PairingSignal {
    Request {
        protocol_major: u16,
        protocol_minor: u16,
        pairing_id: u64,
        initiator_id: String,
        initiator_name: String,
        #[serde(default)]
        initiator_kind: String,
        initiator_service_port: u16,
        transport_badge: String,
        has_camera: bool,
        code_digits: u32,
    },
    Decision {
        pairing_id: u64,
        sender_id: String,
        #[serde(default)]
        sender_name: Option<String>,
        #[serde(default)]
        sender_kind: String,
        #[serde(default)]
        sender_transport_badge: Option<String>,
        accepted: bool,
        fingerprint: Option<String>,
    },
    Unpaired {
        sender_id: String,
    },
}

impl fmt::Debug for PairingSignal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request {
                pairing_id,
                initiator_id,
                initiator_name,
                initiator_service_port,
                ..
            } => f
                .debug_struct("PairingSignal::Request")
                .field("pairing_id", pairing_id)
                .field("initiator_id", initiator_id)
                .field("initiator_name", initiator_name)
                .field("initiator_service_port", initiator_service_port)
                .field("code_digits", &"******")
                .finish(),
            Self::Decision {
                pairing_id,
                sender_id,
                accepted,
                ..
            } => f
                .debug_struct("PairingSignal::Decision")
                .field("pairing_id", pairing_id)
                .field("sender_id", sender_id)
                .field("accepted", accepted)
                .finish(),
            Self::Unpaired { sender_id } => f
                .debug_struct("PairingSignal::Unpaired")
                .field("sender_id", sender_id)
                .finish(),
        }
    }
}

impl fmt::Display for PairingValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidField(name) => write!(f, "invalid pairing field: {name}"),
        }
    }
}

impl std::error::Error for PairingValidationError {}

#[cfg(test)]
mod tests {
    use super::{PairingCode, PeerFingerprint};

    #[test]
    fn pairing_code_formats_leading_zeros_and_redacts_debug_output() {
        let code = PairingCode::from_digits(4_209).unwrap();
        assert_eq!(code.display_grouped(), "004 209");
        assert_eq!(code.digit_chars(), ['0', '0', '4', '2', '0', '9']);
        assert_eq!(format!("{code:?}"), "PairingCode(******)");
        assert!(PairingCode::from_digits(1_000_000).is_err());
    }

    #[test]
    fn fingerprint_rejects_empty_values() {
        assert!(PeerFingerprint::new("   ").is_err());
        assert_eq!(
            PeerFingerprint::new("sha256:abc123").unwrap().as_str(),
            "sha256:abc123"
        );
    }
}
