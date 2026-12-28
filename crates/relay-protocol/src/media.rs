//! Real-time audio datagram header and PCM payload framing shared across platforms.
//!
//! M0 uses 5 ms stereo 48 kHz `i16` PCM (240 frames/channel = 960 bytes payload + 32-byte header
//! = 992 bytes total) so every audio frame fits inside a single QUIC Datagram without fragmentation.
//! M1 upgrades to Opus via capability negotiation while reusing the same datagram header.

use std::fmt;

use crate::{PROTOCOL_MAJOR, SessionId, StreamId};

/// Two-byte magic prefix for AirRelay audio datagrams.
pub const AUDIO_MAGIC: [u8; 2] = *b"AA";

/// Two-byte magic prefix for unencrypted LAN UDP audio packets (`device_id` + `AudioDatagram`).
pub const PLAIN_AUDIO_MAGIC: [u8; 2] = *b"AP";

/// Two-byte magic prefix for lightweight 12-byte LAN UDP RTT ping packets.
pub const PLAIN_PING_MAGIC: [u8; 2] = *b"PG";

/// Two-byte magic prefix for lightweight 10-byte LAN UDP RTT pong echo packets.
pub const PLAIN_PONG_MAGIC: [u8; 2] = *b"PO";

/// Two-byte magic prefix for AirRelay MTU-safe LAN UDP video chunk packets.
pub const VIDEO_MAGIC: [u8; 2] = *b"AV";

/// Port offset separating optional unencrypted LAN UDP audio from the primary QUIC/TCP service port.
pub const PLAIN_UDP_PORT_OFFSET: u16 = 1_000;

/// Port offset separating LAN UDP video chunk streams from the primary QUIC/TCP service port.
pub const VIDEO_UDP_PORT_OFFSET: u16 = 2_000;

/// Deterministic unencrypted LAN UDP port derived from a peer's primary service port.
/// Keeps up to 1,000 local multi-instance ports (8899..9898) collision-free.
pub const fn plain_udp_port_for(service_port: u16) -> u16 {
    if service_port <= u16::MAX - PLAIN_UDP_PORT_OFFSET {
        service_port + PLAIN_UDP_PORT_OFFSET
    } else {
        service_port - PLAIN_UDP_PORT_OFFSET
    }
}

/// Deterministic LAN UDP video port derived from a peer's primary service port (`port + 2000`).
pub const fn video_udp_port_for(service_port: u16) -> u16 {
    if service_port <= u16::MAX - VIDEO_UDP_PORT_OFFSET {
        service_port + VIDEO_UDP_PORT_OFFSET
    } else {
        service_port - VIDEO_UDP_PORT_OFFSET
    }
}

/// Two-byte magic prefix for QUIC audio session authentication hello.
pub const AUDIO_HELLO_MAGIC: [u8; 2] = *b"AH";

/// Two-byte magic prefix for QUIC audio session authentication ack.
pub const AUDIO_ACK_MAGIC: [u8; 2] = *b"AK";

/// Fixed 32-byte big-endian binary header size.
pub const AUDIO_HEADER_LEN: usize = 32;

/// Standard internal and wire audio sample rate (48 kHz).
pub const DEFAULT_SAMPLE_RATE_HZ: u32 = 48_000;

/// Standard stereo channel count.
pub const DEFAULT_CHANNELS: u8 = 2;

/// M0 PCM frame duration (5 ms) sized for single-datagram QUIC transmission.
pub const PCM_FRAME_DURATION_MS: u16 = 5;

/// Samples per channel for a 5 ms frame at 48 kHz.
pub const PCM_SAMPLES_PER_CHANNEL: usize = 240;

/// Hi-Res 48 kHz / 24-bit stereo uncompressed PCM bitrate identifier in kbps (`48 * 24 * 2`).
pub const HIRES_PCM24_BITRATE_KBPS: u16 = 2304;

/// Hi-Res 48 kHz / 24-bit stereo uncompressed PCM bitrate in bits/sec.
pub const HIRES_PCM24_BITRATE_BPS: u32 = 2_304_000;

/// Audio payload codec identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum AudioCodec {
    PcmI16,
    Opus,
    /// Hi-Res 48 kHz / 24-bit signed little-endian lossless PCM (sent in 2.5 ms MTU-safe chunks).
    PcmI24,
}

impl AudioCodec {
    pub const fn to_wire(self) -> u8 {
        match self {
            Self::PcmI16 => 1,
            Self::Opus => 2,
            Self::PcmI24 => 3,
        }
    }

