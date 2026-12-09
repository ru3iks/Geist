//! Visualizer: capture what Windows is playing (WASAPI loopback), analyse it
//! with `geist-dsp`, send bars to the UI and to the device.
//!
//! ```text
//! capture thread --(mono samples)--> Ring --> analysis thread (30 fps)
//!                                              |-- "visualizer" event -> UI
//!                                              '-- Spectrum frame -> device
//! ```
//!
//! On non-Windows builds the capture thread generates a test signal instead.

use crate::device::DeviceHandle;
use crate::eq::EqStore;
use geist_dsp::spectrum::{db_to_u8, SPECTRUM_FLOOR_DB};
use geist_dsp::{BandLayout, Equalizer, Fft1024, Smoother, FFT_LEN};
use geist_protocol::{Spectrum, SPECTRUM_BINS};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// Bars drawn in the app (the device gets SPECTRUM_BINS).
pub const UI_BINS: usize = 64;
const WAVE_POINTS: usize = 256;
const FRAME: Duration = Duration::from_millis(33);

/// Toggles from the UI.
pub struct VizOptions {
    /// Run the captured audio through the EQ before analysing, so the
    /// visualizer shows roughly what the device will output.
    pub preview_eq: AtomicBool,
    /// Stream spectrum frames to the device (until the firmware does its own).
    pub stream_to_device: AtomicBool,
}

impl Default for VizOptions {
    fn default() -> Self {
        Self { preview_eq: AtomicBool::new(false), stream_to_device: AtomicBool::new(true) }
    }
}

#[derive(Deserialize)]
pub struct VizOptionsIn {
    pub preview_eq: Option<bool>,
    pub stream_to_device: Option<bool>,
}

#[derive(Serialize, Clone)]
struct VizFrame {
    /// dBFS per log-spaced band, 20 Hz - 20 kHz, smoothed.
    bins: Vec<f32>,
    /// Oscilloscope points, -1..1.
    wave: Vec<f32>,
    peak_db: f32,
    rms_db: f32,
    sample_rate: u32,
    /// Name of the output device being captured.
    source: String,
    active: bool,
}

/// Mono samples from the capture callback. Kept small and simple: the
/// analysis thread only ever wants "everything since I last looked".
pub struct Ring {
    buf: Vec<f32>,
    write: usize,
    total: u64,
    pub sample_rate: u32,
    pub source: String,
    last_write: Option<Instant>,
}

impl Ring {
    fn new() -> Self {
        Self {
            buf: vec![0.0; FFT_LEN * 16],
            write: 0,
            total: 0,
            sample_rate: 48_000,
            source: String::new(),
            last_write: None,
        }
    }

    pub fn push_interleaved(&mut self, data: &[f32], channels: usize) {
        let ch = channels.max(1);
        let inv = 1.0 / ch as f32;
        for frame in data.chunks(ch) {
            let m = frame.iter().sum::<f32>() * inv;
            self.buf[self.write] = m;
            self.write = (self.write + 1) % self.buf.len();
            self.total += 1;
        }
        self.last_write = Some(Instant::now());
    }

    /// Copy samples written after `since` (at most the ring size).
    fn read_since(&self, since: u64, out: &mut Vec<f32>) -> u64 {
        let new = (self.total - since).min(self.buf.len() as u64) as usize;
        out.clear();
        let len = self.buf.len();
        let start = (self.write + len - new) % len;
        for i in 0..new {
            out.push(self.buf[(start + i) % len]);
        }
        self.total
    }
}

pub fn spawn(app: AppHandle, device: DeviceHandle, eq: Arc<EqStore>, opts: Arc<VizOptions>) {
    let ring = Arc::new(Mutex::new(Ring::new()));
    capture::spawn(ring.clone());
    std::thread::Builder::new()
        .name("geist-viz".into())
        .spawn(move || analysis_loop(app, device, eq, opts, ring))
        .unwrap();
}

