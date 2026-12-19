//! `tvos-app-miracast` — Segregated Miracast cast app bridge.

pub mod error;
pub mod service;

pub use error::ServiceError;
pub use service::{CoreEventCallback, MiracastRtspOutcome, MiracastService};
pub use tvos_protocol::{CastBridge, DisplayArbitrator};