    pub const fn from_wire(value: u8) -> Option<Self> {
        match value {
            1 => Some(Self::PcmI16),
            2 => Some(Self::Opus),
            3 => Some(Self::PcmI24),
            _ => None,
        }
    }
}

/// Fixed 32-byte big-endian header preceding every audio datagram payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioDatagramHeader {
    pub protocol_major: u16,
    pub session_id: SessionId,
    pub stream_id: StreamId,
    pub sequence: u32,
    pub capture_timestamp_us: u64,
    pub codec: AudioCodec,
    pub channels: u8,
    pub sample_rate_khz: u8,
    pub flags: u8,
}

/// Complete real-time audio datagram carrying header metadata and encoded audio bytes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioDatagram {
    pub header: AudioDatagramHeader,
    pub payload: Vec<u8>,
}

/// Errors encountered while decoding an audio datagram.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MediaCodecError {
    PacketTooShort,
    InvalidMagic,
    UnsupportedProtocolMajor(u16),
    UnsupportedCodec(u8),
    InvalidChannelCount(u8),
    InvalidSampleRate(u8),
    MisalignedPcmPayload,
}

impl fmt::Display for MediaCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PacketTooShort => write!(f, "audio datagram shorter than 32-byte header"),
            Self::InvalidMagic => write!(f, "invalid audio datagram magic"),
            Self::UnsupportedProtocolMajor(v) => write!(f, "incompatible audio protocol major {v}"),
            Self::UnsupportedCodec(c) => write!(f, "unsupported audio codec id {c}"),
            Self::InvalidChannelCount(ch) => write!(f, "invalid audio channel count {ch}"),
            Self::InvalidSampleRate(khz) => write!(f, "invalid audio sample rate {khz} kHz"),
            Self::MisalignedPcmPayload => write!(f, "PCM i16 payload byte length is not even"),
        }
    }
}

impl std::error::Error for MediaCodecError {}

impl AudioDatagram {
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(AUDIO_HEADER_LEN + self.payload.len());
        buf.extend_from_slice(&AUDIO_MAGIC);
        buf.extend_from_slice(&self.header.protocol_major.to_be_bytes());
        buf.extend_from_slice(&self.header.session_id.0.to_be_bytes());
        buf.extend_from_slice(&self.header.stream_id.0.to_be_bytes());
        buf.extend_from_slice(&self.header.sequence.to_be_bytes());
        buf.extend_from_slice(&self.header.capture_timestamp_us.to_be_bytes());
        buf.push(self.header.codec.to_wire());
        buf.push(self.header.channels);
        buf.push(self.header.sample_rate_khz);
        buf.push(self.header.flags);
        buf.extend_from_slice(&self.payload);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < AUDIO_HEADER_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != AUDIO_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([bytes[2], bytes[3]]);
        if protocol_major != PROTOCOL_MAJOR {
            return Err(MediaCodecError::UnsupportedProtocolMajor(protocol_major));
        }
        let session_id = SessionId(u64::from_be_bytes([
            bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
        ]));
        let stream_id = StreamId(u32::from_be_bytes([
            bytes[12], bytes[13], bytes[14], bytes[15],
        ]));
        let sequence = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let capture_timestamp_us = u64::from_be_bytes([
            bytes[20], bytes[21], bytes[22], bytes[23], bytes[24], bytes[25], bytes[26], bytes[27],
        ]);
        let codec =
            AudioCodec::from_wire(bytes[28]).ok_or(MediaCodecError::UnsupportedCodec(bytes[28]))?;
        let channels = bytes[29];
        if channels == 0 || channels > 8 {
            return Err(MediaCodecError::InvalidChannelCount(channels));
        }
        let sample_rate_khz = bytes[30];
        if sample_rate_khz == 0 {
            return Err(MediaCodecError::InvalidSampleRate(sample_rate_khz));
        }
        let flags = bytes[31];

        Ok(Self {
            header: AudioDatagramHeader {
                protocol_major,
                session_id,
                stream_id,
                sequence,
                capture_timestamp_us,
                codec,
                channels,
                sample_rate_khz,
                flags,
            },
            payload: bytes[AUDIO_HEADER_LEN..].to_vec(),
        })
    }
}

/// Maximum allowed length of a device ID inside an `AudioSessionHello` control frame.
pub const MAX_SESSION_DEVICE_ID_LEN: usize = 128;

/// Lightweight control handshake sent on the first QUIC bidirectional stream before media datagrams.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AudioSessionHello {
    pub protocol_major: u16,
    pub device_id: String,
}

