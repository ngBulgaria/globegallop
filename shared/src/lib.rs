//! Pure game logic shared by the server (native) and the client (wasm32).
//!
//! No I/O lives here. Everything must compile for both native targets and
//! `wasm32-unknown-unknown`. Simulation code sticks to `+ - * / sqrt` on
//! floats so results are bit-identical across platforms (no `sin`/`exp`).

pub mod billboards;
pub mod bot;
pub mod by_road;
pub mod coded;
pub mod contact;
pub mod golden;
pub mod hazards;
pub mod herds;
pub mod horses;
pub mod magic;
pub mod names;
pub mod net;
pub mod obstacles;
pub mod protocol;
pub mod race;
pub mod recording;
pub mod regions;
pub mod ride;
pub mod rider;
pub mod rng;
pub mod room;
pub mod sim;
pub mod standings;
pub mod steady;
pub mod tuning;
pub mod watch;
pub mod world;

#[cfg(feature = "wasm")]
mod wasm;

pub use protocol::PROTOCOL_VERSION;

/// Default simulation rate, ticks per second (server and client).
pub const DEFAULT_TICK_RATE: u32 = 20;
