//! Re-exports the shared safe Rust mobile orchestration engine for `relay-ios-ffi`.
//!
//! All core logic lives in `relay-mobile-core` so iOS (C-ABI) and Android (JNI) share one
//! single source of truth without duplicating protocol, pairing, or real-time audio pipelines.

pub use relay_mobile_core::engine::*;