fn analysis_loop(
    app: AppHandle,
    device: DeviceHandle,
    eq_store: Arc<EqStore>,
    opts: Arc<VizOptions>,
    ring: Arc<Mutex<Ring>>,
) {
    let mut fft = Fft1024::new();
    let mut fs = 48_000u32;
    let mut ui_layout: BandLayout<UI_BINS> = BandLayout::audible(fs as f32);
    let mut dev_layout: BandLayout<SPECTRUM_BINS> = BandLayout::audible(fs as f32);
    let mut eq_state = eq_store.get();
    let mut eq: Equalizer<1> = Equalizer::new(&eq_state.settings, fs as f32);

    let mut history = [0.0f32; FFT_LEN];
    let mut fresh = Vec::with_capacity(FFT_LEN * 16);
    let mut cursor = 0u64;
    let mut ui_bars = [SPECTRUM_FLOOR_DB; UI_BINS];
    let mut dev_bars = [SPECTRUM_FLOOR_DB; SPECTRUM_BINS];
    let ui_smooth = Smoother { fall_db: 1.2 };
    let dev_smooth = Smoother { fall_db: 2.0 };
    let mut was_active = false;

    loop {
        let tick = Instant::now();

        let (active, source) = {
            let r = ring.lock().unwrap();
            if r.sample_rate != fs && r.sample_rate > 0 {
                fs = r.sample_rate;
                ui_layout = BandLayout::audible(fs as f32);
                dev_layout = BandLayout::audible(fs as f32);
                eq.set_sample_rate(fs as f32, &eq_state.settings);
            }
            cursor = r.read_since(cursor, &mut fresh);
            let active = r.last_write.is_some_and(|t| t.elapsed() < Duration::from_millis(250));
            (active, r.source.clone())
        };

        // Keep the preview EQ in sync with the editor.
        let latest = eq_store.get();
        if latest.settings != eq_state.settings || latest.enabled != eq_state.enabled {
            eq_state = latest;
            eq.set(&eq_state.settings);
        }
        eq.enabled = eq_state.enabled && opts.preview_eq.load(Ordering::Relaxed);

        // WASAPI loopback delivers nothing while nothing plays: feed silence
        // so the bars fall instead of freezing.
        if !active {
            fresh.clear();
            fresh.resize(FFT_LEN / 2, 0.0);
        }
        for s in fresh.iter_mut() {
            *s = eq.process(0, *s);
        }
        let n = fresh.len().min(FFT_LEN);
        history.copy_within(n.., 0);
        history[FFT_LEN - n..].copy_from_slice(&fresh[fresh.len() - n..]);

        let mags = fft.process(&history);
        let mut ui_db = [0.0; UI_BINS];
        ui_layout.bands_db(mags, &mut ui_db);
        ui_smooth.apply(&mut ui_bars, &ui_db);
        let mut dev_db = [0.0; SPECTRUM_BINS];
        dev_layout.bands_db(mags, &mut dev_db);
        dev_smooth.apply(&mut dev_bars, &dev_db);

        let peak = history.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        let rms = (history.iter().map(|x| x * x).sum::<f32>() / FFT_LEN as f32).sqrt();
        let wave: Vec<f32> = history.iter().step_by(FFT_LEN / WAVE_POINTS).copied().collect();

        let _ = app.emit(
            "visualizer",
            VizFrame {
                bins: ui_bars.to_vec(),
                wave,
                peak_db: geist_dsp::lin_to_db(peak),
                rms_db: geist_dsp::lin_to_db(rms),
                sample_rate: fs,
                source,
                active,
            },
        );

        // Send to the device while audio plays, plus one last frame after it
        // stops so the device's bars can settle.
        if opts.stream_to_device.load(Ordering::Relaxed)
            && device.is_connected()
            && !device.has_local_spectrum()
            && (active || was_active)
        {
            let mut bins = [0u8; SPECTRUM_BINS];
            for (b, &db) in bins.iter_mut().zip(dev_bars.iter()) {
                *b = db_to_u8(db, SPECTRUM_FLOOR_DB);
            }
            let peak = db_to_u8(geist_dsp::lin_to_db(peak), SPECTRUM_FLOOR_DB);
            device.send_spectrum(Spectrum { bins, peak });
        }
        was_active = active;

        if let Some(rest) = FRAME.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
}

// ---------------------------------------------------------------------------
// Capture: Windows (WASAPI loopback through cpal)
// ---------------------------------------------------------------------------
#[cfg(windows)]
mod capture {
    use super::Ring;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    pub fn spawn(ring: Arc<Mutex<Ring>>) {
        std::thread::Builder::new()
            .name("geist-capture".into())
            .spawn(move || loop {
                // Runs until the stream breaks or the default output device
                // changes (e.g. you plug in Geist), then starts over.
                if let Err(e) = run(&ring) {
                    eprintln!("[capture] {e}");
                }
                std::thread::sleep(Duration::from_secs(1));
            })
            .unwrap();
    }

    fn run(ring: &Arc<Mutex<Ring>>) -> Result<(), String> {
        let host = cpal::default_host();
        let dev = host.default_output_device().ok_or("no output device")?;
        let dev_id = dev.id().ok();
        let name = dev.description().map(|d| d.name().to_string()).unwrap_or_default();
        let supported = dev.default_output_config().map_err(|e| e.to_string())?;
        let channels = supported.channels() as usize;
        let format = supported.sample_format();
        let config = supported.config();

        {
            let mut r = ring.lock().unwrap();
            r.sample_rate = config.sample_rate;
            r.source = name;
        }

        let broken = Arc::new(AtomicBool::new(false));
        let b2 = broken.clone();
        let on_err = move |e: cpal::Error| {
            eprintln!("[capture] stream error: {e}");
            b2.store(true, Ordering::Relaxed);
        };

        // cpal's WASAPI backend switches to loopback mode automatically when
        // an *input* stream is built on an *output* device.
        let r = ring.clone();
        let stream = match format {
            cpal::SampleFormat::F32 => dev.build_input_stream::<f32, _, _>(
                config,
                move |data, _| r.lock().unwrap().push_interleaved(data, channels),
                on_err,
                None,
            ),
            cpal::SampleFormat::I16 => {
                let mut tmp = Vec::new();
                dev.build_input_stream::<i16, _, _>(
                    config,
                    move |data, _| {
                        tmp.clear();
                        tmp.extend(data.iter().map(|&s| s as f32 / 32768.0));
                        r.lock().unwrap().push_interleaved(&tmp, channels);
                    },
                    on_err,
                    None,
                )
            }
            other => return Err(format!("unsupported sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;

        loop {
            std::thread::sleep(Duration::from_secs(2));
            if broken.load(Ordering::Relaxed) {
                return Err("stream stopped".into());
            }
            let current = host.default_output_device().and_then(|d| d.id().ok());
            if current != dev_id {
                return Ok(()); // default device changed: restart on the new one
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Capture: elsewhere, a test signal (sweeping tone + bass pulse + noise)
// ---------------------------------------------------------------------------
#[cfg(not(windows))]
mod capture {
    use super::Ring;
    use std::f32::consts::PI;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    pub fn spawn(ring: Arc<Mutex<Ring>>) {
        std::thread::Builder::new()
            .name("geist-capture".into())
            .spawn(move || {
                let fs = 48_000.0f32;
                ring.lock().unwrap().source = "Test signal (not Windows)".into();
                let mut n: u64 = 0;
                let mut seed: u32 = 1;
                let mut block = vec![0.0f32; 480];
                loop {
                    for s in block.iter_mut() {
                        let t = n as f32 / fs;
                        let sweep = 200.0 * (2.0f32).powf(((t * 0.2) % 1.0) * 6.0);
                        let beat = (-((t * 2.0) % 1.0) * 12.0).exp();
                        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                        let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 - 0.5;
                        *s = 0.3 * (2.0 * PI * sweep * t).sin()
                            + 0.4 * beat * (2.0 * PI * 55.0 * t).sin()
                            + 0.02 * noise;
                        n += 1;
                    }
                    ring.lock().unwrap().push_interleaved(&block, 1);
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
            .unwrap();
    }
}
