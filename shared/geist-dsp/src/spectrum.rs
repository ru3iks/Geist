//! Spectrum analysis for the visualizer.
//!
//! Pipeline (same on the app and, later, on the ESP32):
//!
//! ```text
//! 1024 mono samples -> Hann window -> real FFT (microfft) -> |X[k]|
//!   -> group bins into N log-spaced bands -> dB -> smoothing -> bars
//! ```
//!
//! 1024 points at 48 kHz gives 46.9 Hz per FFT bin and a new frame every
//! 21 ms if you hop by the full length. The lowest bands (below ~100 Hz)
//! cover less than one FFT bin each, so neighbouring bars there share a bin;
//! that is normal for a 1024-point analyzer.

use core::f32::consts::PI;
use libm::{cosf, powf, sqrtf};

pub const FFT_LEN: usize = 1024;
pub const FFT_BINS: usize = FFT_LEN / 2;

/// Windowed 1024-point FFT returning normalised magnitudes.
pub struct Fft1024 {
    window: [f32; FFT_LEN],
    scratch: [f32; FFT_LEN],
    mags: [f32; FFT_BINS],
}

impl Fft1024 {
    pub fn new() -> Self {
        let mut window = [0.0; FFT_LEN];
        for (n, w) in window.iter_mut().enumerate() {
            *w = 0.5 - 0.5 * cosf(2.0 * PI * n as f32 / FFT_LEN as f32);
        }
        Self { window, scratch: [0.0; FFT_LEN], mags: [0.0; FFT_BINS] }
    }

    /// Analyse one block. A full-scale sine gives a peak magnitude of ~1.0.
    pub fn process(&mut self, samples: &[f32; FFT_LEN]) -> &[f32; FFT_BINS] {
        for ((d, &x), &w) in self.scratch.iter_mut().zip(samples).zip(&self.window) {
            *d = x * w;
        }
        let spec = microfft::real::rfft_1024(&mut self.scratch);
        // Hann window has coherent gain 0.5, real FFT splits energy over
        // +/- frequencies: amplitude = 2 * |X| / (N * 0.5) = 4|X|/N.
        let scale = 4.0 / FFT_LEN as f32;
        for (k, c) in spec.iter().enumerate() {
            self.mags[k] = sqrtf(c.re * c.re + c.im * c.im) * scale;
        }
        // microfft packs the Nyquist bin into bin 0's imaginary part; DC is
        // useless for a visualizer anyway.
        self.mags[0] = 0.0;
        &self.mags
    }
}

impl Default for Fft1024 {
    fn default() -> Self {
        Self::new()
    }
}

/// Precomputed mapping from FFT bins to `N` log-spaced bands.
pub struct BandLayout<const N: usize> {
    /// For band i, FFT bins `lo[i]..=hi[i]`.
    lo: [u16; N],
    hi: [u16; N],
}

impl<const N: usize> BandLayout<N> {
    /// Bands log-spaced from `f_lo` to `f_hi` Hz at sample rate `fs`.
    pub fn new(fs: f32, f_lo: f32, f_hi: f32) -> Self {
        let bin_hz = fs / FFT_LEN as f32;
        let mut lo = [0u16; N];
        let mut hi = [0u16; N];
        let ratio = f_hi / f_lo;
        for i in 0..N {
            let a = f_lo * powf(ratio, i as f32 / N as f32);
            let b = f_lo * powf(ratio, (i + 1) as f32 / N as f32);
            let mut l = libm::roundf(a / bin_hz) as usize;
            let mut h = libm::roundf(b / bin_hz) as usize;
            l = l.clamp(1, FFT_BINS - 1);
            h = h.clamp(l, FFT_BINS - 1);
            lo[i] = l as u16;
            hi[i] = h as u16;
        }
        Self { lo, hi }
    }

    /// Standard visualizer range, 20 Hz - 20 kHz.
    pub fn audible(fs: f32) -> Self {
        Self::new(fs, 20.0, 20_000.0)
    }

    /// Peak magnitude in each band, converted to dBFS.
    pub fn bands_db(&self, mags: &[f32; FFT_BINS], out: &mut [f32; N]) {
        for (o, (&lo, &hi)) in out.iter_mut().zip(self.lo.iter().zip(&self.hi)) {
            let m = mags[lo as usize..=hi as usize].iter().fold(0.0f32, |a, &b| a.max(b));
            *o = crate::lin_to_db(m);
        }
    }
}

/// Bar smoothing: rise fast, fall slowly, like a real analyzer.
#[derive(Clone, Copy)]
pub struct Smoother {
    /// dB the bar may fall per frame.
    pub fall_db: f32,
}

impl Smoother {
    pub fn apply(&self, prev: &mut [f32], new: &[f32]) {
        for (p, &n) in prev.iter_mut().zip(new) {
            *p = if n > *p { n } else { (*p - self.fall_db).max(n) };
        }
    }
}

/// Map dBFS to 0..=255 with `floor_db` (e.g. -72.0) at 0. This is the scale
/// used by `geist_protocol::Spectrum`.
pub fn db_to_u8(db: f32, floor_db: f32) -> u8 {
    let t = ((db - floor_db) / -floor_db).clamp(0.0, 1.0);
    (t * 255.0 + 0.5) as u8
}

/// Floor used for the wire format.
pub const SPECTRUM_FLOOR_DB: f32 = -72.0;

#[cfg(test)]
mod tests {
    use super::*;
    use libm::sinf;

    #[test]
    fn sine_lands_in_right_band() {
        let fs = 48_000.0;
        let mut x = [0.0f32; FFT_LEN];
        for (n, s) in x.iter_mut().enumerate() {
            *s = sinf(2.0 * PI * 1000.0 * n as f32 / fs);
        }
        let mut fft = Fft1024::new();
        let mags = fft.process(&x);
        let peak = mags.iter().cloned().fold(0.0, f32::max);
        assert!((peak - 1.0).abs() < 0.2, "full-scale sine ~1.0, got {peak}");

        let layout: BandLayout<32> = BandLayout::audible(fs);
        let mut db = [0.0; 32];
        layout.bands_db(mags, &mut db);
        let loudest = (0..32).max_by(|&a, &b| db[a].total_cmp(&db[b])).unwrap();
        // Band edges: 20 * 1000^(i/32). 1 kHz is in band 18.
        assert_eq!(loudest, 18);
        assert!(db[loudest] > -2.0);
        assert!(db[2] < -60.0, "far bands should be quiet, got {}", db[2]);
    }

    #[test]
    fn u8_scale() {
        assert_eq!(db_to_u8(0.0, -72.0), 255);
        assert_eq!(db_to_u8(-72.0, -72.0), 0);
        assert_eq!(db_to_u8(-200.0, -72.0), 0);
        assert_eq!(db_to_u8(6.0, -72.0), 255);
    }
}
