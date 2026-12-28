//! Shared, platform-independent mDNS-SD discovery metadata vocabulary.
//!
//! This module contains no sockets, UI, or platform I/O. It defines the canonical
//! service type, TXT record schema, and forward-compatible parsing shared between
//! Windows (`mdns-sd`) and Android (`NsdManager` / Rust core).

use std::fmt;

use crate::ProtocolVersion;

/// Canonical mDNS-SD service type for AirRelay LAN discovery (RFC 6763).
pub const MDNS_SERVICE_TYPE: &str = "_airrelay._udp.local.";

/// Default service port advertised by AirRelay peers.
pub const DEFAULT_SERVICE_PORT: u16 = 8899;

/// Maximum UTF-8 byte length for a peer device identifier.
pub const MAX_DEVICE_ID_BYTES: usize = 64;

/// Maximum UTF-8 byte length for a peer display name.
pub const MAX_DEVICE_NAME_BYTES: usize = 64;

/// Opaque, non-empty identifier for a peer device on the LAN.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub struct DeviceId(String);

impl DeviceId {
    pub fn new(raw: impl Into<String>) -> Result<Self, DiscoveryMetadataError> {
        let trimmed = raw.into().trim().to_string();
        if trimmed.is_empty() || trimmed.len() > MAX_DEVICE_ID_BYTES {
            return Err(DiscoveryMetadataError::InvalidField("device_id"));
        }
        Ok(Self(trimmed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Coarse device OS / form factor advertised in mDNS TXT records and pairing signals.
/// Unknown wire values decode to `Unknown` for forward compatibility.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum DeviceKind {
    #[default]
    Unknown,
    WindowsDesktop,
    AndroidPhone,
    AppleIos,
    MacOs,
    LinuxDesktop,
}

impl DeviceKind {
    pub const fn as_txt_value(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::WindowsDesktop => "windows",
            Self::AndroidPhone => "android",
            Self::AppleIos => "ios",
            Self::MacOs => "macos",
            Self::LinuxDesktop => "linux",
        }
    }

    pub fn from_txt_value(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "windows" => Self::WindowsDesktop,
            "android" => Self::AndroidPhone,
            "ios" | "iphone" | "ipad" => Self::AppleIos,
            "macos" | "mac" | "darwin" => Self::MacOs,
            "linux" => Self::LinuxDesktop,
            _ => Self::Unknown,
        }
    }
}

/// Non-authoritative hint of the network link used by the peer.
/// Unknown wire values decode to `Unknown` for forward compatibility.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum TransportHint {
    Unknown,
    Wifi,
    UsbTethering,
    Ethernet,
}

impl TransportHint {
    pub const fn as_txt_value(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Wifi => "wifi",
            Self::UsbTethering => "usb",
            Self::Ethernet => "ethernet",
        }
    }

    pub fn from_txt_value(value: &str) -> Self {
        match value.trim() {
            "wifi" => Self::Wifi,
            "usb" => Self::UsbTethering,
            "ethernet" => Self::Ethernet,
            _ => Self::Unknown,
        }
    }

    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::UsbTethering => "USB",
            Self::Ethernet => "有线",
            Self::Unknown => "局域网",
        }
    }
}

/// Bitmask of media capabilities advertised by a peer.
/// Unknown upper bits are preserved and ignored by older clients.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct PeerCapabilities(u32);

impl PeerCapabilities {
    pub const AUDIO_SEND: Self = Self(1 << 0);
    pub const AUDIO_RECV: Self = Self(1 << 1);
    pub const VIDEO_SEND: Self = Self(1 << 2);
    pub const VIDEO_RECV: Self = Self(1 << 3);

    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const fn bits(self) -> u32 {
        self.0
    }

    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn can_send_audio(self) -> bool {
        self.contains(Self::AUDIO_SEND)
    }

    pub const fn can_send_video(self) -> bool {
        self.contains(Self::VIDEO_SEND)
    }
}

/// Public, minimal peer metadata carried in mDNS-SD SRV + TXT records.
/// Never includes pairing secrets or media payloads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveryAnnouncement {
    pub protocol_version: ProtocolVersion,
    pub device_id: DeviceId,
    pub device_name: String,
    pub device_kind: DeviceKind,
    pub listen_port: u16,
    pub capabilities: PeerCapabilities,
    pub transport_hint: TransportHint,
}

/// Errors encountered while validating or parsing mDNS discovery metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiscoveryMetadataError {
    MissingField(&'static str),
    InvalidField(&'static str),
}

impl fmt::Display for DiscoveryMetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "missing required discovery field: {name}"),
            Self::InvalidField(name) => write!(f, "invalid discovery field: {name}"),
        }
    }
}

impl std::error::Error for DiscoveryMetadataError {}

impl DiscoveryAnnouncement {
    /// Serializes discovery metadata into standard mDNS TXT key-value pairs.
    pub fn to_txt_records(&self) -> Vec<(&'static str, String)> {
        let trimmed_name = truncate_utf8(self.device_name.trim(), MAX_DEVICE_NAME_BYTES);
        vec![
            (
                "pv",
                format!(
                    "{}.{}",
                    self.protocol_version.major, self.protocol_version.minor
                ),
            ),
            ("id", self.device_id.as_str().to_string()),
            ("name", trimmed_name.to_string()),
            ("kind", self.device_kind.as_txt_value().to_string()),
            ("cap", self.capabilities.bits().to_string()),
            ("tr", self.transport_hint.as_txt_value().to_string()),
            ("av", env!("CARGO_PKG_VERSION").to_string()),
        ]
    }

