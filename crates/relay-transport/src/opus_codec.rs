//! Pure-Rust Opus encoder and decoder with Packet Loss Concealment (PLC) via `mousiki`.
//!
//! Configured for AirRelay M1 real-time streaming: 48 kHz stereo, 5 ms low-delay frames
//! (`240` samples/channel), 128 kbps default bitrate (~80 bytes per datagram vs 960 bytes PCM).

use std::fmt;

use mousiki::{Application, Bitrate, Channels, Decoder, Encoder};
use relay_protocol::media::{DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, PCM_SAMPLES_PER_CHANNEL};

/// Default M1 Opus target bitrate (128 kbps stereo fullband music/voice).
pub const DEFAULT_OPUS_BITRATE_BPS: i32 = 128_000;

/// Maximum encoded Opus packet buffer size for a single 5 ms datagram.
const MAX_OPUS_PACKET_BYTES: usize = 512;

/// Interleaved stereo sample count per 5 ms 48 kHz frame.
const FRAME_INTERLEAVED_SAMPLES: usize = PCM_SAMPLES_PER_CHANNEL * DEFAULT_CHANNELS as usize;

#[derive(Debug)]
pub enum OpusCodecError {
    Init(String),
    Encode(String),
    Decode(String),
}

impl fmt::Display for OpusCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Init(msg) => write!(f, "Opus 编解码器初始化失败：{msg}"),
            Self::Encode(msg) => write!(f, "Opus 编码失败：{msg}"),
            Self::Decode(msg) => write!(f, "Opus 解码失败：{msg}"),
        }
    }
}

impl std::error::Error for OpusCodecError {}

/// Real-time 48 kHz stereo low-delay Opus encoder.
pub struct OpusAudioEncoder {
    encoder: Encoder,
    scratch: Vec<u8>,
}

impl OpusAudioEncoder {
    pub fn new_low_delay() -> Result<Self, OpusCodecError> {
        Self::new_low_delay_with_bitrate(DEFAULT_OPUS_BITRATE_BPS as u32)
    }

    pub fn new_low_delay_with_bitrate(bitrate_bps: u32) -> Result<Self, OpusCodecError> {
        let mut encoder = Encoder::new(
            DEFAULT_SAMPLE_RATE_HZ,
            Channels::Stereo,
            Application::LowDelay,
        )
        .map_err(|err| OpusCodecError::Init(format!("{err:?}")))?;
        let clamped = bitrate_bps.clamp(32_000, 510_000) as i32;
        let _ = encoder.set_bitrate(Bitrate::Bits(clamped));
        let _ = encoder.set_complexity(5);
        Ok(Self {
            encoder,
            scratch: vec![0u8; MAX_OPUS_PACKET_BYTES],
        })
    }

    /// Dynamically updates target Opus bitrate in bits/sec without recreating the stream.
    pub fn set_bitrate_bps(&mut self, bitrate_bps: u32) {
        let clamped = bitrate_bps.clamp(32_000, 510_000) as i32;
        let _ = self.encoder.set_bitrate(Bitrate::Bits(clamped));
    }

    /// Encodes one 5 ms interleaved stereo `f32` frame (`480` floats) into an Opus packet.
    pub fn encode_frame(&mut self, pcm_interleaved: &[f32]) -> Result<Vec<u8>, OpusCodecError> {
        let written = self
            .encoder
            .encode_float(pcm_interleaved, &mut self.scratch)
            .map_err(|err| OpusCodecError::Encode(format!("{err:?}")))?;
        Ok(self.scratch[..written].to_vec())
    }
}

/// Real-time 48 kHz stereo Opus decoder supporting native Packet Loss Concealment (PLC).
pub struct OpusAudioDecoder {
    decoder: Decoder,
}

