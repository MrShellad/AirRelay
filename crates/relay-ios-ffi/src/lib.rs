//! iOS application orchestration and narrow C-ABI FFI boundary for AirRelay.
//!
//! Decoupling boundary:
//! - `engine` contains 100% safe Rust orchestration reusing `relay-protocol`, `relay-core`,
//!   and `relay-transport` (without `mdns-sd`, since iOS uses native `Network.framework` Bonjour).
//! - `ffi` exposes a minimal C-ABI surface (`include/airrelay_ios.h`) consumed by Swift.

pub mod engine;
pub mod ffi;