    /// Parses standard mDNS TXT key-value pairs into a `DiscoveryAnnouncement`.
    /// Unknown keys are skipped for forward compatibility.
    pub fn from_txt_records<'a, I>(
        listen_port: u16,
        records: I,
    ) -> Result<Self, DiscoveryMetadataError>
    where
        I: IntoIterator<Item = (&'a str, &'a str)>,
    {
        if listen_port == 0 {
            return Err(DiscoveryMetadataError::InvalidField("listen_port"));
        }

        let mut protocol_version: Option<ProtocolVersion> = None;
        let mut device_id: Option<DeviceId> = None;
        let mut device_name: Option<String> = None;
        let mut device_kind = DeviceKind::Unknown;
        let mut capabilities = PeerCapabilities::empty();
        let mut transport_hint = TransportHint::Unknown;

        for (key, value) in records {
            match key {
                "pv" => {
                    let (maj, min) = value
                        .split_once('.')
                        .ok_or(DiscoveryMetadataError::InvalidField("pv"))?;
                    let major = maj
                        .parse::<u16>()
                        .map_err(|_| DiscoveryMetadataError::InvalidField("pv"))?;
                    let minor = min
                        .parse::<u16>()
                        .map_err(|_| DiscoveryMetadataError::InvalidField("pv"))?;
                    protocol_version = Some(ProtocolVersion { major, minor });
                }
                "id" => {
                    device_id = Some(DeviceId::new(value)?);
                }
                "name" => {
                    let trimmed = truncate_utf8(value.trim(), MAX_DEVICE_NAME_BYTES);
                    if trimmed.is_empty() {
                        return Err(DiscoveryMetadataError::InvalidField("name"));
                    }
                    device_name = Some(trimmed.to_string());
                }
                "kind" => {
                    device_kind = DeviceKind::from_txt_value(value);
                }
                "cap" => {
                    let bits = value
                        .parse::<u32>()
                        .map_err(|_| DiscoveryMetadataError::InvalidField("cap"))?;
                    capabilities = PeerCapabilities::from_bits(bits);
                }
                "tr" => {
                    transport_hint = TransportHint::from_txt_value(value);
                }
                _ => {
                    // Forward compatibility: ignore unknown TXT keys from newer versions.
                }
            }
        }

        Ok(Self {
            protocol_version: protocol_version.ok_or(DiscoveryMetadataError::MissingField("pv"))?,
            device_id: device_id.ok_or(DiscoveryMetadataError::MissingField("id"))?,
            device_name: device_name.ok_or(DiscoveryMetadataError::MissingField("name"))?,
            device_kind,
            listen_port,
            capabilities,
            transport_hint,
        })
    }
}

fn truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_SERVICE_PORT, DeviceId, DeviceKind, DiscoveryAnnouncement, DiscoveryMetadataError,
        PeerCapabilities, TransportHint,
    };
    use crate::ProtocolVersion;

    #[test]
    fn txt_records_round_trip_and_ignore_unknown_future_keys() {
        let ann = DiscoveryAnnouncement {
            protocol_version: ProtocolVersion::CURRENT,
            device_id: DeviceId::new("android-pixel9-01").unwrap(),
            device_name: "Pixel 9 Pro".into(),
            device_kind: DeviceKind::AndroidPhone,
            listen_port: DEFAULT_SERVICE_PORT,
            capabilities: PeerCapabilities::AUDIO_SEND
                .with(PeerCapabilities::AUDIO_RECV)
                .with(PeerCapabilities::VIDEO_SEND),
            transport_hint: TransportHint::Wifi,
        };

        let mut records = ann.to_txt_records();
        assert!(
            records
                .iter()
                .any(|(k, v)| *k == "av" && v == env!("CARGO_PKG_VERSION")),
            "mDNS TXT records should carry aligned app version (av)"
        );
        records.push(("future_key", "future_value".into()));

        let parsed = DiscoveryAnnouncement::from_txt_records(
            DEFAULT_SERVICE_PORT,
            records.iter().map(|(k, v)| (*k, v.as_str())),
        )
        .unwrap();
        assert_eq!(parsed, ann);
    }

    #[test]
    fn unknown_kind_and_transport_values_degrade_safely() {
        let records = [
            ("pv", "0.2"),
            ("id", "future-device"),
            ("name", "Future Tablet"),
            ("kind", "vision_headset"),
            ("cap", "1"),
            ("tr", "wifi7_direct"),
        ];
        let parsed = DiscoveryAnnouncement::from_txt_records(9000, records).unwrap();
        assert_eq!(parsed.device_kind, DeviceKind::Unknown);
        assert_eq!(parsed.transport_hint, TransportHint::Unknown);
        assert_eq!(parsed.listen_port, 9000);
    }

    #[test]
    fn missing_required_txt_fields_return_error() {
        let records = [("pv", "0.1"), ("name", "No Id")];
        assert_eq!(
            DiscoveryAnnouncement::from_txt_records(8899, records),
            Err(DiscoveryMetadataError::MissingField("id"))
        );
    }
}
