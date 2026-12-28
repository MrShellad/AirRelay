//! Windows WASAPI loopback capture (system excluding self & per-application process tree),
//! running application enumeration, and low-latency audio playback adapters.

mod accessibility;
pub mod autostart;
pub mod capture;
pub mod mf_video;
pub mod mic_capture;
pub mod playback;
pub mod processes;
pub mod tray;
pub mod virtual_cam;
pub mod virtual_mic;

pub use accessibility::prefers_reduced_motion;
pub use autostart::{is_launch_at_startup_enabled, set_launch_at_startup};
pub use capture::{CaptureDebugStats, WasapiLoopbackCapture, WindowsAudioError};
pub use mf_video::{MfH264Decoder, list_video_decode_adapters};
pub use mic_capture::{MicPingRecording, record_default_mic_for_ping};
pub use playback::{PlaybackDebugStats, WasapiAudioPlayback, list_audio_output_devices};
pub use processes::list_capturable_applications;
pub use tray::{TrayAction, WindowsTray};
pub use virtual_cam::{
    WindowsVirtualCameraSink, is_mf_virtual_camera_api_supported,
    is_virtual_camera_com_source_registered,
};
pub use virtual_mic::{
    NativeDriverVirtualMicSink, ThirdPartyBridgeVirtualMicSink, is_native_driver_ipc_present,
    probe_virtual_mic_status,
};
