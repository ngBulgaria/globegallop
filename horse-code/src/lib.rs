//! The code of the featured race's horses (M31): every
//! `horses/NN-name/ride.rs`, gathered and checked by `build.rs` (its rules:
//! `check.rs`; what the code sees and answers: `gallop-horse-api`).
//!
//! There is no standard library here, so a horse's code can't reach files,
//! the network or the clock, nor take more memory than it is given.

#![no_std]
#![forbid(unsafe_code)]

pub use gallop_horse_api::Code;

include!(concat!(env!("OUT_DIR"), "/horses.rs"));

/// The prebuilt front runner written as a horse's code, to try things with.
/// No horse of the stable rides by it.
pub const EXAMPLE: Code = example::ride;
