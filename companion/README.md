# Geist Companion (Windows)

Desktop app for Geist, built with Tauri 2 (Rust) and Svelte 5.

![app](docs/screenshot.png)

What it does today:

* **Now playing**: title, artist, album art and progress from whatever is
  playing on Windows (Spotify, browsers, foobar2000, anything that shows up in
  the volume flyout).
* **Track controls**: previous, play/pause, next, and click-to-seek.
* **Visualizer**: captures what Windows is playing (WASAPI loopback) and draws
  bars, a curve, a waveform or a spectrogram. Optional "Preview EQ" runs the
  audio through your EQ first.
* **10-band parametric EQ**: drag points on the curve, pick filter types, presets,
  preamp with a clipping warning. Settings are saved and **sent to the device,
  which applies them** (the app itself never changes your audio).
* **Device link**: auto-detects Geist over USB serial, does a handshake,
  re-sends everything after a reconnect, and shows a protocol log.
* **Mock device**: a pretend Geist inside the app, with a live 240×240 preview
  of what its screen would show. Lets you use everything before the firmware
  exists.

## Running it

### Option A: just install it (no tools needed)

Every push builds a Windows installer on GitHub.

1. Open the repo on GitHub → **Actions** tab → **Companion app** → the newest
   run with a green tick.
2. Scroll to **Artifacts**, download `geist-companion-windows`, unzip it.
3. Run the `...-setup.exe`. Windows SmartScreen may warn because the app is not
   code-signed: click **More info → Run anyway**.

### Option B: run from source (for changing the code)

One-time setup:

1. Install **Rust**: https://rustup.rs (accept the defaults; it will also offer
   to install the Visual Studio C++ build tools, say yes).
2. Install **Node.js 22 LTS**: https://nodejs.org
3. In a terminal: `npm install -g pnpm`

Then, from the repo folder:

```powershell
cd companion
pnpm install        # first time only, downloads the JavaScript packages
pnpm tauri dev      # builds and opens the app; edits reload automatically
```

The first build takes a few minutes (it compiles all Rust dependencies). After
that it starts in seconds. `pnpm tauri build` makes an installer in
`src-tauri/target/release/bundle/`.

To try it without hardware, pick **Mock device** in the Device panel, or start
it with the mock already connected:

```powershell
$env:GEIST_DEVICE="mock"; pnpm tauri dev
```

On macOS/Linux the app also runs, with a demo track and a test tone instead of
real media and audio, which is handy for UI work.

## How it fits together

```
 Windows media session (GSMTC) ──► media.rs ──┐
                                              ├──► device/ ──► Transport ──► Geist (USB CDC serial)
 WASAPI loopback ──► audio.rs (FFT) ──────────┤               └─► MockDevice (in-app)
                                              │
 Svelte UI ◄── events ── commands.rs ◄── eq.rs (saved to %APPDATA%)
```

| Path | What lives there |
|---|---|
| `../shared/geist-protocol` | Message types + framing. `no_std`, meant to be used by the firmware too. Spec: [`../shared/PROTOCOL.md`](../shared/PROTOCOL.md) |
| `../shared/geist-dsp` | Biquad EQ design/processing and the 1024-point spectrum analyzer. `no_std`, `f32` only, so the firmware can reuse it |
| `src-tauri/src/media.rs` | Now playing and transport controls (Windows GSMTC) |
| `src-tauri/src/audio.rs` | Loopback capture and the visualizer loop |
| `src-tauri/src/device/` | Link manager, `Transport` trait, serial transport, mock device |
| `src-tauri/src/eq.rs` | EQ storage and validation |
| `src-tauri/src/art.rs` | Album art → 120×120 RGB565 for the ST7789 |
| `src/` | Svelte UI |

The shared crates are plain library code: firmware is yours to write, and you
can use them, copy bits, or ignore them. `device/mock.rs` shows how each
message is expected to be handled.

## Moving the visualizer onto the device

The groundwork is there for doing this in steps:

1. **Now**: the app does the FFT and streams 32 bars to the device
   (`Spectrum` message, ~1 KB/s). The firmware only has to draw them.
2. **Later**: the firmware runs `geist_dsp::Fft1024` + `BandLayout<32>` on the
   USB audio it is already receiving, and sets the `LOCAL_SPECTRUM` feature bit
   in its `Hello`. The app sees that and stops streaming. Nothing else changes.

Since Geist *is* the sound card, the on-device version will see the real audio
after the EQ, which the app's loopback capture can't.

## Ideas for later

Spitballs, roughly in order of payoff for effort:

* **AutoEQ import**: paste a headphone profile from the AutoEQ project
  (`Filter 1: ON PK Fc 105 Hz Gain 6.4 dB Q 0.70`) and the app fills in the
  bands. Ten bands of PK/LSC/HSC map 1:1 onto this EQ.
* **Per-output EQ**: the device already reports which jack is in use
  (balanced vs 3.5 mm). Keep one EQ per jack and switch automatically.
* **Per-app EQ**: switch profile depending on which app is playing (the
  media session already tells us).
* **Crossfeed**: a small headphone crossfeed filter (like bs2b) in the
  device's DSP chain with an on/off in the app. Cheap and very audible.
* **Clip counter**: the device counts samples that clipped after EQ and
  reports it in `Status`, so the app can tell you to lower the preamp.
* **Encoder long-press cycles EQ presets**, with the device telling the app.
* **Synced lyrics** on the display, from a free lyrics API with timestamps.
* **Hardware check worth doing early**: UAC audio + HID + CDC is several USB
  endpoints at once, and the ESP32-S3's USB controller has a limited endpoint
  budget. Count them against the datasheet before the firmware gets far.
