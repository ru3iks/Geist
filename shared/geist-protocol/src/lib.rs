//! # Geist wire protocol
//!
//! Shared by the companion app (with the `std` feature) and the firmware
//! (`no_std`, no allocator needed). See `PROTOCOL.md` next to this crate for
//! the human-readable spec.
//!
//! Every message is one [`postcard`]-encoded enum value, COBS-framed, and
//! terminated by a single `0x00` byte:
//!
//! ```text
//! [ COBS( postcard(message) ) ][ 0x00 ]
//! ```
//!
//! Rules that keep old firmware and new apps compatible:
//! * Never reorder or remove enum variants or struct fields. Only append.
//! * Bump [`PROTOCOL_VERSION`] when a change is not backwards compatible.
#![no_std]

#[cfg(feature = "std")]
extern crate std;

use serde::{Deserialize, Serialize};

pub use postcard;
pub use postcard::accumulator::{CobsAccumulator, FeedResult};

/// Bumped on any breaking change to the message layout.
pub const PROTOCOL_VERSION: u16 = 1;

/// Largest encoded frame (including COBS overhead and the 0x00 terminator)
/// either side will ever send. Size your receive buffers to this.
pub const MAX_FRAME_LEN: usize = 512;

/// Number of EQ bands. Matches the "10-band parametric EQ" in the README.
pub const EQ_BANDS: usize = 10;

/// Number of spectrum bars sent to the device display.
pub const SPECTRUM_BINS: usize = 32;

/// Strings in [`NowPlaying`] are cut to this many bytes (on a UTF-8 char
/// boundary) by the sender, so a frame always fits in [`MAX_FRAME_LEN`].
pub const MAX_TEXT_LEN: usize = 96;

/// Album-art payload bytes per [`HostToDevice::ArtChunk`].
pub const ART_CHUNK_LEN: usize = 256;

/// Side length of the album art the app sends (square, RGB565).
pub const ART_SIZE: u16 = 120;

/// USB vendor ID the firmware should enumerate with (Espressif).
pub const USB_VID: u16 = 0x303A;
/// USB product string the app looks for when auto-connecting.
pub const USB_PRODUCT: &str = "Geist";

// ---------------------------------------------------------------------------
// Shared value types
// ---------------------------------------------------------------------------

/// Biquad filter shape for one EQ band (RBJ "Audio EQ Cookbook" filters).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

/// One EQ band, in human units. The *device* turns this into biquad
/// coefficients (see the `geist-dsp` crate) because only the device knows the
/// sample rate it is actually running at (48 kHz or 96 kHz).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct EqBand {
    pub kind: FilterKind,
    pub enabled: bool,
    /// Centre / corner frequency in Hz (20.0 ..= 20_000.0).
    pub freq_hz: f32,
    /// Gain in dB (-12.0 ..= 12.0). Ignored by LowPass/HighPass.
    pub gain_db: f32,
    /// Quality factor (0.1 ..= 10.0).
    pub q: f32,
}

/// The whole EQ: a preamp plus [`EQ_BANDS`] bands, always sent together so
/// the device never applies a half-updated curve.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct EqSettings {
    /// Applied before the bands. Use negative values to leave headroom for
    /// boosts and avoid clipping.
    pub preamp_db: f32,
    pub bands: [EqBand; EQ_BANDS],
}

impl EqSettings {
    /// Ten peaking bands at the usual octave centres, all at 0 dB.
    pub const fn flat() -> Self {
        const F: [f32; EQ_BANDS] = [
            31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
        ];
        let mut bands = [EqBand {
            kind: FilterKind::Peak,
            enabled: true,
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.41,
        }; EQ_BANDS];
        let mut i = 0;
        while i < EQ_BANDS {
            bands[i].freq_hz = F[i];
            i += 1;
        }
        Self { preamp_db: 0.0, bands }
    }
}

impl Default for EqSettings {
    fn default() -> Self {
        Self::flat()
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

/// Track metadata. Borrowed strings so the firmware can decode it straight
/// out of its receive buffer without copying.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub struct NowPlaying<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    /// 0 when unknown (e.g. a live stream).
    pub duration_ms: u32,
    pub position_ms: u32,
    pub state: PlaybackState,
}

/// Spectrum frame for the device display. Each bin is a log-spaced band
/// from 20 Hz to 20 kHz, 0 = floor (-72 dBFS), 255 = 0 dBFS.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spectrum {
    pub bins: [u8; SPECTRUM_BINS],
    /// Overall peak level, same scale as `bins`.
    pub peak: u8,
}

/// What the ST7789 shows.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    NowPlaying,
    Visualizer,
    Eq,
}

/// Pixel format of album art.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtFormat {
    /// 16-bit, big-endian RGB565: the ST7789's native format, so the firmware
    /// can DMA it straight to the panel.
    Rgb565Be,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputJack {
    Balanced,
    SingleEnded,
}

