//! A pretend Geist that lives inside the app.
//!
//! It decodes frames exactly the way the firmware will (same crate, same
//! functions), keeps the state the real device would keep, and answers with
//! real protocol frames. The UI shows its "screen" so you can see what the
//! device would display before any firmware exists.
//!
//! When writing the firmware, this file is a decent reference for what each
//! message should do.

use super::transport::Transport;
use base64::Engine;
use geist_dsp::{Coeffs, Equalizer};
use geist_protocol::{
    crc32_update, encode_vec, errors, features, CobsAccumulator, DeviceToHost,
    DisplayMode, EqSettings, FeedResult, HostToDevice, OutputJack, PlaybackState,
    MAX_FRAME_LEN, PROTOCOL_VERSION, SPECTRUM_BINS,
};
use serde::Serialize;
use std::collections::VecDeque;
use std::io;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const SAMPLE_RATE: u32 = 48_000;

/// What the pretend device currently "knows". Sent to the UI as `mock-state`.
#[derive(Serialize, Clone, Default)]
pub struct MockState {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u32,
    pub position_ms: u32,
    pub playing: bool,
    pub eq: Option<EqSettings>,
    pub eq_enabled: bool,
    /// Biquad coefficients the device computed from the last SetEq, so you can
    /// compare against what your firmware computes.
    pub coeffs: Vec<[f32; 5]>,
    pub display_mode: String,
    /// Last complete album art as base64 RGB565 (big-endian), 120x120.
    pub art_rgb565: Option<String>,
    pub frames_received: u64,
    pub bad_frames: u64,
}

pub struct MockDevice {
    app: AppHandle,
    acc: CobsAccumulator<MAX_FRAME_LEN>,
    out: VecDeque<u8>,
    state: MockState,
    display: DisplayMode,
    eq: Equalizer<2>,
    art: Vec<u8>,
    art_expected: usize,
}

impl MockDevice {
    pub fn new(app: AppHandle) -> Self {
        let flat = EqSettings::flat();
        Self {
            app,
            acc: CobsAccumulator::new(),
            out: VecDeque::new(),
            state: MockState { eq_enabled: true, display_mode: "NowPlaying".into(), ..Default::default() },
            display: DisplayMode::NowPlaying,
            eq: Equalizer::new(&flat, SAMPLE_RATE as f32),
            art: Vec::new(),
            art_expected: 0,
        }
    }

    fn reply(&mut self, msg: &DeviceToHost) {
        self.out.extend(encode_vec(msg).unwrap());
    }

    fn status(&mut self) {
        let msg = DeviceToHost::Status {
            sample_rate: SAMPLE_RATE,
            output: OutputJack::Balanced,
            volume: 50,
            eq_enabled: self.state.eq_enabled,
            display_mode: self.display,
        };
        self.reply(&msg);
    }

    fn publish(&self) {
        let _ = self.app.emit("mock-state", &self.state);
    }

    /// The equivalent of the firmware's message handler.
    fn handle(&mut self, msg: HostToDevice) {
        self.state.frames_received += 1;
        match msg {
            HostToDevice::Hello { protocol_version } => {
                if protocol_version != PROTOCOL_VERSION {
                    self.reply(&DeviceToHost::Error { code: errors::UNSUPPORTED_VERSION });
                }
                self.reply(&DeviceToHost::Hello {
                    protocol_version: PROTOCOL_VERSION,
                    firmware_version: "mock-0.1.0",
                    features: features::EQ | features::ALBUM_ART,
                });
                self.status();
                self.reply(&DeviceToHost::Log("mock device ready"));
            }
            HostToDevice::Ping { seq } => self.reply(&DeviceToHost::Pong { seq }),
            HostToDevice::NowPlaying(np) => {
                self.state.title = np.title.into();
                self.state.artist = np.artist.into();
                self.state.album = np.album.into();
                self.state.duration_ms = np.duration_ms;
                self.state.position_ms = np.position_ms;
                self.state.playing = np.state == PlaybackState::Playing;
                self.publish();
            }
            HostToDevice::Progress { position_ms, state } => {
                self.state.position_ms = position_ms;
                self.state.playing = state == PlaybackState::Playing;
                self.publish();
            }
            HostToDevice::SetEq(s) => {
                // Real firmware: recompute coefficients, swap them in between
                // audio blocks so the DSP task never sees a half-written set.
                self.eq.set(&s);
                self.state.coeffs = s
                    .bands
                    .iter()
                    .map(|b| {
                        let c = Coeffs::design(b, SAMPLE_RATE as f32);
                        [c.b0, c.b1, c.b2, c.a1, c.a2]
                    })
                    .collect();
                self.state.eq = Some(s);
                self.publish();
            }
            HostToDevice::SetEqEnabled(on) => {
                self.eq.enabled = on;
                self.state.eq_enabled = on;
                self.status();
                self.publish();
            }
            HostToDevice::Spectrum(spec) => {
                // Not stored in MockState (30/s); forwarded straight to the
                // preview screen.
                let _ = self.app.emit("mock-spectrum", (spec.bins.to_vec(), spec.peak));
                let _ = SPECTRUM_BINS;
            }
            HostToDevice::SetDisplayMode(m) => {
                self.display = m;
                self.state.display_mode = format!("{m:?}");
                self.status();
                self.publish();
            }
            HostToDevice::ArtBegin { total_len, .. } => {
                self.art.clear();
                self.art_expected = total_len as usize;
            }
            HostToDevice::ArtChunk { offset, data } => {
                let off = offset as usize;
                if off == self.art.len() && off + data.len() <= self.art_expected {
                    self.art.extend_from_slice(data);
                }
            }
            HostToDevice::ArtEnd { crc } => {
                if self.art.len() == self.art_expected && crc32_update(0, &self.art) == crc {
                    self.state.art_rgb565 =
                        Some(base64::engine::general_purpose::STANDARD.encode(&self.art));
                } else {
                    self.reply(&DeviceToHost::Error { code: errors::ART_CRC });
                }
                self.publish();
            }
            HostToDevice::ArtClear => {
                self.state.art_rgb565 = None;
                self.publish();
            }
        }
    }
}

impl Transport for MockDevice {
    fn name(&self) -> String {
        "Mock device".into()
    }

    fn write_all(&mut self, data: &[u8]) -> io::Result<()> {
        // Take the accumulator out so decoded messages (which borrow from it)
        // can be handed to `self.handle`.
        let mut acc = std::mem::replace(&mut self.acc, CobsAccumulator::new());
        let mut window = data;
        while !window.is_empty() {
            window = match acc.feed_ref::<HostToDevice>(window) {
                FeedResult::Consumed => break,
                FeedResult::OverFull(rest) | FeedResult::DeserError(rest) => {
                    self.state.bad_frames += 1;
                    self.reply(&DeviceToHost::Error { code: errors::BAD_FRAME });
                    rest
                }
                FeedResult::Success { data, remaining } => {
                    self.handle(data);
                    remaining
                }
            };
        }
        self.acc = acc;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.out.is_empty() {
            // Behave like a serial port with a 10 ms timeout.
            std::thread::sleep(Duration::from_millis(10));
            return Ok(0);
        }
        let n = buf.len().min(self.out.len());
        for (i, b) in self.out.drain(..n).enumerate() {
            buf[i] = b;
        }
        Ok(n)
    }
}
