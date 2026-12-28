//! Transport and LAN discovery adapters implementing `relay-core` ports.

#[cfg(feature = "mdns-rs")]
pub mod discovery;
pub mod dual_stack;
pub mod net_info;
pub mod opus_codec;
pub mod pairing;
pub mod quic_audio;
pub mod storage;
#[cfg(feature = "video-decode")]
pub mod udp_video;

#[cfg(feature = "mdns-rs")]
pub use discovery::{LanDiscoveryConfig, LanDiscoveryService, TransportDiscoveryError};
pub use net_info::{
    detect_local_endpoint, detect_local_ipv4, detect_local_transport_hint,
    pick_available_service_port,
};
pub use pairing::{LanPairingTransport, PairingTransportError, SystemPairingCodeGenerator};
pub use quic_audio::{QuicAudioError, QuinnAudioTransport, RemoteControlInbound, StreamDebugStats};
pub use storage::{DeviceStoreError, JsonPairedDeviceStore};
#[cfg(feature = "video-decode")]
pub use udp_video::{DecodedVideoFrame, OpenH264Decoder, UdpVideoError, UdpVideoReceiver};