/// Feature bits in [`DeviceToHost::Hello`].
pub mod features {
    /// Device runs its own FFT on the USB audio stream; the app stops
    /// sending [`super::HostToDevice::Spectrum`].
    pub const LOCAL_SPECTRUM: u32 = 1 << 0;
    /// Device applies the EQ in its DSP chain.
    pub const EQ: u32 = 1 << 1;
    /// Device can show album art.
    pub const ALBUM_ART: u32 = 1 << 2;
}

// ---------------------------------------------------------------------------
// Messages
// ---------------------------------------------------------------------------

/// App -> device. Variant order is the wire tag: append only.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum HostToDevice<'a> {
    /// First message after the port opens. Device answers with
    /// [`DeviceToHost::Hello`].
    Hello { protocol_version: u16 },
    /// Keep-alive. Device answers with [`DeviceToHost::Pong`].
    Ping { seq: u32 },
    /// Sent whenever the track or play state changes.
    #[serde(borrow)]
    NowPlaying(NowPlaying<'a>),
    /// Cheap periodic position update (about once a second while playing).
    Progress { position_ms: u32, state: PlaybackState },
    /// Replace the whole EQ.
    SetEq(EqSettings),
    /// Bypass switch, so A/B comparison does not need a full SetEq.
    SetEqEnabled(bool),
    /// ~30 per second while audio plays, unless the device reported
    /// [`features::LOCAL_SPECTRUM`].
    Spectrum(Spectrum),
    SetDisplayMode(DisplayMode),
    /// Starts an album-art transfer. Followed by ArtChunk messages, then ArtEnd.
    ArtBegin { width: u16, height: u16, format: ArtFormat, total_len: u32 },
    ArtChunk { offset: u32, data: &'a [u8] },
    /// `crc` is CRC-32 (IEEE) of all art bytes, so the device can drop a
    /// corrupt image instead of showing garbage.
    ArtEnd { crc: u32 },
    /// No art for the current track: device should clear it.
    ArtClear,
}

/// Device -> app. Variant order is the wire tag: append only.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
pub enum DeviceToHost<'a> {
    Hello {
        protocol_version: u16,
        firmware_version: &'a str,
        /// Bit set from [`features`].
        features: u32,
    },
    Pong { seq: u32 },
    /// Sent after Hello, and whenever something below changes.
    Status {
        sample_rate: u32,
        output: OutputJack,
        /// 0..=100, the encoder-controlled volume.
        volume: u8,
        eq_enabled: bool,
        display_mode: DisplayMode,
    },
    /// Free-form debug text from the firmware; the app shows it in its log.
    Log(&'a str),
    /// Something the app sent was rejected. `code` is one of [`errors`].
    Error { code: u16 },
}

/// Error codes for [`DeviceToHost::Error`].
pub mod errors {
    pub const BAD_FRAME: u16 = 1;
    pub const UNSUPPORTED_VERSION: u16 = 2;
    pub const BAD_EQ: u16 = 3;
    pub const ART_CRC: u16 = 4;
}

// ---------------------------------------------------------------------------
// Framing helpers
// ---------------------------------------------------------------------------

/// Encode `msg` into `buf` as one complete frame (COBS + trailing 0x00).
/// Returns the slice of `buf` to write to the wire.
pub fn encode<'b, T: Serialize>(msg: &T, buf: &'b mut [u8]) -> postcard::Result<&'b mut [u8]> {
    postcard::to_slice_cobs(msg, buf)
}

/// Decode one frame in place. `frame` is the bytes up to and including the
/// 0x00 terminator (the terminator may also be left off). The returned
/// message borrows from `frame`.
pub fn decode<'a, T: Deserialize<'a>>(frame: &'a mut [u8]) -> postcard::Result<T> {
    postcard::from_bytes_cobs(frame)
}

/// Encode into a fresh `Vec` (desktop app only).
#[cfg(feature = "std")]
pub fn encode_vec<T: Serialize>(msg: &T) -> postcard::Result<std::vec::Vec<u8>> {
    postcard::to_stdvec_cobs(msg)
}

