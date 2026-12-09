//! Biquad (second-order IIR) filters and a 10-band EQ chain.
//!
//! Formulas are from Robert Bristow-Johnson's "Audio EQ Cookbook"
//! (https://www.w3.org/TR/audio-eq-cookbook/), the standard reference.

use core::f32::consts::PI;
use geist_protocol::{EqBand, EqSettings, FilterKind, EQ_BANDS};
use libm::{cosf, sinf, sqrtf};

/// Normalised coefficients (a0 already divided out).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl Coeffs {
    /// Passes audio through unchanged.
    pub const IDENTITY: Coeffs = Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// Design a filter for one EQ band at sample rate `fs`.
    /// Out-of-range values are clamped rather than rejected, so a bad
    /// message can never produce an unstable filter.
    pub fn design(band: &EqBand, fs: f32) -> Coeffs {
        if !band.enabled {
            return Coeffs::IDENTITY;
        }
        let nyq = fs * 0.5;
        let f0 = band.freq_hz.clamp(10.0, nyq * 0.95);
        let q = band.q.clamp(0.1, 18.0);
        let gain = band.gain_db.clamp(-24.0, 24.0);

        let a = libm::powf(10.0, gain / 40.0);
        let w0 = 2.0 * PI * f0 / fs;
        let (sw, cw) = (sinf(w0), cosf(w0));
        let alpha = sw / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match band.kind {
            FilterKind::Peak => (
                1.0 + alpha * a,
                -2.0 * cw,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cw,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let t = 2.0 * sqrtf(a) * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cw + t),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
                    a * ((a + 1.0) - (a - 1.0) * cw - t),
                    (a + 1.0) + (a - 1.0) * cw + t,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cw),
                    (a + 1.0) + (a - 1.0) * cw - t,
                )
            }
            FilterKind::HighShelf => {
                let t = 2.0 * sqrtf(a) * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cw + t),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
                    a * ((a + 1.0) + (a - 1.0) * cw - t),
                    (a + 1.0) - (a - 1.0) * cw + t,
                    2.0 * ((a - 1.0) - (a + 1.0) * cw),
                    (a + 1.0) - (a - 1.0) * cw - t,
                )
            }
            FilterKind::LowPass => (
                (1.0 - cw) / 2.0,
                1.0 - cw,
                (1.0 - cw) / 2.0,
                1.0 + alpha,
                -2.0 * cw,
                1.0 - alpha,
            ),
            FilterKind::HighPass => (
                (1.0 + cw) / 2.0,
                -(1.0 + cw),
                (1.0 + cw) / 2.0,
                1.0 + alpha,
                -2.0 * cw,
                1.0 - alpha,
            ),
        };
        Coeffs { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }

    /// Gain of this filter in dB at frequency `f` (for drawing the EQ curve).
    pub fn response_db(&self, f: f32, fs: f32) -> f32 {
        // |H(e^jw)|^2 evaluated directly from the coefficients.
        let w = 2.0 * PI * f / fs;
        let (c1, s1) = (cosf(w), sinf(w));
        let (c2, s2) = (cosf(2.0 * w), sinf(2.0 * w));
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        let num = nr * nr + ni * ni;
        let den = dr * dr + di * di;
        10.0 * libm::log10f((num / den).max(1e-20))
    }
}

