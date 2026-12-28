//! Windows WASAPI loopback capture adapter (48 kHz stereo `f32` PCM in 5 ms frames).
//!
//! Uses `wasapi` shared-mode event-driven loopback with Windows autoconvert to 48 kHz
//! stereo `f32`, pushing fixed 5 ms frames (240 stereo samples = 480 `f32`s) into a
//! bounded queue that drops the newest/excess frame on saturation without blocking capture.

use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
};

use relay_core::audio::AudioCaptureTarget;
use relay_protocol::media::{DEFAULT_CHANNELS, DEFAULT_SAMPLE_RATE_HZ, PCM_SAMPLES_PER_CHANNEL};
use wasapi::{
    AudioClient, Direction, SampleType, StreamMode, WaveFormat, get_default_device, initialize_mta,
};

const FRAME_SAMPLES_INTERLEAVED: usize = PCM_SAMPLES_PER_CHANNEL * DEFAULT_CHANNELS as usize;

/// Errors returned by Windows WASAPI capture or playback adapters.
#[derive(Debug)]
pub enum WindowsAudioError {
    Wasapi(String),
}

impl fmt::Display for WindowsAudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wasapi(msg) => write!(f, "Windows WASAPI 音频设备错误：{msg}"),
        }
    }
}

impl std::error::Error for WindowsAudioError {}

/// Lock-free diagnostic counters for `WasapiLoopbackCapture`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CaptureDebugStats {
    pub frames_sent: u64,
    pub dropped_frames: u64,
    pub discontinuities: u64,
}

/// Active WASAPI loopback capture handle streaming 5 ms 48 kHz stereo `f32` frames.
pub struct WasapiLoopbackCapture {
    stop_flag: Arc<AtomicBool>,
    frames_sent: Arc<AtomicU64>,
    dropped_frames: Arc<AtomicU64>,
    discontinuities: Arc<AtomicU64>,
    worker: Option<JoinHandle<()>>,
}

