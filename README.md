<div align="center">

# GEIST

**A balanced USB DAC, DSP engine and media controller, designed from scratch: board, firmware and desktop app.**

`ESP32-S3` · `PCM5102A` · `OPA1656` · `Rust` · `Tauri`

---

*Balanced 4.4mm Pentaconn · 10-Band Parametric EQ · FFT Visualizer*

![Geist companion app](companion/docs/screenshot.png)

</div>

## Status

| Part | State |
|---|---|
| Schematic and PCB | **In revision: fixing wiring faults found in review.** 2-layer board, not fabricated yet. The Gerbers in [`Gerber/`](Gerber/) predate these fixes, so don't order from them |
| Companion app (Windows) | **Working.** Visualizer, now playing, 10-band EQ editor, and a mock device for use without hardware |
| Shared Rust crates | **Working.** Device protocol and DSP library, `no_std` |
| Firmware | **Not written yet.** The architecture below is the plan |
| Enclosure | **Early draft** |

<div align="center">

<img src="docs/concept-render.png" alt="Concept render of Geist with the lid lifted off, showing the board in its tray" width="720">

*Concept render, not built. The tray is from the Fusion model; the lid, controls and USB opening are a concept.*

</div>

![Geist board render](Geist.png)

---

## What is Geist?

Geist is an open-source USB audio device: the circuit, the PCB, the firmware and the companion app. The finished device will plug in over USB-C and do three jobs:

1. **USB DAC**: a class-compliant USB Audio device (UAC1) feeding a hardware DAC and a balanced headphone output.
2. **DSP engine**: a 10-band parametric EQ running on the ESP32-S3, with a live spectrum on the onboard display.
3. **Media controller**: a rotary encoder, buttons and a toggle switch for volume and playback.

The companion app edits the EQ, shows what's playing and visualizes system audio. It works today without the hardware, using a built-in mock device.

---

## Hardware Architecture

### The Signal Chain

```
  USB-C ──► AP2112K (3.3V LDO) ──► ESP32-S3 ──► PCM5102A DAC ──► 2× OPA1656 ──► Headphones
       └──► LM27762 (±4.5V Charge Pump) ─────────────────────────────┘
```

Every component was selected to serve a specific role in the audio path:

| Block | Component | Role |
|---|---|---|
| **Power (Digital)** | AP2112K-3.3 | LDO regulator — steps 5V USB to clean 3.3V for all digital logic |
| **Power (Analog)** | LM27762 | Bipolar charge pump — generates ±4.5V dual rails for the op-amps |
| **Digital Brain** | ESP32-S3-WROOM-1 | Dual-core 240MHz processor — USB audio streaming, DSP, UI control |
| **DAC** | PCM5102A | 32-bit delta-sigma DAC — converts I2S digital audio to analog |
| **Amplifiers** | 2× OPA1656 | Ultra-low-noise dual op-amps — buffers and creates balanced output |
| **Display** | ST7789 (240×240) | SPI LCD — track info or FFT visualizer |
| **Input** | Alps EC11 + 3 push buttons + SPDT toggle | Volume/nav encoder, media keys, mode switch |
| **Output** | 4.4mm Pentaconn + 3.5mm TRS | True balanced and single-ended headphone outputs |

### The Life of an Audio Sample

This table traces one half-scale sample from the PC to the headphones. Voltages are calculated from the design and the PCM5102A's 2.1 Vrms ground-centred output, not measured:

```
Step   Location                  Signal State                        Domain
─────────────────────────────────────────────────────────────────────────────
 1     PC audio engine           24-bit integer: 0x3FFFFF            Software
 2     USB cable (D+/D-)         NRZI-encoded differential packet    Digital
 3     ESP32 USB DMA buffer      Bytes in RAM                        Digital
 4     ESP32 I2S peripheral      Serial bitstream at 3.072 MHz       Digital (3.3V)
 5     PCM5102A delta-sigma      Oversampled modulator output         Digital
 6     PCM5102A OUTL pin         +1.48V (centred on 0V, no DC bias)   Analog
 7     OPA1656 buffer output     +1.48V → OUT_L+ (hot phase)          Analog
 8     OPA1656 inverter output   −1.48V → OUT_L− (cold phase)         Analog
 9     After 2.2Ω resistors      ±1.48V less a small load drop        Analog
 10    Headphone driver          ΔV ≈ 2.97V before load drop → sound  Acoustic
```

### Why Balanced?

A balanced signal carries audio on two wires moving in opposite directions. Any noise that couples into the cable appears equally on both wires and is cancelled by subtraction at the receiver:

```
Single-Ended:                      Balanced:
Signal ── ╱╲╱~~╲╱╲ ── +V+noise     HOT  ── ╱╲╱~~╲╱╲ ── +V+noise
Ground ── ──────── ── 0V            COLD ── ╲╱╲~~╱╲╱ ── −V+noise

Amp sees: signal + noise            Amp subtracts: (+V+noise) − (−V+noise)
→ noise passes through ✗            = 2V signal, noise cancelled ✓
```