impl AudioSessionHello {
    pub fn encode(&self) -> Vec<u8> {
        let id_bytes = self.device_id.as_bytes();
        let len = id_bytes.len().min(MAX_SESSION_DEVICE_ID_LEN);
        let mut buf = Vec::with_capacity(6 + len);
        buf.extend_from_slice(&AUDIO_HELLO_MAGIC);
        buf.extend_from_slice(&self.protocol_major.to_be_bytes());
        buf.extend_from_slice(&(len as u16).to_be_bytes());
        buf.extend_from_slice(&id_bytes[..len]);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < 6 {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != AUDIO_HELLO_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([bytes[2], bytes[3]]);
        let len = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        if len == 0 || len > MAX_SESSION_DEVICE_ID_LEN || bytes.len() < 6 + len {
            return Err(MediaCodecError::PacketTooShort);
        }
        let device_id = std::str::from_utf8(&bytes[6..6 + len])
            .map_err(|_| MediaCodecError::InvalidMagic)?
            .to_string();
        Ok(Self {
            protocol_major,
            device_id,
        })
    }
}

/// Server authorization response for an incoming QUIC audio session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AudioSessionAck {
    Accepted,
    RejectedUnpaired,
    RejectedIncompatibleVersion,
}

impl AudioSessionAck {
    pub fn encode(self) -> [u8; 3] {
        let code = match self {
            Self::Accepted => 0,
            Self::RejectedUnpaired => 1,
            Self::RejectedIncompatibleVersion => 2,
        };
        [AUDIO_ACK_MAGIC[0], AUDIO_ACK_MAGIC[1], code]
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < 3 {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != AUDIO_ACK_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        match bytes[2] {
            0 => Ok(Self::Accepted),
            1 => Ok(Self::RejectedUnpaired),
            2 => Ok(Self::RejectedIncompatibleVersion),
            _ => Err(MediaCodecError::InvalidMagic),
        }
    }
}

/// Unencrypted LAN UDP audio packet carrying sender identity alongside a canonical `AudioDatagram`.
///
/// Paired-peer trust (`NFR-04`) is still enforced on the receiver via `device_id` allowlist lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlainAudioPacket {
    pub protocol_major: u16,
    pub device_id: String,
    pub datagram: AudioDatagram,
}

impl PlainAudioPacket {
    pub fn encode(&self) -> Vec<u8> {
        let id_bytes = self.device_id.as_bytes();
        let len = id_bytes.len().min(MAX_SESSION_DEVICE_ID_LEN);
        let dgram_bytes = self.datagram.encode();
        let mut buf = Vec::with_capacity(6 + len + dgram_bytes.len());
        buf.extend_from_slice(&PLAIN_AUDIO_MAGIC);
        buf.extend_from_slice(&self.protocol_major.to_be_bytes());
        buf.extend_from_slice(&(len as u16).to_be_bytes());
        buf.extend_from_slice(&id_bytes[..len]);
        buf.extend_from_slice(&dgram_bytes);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < 6 + AUDIO_HEADER_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != PLAIN_AUDIO_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([bytes[2], bytes[3]]);
        if protocol_major != PROTOCOL_MAJOR {
            return Err(MediaCodecError::UnsupportedProtocolMajor(protocol_major));
        }
        let len = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        if len == 0 || len > MAX_SESSION_DEVICE_ID_LEN || bytes.len() < 6 + len + AUDIO_HEADER_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        let device_id = std::str::from_utf8(&bytes[6..6 + len])
            .map_err(|_| MediaCodecError::InvalidMagic)?
            .to_string();
        let datagram = AudioDatagram::decode(&bytes[6 + len..])?;
        Ok(Self {
            protocol_major,
            device_id,
            datagram,
        })
    }
}

/// Fixed 12-byte LAN UDP RTT probe sent periodically by a plain UDP audio sender.
/// Also carries the sender's most recently measured one-way latency so the receiver can display it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlainPingPacket {
    pub sent_us: u64,
    pub sender_one_way_ms: Option<u16>,
}

impl PlainPingPacket {
    pub const WIRE_LEN: usize = 12;