/// Cut `s` to at most `max` bytes without splitting a UTF-8 character.
pub fn truncate_str(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// CRC-32 (IEEE 802.3, reflected, poly 0xEDB88320). Bitwise so it needs no
/// table; plenty fast for a 29 KB image. Feed chunks by passing the previous
/// return value as `crc` (start with 0).
pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip_host(msg: HostToDevice) {
        let mut buf = [0u8; MAX_FRAME_LEN];
        let len = encode(&msg, &mut buf).unwrap().len();
        assert_eq!(buf[len - 1], 0, "frame must end with 0x00");
        assert!(buf[..len - 1].iter().all(|&b| b != 0), "no 0x00 inside frame");
        let back: HostToDevice = decode(&mut buf[..len]).unwrap();
        assert_eq!(back, msg);
    }

    #[test]
    fn host_messages_roundtrip() {
        roundtrip_host(HostToDevice::Hello { protocol_version: PROTOCOL_VERSION });
        roundtrip_host(HostToDevice::Ping { seq: 7 });
        roundtrip_host(HostToDevice::SetEq(EqSettings::flat()));
        roundtrip_host(HostToDevice::SetEqEnabled(false));
        roundtrip_host(HostToDevice::Spectrum(Spectrum { bins: [200; SPECTRUM_BINS], peak: 255 }));
        roundtrip_host(HostToDevice::ArtChunk { offset: 256, data: &[0u8; ART_CHUNK_LEN] });
        roundtrip_host(HostToDevice::NowPlaying(NowPlaying {
            title: "Teardrop",
            artist: "Massive Attack",
            album: "Mezzanine",
            duration_ms: 330_000,
            position_ms: 12_000,
            state: PlaybackState::Playing,
        }));
    }

    #[test]
    fn worst_case_frames_fit() {
        let long = "ü".repeat(200);
        let t = truncate_str(&long, MAX_TEXT_LEN);
        assert!(t.len() <= MAX_TEXT_LEN);
        let np = HostToDevice::NowPlaying(NowPlaying {
            title: t,
            artist: t,
            album: t,
            duration_ms: u32::MAX,
            position_ms: u32::MAX,
            state: PlaybackState::Paused,
        });
        let mut buf = [0u8; MAX_FRAME_LEN];
        encode(&np, &mut buf).expect("NowPlaying must fit MAX_FRAME_LEN");
        let chunk = HostToDevice::ArtChunk { offset: u32::MAX, data: &[0xFF; ART_CHUNK_LEN] };
        encode(&chunk, &mut buf).expect("ArtChunk must fit MAX_FRAME_LEN");
        let eq = HostToDevice::SetEq(EqSettings::flat());
        encode(&eq, &mut buf).expect("SetEq must fit");
    }

    #[test]
    fn device_messages_roundtrip() {
        let msgs = [
            DeviceToHost::Hello {
                protocol_version: 1,
                firmware_version: "0.1.0",
                features: features::EQ | features::ALBUM_ART,
            },
            DeviceToHost::Pong { seq: 3 },
            DeviceToHost::Status {
                sample_rate: 96_000,
                output: OutputJack::Balanced,
                volume: 40,
                eq_enabled: true,
                display_mode: DisplayMode::Visualizer,
            },
            DeviceToHost::Log("hi"),
            DeviceToHost::Error { code: errors::BAD_EQ },
        ];
        for m in msgs {
            let mut buf = [0u8; MAX_FRAME_LEN];
            let len = encode(&m, &mut buf).unwrap().len();
            let back: DeviceToHost = decode(&mut buf[..len]).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn accumulator_splits_stream() {
        // Two frames glued together and delivered in awkward pieces, the way
        // USB CDC actually delivers them.
        let mut wire = [0u8; 64];
        let a = encode(&HostToDevice::Ping { seq: 1 }, &mut wire).unwrap().len();
        let b = encode(&HostToDevice::SetEqEnabled(true), &mut wire[a..]).unwrap().len();
        let stream = &wire[..a + b];
        let mut acc: CobsAccumulator<MAX_FRAME_LEN> = CobsAccumulator::new();
        let mut got = 0;
        for piece in stream.chunks(3) {
            let mut window = piece;
            while !window.is_empty() {
                window = match acc.feed_ref::<HostToDevice>(window) {
                    FeedResult::Consumed => break,
                    FeedResult::Success { data, remaining } => {
                        match got {
                            0 => assert_eq!(data, HostToDevice::Ping { seq: 1 }),
                            _ => assert_eq!(data, HostToDevice::SetEqEnabled(true)),
                        }
                        got += 1;
                        remaining
                    }
                    _ => panic!("bad frame"),
                };
            }
        }
        assert_eq!(got, 2);
    }

    #[test]
    fn known_bytes() {
        // Pins the wire format so an accidental reorder breaks this test.
        let mut buf = [0u8; 16];
        let f = encode(&HostToDevice::Ping { seq: 1 }, &mut buf).unwrap();
        // postcard: [tag=1][seq varint=1] -> COBS -> [03 01 01] + [00]
        assert_eq!(f, &[0x03, 0x01, 0x01, 0x00]);
    }

    #[test]
    fn crc_matches_reference() {
        assert_eq!(crc32_update(0, b"123456789"), 0xCBF4_3926);
        let split = crc32_update(crc32_update(0, b"12345"), b"6789");
        assert_eq!(split, 0xCBF4_3926);
    }
}