The OPA1656 op-amps create this balanced pair — one half buffers the DAC output (positive phase), the other half inverts it (negative phase, gain = −1).

---

## PCB Design Philosophy

Geist is laid out on a **2-layer PCB** with strict attention to analog/digital noise isolation:

```
◄──── DIGITAL ZONE ──────────►│◄──────── ANALOG ZONE ──────────►

┌──────────┐  ┌──────────────┐ │  ┌───────────┐  ┌───────────┐
│ ESP32-S3 │  │ Display,     │ │  │ OPA1656×2 │  │ Audio     │
│          │  │ Encoder,     │ │  │           │  │ Jacks     │
│          │  │ Buttons      │ │  │           │  │           │
└──────────┘  └──────────────┘ │  └───────────┘  └───────────┘
                               │
                         ┌─────┴─────┐
                         │ PCM5102A  │ ← sits on the border
                         └───────────┘

Bottom layer: ground copper pour, no split grounds.
```

### Key Layout Rules

- **Zonal Segregation** — All digital components (ESP32, display, buttons) on one side. All analog components (op-amps, output jacks) on the other. The PCM5102A sits on the boundary with its digital input pins facing left and analog outputs facing right.

- **Solid Ground Plane** — No split grounds. The bottom layer is a single ground pour with only a few short traces crossing it, which allows return currents to flow directly beneath their source traces (path of least inductance), minimizing loop area and radiated noise. This is the modern best practice endorsed by TI, Analog Devices, and EMC engineers — not the outdated "split and bridge" approach.

- **Close Decoupling (being fixed)** — Bypass capacitors should sit right at the power pins of the ICs they serve, to keep trace inductance low. The current layout misses this: the ESP32-S3's nearest one is about 43 mm away. They are being moved in this revision.

- **Antenna Isolation** — The ESP32's antenna sits at the board edge with a keepout zone beneath it. No copper, no traces, no components under the antenna.

---

## Firmware Architecture (planned)

The firmware will be written in **Rust** using the Embassy async runtime: bare-metal, no RTOS. Nothing in this section is implemented yet, apart from the shared crates it will use.

```
geist-firmware/
├── src/
│   ├── main.rs                ← Embassy entry, spawns all tasks
│   ├── usb/
│   │   ├── descriptors.rs     ← USB composite device (UAC1 + HID + CDC)
│   │   ├── audio.rs           ← Isochronous audio reception, buffer management
│   │   ├── hid.rs             ← Media key HID reports
│   │   └── cdc.rs             ← Serial link to companion app
│   ├── audio/
│   │   ├── i2s.rs             ← I2S DMA driver for PCM5102A
│   │   ├── buffer.rs          ← Lock-free ring buffer (USB → I2S)
│   │   └── dsp.rs             ← Biquad EQ engine + FFT analysis
│   ├── ui/
│   │   ├── display.rs         ← ST7789 SPI driver
│   │   ├── encoder.rs         ← EC11 rotary encoder with debounce
│   │   ├── buttons.rs         ← Debounced media buttons
│   │   └── renderer.rs        ← Track info view + spectrum visualizer
│   └── app/
│       └── state.rs           ← Global state machine
```

### USB Composite Device

Geist will enumerate as three USB interfaces at once, with no custom drivers:

| Interface | USB Class | Function |
|---|---|---|
| Audio Control + Audio Streaming | UAC1 | Appears as a sound card — receives PCM audio from the OS |
| HID (Consumer Control) | HID | Sends media keys (play/pause/next/prev) and volume from the encoder |
| CDC ACM | CDC | Virtual serial port for companion app communication |

### Real-Time DSP

The 10-band parametric EQ is a chain of biquad filters (implemented in [`shared/geist-dsp`](shared/geist-dsp)). Each band is 5 multiplies and 4 adds per sample:

```rust
// One EQ band — runs for every sample, every channel
fn process(&mut self, x: f32) -> f32 {
    let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
          - self.a1 * self.y1 - self.a2 * self.y2;
    self.x2 = self.x1; self.x1 = x;
    self.y2 = self.y1; self.y1 = y;
    y
}
```

At 48kHz stereo with 10 bands, that is roughly 9 million operations per second before overhead. The load on the ESP32-S3 has not been measured yet. The app sends the EQ settings over the CDC serial link and the device applies them.

### Task Model

```
Core 0 (Real-time audio — never blocked):
├── usb_audio_task()       ← Isochronous USB reception
├── i2s_feed_task()        ← Drains ring buffer → I2S DMA → PCM5102A
└── usb_hid_cdc_task()     ← HID reports + serial I/O

Core 1 (UI + DSP — lower priority):
├── dsp_task()             ← Biquad EQ processing + FFT analysis
├── display_task()         ← ST7789 rendering @ 30fps
└── input_task()           ← Encoder + button polling + debounce
```