    pub fn encode(self) -> [u8; Self::WIRE_LEN] {
        let mut out = [0u8; Self::WIRE_LEN];
        out[0..2].copy_from_slice(&PLAIN_PING_MAGIC);
        out[2..10].copy_from_slice(&self.sent_us.to_be_bytes());
        let reported = self.sender_one_way_ms.unwrap_or(u16::MAX);
        out[10..12].copy_from_slice(&reported.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < Self::WIRE_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != PLAIN_PING_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let sent_us = u64::from_be_bytes([
            bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9],
        ]);
        let reported = u16::from_be_bytes([bytes[10], bytes[11]]);
        Ok(Self {
            sent_us,
            sender_one_way_ms: (reported != u16::MAX).then_some(reported),
        })
    }
}

/// Fixed 10-byte LAN UDP RTT pong echoed immediately by the plain UDP receiver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlainPongPacket {
    pub sent_us: u64,
}

impl PlainPongPacket {
    pub const WIRE_LEN: usize = 10;

    pub fn encode(self) -> [u8; Self::WIRE_LEN] {
        let mut out = [0u8; Self::WIRE_LEN];
        out[0..2].copy_from_slice(&PLAIN_PONG_MAGIC);
        out[2..10].copy_from_slice(&self.sent_us.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < Self::WIRE_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != PLAIN_PONG_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let sent_us = u64::from_be_bytes([
            bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9],
        ]);
        Ok(Self { sent_us })
    }
}

/// Video payload codec identifier for AirRelay LAN video chunk streams.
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

/// Fixed 28-byte big-endian video chunk header (`b"AV"` magic) preceding `device_id` + payload.
pub const VIDEO_HEADER_LEN: usize = 28;
pub const VIDEO_FLAG_KEYFRAME: u8 = 1 << 0;
pub const VIDEO_FLAG_SCREEN_BROADCAST: u8 = 1 << 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VideoChunkHeader {
    pub protocol_major: u16,
    pub frame_id: u32,
    pub chunk_index: u16,
    pub chunk_count: u16,
    pub capture_timestamp_us: u64,
    pub width: u16,
    pub height: u16,
    pub codec: VideoCodec,
    pub flags: u8,
}

/// MTU-safe fragmented video access unit packet shared between iOS senders and desktop receivers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VideoChunkPacket {
    pub header: VideoChunkHeader,
    pub device_id: String,
    pub payload: Vec<u8>,
}

impl VideoChunkPacket {
    pub fn encode(&self) -> Vec<u8> {
        let id_bytes = self.device_id.as_bytes();
        let id_len = id_bytes.len().min(MAX_SESSION_DEVICE_ID_LEN);
        let mut buf = Vec::with_capacity(VIDEO_HEADER_LEN + id_len + self.payload.len());
        buf.extend_from_slice(&VIDEO_MAGIC);
        buf.extend_from_slice(&self.header.protocol_major.to_be_bytes());
        buf.extend_from_slice(&self.header.frame_id.to_be_bytes());
        buf.extend_from_slice(&self.header.chunk_index.to_be_bytes());
        buf.extend_from_slice(&self.header.chunk_count.to_be_bytes());
        buf.extend_from_slice(&self.header.capture_timestamp_us.to_be_bytes());
        buf.extend_from_slice(&self.header.width.to_be_bytes());
        buf.extend_from_slice(&self.header.height.to_be_bytes());
        buf.push(self.header.codec.to_wire());
        buf.push(self.header.flags);
        buf.push(id_len as u8);
        buf.push(0);
        buf.extend_from_slice(&id_bytes[..id_len]);
        buf.extend_from_slice(&self.payload);
        buf
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, MediaCodecError> {
        if bytes.len() < VIDEO_HEADER_LEN {
            return Err(MediaCodecError::PacketTooShort);
        }
        if bytes[0..2] != VIDEO_MAGIC {
            return Err(MediaCodecError::InvalidMagic);
        }
        let protocol_major = u16::from_be_bytes([bytes[2], bytes[3]]);
        if protocol_major != PROTOCOL_MAJOR {
            return Err(MediaCodecError::UnsupportedProtocolMajor(protocol_major));
        }
        let frame_id = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let chunk_index = u16::from_be_bytes([bytes[8], bytes[9]]);
        let chunk_count = u16::from_be_bytes([bytes[10], bytes[11]]);
        let capture_timestamp_us = u64::from_be_bytes([
            bytes[12], bytes[13], bytes[14], bytes[15], bytes[16], bytes[17], bytes[18], bytes[19],
        ]);
        let width = u16::from_be_bytes([bytes[20], bytes[21]]);
        let height = u16::from_be_bytes([bytes[22], bytes[23]]);
        let codec =
            VideoCodec::from_wire(bytes[24]).ok_or(MediaCodecError::UnsupportedCodec(bytes[24]))?;
        let flags = bytes[25];
        let id_len = usize::from(bytes[26]);
        if id_len == 0
            || id_len > MAX_SESSION_DEVICE_ID_LEN
            || bytes.len() < VIDEO_HEADER_LEN + id_len
        {
            return Err(MediaCodecError::PacketTooShort);
        }
        let device_id = std::str::from_utf8(&bytes[VIDEO_HEADER_LEN..VIDEO_HEADER_LEN + id_len])
            .map_err(|_| MediaCodecError::InvalidMagic)?
            .to_string();
        Ok(Self {
            header: VideoChunkHeader {
                protocol_major,
                frame_id,
                chunk_index,
                chunk_count,
                capture_timestamp_us,
                width,
                height,
                codec,
                flags,
            },
            device_id,
            payload: bytes[VIDEO_HEADER_LEN + id_len..].to_vec(),
        })
    }
}

/// Quantizes normalized `f32` (`-1.0..=1.0`) interleaved samples into little-endian `i16` PCM bytes.
pub fn encode_pcm_f32_to_i16(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let quantized = (clamped * f32::from(i16::MAX)).round() as i16;
        out.extend_from_slice(&quantized.to_le_bytes());
    }
    out
}

