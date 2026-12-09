# Geist device protocol (v1)

How the companion app and the Geist firmware talk to each other. The source
of truth is [`geist-protocol/src/lib.rs`](geist-protocol/src/lib.rs); this file
explains it in plain words.

## Physical link

The schematic routes the USB-C data pins (`USB_D+` / `USB_D-`) straight to the
ESP32-S3's native USB pins (GPIO20 / GPIO19). So the firmware enumerates as a
composite USB device (UAC1 audio + HID media keys + **CDC-ACM serial**, as the
README plans) and this protocol runs over the CDC serial port. Windows shows it
as a COM port; no driver needed.

For the app to auto-detect it, the firmware should use:

| USB field | Value |
|---|---|
| Vendor ID | `0x303A` (Espressif) |
| Product string | contains `Geist` |
| Product ID | your choice (Espressif hands out free PIDs on request) |

Many CDC stacks (embassy-usb included) only start sending once the host sets
DTR. The app sets DTR when it opens the port.

## Framing

Every message is one Rust enum value, serialized with
[postcard](https://docs.rs/postcard) and framed with
[COBS](https://en.wikipedia.org/wiki/Consistent_Overhead_Byte_Stuffing):

```
[ COBS( postcard(message) ) ] [ 0x00 ]
```

* COBS removes every `0x00` from the payload, so `0x00` only ever means "end
  of message". If a byte gets lost, the receiver throws away one message and
  resyncs at the next `0x00`. No length headers, no escape characters.
* postcard is a compact binary format: enum tags and integers are varints
  (small numbers take one byte), `f32` is 4 bytes little-endian, strings are
  a length followed by UTF-8 bytes.
* No checksum: USB already CRC-checks every packet. Album art has its own
  CRC-32 because it spans many messages.
* Max frame size is **512 bytes** (`MAX_FRAME_LEN`), so a fixed buffer is
  enough on the ESP32. No heap needed.

Because both sides use the same Rust crate, you never hand-write any of this:

```rust
// Firmware side, receiving (no_std, no allocator):
let mut acc: CobsAccumulator<MAX_FRAME_LEN> = CobsAccumulator::new();
// for each chunk read from the CDC endpoint:
let mut window = &chunk[..];
while !window.is_empty() {
    window = match acc.feed_ref::<HostToDevice>(window) {
        FeedResult::Consumed => break,
        FeedResult::OverFull(rest) | FeedResult::DeserError(rest) => rest, // bad frame, skip
        FeedResult::Success { data, remaining } => { handle(data); remaining }
    };
}

// Firmware side, sending:
let mut buf = [0u8; MAX_FRAME_LEN];
let frame = geist_protocol::encode(&DeviceToHost::Pong { seq }, &mut buf)?;
cdc.write_packet(frame).await?; // split into 64-byte packets as usual
```

`companion/src-tauri/src/device/mock.rs` is a complete pretend device that
handles every message; it is a reasonable template for the firmware's handler.

## Conversation

```
app                                   device
 |  Hello { protocol_version: 1 }  ->  |
 |  <- Hello { fw version, features }  |
 |  <- Status { sample rate, ... }     |
 |  SetEq, SetEqEnabled, SetDisplayMode, NowPlaying, Art...   (state replay)
 |  Spectrum (30/s while audio plays)  |
 |  Progress (1/s while playing)       |
 |  Ping { seq } (every 2 s)  ->       |
 |  <- Pong { seq }                    |
```

* The app resends `Hello` every second until the device answers.
* After the device's `Hello`, the app replays the current EQ, display mode,
  now-playing and album art, so the device never needs to remember anything
  across a reconnect (it still can, e.g. EQ in flash).
* If the app hears nothing for 6 seconds it drops the link and reconnects.
* The device sends `Status` after `Hello` and whenever volume, output jack,
  sample rate, EQ bypass or display mode changes (e.g. the encoder turns).

## Messages: app → device (`HostToDevice`)

The number is the wire tag (first byte). **Never reorder; only append.**

| # | Message | Fields | What the device does |
|---|---|---|---|
| 0 | `Hello` | `protocol_version: u16` | Answer with `Hello` + `Status` |
| 1 | `Ping` | `seq: u32` | Answer `Pong { seq }` |
| 2 | `NowPlaying` | `title, artist, album: str` (≤ 96 bytes each), `duration_ms, position_ms: u32`, `state` | Show the track |
| 3 | `Progress` | `position_ms: u32`, `state` | Update the progress bar |
| 4 | `SetEq` | `EqSettings` (preamp + 10 bands) | Recompute biquads, swap them in |
| 5 | `SetEqEnabled` | `bool` | Bypass on/off |
| 6 | `Spectrum` | `bins: [u8; 32]`, `peak: u8` | Draw the visualizer |
| 7 | `SetDisplayMode` | `NowPlaying` / `Visualizer` / `Eq` | Switch screens |
| 8 | `ArtBegin` | `width, height: u16`, `format`, `total_len: u32` | Start collecting art |
| 9 | `ArtChunk` | `offset: u32`, `data: bytes` (≤ 256) | Copy into the art buffer |
| 10 | `ArtEnd` | `crc: u32` (CRC-32/IEEE of all art bytes) | Check CRC, show art |
| 11 | `ArtClear` | — | Remove art |

`PlaybackState`: 0 Stopped, 1 Playing, 2 Paused.

### EQ

```
EqSettings { preamp_db: f32, bands: [EqBand; 10] }
EqBand     { kind, enabled: bool, freq_hz: f32, gain_db: f32, q: f32 }
kind       0 Peak, 1 LowShelf, 2 HighShelf, 3 LowPass, 4 HighPass
```

Ranges the app sends: freq 20–20 000 Hz, gain ±12 dB, Q 0.1–10, preamp −24
to +12 dB.

The app sends **human units, not filter coefficients**. This is a small change
from the README's original plan, for two reasons:

1. Coefficients depend on the sample rate, and only the device knows whether
   the host is playing 48 kHz or 96 kHz right now. If the rate changes
   mid-session the device can recompute on its own.
2. `geist-dsp::Coeffs::design` turns a band into coefficients in a few
   microseconds on the ESP32, and it is the same function the app uses to draw
   the curve, so what you see is exactly what the device applies.

The `SetEq` frame is 147 bytes. Apply it between audio blocks so the DSP never
runs on a half-updated set (double-buffer the coefficients and flip a flag).

### Spectrum

32 log-spaced bands from 20 Hz to 20 kHz. `0` = −72 dBFS or quieter,
`255` = 0 dBFS (linear in dB). Already smoothed (fast attack, slow fall), so
the device can draw them as-is. 36 bytes per frame, ~30 frames/s ≈ 1 KB/s.

Once the firmware runs its own FFT on the USB audio stream, it reports the
`LOCAL_SPECTRUM` feature bit and the app stops sending these.

### Album art

120×120 pixels, RGB565 big-endian (the ST7789's native format, so the
firmware can push the buffer straight to the panel with DMA): 28 800 bytes in
113 chunks. The device should buffer it and only show it if `ArtEnd`'s CRC
matches.

## Messages: device → app (`DeviceToHost`)

| # | Message | Fields |
|---|---|---|
| 0 | `Hello` | `protocol_version: u16`, `firmware_version: str`, `features: u32` |
| 1 | `Pong` | `seq: u32` |
| 2 | `Status` | `sample_rate: u32`, `output` (0 Balanced, 1 SingleEnded), `volume: u8` (0–100), `eq_enabled: bool`, `display_mode` |
| 3 | `Log` | `str` (shown in the app's protocol log) |
| 4 | `Error` | `code: u16`: 1 bad frame, 2 unsupported version, 3 bad EQ, 4 art CRC mismatch |

Feature bits: `1` LOCAL_SPECTRUM, `2` EQ, `4` ALBUM_ART.

## Example bytes

| Message | postcard bytes | On the wire (COBS + 00) |
|---|---|---|
| `Hello { protocol_version: 1 }` | `00 01` | `01 02 01 00` |
| `Ping { seq: 300 }` | `01 AC 02` | `04 01 AC 02 00` |
| `SetEqEnabled(true)` | `05 01` | `03 05 01 00` |
| `Progress { 61000 ms, Playing }` | `03 C8 DC 03 01` | `06 03 C8 DC 03 01 00` |
| `Status { 48000, Balanced, 50, true, NowPlaying }` | `02 80 F7 02 00 32 01 00` | `05 02 80 F7 02 03 32 01 01 00` |

One `EqBand { Peak, enabled, 1000 Hz, +3 dB, Q 1 }` is
`00 01 | 00 00 7A 44 | 00 00 40 40 | 00 00 80 3F`.

## Changing the protocol

* Add new messages or fields **at the end** of an enum/struct.
* Bump `PROTOCOL_VERSION` if old firmware could misread the new layout. The app
  shows a warning when versions differ.
* `cargo test` in `geist-protocol` pins some byte sequences, so an accidental
  reorder fails the test.
