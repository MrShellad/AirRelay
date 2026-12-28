//! Short-lived Windows WASAPI default microphone capture for acoustic Pulse Ping calibration.
//!
//! Opens the system default capture endpoint at 48 kHz mono `f32`, records a bounded window
//! (< 1 second) while triggering the acoustic probe once capture is live, and immediately
//! stops and releases the microphone.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use relay_core::audio::ACOUSTIC_PING_SAMPLE_RATE_HZ;
use wasapi::{Direction, SampleType, StreamMode, WaveFormat, get_default_device, initialize_mta};

use crate::capture::WindowsAudioError;

/// Captured 48 kHz mono microphone recording paired with the exact sample offset at which
/// the acoustic probe pulse was triggered.
#[derive(Clone, Debug)]
pub struct MicPingRecording {
    pub samples_mono: Vec<f32>,
    pub emit_sample_offset: usize,
}

/// Captures a bounded 48 kHz mono snippet from the default Windows microphone.
///
/// Calls `on_capture_ready()` exactly once right after the first live microphone packet is
/// received so the caller can inject the outgoing probe pulse aligned to `emit_sample_offset`.
pub fn record_default_mic_for_ping<F>(
    post_trigger_duration: Duration,
    mut on_capture_ready: F,
) -> Result<MicPingRecording, WindowsAudioError>
where
    F: FnMut(),
{
    let _ = initialize_mta();
    let device = get_default_device(&Direction::Capture)
        .map_err(|e| WindowsAudioError::Wasapi(format!("未找到可用默认麦克风：{e}")))?;
    let mut audio_client = device
        .get_iaudioclient()
        .map_err(|e| WindowsAudioError::Wasapi(e.to_string()))?;

    let desired_format = WaveFormat::new(
        32,
        32,
        &SampleType::Float,
        ACOUSTIC_PING_SAMPLE_RATE_HZ as usize,
        1,
        None,
    );
    let (def_time, _min_time) = audio_client
        .get_device_period()
        .map_err(|e| WindowsAudioError::Wasapi(e.to_string()))?;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: def_time,
    };
    audio_client
        .initialize_client(&desired_format, &Direction::Capture, &mode)
        .map_err(|e| WindowsAudioError::Wasapi(format!("麦克风初始化失败：{e}")))?;
    let h_event = audio_client
        .set_get_eventhandle()
        .map_err(|e| WindowsAudioError::Wasapi(e.to_string()))?;
    let capture_client = audio_client
        .get_audiocaptureclient()
        .map_err(|e| WindowsAudioError::Wasapi(e.to_string()))?;

    audio_client
        .start_stream()
        .map_err(|e| WindowsAudioError::Wasapi(e.to_string()))?;

    let target_post_samples = ((ACOUSTIC_PING_SAMPLE_RATE_HZ as u64)
        .saturating_mul(post_trigger_duration.as_millis() as u64)
        / 1000) as usize;
    let mut raw_bytes: VecDeque<u8> = VecDeque::with_capacity(4096 * 4);
    let mut samples_mono: Vec<f32> = Vec::with_capacity(target_post_samples + 4800);
    let mut triggered = false;
    let mut emit_sample_offset = 0usize;
    let deadline = Instant::now() + post_trigger_duration + Duration::from_millis(400);

    while Instant::now() < deadline {
        while let Ok(Some(next_frames)) = capture_client.get_next_packet_size() {
            if next_frames == 0 {
                break;
            }
            let needed = next_frames as usize * 4;
            if raw_bytes.capacity() - raw_bytes.len() < needed {
                raw_bytes.reserve(needed);
            }
            if capture_client
                .read_from_device_to_deque(&mut raw_bytes)
                .is_err()
            {
                break;
            }
        }

        while raw_bytes.len() >= 4 {
            let b0 = raw_bytes.pop_front().unwrap_or(0);
            let b1 = raw_bytes.pop_front().unwrap_or(0);
            let b2 = raw_bytes.pop_front().unwrap_or(0);
            let b3 = raw_bytes.pop_front().unwrap_or(0);
            samples_mono.push(f32::from_le_bytes([b0, b1, b2, b3]));
        }

        if !triggered && !samples_mono.is_empty() {
            triggered = true;
            emit_sample_offset = samples_mono.len();
            on_capture_ready();
        }

        if triggered && samples_mono.len() >= emit_sample_offset + target_post_samples {
            break;
        }

        let _ = h_event.wait_for_event(25);
    }

    let _ = audio_client.stop_stream();

    if !triggered {
        return Err(WindowsAudioError::Wasapi(
            "麦克风未返回音频数据，请检查系统麦克风权限".into(),
        ));
    }

    Ok(MicPingRecording {
        samples_mono,
        emit_sample_offset,
    })
}
