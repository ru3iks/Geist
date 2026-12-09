//! EQ settings: kept in memory, saved to disk, sanitised before use.

use geist_protocol::{EqSettings, EQ_BANDS};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct EqState {
    pub settings: EqSettings,
    pub enabled: bool,
}

pub struct EqStore {
    state: Mutex<EqState>,
    path: Option<PathBuf>,
}

impl EqStore {
    pub fn load(config_dir: Option<PathBuf>) -> Self {
        let path = config_dir.map(|d| d.join("eq.json"));
        let state = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<EqState>(&s).ok())
            .map(|mut s| {
                s.settings = sanitize(s.settings);
                s
            })
            .unwrap_or(EqState { settings: EqSettings::flat(), enabled: true });
        Self { state: Mutex::new(state), path }
    }

    pub fn get(&self) -> EqState {
        *self.state.lock().unwrap()
    }

    pub fn update(&self, f: impl FnOnce(&mut EqState)) -> EqState {
        let mut s = self.state.lock().unwrap();
        f(&mut s);
        s.settings = sanitize(s.settings);
        let out = *s;
        drop(s);
        self.save(&out);
        out
    }

    fn save(&self, s: &EqState) {
        if let Some(p) = &self.path {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_string_pretty(s) {
                let _ = std::fs::write(p, json);
            }
        }
    }
}

/// Clamp everything into the ranges the protocol documents.
pub fn sanitize(mut s: EqSettings) -> EqSettings {
    let fix = |v: f32, lo: f32, hi: f32, dflt: f32| if v.is_finite() { v.clamp(lo, hi) } else { dflt };
    s.preamp_db = fix(s.preamp_db, -24.0, 12.0, 0.0);
    for b in s.bands.iter_mut().take(EQ_BANDS) {
        b.freq_hz = fix(b.freq_hz, 20.0, 20_000.0, 1000.0);
        b.gain_db = fix(b.gain_db, -12.0, 12.0, 0.0);
        b.q = fix(b.q, 0.1, 10.0, 1.0);
    }
    s
}