impl OpusAudioDecoder {
    pub fn new() -> Result<Self, OpusCodecError> {
        let decoder = Decoder::new(DEFAULT_SAMPLE_RATE_HZ, Channels::Stereo)
            .map_err(|err| OpusCodecError::Init(format!("{err:?}")))?;
        Ok(Self { decoder })
    }

    /// Decodes an Opus packet into interleaved stereo `f32` samples.
    pub fn decode_frame(&mut self, packet: &[u8]) -> Result<Vec<f32>, OpusCodecError> {
        let mut pcm = vec![0.0f32; FRAME_INTERLEAVED_SAMPLES];
        let frames_per_channel = self
            .decoder
            .decode_float(packet, &mut pcm, false)
            .map_err(|err| OpusCodecError::Decode(format!("{err:?}")))?;
        pcm.truncate(frames_per_channel * usize::from(DEFAULT_CHANNELS));
        Ok(pcm)
    }

    /// Synthesizes one 5 ms concealment frame when a datagram is lost in transit.
    pub fn conceal_frame(&mut self) -> Result<Vec<f32>, OpusCodecError> {
        let mut pcm = vec![0.0f32; FRAME_INTERLEAVED_SAMPLES];
        let frames_per_channel = self
            .decoder
            .conceal_float(&mut pcm)
            .map_err(|err| OpusCodecError::Decode(format!("{err:?}")))?;
        pcm.truncate(frames_per_channel * usize::from(DEFAULT_CHANNELS));
        Ok(pcm)
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::{FRAME_INTERLEAVED_SAMPLES, OpusAudioDecoder, OpusAudioEncoder};

    #[test]
    fn opus_round_trip_compresses_5ms_stereo_and_supports_plc() {
        let mut encoder = OpusAudioEncoder::new_low_delay().expect("encoder init");
        let mut decoder = OpusAudioDecoder::new().expect("decoder init");

        let mut sine = Vec::with_capacity(FRAME_INTERLEAVED_SAMPLES);
        for i in 0..240 {
            let v = (TAU * 440.0 * (i as f32 / 48_000.0)).sin() * 0.5;
            sine.push(v);
            sine.push(v);
        }

        let encoded = encoder.encode_frame(&sine).expect("encode succeeds");
        assert!(!encoded.is_empty());
        // 5 ms PCM is 960 bytes; 128 kbps Opus should be dramatically smaller (~80 bytes).
        assert!(
            encoded.len() < 256,
            "expected compressed Opus packet < 256B, got {}B",
            encoded.len()
        );

        let decoded = decoder.decode_frame(&encoded).expect("decode succeeds");
        assert_eq!(decoded.len(), FRAME_INTERLEAVED_SAMPLES);

        let concealed = decoder.conceal_frame().expect("PLC succeeds");
        assert_eq!(concealed.len(), FRAME_INTERLEAVED_SAMPLES);

        // Verify continuous 20-frame (100 ms) 440 Hz stereo sine does not clip or explode.
        let mut enc2 = OpusAudioEncoder::new_low_delay().expect("enc2");
        let mut dec2 = OpusAudioDecoder::new().expect("dec2");
        let mut sample_idx = 0usize;
        let mut max_abs = 0.0f32;
        for _ in 0..20 {
            let mut frame = Vec::with_capacity(FRAME_INTERLEAVED_SAMPLES);
            for _ in 0..240 {
                let v = (TAU * 440.0 * (sample_idx as f32 / 48_000.0)).sin() * 0.5;
                frame.push(v);
                frame.push(v);
                sample_idx += 1;
            }
            let pkt = enc2.encode_frame(&frame).expect("encode");
            let out = dec2.decode_frame(&pkt).expect("decode");
            for s in out {
                assert!(s.is_finite(), "decoded sample must be finite");
                max_abs = max_abs.max(s.abs());
            }
        }
        assert!(
            (0.3..=0.85).contains(&max_abs),
            "expected clean 0.5-amplitude sine without clipping, got max_abs={max_abs}"
        );
    }
}
