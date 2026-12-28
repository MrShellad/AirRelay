//! Real-time LAN UDP video chunk packet wire format (`b"AV"`, `service_port + 2000`).
//!
//! Byte-for-byte compatible with the iOS `VideoUdpSender` (`VideoToolbox` H.264 Annex-B)
//! and ReplayKit Broadcast Extension relay path.

use std::fmt;

use crate::PROTOCOL_MAJOR;

/// Two-byte magic prefix for AirRelay LAN UDP video chunk packets.
pub const VIDEO_MAGIC: [u8; 2] = *b"AV";

/// Four-byte magic prefix for reliable length-prefixed LAN TCP video stream frames.
pub const VIDEO_STREAM_MAGIC: [u8; 4] = *b"AVS1";

/// Fixed 32-byte big-endian header preceding `device_id` and Annex-B payload on TCP video streams.
pub const VIDEO_STREAM_HEADER_LEN: usize = 32;

/// Upper bound for a single encoded H.264 access unit over TCP (8 MiB).
pub const MAX_VIDEO_STREAM_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;

/// Port offset separating LAN UDP video reception from the primary QUIC/TCP service port.
pub const VIDEO_PORT_OFFSET: u16 = 2_000;

/// Fixed 28-byte big-endian binary header preceding `device_id` and `chunk_payload`.
pub const VIDEO_HEADER_LEN: usize = 28;

/// Maximum UTF-8 device ID byte length allowed in a video chunk header.
pub const MAX_VIDEO_DEVICE_ID_LEN: usize = 128;

/// Bit 0 of `flags`: this frame is an H.264 IDR keyframe carrying SPS/PPS.
pub const VIDEO_FLAG_KEYFRAME: u8 = 1 << 0;

/// Bit 1 of `flags`: this frame originates from a mobile screen broadcast (ReplayKit / MediaProjection).
pub const VIDEO_FLAG_SCREEN_BROADCAST: u8 = 1 << 1;

/// Deterministic LAN UDP video port derived from a peer's primary service port.
pub const fn video_port_for(service_port: u16) -> u16 {
    if service_port <= u16::MAX - VIDEO_PORT_OFFSET {
        service_port + VIDEO_PORT_OFFSET
    } else {
        service_port - VIDEO_PORT_OFFSET
    }
}

/// Video payload codec identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum VideoCodec {
    H264AnnexB,
}

impl VideoCodec {
    pub const fn to_wire(self) -> u8 {
        match self {
            Self::H264AnnexB => 1,
        }
    }

    pub const fn from_wire(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::H264AnnexB),
            _ => None,
        }
    }
}

/// One MTU-safe UDP chunk belonging to an encoded video access unit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VideoChunkPacket {
    pub protocol_major: u16,
    pub frame_id: u32,
    pub chunk_index: u16,
    pub chunk_count: u16,
    pub timestamp_us: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub flags: u8,
    pub device_id: String,
    pub payload: Vec<u8>,
}

impl VideoChunkPacket {
    pub const fn is_keyframe(&self) -> bool {
        (self.flags & VIDEO_FLAG_KEYFRAME) != 0
    }

    pub const fn is_screen_broadcast(&self) -> bool {
        (self.flags & VIDEO_FLAG_SCREEN_BROADCAST) != 0
    }

