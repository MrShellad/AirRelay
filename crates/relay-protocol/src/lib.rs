//! Shared, platform-independent protocol vocabulary.
//!
//! This crate intentionally contains no socket, UI, or device code.

pub mod control;
pub mod discovery;
pub mod media;
pub mod pairing;
pub mod video;

pub const PROTOCOL_MAJOR: u16 = 0;
pub const PROTOCOL_MINOR: u16 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProtocolVersion {
    pub major: u16,
    pub minor: u16,
}

impl ProtocolVersion {
    pub const CURRENT: Self = Self {
        major: PROTOCOL_MAJOR,
        minor: PROTOCOL_MINOR,
    };

    pub const fn is_compatible_with(self, other: Self) -> bool {
        self.major == other.major
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StreamKind {
    DesktopAudio,
    PhoneMicrophone,
    PhoneCamera,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct StreamId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct SessionId(pub u64);

#[cfg(test)]
mod tests {
    use super::ProtocolVersion;

    #[test]
    fn major_version_controls_compatibility() {
        let current = ProtocolVersion::CURRENT;
        assert!(current.is_compatible_with(ProtocolVersion {
            major: current.major,
            minor: current.minor + 1,
        }));
        assert!(!current.is_compatible_with(ProtocolVersion {
            major: current.major + 1,
            minor: 0,
        }));
    }
}
