//! The arithmetic that decides how the pointer moves.
//!
//! This lives outside the firmware for one reason: it has to be testable on a
//! desk. The pipeline from head rate to pointer movement is pure arithmetic over a
//! stream of samples, so a recorded session is a complete test input, and every
//! constant in it was chosen from one. Keeping that arithmetic in a crate that
//! builds for the host means the tool that picks the constants runs *the*
//! implementation rather than a paraphrase of it in another language, which is the
//! failure mode this arrangement exists to avoid.
//!
//! The firmware depends on this with `default-features = false`, so the crate is
//! `no_std` there. With the `std` feature it additionally knows how to load a capture,
//! which is what the tests and the two examples use: `replay` scores the pipeline, and
//! `session` reports what a recording contains.
//!
//! What is here is everything that is a decision. What is not here is everything
//! that is a wire: the I2C driver, the USB stack and the guided calibration
//! prompts all stay in the firmware, because none of them can be tested without
//! the hardware anyway.

#![cfg_attr(not(feature = "std"), no_std)]

#[cfg(feature = "std")]
pub mod capture;
pub mod head;
pub mod pointer;
pub mod settings;
pub mod vec3;

pub use head::HeadFrame;
pub use pointer::{Move, Pointer};
pub use settings::{Settings, Smoothing};

/// Millidegrees per second per raw gyro count, at the plus or minus 245 dps range
/// the firmware configures. The firmware does this conversion in integers to keep
/// it exact; the host tools need the same number.
pub const GYRO_MDPS_PER_COUNT: f32 = 8.75;

/// Milli-g per raw accelerometer count, at plus or minus 2 g.
pub const ACCEL_MG_PER_COUNT: f32 = 0.061;
