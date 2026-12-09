//! Now playing + transport controls from the OS media session.
//!
//! Windows: Global System Media Transport Controls (GSMTC), the same API the
//! volume flyout uses. Works with Spotify, browsers, foobar2000, etc.
//! Other OSes: a fake "demo" track so the UI can be developed anywhere.

use crate::device::DeviceHandle;
use geist_protocol::PlaybackState;
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct NowPlayingInfo {
    pub available: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// e.g. "Spotify.exe"
    pub source_app: String,
    pub duration_ms: u32,
    pub position_ms: u32,
    /// "playing" | "paused" | "stopped"
    pub state: String,
    pub can_play_pause: bool,
    pub can_next: bool,
    pub can_previous: bool,
    pub can_seek: bool,
    /// data: URL of the thumbnail, for the UI.
    pub art: Option<String>,
}

impl NowPlayingInfo {
    fn track_key(&self) -> (String, String, String, String) {
        (self.title.clone(), self.artist.clone(), self.album.clone(), self.source_app.clone())
    }
    fn playback(&self) -> PlaybackState {
        match self.state.as_str() {
            "playing" => PlaybackState::Playing,
            "paused" => PlaybackState::Paused,
            _ => PlaybackState::Stopped,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum MediaCmd {
    PlayPause,
    Next,
    Previous,
    Seek { position_ms: u32 },
}

#[derive(Clone)]
pub struct MediaHandle {
    tx: Sender<MediaCmd>,
    latest: Arc<Mutex<NowPlayingInfo>>,
}

impl MediaHandle {
    pub fn command(&self, c: MediaCmd) {
        let _ = self.tx.send(c);
    }
    pub fn latest(&self) -> NowPlayingInfo {
        self.latest.lock().unwrap().clone()
    }
}

pub fn spawn(app: AppHandle, device: DeviceHandle) -> MediaHandle {
    let (tx, rx) = channel::<MediaCmd>();
    let latest = Arc::new(Mutex::new(NowPlayingInfo::default()));
    let handle = MediaHandle { tx, latest: latest.clone() };

    std::thread::Builder::new()
        .name("geist-media".into())
        .spawn(move || {
            let mut source = platform::Source::new();
            let mut last_key = None;
            let mut last_state = String::new();
            let mut last_progress = Instant::now();
            loop {
                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(cmd) => source.command(cmd),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                let (info, art_bytes) = source.poll();
                let key = info.track_key();
                let track_changed = last_key.as_ref() != Some(&key);

                if track_changed || info.state != last_state {
                    device.send_now_playing(
                        &info.title,
                        &info.artist,
                        &info.album,
                        info.duration_ms,
                        info.position_ms,
                        info.playback(),
                    );
                    last_progress = Instant::now();
                } else if info.state == "playing" && last_progress.elapsed() >= Duration::from_secs(1) {
                    device.send_progress(info.position_ms, info.playback());
                    last_progress = Instant::now();
                }
                if track_changed {
                    let pixels = art_bytes.as_deref().and_then(crate::art::to_rgb565);
                    device.send_art(pixels.as_deref());
                }

                last_key = Some(key);
                last_state = info.state.clone();
                *latest.lock().unwrap() = info.clone();
                let _ = app.emit("now-playing", &info);
            }
        })
        .unwrap();
    handle
}

#[cfg_attr(not(windows), allow(dead_code))]
fn data_url(bytes: &[u8], mime: &str) -> String {
    use base64::Engine;
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

// ---------------------------------------------------------------------------
// Windows: GSMTC
// ---------------------------------------------------------------------------
#[cfg(windows)]
mod platform {
    use super::{data_url, MediaCmd, NowPlayingInfo};
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows::core::Result;
    use windows::Foundation::TimeSpan;
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::DataReader;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    pub struct Source {
        manager: Option<Manager>,
        art_key: Option<(String, String, String)>,
        art_cache: Option<(Vec<u8>, String)>,
    }

    /// 100 ns ticks between 1601-01-01 (Windows epoch) and 1970-01-01.
    const EPOCH_DIFF_TICKS: i64 = 116_444_736_000_000_000;

    fn now_ticks() -> i64 {
        let d = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        (d.as_nanos() / 100) as i64 + EPOCH_DIFF_TICKS
    }

    fn ms(t: TimeSpan) -> i64 {
        t.duration / 10_000
    }

    impl Source {
        pub fn new() -> Self {
            unsafe {
                let _ = RoInitialize(RO_INIT_MULTITHREADED);
            }
            Self { manager: None, art_key: None, art_cache: None }
        }

        fn session(&mut self) -> Option<Session> {
            if self.manager.is_none() {
                self.manager = Manager::RequestAsync().ok().and_then(|op| op.join().ok());
            }
            self.manager.as_ref()?.GetCurrentSession().ok()
        }

        pub fn command(&mut self, cmd: MediaCmd) {
            let Some(s) = self.session() else { return };
            let _ = match cmd {
                MediaCmd::PlayPause => s.TryTogglePlayPauseAsync().and_then(|o| o.join()),
                MediaCmd::Next => s.TrySkipNextAsync().and_then(|o| o.join()),
                MediaCmd::Previous => s.TrySkipPreviousAsync().and_then(|o| o.join()),
                MediaCmd::Seek { position_ms } => s
                    .TryChangePlaybackPositionAsync(position_ms as i64 * 10_000)
                    .and_then(|o| o.join()),
            };
        }

        pub fn poll(&mut self) -> (NowPlayingInfo, Option<Vec<u8>>) {
            match self.session() {
                Some(s) => self.read(&s).unwrap_or_default(),
                None => (NowPlayingInfo::default(), None),
            }
        }

        fn read(&mut self, s: &Session) -> Result<(NowPlayingInfo, Option<Vec<u8>>)> {
            let props = s.TryGetMediaPropertiesAsync()?.join()?;
            let playback = s.GetPlaybackInfo()?;
            let timeline = s.GetTimelineProperties()?;
            let controls = playback.Controls()?;

            let status = playback.PlaybackStatus()?;
            let state = if status == Status::Playing {
                "playing"
            } else if status == Status::Paused {
                "paused"
            } else {
                "stopped"
            };

            let start = ms(timeline.StartTime()?);
            let end = ms(timeline.EndTime()?);
            let mut pos = ms(timeline.Position()?) - start;
            // Apps only update Position now and then; extrapolate while playing.
            if state == "playing" {
                let updated = timeline.LastUpdatedTime()?.universal_time;
                let since = (now_ticks() - updated) / 10_000;
                if since > 0 && updated > 0 {
                    pos += since;
                }
            }
            let duration = (end - start).max(0);
            let pos = pos.clamp(0, if duration > 0 { duration } else { i64::MAX });

            let title = props.Title()?.to_string_lossy();
            let artist = props.Artist()?.to_string_lossy();
            let album = props.AlbumTitle()?.to_string_lossy();

            // Thumbnails are only fetched when the track changes. Some apps
            // publish the art a moment after the title, so retry while empty.
            let key = (title.clone(), artist.clone(), album.clone());
            if self.art_key.as_ref() != Some(&key) || self.art_cache.is_none() {
                self.art_cache = read_thumbnail(&props).ok().flatten();
                self.art_key = Some(key);
            }
            let art_bytes = self.art_cache.as_ref().map(|(b, _)| b.clone());
            let art = self.art_cache.as_ref().map(|(b, m)| data_url(b, m));

            let info = NowPlayingInfo {
                available: true,
                title,
                artist,
                album,
                source_app: s.SourceAppUserModelId()?.to_string_lossy(),
                duration_ms: duration.clamp(0, u32::MAX as i64) as u32,
                position_ms: pos.clamp(0, u32::MAX as i64) as u32,
                state: state.into(),
                can_play_pause: controls.IsPlayPauseToggleEnabled()?,
                can_next: controls.IsNextEnabled()?,
                can_previous: controls.IsPreviousEnabled()?,
                can_seek: controls.IsPlaybackPositionEnabled()?,
                art,
            };
            Ok((info, art_bytes))
        }
    }

    fn read_thumbnail(
        props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    ) -> Result<Option<(Vec<u8>, String)>> {
        let Ok(thumb) = props.Thumbnail() else { return Ok(None) };
        let stream = thumb.OpenReadAsync()?.join()?;
        let size = stream.Size()? as u32;
        if size == 0 || size > 8 * 1024 * 1024 {
            return Ok(None);
        }
        let mime = stream.ContentType().map(|m| m.to_string_lossy()).unwrap_or_default();
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut buf = vec![0u8; size as usize];
        reader.ReadBytes(&mut buf)?;
        let mime = if mime.is_empty() { "image/png".to_string() } else { mime };
        Ok(Some((buf, mime)))
    }
}

// ---------------------------------------------------------------------------
// Everything else: a demo track, so the UI works on any machine.
// ---------------------------------------------------------------------------
#[cfg(not(windows))]
mod platform {
    use super::{MediaCmd, NowPlayingInfo};
    use std::time::Instant;

    const TRACKS: [(&str, &str, &str, u32); 3] = [
        ("Demo Track One", "Geist", "Not Windows", 214_000),
        ("Second Demo", "Geist", "Not Windows", 187_000),
        ("A Third Song With A Much Longer Title To Test Wrapping", "Geist", "Not Windows", 301_000),
    ];

    pub struct Source {
        idx: usize,
        playing: bool,
        pos_at: u32,
        since: Instant,
    }

    impl Source {
        pub fn new() -> Self {
            Self { idx: 0, playing: true, pos_at: 0, since: Instant::now() }
        }
        fn pos(&self) -> u32 {
            if self.playing {
                self.pos_at + self.since.elapsed().as_millis() as u32
            } else {
                self.pos_at
            }
        }
        fn jump(&mut self, idx: usize) {
            self.idx = idx % TRACKS.len();
            self.pos_at = 0;
            self.since = Instant::now();
        }
        pub fn command(&mut self, cmd: MediaCmd) {
            match cmd {
                MediaCmd::PlayPause => {
                    self.pos_at = self.pos();
                    self.since = Instant::now();
                    self.playing = !self.playing;
                }
                MediaCmd::Next => self.jump(self.idx + 1),
                MediaCmd::Previous => self.jump(self.idx + TRACKS.len() - 1),
                MediaCmd::Seek { position_ms } => {
                    self.pos_at = position_ms;
                    self.since = Instant::now();
                }
            }
        }
        pub fn poll(&mut self) -> (NowPlayingInfo, Option<Vec<u8>>) {
            let (t, a, al, d) = TRACKS[self.idx];
            if self.pos() >= d {
                self.jump(self.idx + 1);
            }
            let info = NowPlayingInfo {
                available: true,
                title: t.into(),
                artist: a.into(),
                album: al.into(),
                source_app: "demo".into(),
                duration_ms: d,
                position_ms: self.pos(),
                state: if self.playing { "playing" } else { "paused" }.into(),
                can_play_pause: true,
                can_next: true,
                can_previous: true,
                can_seek: true,
                art: None,
            };
            (info, None)
        }
    }
}