/// Decodes little-endian `i16` PCM bytes into normalized `f32` (`-1.0..=1.0`) interleaved samples.
pub fn decode_pcm_i16_to_f32(bytes: &[u8]) -> Result<Vec<f32>, MediaCodecError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(MediaCodecError::MisalignedPcmPayload);
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for chunk in bytes.chunks_exact(2) {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        out.push(f32::from(sample) / f32::from(i16::MAX));
    }
    Ok(out)
}

const PCM_I24_MAX_F32: f32 = 8_388_607.0;

/// Quantizes normalized `f32` (`-1.0..=1.0`) interleaved samples into packed 24-bit signed
/// little-endian PCM bytes (`3 bytes/sample`, preserving full `f32` 24-bit mantissa precision).
pub fn encode_pcm_f32_to_i24(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 3);
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let quantized = (clamped * PCM_I24_MAX_F32).round() as i32;
        let le = quantized.to_le_bytes();
        out.extend_from_slice(&le[..3]);
    }
    out
}

/// Decodes packed 24-bit signed little-endian PCM bytes into normalized `f32` (`-1.0..=1.0`) samples.
pub fn decode_pcm_i24_to_f32(bytes: &[u8]) -> Result<Vec<f32>, MediaCodecError> {
    if !bytes.len().is_multiple_of(3) {
        return Err(MediaCodecError::MisalignedPcmPayload);
    }
    let mut out = Vec::with_capacity(bytes.len() / 3);
    for chunk in bytes.chunks_exact(3) {
        let sign = if (chunk[2] & 0x80) != 0 { 0xFF } else { 0x00 };
        let val = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], sign]);
        out.push((val as f32 / PCM_I24_MAX_F32).clamp(-1.0, 1.0));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        AUDIO_HEADER_LEN, AudioCodec, AudioDatagram, AudioDatagramHeader, MediaCodecError,
        PCM_SAMPLES_PER_CHANNEL, decode_pcm_i16_to_f32, decode_pcm_i24_to_f32,
        encode_pcm_f32_to_i16, encode_pcm_f32_to_i24,
    };
    use crate::{PROTOCOL_MAJOR, SessionId, StreamId};

    #[test]
    fn audio_datagram_round_trip_and_mtu_budget() {
        let samples = vec![0.5f32; PCM_SAMPLES_PER_CHANNEL * 2];
        let payload = encode_pcm_f32_to_i16(&samples);
        let dgram = AudioDatagram {
            header: AudioDatagramHeader {
                protocol_major: PROTOCOL_MAJOR,
                session_id: SessionId(0x1234_5678),
                stream_id: StreamId(1),
                sequence: 42,
                capture_timestamp_us: 1_500_000,
                codec: AudioCodec::PcmI16,
                channels: 2,
                sample_rate_khz: 48,
                flags: 0,
            },
            payload,
        };

        let encoded = dgram.encode();
        assert_eq!(encoded.len(), AUDIO_HEADER_LEN + 960);
        assert!(
            encoded.len() < 1150,
            "must fit inside a single QUIC datagram"
        );

        let decoded = AudioDatagram::decode(&encoded).unwrap();
        assert_eq!(decoded, dgram);

        let recovered = decode_pcm_i16_to_f32(&decoded.payload).unwrap();
        assert_eq!(recovered.len(), samples.len());
        assert!((recovered[0] - 0.5).abs() < 0.001);

        // Hi-Res 24-bit 2.5 ms sub-frame (120 stereo pairs = 720 bytes) stays well under 1200 B MTU.
        let hires_chunk = vec![0.123_456_7f32, -0.765_432_1f32]
            .into_iter()
            .cycle()
            .take(PCM_SAMPLES_PER_CHANNEL)
            .collect::<Vec<_>>();
        let p24 = encode_pcm_f32_to_i24(&hires_chunk);
        assert_eq!(p24.len(), 720);
        assert!(AUDIO_HEADER_LEN + p24.len() < 1200);
        let back24 = decode_pcm_i24_to_f32(&p24).unwrap();
        assert_eq!(back24.len(), hires_chunk.len());
        assert!((back24[0] - 0.123_456_7).abs() < 1e-6);
        assert!((back24[1] + 0.765_432_1).abs() < 1e-6);
    }

    #[test]
    fn incompatible_major_version_is_rejected() {
        let mut raw = AudioDatagram {
            header: AudioDatagramHeader {
                protocol_major: PROTOCOL_MAJOR + 1,
                session_id: SessionId(1),
                stream_id: StreamId(1),
                sequence: 0,
                capture_timestamp_us: 0,
                codec: AudioCodec::PcmI16,
                channels: 2,
                sample_rate_khz: 48,
                flags: 0,
            },
            payload: vec![0, 0, 0, 0],
        }
        .encode();

        assert_eq!(
            AudioDatagram::decode(&raw),
            Err(MediaCodecError::UnsupportedProtocolMajor(
                PROTOCOL_MAJOR + 1
            ))
        );

        raw[0] = b'X';
        assert_eq!(
            AudioDatagram::decode(&raw),
            Err(MediaCodecError::InvalidMagic)
        );
    }

    #[test]
    fn plain_udp_packet_round_trips_within_mtu_and_derives_distinct_port() {
        use super::{PlainAudioPacket, plain_udp_port_for};

        assert_eq!(plain_udp_port_for(8899), 9899);
        assert_eq!(plain_udp_port_for(65000), 64000);

        let pkt = PlainAudioPacket {
            protocol_major: PROTOCOL_MAJOR,
            device_id: "ios-iphone-16pro-a1b2c3d4".into(),
            datagram: AudioDatagram {
                header: AudioDatagramHeader {
                    protocol_major: PROTOCOL_MAJOR,
                    session_id: SessionId(99),
                    stream_id: StreamId(1),
                    sequence: 7,
                    capture_timestamp_us: 123_456,
                    codec: AudioCodec::PcmI16,
                    channels: 2,
                    sample_rate_khz: 48,
                    flags: 0,
                },
                payload: vec![0u8; 960],
            },
        };
        let encoded = pkt.encode();
        assert!(
            encoded.len() < 1200,
            "plain UDP PCM packet must fit in a single LAN MTU"
        );
        let decoded = PlainAudioPacket::decode(&encoded).unwrap();
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn plain_ping_pong_and_video_chunk_packets_round_trip() {
        use super::{
            PlainPingPacket, PlainPongPacket, VIDEO_FLAG_KEYFRAME, VideoChunkHeader,
            VideoChunkPacket, VideoCodec, video_udp_port_for,
        };

        assert_eq!(video_udp_port_for(8899), 10899);

        let ping = PlainPingPacket {
            sent_us: 987_654_321,
            sender_one_way_ms: Some(4),
        };
        assert_eq!(PlainPingPacket::decode(&ping.encode()).unwrap(), ping);

        let pong = PlainPongPacket {
            sent_us: 987_654_321,
        };
        assert_eq!(PlainPongPacket::decode(&pong.encode()).unwrap(), pong);

        let vchunk = VideoChunkPacket {
            header: VideoChunkHeader {
                protocol_major: PROTOCOL_MAJOR,
                frame_id: 42,
                chunk_index: 0,
                chunk_count: 3,
                capture_timestamp_us: 1_234_567,
                width: 1920,
                height: 1080,
                codec: VideoCodec::H264AnnexB,
                flags: VIDEO_FLAG_KEYFRAME,
            },
            device_id: "ios-iphone-16pro".into(),
            payload: vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x42],
        };
        let encoded = vchunk.encode();
        assert_eq!(VideoChunkPacket::decode(&encoded).unwrap(), vchunk);
    }
}
