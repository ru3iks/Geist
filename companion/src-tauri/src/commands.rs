//! Functions the Svelte UI calls with `invoke("name", {...})`.

use crate::audio::VizOptionsIn;
use crate::device::{transport, DeviceStatus, LogLine, Target};
use crate::eq::EqState;
use crate::media::{MediaCmd, NowPlayingInfo};
use crate::AppState;
use geist_protocol::{DisplayMode, EqSettings};
use std::sync::atomic::Ordering;
use tauri::State;

#[tauri::command]
pub fn media_command(state: State<AppState>, command: MediaCmd) {
    state.media.command(command);
}

#[tauri::command]
pub fn get_now_playing(state: State<AppState>) -> NowPlayingInfo {
    state.media.latest()
}

#[tauri::command]
pub fn get_eq(state: State<AppState>) -> EqState {
    state.eq.get()
}

#[tauri::command]
pub fn set_eq(state: State<AppState>, settings: EqSettings) -> EqState {
    let s = state.eq.update(|s| s.settings = settings);
    state.device.send_eq(&s);
    s
}

#[tauri::command]
pub fn set_eq_enabled(state: State<AppState>, enabled: bool) -> EqState {
    let s = state.eq.update(|s| s.enabled = enabled);
    state.device.send_eq(&s);
    s
}

/// Frequency response of `settings` as `[freq_hz, gain_db]` points, using
/// the same filter math the device will use.
#[tauri::command]
pub fn eq_curve(settings: EqSettings, points: Option<usize>) -> Vec<[f32; 2]> {
    let settings = crate::eq::sanitize(settings);
    let n = points.unwrap_or(200).clamp(16, 1000);
    let fs = 48_000.0;
    (0..n)
        .map(|i| {
            let f = 20.0 * 1000f32.powf(i as f32 / (n - 1) as f32);
            [f, geist_dsp::biquad::total_response_db(&settings, f, fs)]
        })
        .collect()
}

#[tauri::command]
pub fn list_ports() -> Vec<transport::PortInfo> {
    transport::list_ports()
}

#[tauri::command]
pub fn connect(state: State<AppState>, target: Target) {
    state.device.set_target(target);
}

#[tauri::command]
pub fn disconnect(state: State<AppState>) {
    state.device.set_target(Target::None);
}

#[tauri::command]
pub fn get_device_status(state: State<AppState>) -> DeviceStatus {
    state.device.status()
}

#[tauri::command]
pub fn set_display_mode(state: State<AppState>, mode: DisplayMode) {
    state.device.send_display_mode(mode);
}

#[tauri::command]
pub fn set_viz_options(state: State<AppState>, options: VizOptionsIn) {
    if let Some(v) = options.preview_eq {
        state.viz.preview_eq.store(v, Ordering::Relaxed);
    }
    if let Some(v) = options.stream_to_device {
        state.viz.stream_to_device.store(v, Ordering::Relaxed);
    }
}

#[tauri::command]
pub fn get_device_log(state: State<AppState>) -> Vec<LogLine> {
    state.device.log()
}