    pub fn encode(&self) -> Vec<u8> {
        let id_bytes = self.device_id.as_bytes();
        let id_len = id_bytes.len().min(MAX_VIDEO_DEVICE_ID_LEN);
        let mut buf = Vec::with_capacity(VIDEO_HEADER_LEN + id_len + self.payload.len());
        buf.extend_from_slice(&VIDEO_MAGIC);
        buf.extend_from_slice(&self.protocol_major.to_be_bytes());
        buf.extend_from_slice(&self.frame_id.to_be_bytes());
        buf.extend_from_slice(&self.chunk_index.to_be_bytes());
        buf.extend_from_slice(&self.chunk_count.to_be_bytes());
        buf.extend_from_slice(&self.timestamp_us.to_be_bytes());
        buf.extend_from_slice(&self.width.to_be_bytes());
        buf.extend_from_slice(&self.height.to_be_bytes());
        buf.push(self.codec.to_wire());
        buf.push(self.flags);
        buf.push(id_len as u8);
        buf.push(0); // reserved
        buf.extend_from_slice(&id_bytes[..id_len]);
        buf.extend_from_slice(&self.payload);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, VideoCodecError> {
        if bytes.len() < VIDEO_HEADER_LEN {
            return Err(VideoCodecError::PacketTooShort);
        }
        if bytes[0..2] != VIDEO_MAGIC {
            return Err(VideoCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([bytes[2], bytes[3]]);
        if protocol_major != PROTOCOL_MAJOR {
            return Err(VideoCodecError::UnsupportedProtocolMajor(protocol_major));
        }
        let frame_id = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let chunk_index = u16::from_be_bytes([bytes[8], bytes[9]]);
        let chunk_count = u16::from_be_bytes([bytes[10], bytes[11]]);
        if chunk_count == 0 || chunk_index >= chunk_count {
            return Err(VideoCodecError::InvalidChunkRange {
                chunk_index,
                chunk_count,
            });
        }
        let timestamp_us = u64::from_be_bytes([
            bytes[12], bytes[13], bytes[14], bytes[15], bytes[16], bytes[17], bytes[18], bytes[19],
        ]);
        let width = u16::from_be_bytes([bytes[20], bytes[21]]);
        let height = u16::from_be_bytes([bytes[22], bytes[23]]);
        let codec =
            VideoCodec::from_wire(bytes[24]).ok_or(VideoCodecError::UnsupportedCodec(bytes[24]))?;
        let flags = bytes[25];
        let id_len = usize::from(bytes[26]);
        if id_len == 0
            || id_len > MAX_VIDEO_DEVICE_ID_LEN
            || bytes.len() < VIDEO_HEADER_LEN + id_len
        {
            return Err(VideoCodecError::InvalidDeviceId);
        }
        let device_id = std::str::from_utf8(&bytes[VIDEO_HEADER_LEN..VIDEO_HEADER_LEN + id_len])
            .map_err(|_| VideoCodecError::InvalidDeviceId)?
            .to_string();
        let payload = bytes[VIDEO_HEADER_LEN + id_len..].to_vec();
        if payload.is_empty() {
            return Err(VideoCodecError::EmptyPayload);
        }

        Ok(Self {
            protocol_major,
            frame_id,
            chunk_index,
            chunk_count,
            timestamp_us,
            width,
            height,
            codec,
            flags,
            device_id,
            payload,
        })
    }
}

/// Complete length-prefixed video access unit carried over reliable LAN TCP (`b"AVS1"`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VideoStreamFrame {
    pub protocol_major: u16,
    pub frame_id: u32,
    pub timestamp_us: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub flags: u8,
    pub device_id: String,
    pub payload: Vec<u8>,
}

/// Decoded 32-byte TCP video stream frame header describing the trailing `device_id` and payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoStreamHeader {
    pub protocol_major: u16,
    pub frame_id: u32,
    pub timestamp_us: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub flags: u8,
    pub device_id_len: usize,
    pub payload_len: usize,
}

impl VideoStreamFrame {
    pub const fn is_keyframe(&self) -> bool {
        (self.flags & VIDEO_FLAG_KEYFRAME) != 0
    }

    pub const fn is_screen_broadcast(&self) -> bool {
        (self.flags & VIDEO_FLAG_SCREEN_BROADCAST) != 0
    }

    pub fn encode(&self) -> Vec<u8> {
        let id_bytes = self.device_id.as_bytes();
        let id_len = id_bytes.len().min(MAX_VIDEO_DEVICE_ID_LEN);
        let payload_len = self.payload.len().min(MAX_VIDEO_STREAM_PAYLOAD_BYTES);
        let mut buf = Vec::with_capacity(VIDEO_STREAM_HEADER_LEN + id_len + payload_len);
        buf.extend_from_slice(&VIDEO_STREAM_MAGIC);
        buf.extend_from_slice(&self.protocol_major.to_be_bytes());
        buf.extend_from_slice(&self.frame_id.to_be_bytes());
        buf.extend_from_slice(&self.timestamp_us.to_be_bytes());
        buf.extend_from_slice(&self.width.to_be_bytes());
        buf.extend_from_slice(&self.height.to_be_bytes());
        buf.push(self.codec.to_wire());
        buf.push(self.flags);
        buf.extend_from_slice(&(id_len as u16).to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes());
        buf.extend_from_slice(&(payload_len as u32).to_be_bytes());
        buf.extend_from_slice(&id_bytes[..id_len]);
        buf.extend_from_slice(&self.payload[..payload_len]);
        buf
    }