/// One filter with its own state (Direct Form I, as in the README).
/// Use one per band *per channel*.
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    pub c: Coeffs,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    pub const fn new(c: Coeffs) -> Self {
        Self { c, x1: 0.0, x2: 0.0, y1: 0.0, y2: 0.0 }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let c = &self.c;
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Preamp + [`EQ_BANDS`] biquads for `CH` channels.
pub struct Equalizer<const CH: usize> {
    preamp: f32,
    filters: [[Biquad; EQ_BANDS]; CH],
    pub enabled: bool,
    fs: f32,
}

impl<const CH: usize> Equalizer<CH> {
    pub fn new(settings: &EqSettings, fs: f32) -> Self {
        let mut eq = Self {
            preamp: 1.0,
            filters: [[Biquad::new(Coeffs::IDENTITY); EQ_BANDS]; CH],
            enabled: true,
            fs,
        };
        eq.set(settings);
        eq
    }

    /// Load new settings. Filter state is kept so the change is click-free
    /// for small moves.
    pub fn set(&mut self, settings: &EqSettings) {
        self.preamp = crate::db_to_lin(settings.preamp_db.clamp(-24.0, 12.0));
        for (i, band) in settings.bands.iter().enumerate() {
            let c = Coeffs::design(band, self.fs);
            for ch in self.filters.iter_mut() {
                ch[i].c = c;
            }
        }
    }

    /// Change sample rate (e.g. host switched 48k <-> 96k).
    pub fn set_sample_rate(&mut self, fs: f32, settings: &EqSettings) {
        self.fs = fs;
        self.set(settings);
        for ch in self.filters.iter_mut() {
            for f in ch.iter_mut() {
                f.reset();
            }
        }
    }

    /// Process one sample on channel `ch`.
    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        if !self.enabled {
            return x;
        }
        let mut y = x * self.preamp;
        for f in self.filters[ch].iter_mut() {
            y = f.process(y);
        }
        y
    }
}

/// Total EQ gain in dB at frequency `f` (preamp + all enabled bands).
pub fn total_response_db(settings: &EqSettings, f: f32, fs: f32) -> f32 {
    let mut db = settings.preamp_db;
    for b in settings.bands.iter() {
        if b.enabled {
            db += Coeffs::design(b, fs).response_db(f, fs);
        }
    }
    db
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn band(kind: FilterKind, f: f32, g: f32, q: f32) -> EqBand {
        EqBand { kind, enabled: true, freq_hz: f, gain_db: g, q }
    }

    #[test]
    fn peak_has_gain_at_centre() {
        let c = Coeffs::design(&band(FilterKind::Peak, 1000.0, 6.0, 1.0), FS);
        assert!((c.response_db(1000.0, FS) - 6.0).abs() < 0.05);
        assert!(c.response_db(20.0, FS).abs() < 0.1);
        assert!(c.response_db(18_000.0, FS).abs() < 0.2);
    }

    #[test]
    fn shelves_reach_gain() {
        let lo = Coeffs::design(&band(FilterKind::LowShelf, 100.0, 6.0, 0.707), FS);
        assert!((lo.response_db(20.0, FS) - 6.0).abs() < 0.3);
        assert!(lo.response_db(5000.0, FS).abs() < 0.1);
        let hi = Coeffs::design(&band(FilterKind::HighShelf, 8000.0, -6.0, 0.707), FS);
        assert!((hi.response_db(20_000.0, FS) + 6.0).abs() < 0.5);
    }

    #[test]
    fn flat_is_flat() {
        let s = EqSettings::flat();
        for f in [20.0, 100.0, 1000.0, 10_000.0, 20_000.0] {
            assert!(total_response_db(&s, f, FS).abs() < 1e-3);
        }
    }

    #[test]
    fn processing_matches_response() {
        // Push a 1 kHz sine through a +6 dB peak and measure the output level.
        let mut s = EqSettings::flat();
        s.bands[5] = band(FilterKind::Peak, 1000.0, 6.0, 1.0);
        let mut eq: Equalizer<1> = Equalizer::new(&s, FS);
        let mut peak: f32 = 0.0;
        for n in 0..48_000 {
            let x = 0.25 * sinf(2.0 * PI * 1000.0 * n as f32 / FS);
            let y = eq.process(0, x);
            if n > 4800 {
                peak = peak.max(y.abs());
            }
        }
        let gain_db = crate::lin_to_db(peak / 0.25);
        assert!((gain_db - 6.0).abs() < 0.1, "got {gain_db}");
    }

    #[test]
    fn garbage_input_stays_stable() {
        let b = EqBand { kind: FilterKind::Peak, enabled: true, freq_hz: 1e9, gain_db: 1e9, q: 0.0 };
        let c = Coeffs::design(&b, FS);
        let mut f = Biquad::new(c);
        let mut y = 0.0;
        for _ in 0..10_000 {
            y = f.process(1.0);
        }
        assert!(y.is_finite());
    }
}