---

## Companion App

Built with **Tauri** (Rust backend + web frontend) — a ~5MB native app, not a 150MB Electron wrapper.

### What works today

- **Now playing**: title, artist, album art and progress from the Windows media session, with playback controls
- **Visualizer**: captures system audio (WASAPI loopback) and draws bars, a curve, a waveform or a spectrogram
- **10-band parametric EQ editor**: drag points on the curve, choose filter types and presets, with a clipping warning
- **Device link**: serial protocol with auto-detect, handshake and a protocol log
- **Mock device**: a simulated Geist with a live preview of its 240×240 screen

### Tech Stack

| Layer | Technology |
|---|---|
| Backend | Rust (Windows GSMTC and WASAPI loopback) |
| Frontend | Svelte + HTML5 Canvas for visualizations |
| Framework | Tauri v2 |
| Protocol | postcard + COBS over CDC serial ([spec](shared/PROTOCOL.md)) |

---

## Bill of Materials

| Component | Part Number | Quantity | Description |
|---|---|---|---|
| MCU | ESP32-S3-WROOM-1 | 1 | Dual-core 240MHz, USB OTG, vector DSP |
| DAC | PCM5102A (PWR) | 1 | 32-bit delta-sigma, I2S input, 112dB SNR |
| Op-Amp | OPA1656IDR | 2 | Ultra-low-noise dual op-amp, 2.9 nV/√Hz at 10 kHz |
| LDO | AP2112K-3.3TRG1 | 1 | 3.3V, 600mA, low-dropout regulator |
| Charge Pump | LM27762DSSR | 1 | Bipolar ±output from single supply |
| USB Connector | USB-C 16-pin | 1 | PCB-mount receptacle |
| Display | ST7789 240×240 | 1 | SPI TFT LCD module |
| Encoder | Alps EC11 | 1 | Rotary encoder with push switch |
| Toggle | SPDT | 1 | Mode select switch |
| Buttons | Tactile push | 3 | Prev / Play-Pause / Next |
| Balanced Jack | 4.4mm Pentaconn | 1 | Panel-mount, 5-pole |
| SE Jack | 3.5mm TRS | 1 | Panel-mount, 3-pole |
| Resistors | 0805 | 16 | Various values (see schematic) |
| Capacitors | 0805 | 15 | 0.1µF, 1µF, 2.2µF, 4.7µF, 10µF |

---

## Project Structure

```
├── Geist.kicad_*        ← KiCad schematic and PCB
├── Gerber/              ← fabrication files
├── companion/           ← Tauri desktop app (Rust + Svelte)
├── shared/
│   ├── geist-protocol/  ← no_std message types and framing
│   ├── geist-dsp/       ← no_std biquad EQ and spectrum analyzer
│   └── PROTOCOL.md      ← protocol spec
├── Enclosure/           ← early enclosure model
└── docs/                ← signal path and USB audio notes
```

---

## Design Targets

From component datasheets and design intent. None of these have been measured on a board.

| Parameter | Value |
|---|---|
| Audio Format | PCM, 24-bit, 48kHz / 96kHz |
| USB Class | UAC1 (class-compliant, driverless) |
| DAC SNR | 112 dB (A-weighted) |
| DAC THD+N | −93 dB |
| Amp Noise | 2.9 nV/√Hz at 10 kHz |
| Amp THD+N | −131 dB (0.000029%) at 1 kHz |
| Output (Balanced) | 4.4mm Pentaconn, ~4 Vrms differential |
| Output (SE) | 3.5mm TRS |
| DSP | 10-band parametric EQ (biquad IIR) |
| Visualization | 1024-point FFT, real-time spectrum |
| Power | USB bus-powered (5V, <500mA) |
| PCB | 80 × 80 mm, 2-layer, ground pour on the bottom layer |
| Firmware | Rust + Embassy (bare-metal async) |
| Companion App | Rust + Tauri + Svelte |

---

## Building

### Companion App
```bash
# Prerequisites: Rust, Node.js 22, pnpm
cd companion
pnpm install
pnpm tauri dev     # development
pnpm tauri build   # production binary
```

Full instructions (including a no-tools install from GitHub Actions) are in
[`companion/README.md`](companion/README.md). The app ↔ device protocol is
documented in [`shared/PROTOCOL.md`](shared/PROTOCOL.md).

---

## AI assistance

The companion app and shared crates were developed with AI assistance (Claude), as the commit history shows.

---

## License

This project is open-source under the [MIT License](LICENSE).

---

<div align="center">

Designed by **Arihant Randhawa** · MIT Manipal · 2026

*A project born from curiosity about what sits between the music and the ear.*

</div>
