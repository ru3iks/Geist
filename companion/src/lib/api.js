// Thin wrappers around the Rust commands in src-tauri/src/commands.rs and
// the events the backend emits. Everything the UI does goes through here.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export const api = {
  media: (command, extra = {}) => invoke("media_command", { command: { cmd: command, ...extra } }),
  getNowPlaying: () => invoke("get_now_playing"),
  getEq: () => invoke("get_eq"),
  setEq: (settings) => invoke("set_eq", { settings }),
  setEqEnabled: (enabled) => invoke("set_eq_enabled", { enabled }),
  eqCurve: (settings, points = 240) => invoke("eq_curve", { settings, points }),
  listPorts: () => invoke("list_ports"),
  connect: (target) => invoke("connect", { target }),
  disconnect: () => invoke("disconnect"),
  getDeviceStatus: () => invoke("get_device_status"),
  getDeviceLog: () => invoke("get_device_log"),
  setDisplayMode: (mode) => invoke("set_display_mode", { mode }),
  setVizOptions: (options) => invoke("set_viz_options", { options }),
};

/** Subscribe to a backend event; returns an unsubscribe function. */
export function on(event, fn) {
  const p = listen(event, (e) => fn(e.payload));
  return () => p.then((un) => un());
}

export function fmtTime(ms) {
  if (!ms || ms < 0) return "0:00";
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

export function fmtHz(f) {
  return f >= 1000 ? `${(f / 1000).toFixed(f >= 10000 ? 0 : 1)}k` : `${Math.round(f)}`;
}