impl WasapiLoopbackCapture {
    /// Starts capturing Windows audio for the given `AudioCaptureTarget` on a dedicated thread:
    /// - `SystemExcludingSelf`: captures all system audio excluding AirRelay's own process tree.
    /// - `Application { pid, .. }`: captures only the specified application and its child processes.
    pub fn start_for_target_tagged(
        target: AudioCaptureTarget,
        channel_id: usize,
        tx: SyncSender<(usize, Vec<f32>)>,
    ) -> Result<Self, WindowsAudioError> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let frames_sent = Arc::new(AtomicU64::new(0));
        let dropped_frames = Arc::new(AtomicU64::new(0));
        let discontinuities = Arc::new(AtomicU64::new(0));
        let (init_tx, init_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        let stop_for_worker = Arc::clone(&stop_flag);
        let sent_for_worker = Arc::clone(&frames_sent);
        let dropped_for_worker = Arc::clone(&dropped_frames);
        let disc_for_worker = Arc::clone(&discontinuities);

        let worker = thread::Builder::new()
            .name("airrelay-wasapi-loopback".into())
            .spawn(move || {
                run_capture_loop(
                    target,
                    channel_id,
                    stop_for_worker,
                    sent_for_worker,
                    dropped_for_worker,
                    disc_for_worker,
                    tx,
                    init_tx,
                );
            })
            .map_err(|err| WindowsAudioError::Wasapi(err.to_string()))?;

        match init_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop_flag,
                frames_sent,
                dropped_frames,
                discontinuities,
                worker: Some(worker),
            }),
            Ok(Err(err)) => {
                stop_flag.store(true, Ordering::Release);
                let _ = worker.join();
                Err(WindowsAudioError::Wasapi(err))
            }
            Err(_) => Err(WindowsAudioError::Wasapi("WASAPI 采集线程异常退出".into())),
        }
    }

    pub fn debug_stats(&self) -> CaptureDebugStats {
        CaptureDebugStats {
            frames_sent: self.frames_sent.load(Ordering::Relaxed),
            dropped_frames: self.dropped_frames.load(Ordering::Relaxed),
            discontinuities: self.discontinuities.load(Ordering::Relaxed),
        }
    }

    pub fn dropped_frame_count(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for WasapiLoopbackCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn run_capture_loop(
    target: AudioCaptureTarget,
    channel_id: usize,
    stop_flag: Arc<AtomicBool>,
    frames_sent: Arc<AtomicU64>,
    dropped_frames: Arc<AtomicU64>,
    discontinuities: Arc<AtomicU64>,
    tx: SyncSender<(usize, Vec<f32>)>,
    init_tx: SyncSender<Result<(), String>>,
) {
    let setup =
        (|| -> Result<(AudioClient, wasapi::AudioCaptureClient, wasapi::Handle), String> {
            let _ = initialize_mta();
            let desired_format = WaveFormat::new(
                32,
                32,
                &SampleType::Float,
                DEFAULT_SAMPLE_RATE_HZ as usize,
                DEFAULT_CHANNELS as usize,
                None,
            );

            let (mut audio_client, buffer_duration_hns) = match &target {
                AudioCaptureTarget::Application { pid, .. } => {
                    let client = AudioClient::new_application_loopback_client(*pid, true)
                        .map_err(|e| format!("无法采集所选软件进程 (PID {pid})：{e}"))?;
                    // Official wasapi Process Loopback requires `buffer_duration_hns = 0`.
                    (client, 0i64)
                }
                AudioCaptureTarget::SystemExcludingSelf => {
                    // Prefer Windows 10 20348+ / Windows 11 process loopback excluding AirRelay itself
                    // to prevent acoustic feedback; fall back to default render loopback if unavailable.
                    match AudioClient::new_application_loopback_client(std::process::id(), false) {
                        Ok(client) => (client, 0i64),
                        Err(_) => {
                            let device = get_default_device(&Direction::Render)
                                .map_err(|e| e.to_string())?;
                            let client = device.get_iaudioclient().map_err(|e| e.to_string())?;
                            let (def_time, _min_time) =
                                client.get_device_period().map_err(|e| e.to_string())?;
                            (client, def_time)
                        }
                    }
                }
            };

            let mode = StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns,
            };
            audio_client
                .initialize_client(&desired_format, &Direction::Capture, &mode)
                .map_err(|e| e.to_string())?;
            let h_event = audio_client
                .set_get_eventhandle()
                .map_err(|e| e.to_string())?;
            let capture_client = audio_client
                .get_audiocaptureclient()
                .map_err(|e| e.to_string())?;
            audio_client.start_stream().map_err(|e| e.to_string())?;
            Ok((audio_client, capture_client, h_event))
        })();

    let (audio_client, capture_client, h_event) = match setup {
        Ok(parts) => {
            let _ = init_tx.send(Ok(()));
            parts
        }
        Err(err) => {
            let _ = init_tx.send(Err(err));
            return;
        }
    };

    let block_align = DEFAULT_CHANNELS as usize * 4; // 2 channels * f32 (4 bytes)
    let mut raw_bytes: VecDeque<u8> = VecDeque::with_capacity(FRAME_SAMPLES_INTERLEAVED * 4 * 4);
    let mut sample_accum: Vec<f32> = Vec::with_capacity(FRAME_SAMPLES_INTERLEAVED * 2);

    while !stop_flag.load(Ordering::Acquire) {
        // Drain every ready packet from the WASAPI loopback buffer before waiting again.
        while let Ok(Some(next_frames)) = capture_client.get_next_packet_size() {
            if next_frames == 0 {
                break;
            }
            let needed = next_frames as usize * block_align;
            if raw_bytes.capacity() - raw_bytes.len() < needed {
                raw_bytes.reserve(needed);
            }
            match capture_client.read_from_device_to_deque(&mut raw_bytes) {
                Ok(flags) => {
                    if flags.data_discontinuity {
                        discontinuities.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(_) => break,
            }
        }

        while raw_bytes.len() >= 4 {
            let b0 = raw_bytes.pop_front().unwrap_or(0);
            let b1 = raw_bytes.pop_front().unwrap_or(0);
            let b2 = raw_bytes.pop_front().unwrap_or(0);
            let b3 = raw_bytes.pop_front().unwrap_or(0);
            sample_accum.push(f32::from_le_bytes([b0, b1, b2, b3]));

            if sample_accum.len() >= FRAME_SAMPLES_INTERLEAVED {
                let frame: Vec<f32> = sample_accum.drain(..FRAME_SAMPLES_INTERLEAVED).collect();
                if tx.try_send((channel_id, frame)).is_ok() {
                    frames_sent.fetch_add(1, Ordering::Relaxed);
                } else {
                    dropped_frames.fetch_add(1, Ordering::Relaxed);
                }
            }
        }

        let _ = h_event.wait_for_event(50);
    }

    let _ = audio_client.stop_stream();
}
