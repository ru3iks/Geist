//! # geist-dsp
//!
//! The signal-processing pieces Geist needs, written once and used in two
//! places:
//!
//! * The companion app uses them today (EQ curve drawing, visualizer).
//! * The firmware can use the exact same code later (applying the EQ to the
//!   USB audio stream, running the visualizer on-device).
//!
//! `no_std`, no allocator, `f32` only (the ESP32-S3 has a hardware FPU for
//! single precision but not double).
#![no_std]

pub mod biquad;
pub mod spectrum;

pub use biquad::{Biquad, Coeffs, Equalizer};
pub use spectrum::{BandLayout, Fft1024, Smoother, FFT_LEN};

/// dB -> linear amplitude.
#[inline]
pub fn db_to_lin(db: f32) -> f32 {
    libm::powf(10.0, db / 20.0)
}

/// linear amplitude -> dB, floored at -140 dB so silence is not -inf.
#[inline]
pub fn lin_to_db(x: f32) -> f32 {
    20.0 * libm::log10f(if x > 1e-7 { x } else { 1e-7 })
}
