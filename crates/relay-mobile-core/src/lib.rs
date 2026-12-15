//! Shared safe Rust orchestration engine for AirRelay mobile clients (iOS & Android).
//!
//! Decoupling boundary:
//! - Reuses `relay-protocol`, `relay-core`, and `relay-transport` (without `mdns-sd`).
//! - Never depends on Swift/Kotlin UI frameworks, JNI, C-ABI, or platform audio/video APIs.
//! - Isolates real-time TX/RX audio frames in lock-avoiding `rtrb` SPSC ring slots so UI polling
//!   never contends with OS audio threads.

pub mod engine;

pub use engine::*;

pub type MobileAudioEngine = IosAudioEngine;
pub type MobileCoreConfig = IosCoreConfig;
pub type MobileCoreSnapshot = IosCoreSnapshot;
