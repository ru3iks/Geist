//! The link to the Geist: owns the transport on its own thread, does the
//! handshake, keeps the connection alive, and replays state after reconnect.
//!
//! The rest of the app just calls `DeviceHandle::send_*` and never cares
//! whether a device is connected; messages are dropped while disconnected
//! and the latest "sticky" state is replayed as soon as one connects.

mod mock;
pub mod transport;

use geist_protocol::{
    encode_vec, features, CobsAccumulator, DeviceToHost, DisplayMode, FeedResult,
    HostToDevice, NowPlaying, PlaybackState, Spectrum, MAX_FRAME_LEN, MAX_TEXT_LEN,
    PROTOCOL_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use transport::{SerialTransport, Transport};

/// Which device to talk to.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", content = "port")]
pub enum Target {
    None,
    /// Scan for a port that identifies as Geist, connect when it appears.
    Auto,
    Mock,
    Port(String),
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct DeviceStatus {
    /// "disconnected" | "searching" | "handshaking" | "connected"
    pub connection: String,
    pub target: Option<Target>,
    pub transport: Option<String>,
    pub firmware_version: Option<String>,
    pub protocol_version: Option<u16>,
    pub features: u32,
    pub sample_rate: Option<u32>,
    pub output: Option<String>,
    pub volume: Option<u8>,
    pub eq_enabled: Option<bool>,
    pub display_mode: Option<String>,
    pub last_error: Option<String>,
}

/// State that is replayed to the device after every (re)connect, in this
/// key order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Sticky {
    Eq,
    EqEnabled,
    DisplayMode,
    NowPlaying,
    Art,
}

enum Cmd {
    SetTarget(Target),
    Send { frames: Vec<Vec<u8>>, sticky: Option<Sticky>, log: Option<String> },
}

#[derive(Clone)]
pub struct DeviceHandle {
    tx: Sender<Cmd>,
    status: Arc<Mutex<DeviceStatus>>,
    log: Arc<Mutex<VecDeque<LogLine>>>,
}

#[derive(Serialize, Clone)]
pub struct LogLine {
    dir: &'static str,
    text: String,
    /// Milliseconds since the Unix epoch.
    at: u64,
}

const LOG_KEEP: usize = 300;

impl DeviceHandle {
    /// Recent protocol log lines (so the UI can show what happened before it
    /// started listening).
    pub fn log(&self) -> Vec<LogLine> {
        self.log.lock().unwrap().iter().cloned().collect()
    }

    pub fn status(&self) -> DeviceStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn set_target(&self, t: Target) {
        let _ = self.tx.send(Cmd::SetTarget(t));
    }

    pub fn is_connected(&self) -> bool {
        self.status.lock().unwrap().connection == "connected"
    }

    /// True when the firmware runs its own FFT, so the app should not stream
    /// spectrum frames.
    pub fn has_local_spectrum(&self) -> bool {
        self.status.lock().unwrap().features & features::LOCAL_SPECTRUM != 0
    }

    fn send(&self, msg: &HostToDevice, sticky: Option<Sticky>, log: bool) {
        let log = log.then(|| format!("{msg:?}"));
        if let Ok(f) = encode_vec(msg) {
            let _ = self.tx.send(Cmd::Send { frames: vec![f], sticky, log });
        }
    }

    pub fn send_eq(&self, s: &crate::eq::EqState) {
        self.send(&HostToDevice::SetEq(s.settings), Some(Sticky::Eq), true);
        self.send(&HostToDevice::SetEqEnabled(s.enabled), Some(Sticky::EqEnabled), true);
    }

    pub fn send_display_mode(&self, m: DisplayMode) {
        self.send(&HostToDevice::SetDisplayMode(m), Some(Sticky::DisplayMode), true);
    }

    pub fn send_now_playing(
        &self,
        title: &str,
        artist: &str,
        album: &str,
        duration_ms: u32,
        position_ms: u32,
        state: PlaybackState,
    ) {
        let t = |s| geist_protocol::truncate_str(s, MAX_TEXT_LEN);
        let msg = HostToDevice::NowPlaying(NowPlaying {
            title: t(title),
            artist: t(artist),
            album: t(album),
            duration_ms,
            position_ms,
            state,
        });
        self.send(&msg, Some(Sticky::NowPlaying), true);
    }

    pub fn send_progress(&self, position_ms: u32, state: PlaybackState) {
        self.send(&HostToDevice::Progress { position_ms, state }, None, false);
    }

    pub fn send_spectrum(&self, s: Spectrum) {
        self.send(&HostToDevice::Spectrum(s), None, false);
    }

    /// `pixels`: 120x120 RGB565 big-endian, or None to clear.
    pub fn send_art(&self, pixels: Option<&[u8]>) {
        let (frames, log) = match pixels {
            Some(p) => {
                let f = crate::art::frames(p);
                let log = format!("Art {} bytes in {} frames", p.len(), f.len());
                (f, log)
            }
            None => (vec![encode_vec(&HostToDevice::ArtClear).unwrap()], "ArtClear".into()),
        };
        let _ = self.tx.send(Cmd::Send { frames, sticky: Some(Sticky::Art), log: Some(log) });
    }
}

pub fn spawn(app: AppHandle) -> DeviceHandle {
    let (tx, rx) = channel();
    let status = Arc::new(Mutex::new(DeviceStatus {
        connection: "disconnected".into(),
        ..Default::default()
    }));
    let log = Arc::new(Mutex::new(VecDeque::new()));
    let handle = DeviceHandle { tx, status: status.clone(), log: log.clone() };
    std::thread::Builder::new()
        .name("geist-link".into())
        .spawn(move || Link::new(app, rx, status, log).run())
        .unwrap();
    // Start looking for a real device right away. GEIST_DEVICE=mock starts
    // with the mock instead (handy for UI work without hardware).
    let start = match std::env::var("GEIST_DEVICE").as_deref() {
        Ok("mock") => Target::Mock,
        Ok("off") => Target::None,
        _ => Target::Auto,
    };
    handle.set_target(start);
    handle
}

struct Link {
    app: AppHandle,
    rx: Receiver<Cmd>,
    status: Arc<Mutex<DeviceStatus>>,
    log: Arc<Mutex<VecDeque<LogLine>>>,
    target: Target,
    transport: Option<Box<dyn Transport>>,
    ready: bool,
    sticky: BTreeMap<Sticky, Vec<Vec<u8>>>,
    acc: CobsAccumulator<MAX_FRAME_LEN>,
    last_scan: Instant,
    last_ping: Instant,
    last_rx: Instant,
    hello_sent: Instant,
    ping_seq: u32,
}

impl Link {
    fn new(
        app: AppHandle,
        rx: Receiver<Cmd>,
        status: Arc<Mutex<DeviceStatus>>,
        log: Arc<Mutex<VecDeque<LogLine>>>,
    ) -> Self {
        let long_ago = Instant::now() - Duration::from_secs(60);
        Self {
            app,
            rx,
            status,
            log,
            target: Target::None,
            transport: None,
            ready: false,
            sticky: BTreeMap::new(),
            acc: CobsAccumulator::new(),
            last_scan: long_ago,
            last_ping: long_ago,
            last_rx: long_ago,
            hello_sent: long_ago,
            ping_seq: 0,
        }
    }

    fn log(&self, dir: &'static str, text: String) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let line = LogLine { dir, text, at };
        let mut log = self.log.lock().unwrap();
        log.push_back(line.clone());
        while log.len() > LOG_KEEP {
            log.pop_front();
        }
        drop(log);
        let _ = self.app.emit("device-log", line);
    }

    fn update_status(&self, f: impl FnOnce(&mut DeviceStatus)) {
        let mut s = self.status.lock().unwrap();
        f(&mut s);
        let snapshot = s.clone();
        drop(s);
        let _ = self.app.emit("device-status", snapshot);
    }

    fn run(mut self) {
        let mut buf = [0u8; 1024];
        loop {
            // 1. Commands from the rest of the app.
            loop {
                match self.rx.try_recv() {
                    Ok(cmd) => self.on_cmd(cmd),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }

            // 2. Connect if we should be connected.
            if self.transport.is_none() {
                self.try_connect();
                if self.transport.is_none() {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }

            // 3. Read (blocks up to ~10 ms, which paces this loop).
            let res = self.transport.as_mut().unwrap().read(&mut buf);
            match res {
                Ok(0) => {}
                Ok(n) => {
                    self.last_rx = Instant::now();
                    self.on_bytes(&buf[..n]);
                }
                Err(e) => {
                    self.drop_transport(format!("read failed: {e}"));
                    continue;
                }
            }

            // 4. Handshake retries and keep-alive.
            let now = Instant::now();
            if !self.ready && now.duration_since(self.hello_sent) > Duration::from_secs(1) {
                self.send_hello();
            }
            if self.ready && now.duration_since(self.last_ping) > Duration::from_secs(2) {
                self.last_ping = now;
                self.ping_seq = self.ping_seq.wrapping_add(1);
                let f = encode_vec(&HostToDevice::Ping { seq: self.ping_seq }).unwrap();
                self.write(&f);
            }
            if self.ready && now.duration_since(self.last_rx) > Duration::from_secs(6) {
                self.drop_transport("device stopped answering".into());
            }
        }
    }

    fn on_cmd(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::SetTarget(t) => {
                if self.transport.is_some() {
                    self.drop_transport_quiet();
                }
                self.target = t.clone();
                self.last_scan = Instant::now() - Duration::from_secs(60);
                self.update_status(|s| {
                    *s = DeviceStatus {
                        connection: if t == Target::None { "disconnected" } else { "searching" }.into(),
                        target: Some(t),
                        ..Default::default()
                    }
                });
            }
            Cmd::Send { frames, sticky, log } => {
                if let Some(k) = sticky {
                    self.sticky.insert(k, frames.clone());
                }
                if self.ready {
                    if let Some(l) = log {
                        self.log("tx", l);
                    }
                    for f in &frames {
                        self.write(f);
                    }
                }
            }
        }
    }

    fn try_connect(&mut self) {
        if self.target == Target::None {
            return;
        }
        if self.last_scan.elapsed() < Duration::from_secs(2) {
            return;
        }
        self.last_scan = Instant::now();
        let opened: Option<Box<dyn Transport>> = match &self.target {
            Target::None => None,
            Target::Mock => Some(Box::new(mock::MockDevice::new(self.app.clone()))),
            Target::Port(name) => match SerialTransport::open(name) {
                Ok(t) => Some(Box::new(t)),
                Err(e) => {
                    let msg = format!("{name}: {e}");
                    self.update_status(|s| s.last_error = Some(msg));
                    None
                }
            },
            Target::Auto => transport::list_ports()
                .into_iter()
                .find(|p| p.is_geist)
                .and_then(|p| SerialTransport::open(&p.name).ok())
                .map(|t| Box::new(t) as Box<dyn Transport>),
        };
        if let Some(t) = opened {
            let name = t.name();
            self.transport = Some(t);
            self.ready = false;
            self.acc = CobsAccumulator::new();
            self.last_rx = Instant::now();
            self.log("info", format!("opened {name}"));
            self.update_status(|s| {
                s.connection = "handshaking".into();
                s.transport = Some(name);
                s.last_error = None;
            });
            self.send_hello();
        }
    }

    fn send_hello(&mut self) {
        self.hello_sent = Instant::now();
        let f = encode_vec(&HostToDevice::Hello { protocol_version: PROTOCOL_VERSION }).unwrap();
        self.log("tx", format!("Hello {{ protocol_version: {PROTOCOL_VERSION} }}"));
        self.write(&f);
    }

    fn write(&mut self, frame: &[u8]) {
        if let Some(t) = self.transport.as_mut() {
            if let Err(e) = t.write_all(frame) {
                self.drop_transport(format!("write failed: {e}"));
            }
        }
    }

    fn drop_transport_quiet(&mut self) {
        self.transport = None;
        self.ready = false;
    }

    fn drop_transport(&mut self, why: String) {
        self.drop_transport_quiet();
        self.log("info", format!("disconnected: {why}"));
        let searching = self.target != Target::None;
        self.update_status(|s| {
            let target = s.target.clone();
            *s = DeviceStatus {
                connection: if searching { "searching" } else { "disconnected" }.into(),
                target,
                last_error: Some(why),
                ..Default::default()
            };
        });
    }

    fn on_bytes(&mut self, mut window: &[u8]) {
        let mut acc = std::mem::replace(&mut self.acc, CobsAccumulator::new());
        while !window.is_empty() {
            window = match acc.feed_ref::<DeviceToHost>(window) {
                FeedResult::Consumed => break,
                FeedResult::OverFull(rest) | FeedResult::DeserError(rest) => {
                    self.log("rx", "<undecodable frame>".into());
                    rest
                }
                FeedResult::Success { data, remaining } => {
                    self.on_message(data);
                    remaining
                }
            };
        }
        self.acc = acc;
    }

    fn on_message(&mut self, msg: DeviceToHost) {
        if !matches!(msg, DeviceToHost::Pong { .. }) {
            self.log("rx", format!("{msg:?}"));
        }
        match msg {
            DeviceToHost::Hello { protocol_version, firmware_version, features } => {
                let fw = firmware_version.to_string();
                self.update_status(|s| {
                    s.firmware_version = Some(fw);
                    s.protocol_version = Some(protocol_version);
                    s.features = features;
                });
                if protocol_version != PROTOCOL_VERSION {
                    let why = format!(
                        "firmware speaks protocol v{protocol_version}, app speaks v{PROTOCOL_VERSION}"
                    );
                    self.update_status(|s| s.last_error = Some(why));
                }
                if !self.ready {
                    self.ready = true;
                    self.update_status(|s| s.connection = "connected".into());
                    // Bring the device up to date.
                    let all: Vec<Vec<u8>> = self.sticky.values().flatten().cloned().collect();
                    self.log("info", format!("replaying {} state frames", all.len()));
                    for f in all {
                        self.write(&f);
                    }
                }
            }
            DeviceToHost::Pong { .. } => {}
            DeviceToHost::Status { sample_rate, output, volume, eq_enabled, display_mode } => {
                self.update_status(|s| {
                    s.sample_rate = Some(sample_rate);
                    s.output = Some(format!("{output:?}"));
                    s.volume = Some(volume);
                    s.eq_enabled = Some(eq_enabled);
                    s.display_mode = Some(format!("{display_mode:?}"));
                });
            }
            DeviceToHost::Log(_) => {}
            DeviceToHost::Error { code } => {
                self.update_status(|s| s.last_error = Some(format!("device error code {code}")));
            }
        }
    }
}