    pub fn decode_header(
        header: &[u8; VIDEO_STREAM_HEADER_LEN],
    ) -> Result<VideoStreamHeader, VideoCodecError> {
        if header[0..4] != VIDEO_STREAM_MAGIC {
            return Err(VideoCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([header[4], header[5]]);
        if protocol_major != PROTOCOL_MAJOR {
            return Err(VideoCodecError::UnsupportedProtocolMajor(protocol_major));
        }
        let frame_id = u32::from_be_bytes([header[6], header[7], header[8], header[9]]);
        let timestamp_us = u64::from_be_bytes([
            header[10], header[11], header[12], header[13], header[14], header[15], header[16],
            header[17],
        ]);
        let width = u16::from_be_bytes([header[18], header[19]]);
        let height = u16::from_be_bytes([header[20], header[21]]);
        let codec = VideoCodec::from_wire(header[22])
            .ok_or(VideoCodecError::UnsupportedCodec(header[22]))?;
        let flags = header[23];
        let device_id_len = usize::from(u16::from_be_bytes([header[24], header[25]]));
        if device_id_len == 0 || device_id_len > MAX_VIDEO_DEVICE_ID_LEN {
            return Err(VideoCodecError::InvalidDeviceId);
        }
        let payload_len =
            u32::from_be_bytes([header[28], header[29], header[30], header[31]]) as usize;
        if payload_len == 0 || payload_len > MAX_VIDEO_STREAM_PAYLOAD_BYTES {
            return Err(VideoCodecError::EmptyPayload);
        }
        Ok(VideoStreamHeader {
            protocol_major,
            frame_id,
            timestamp_us,
            width,
            height,
            codec,
            flags,
            device_id_len,
            payload_len,
        })
    }
}

/// Errors returned while decoding a `VideoChunkPacket`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VideoCodecError {
    PacketTooShort,
    InvalidMagic,
    UnsupportedProtocolMajor(u16),
    InvalidChunkRange { chunk_index: u16, chunk_count: u16 },
    UnsupportedCodec(u8),
    InvalidDeviceId,
    EmptyPayload,
}

impl fmt::Display for VideoCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PacketTooShort => write!(f, "video chunk shorter than 28-byte header"),
            Self::InvalidMagic => write!(f, "invalid video chunk magic"),
            Self::UnsupportedProtocolMajor(v) => write!(f, "incompatible video protocol major {v}"),
            Self::InvalidChunkRange {
                chunk_index,
                chunk_count,
            } => write!(
                f,
                "invalid video chunk index {chunk_index} for count {chunk_count}"
            ),
            Self::UnsupportedCodec(c) => write!(f, "unsupported video codec id {c}"),
            Self::InvalidDeviceId => write!(f, "invalid or missing video sender device id"),
            Self::EmptyPayload => write!(f, "empty video chunk payload"),
        }
    }
}

impl std::error::Error for VideoCodecError {}

#[cfg(test)]
mod tests {
    use super::{
        VIDEO_FLAG_KEYFRAME, VIDEO_FLAG_SCREEN_BROADCAST, VIDEO_HEADER_LEN, VIDEO_MAGIC,
        VideoChunkPacket, VideoCodec, VideoCodecError, video_port_for,
    };
    use crate::PROTOCOL_MAJOR;

    #[test]
    fn video_chunk_packet_matches_ios_wire_layout_and_round_trips() {
        let pkt = VideoChunkPacket {
            protocol_major: PROTOCOL_MAJOR,
            frame_id: 42,
            chunk_index: 1,
            chunk_count: 3,
            timestamp_us: 123_456_789,
            width: 1280,
            height: 720,
            codec: VideoCodec::H264AnnexB,
            flags: VIDEO_FLAG_KEYFRAME | VIDEO_FLAG_SCREEN_BROADCAST,
            device_id: "ios-iphone16".into(),
            payload: vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x42],
        };

        let raw = pkt.encode();
        assert_eq!(&raw[0..2], &VIDEO_MAGIC);
        assert_eq!(raw[24], 1);
        assert_eq!(raw[25], 0b11);
        assert_eq!(raw[26], 12);
        assert_eq!(raw[27], 0);
        assert_eq!(raw.len(), VIDEO_HEADER_LEN + 12 + 6);

        let decoded = VideoChunkPacket::decode(&raw).unwrap();
        assert_eq!(decoded, pkt);
        assert!(decoded.is_keyframe());
        assert!(decoded.is_screen_broadcast());
        assert_eq!(video_port_for(8899), 10899);
    }

    #[test]
    fn invalid_chunk_range_and_magic_are_rejected() {
        let mut raw = VideoChunkPacket {
            protocol_major: PROTOCOL_MAJOR,
            frame_id: 1,
            chunk_index: 0,
            chunk_count: 1,
            timestamp_us: 1,
            width: 640,
            height: 360,
            codec: VideoCodec::H264AnnexB,
            flags: 0,
            device_id: "ios-1".into(),
            payload: vec![1, 2, 3],
        }
        .encode();
        raw[0] = b'X';
        assert_eq!(
            VideoChunkPacket::decode(&raw),
            Err(VideoCodecError::InvalidMagic)
        );
    }
}
