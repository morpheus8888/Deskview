// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Optional native video worker. One PCM owner remains in audio::Player; decoder
//! teardown, URL resolution and process IO never block the UI thread.
use crate::ha::music::Item;
use audio::{Player, Stream, StreamFormat};
use serde::Deserialize;
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::fd::AsRawFd,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::{Duration, Instant},
};
static REMOTE: Mutex<Option<SyncSender<Command>>> = Mutex::new(None);
static EPOCH: AtomicU64 = AtomicU64::new(0);
static DUCK: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static VIDEO_DECODER_BUSY: AtomicBool = AtomicBool::new(false);
static VIDEO_REQUEST: AtomicU64 = AtomicU64::new(0);
pub(crate) const YOUTUBE_RESOLVE_DEADLINE: Duration = Duration::from_secs(35);
pub fn decoder_busy() -> bool {
    let request = VIDEO_REQUEST.load(Ordering::Acquire);
    (request != 0 && request == EPOCH.load(Ordering::Acquire))
        || VIDEO_DECODER_BUSY.load(Ordering::Acquire)
}
pub fn session_busy() -> bool {
    BUSY.load(Ordering::Acquire)
}
#[derive(Clone, Debug)]
pub enum Command {
    Open(Item, u64, Option<u64>, bool, u64),
    Mode { generation: u64, audio: bool, position: Option<u64> },
    Play,
    Pause,
    Toggle,
    Seek(Seek),
    Duck(bool),
}
#[derive(Clone, Copy, Debug)]
pub enum Seek {
    Relative(i64),
    Absolute(u64),
}
impl Seek {
    pub fn target(self, position: u64, duration: u64) -> u64 {
        let limit = if duration == 0 { 604800 } else { duration.min(604800) };
        match self {
            Self::Relative(delta) => position.saturating_add_signed(delta),
            Self::Absolute(seconds) => seconds,
        }.min(limit)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Status {
    pub playing: bool,
    pub position: u64,
    pub duration: u64,
    pub error: String,
    pub ended: bool,
    pub frames: u64,
    pub seek: u64,
    pub seekable: bool,
    pub preparing: bool,
    pub audio_only: Option<bool>,
    #[serde(skip)]
    pub pcm_bytes: u64,
}
#[derive(Clone, Debug)]
pub enum Event {
    Resolving(u64, SourceProgress),
    Opened(u64, Item, PathBuf),
    Status(u64, Status),
    Stopped(u64),
    Failed(u64, &'static str),
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceProgress {
    Extracting,
    Checking,
}
impl SourceProgress {
    fn stage(self) -> &'static str {
        match self {
            Self::Extracting => "youtube_extracting",
            Self::Checking => "youtube_checking",
        }
    }
}
pub struct Link {
    pub tx: SyncSender<Command>,
    pub rx: Receiver<Event>,
}
pub fn request(link: &Link, item: Item, audio_start: Option<u64>, video_source: bool, video_start: u64) -> Result<u64, ()> {
    let generation = EPOCH.fetch_add(1, Ordering::AcqRel) + 1;
    if audio_start.is_none() {
        VIDEO_REQUEST.store(generation, Ordering::Release);
    }
    if link.tx.try_send(Command::Open(item, generation, audio_start, video_source, video_start)).is_err() {
        release_request(generation);
        return Err(());
    }
    Ok(generation)
}
fn release_request(generation: u64) {
    let _ = VIDEO_REQUEST.compare_exchange(generation, 0, Ordering::AcqRel, Ordering::Acquire);
}
pub fn cancel(_link: &Link) {
    EPOCH.fetch_add(1, Ordering::AcqRel);
}
pub fn duck(value: bool) {
    DUCK.store(value, Ordering::Release);
}
pub fn remote(value: crate::airplay::Remote) -> bool {
    use crate::airplay::Remote as R;
    let command = match value {
        R::PlayPause => Command::Toggle,
        R::Play => Command::Play,
        R::Pause => Command::Pause,
        _ => return false,
    };
    REMOTE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|tx| tx.try_send(command).is_ok())
}
pub fn valid_url(value: &str) -> bool {
    value.len() <= 2048
        && !value.chars().any(|v| v.is_ascii_control() || v.is_whitespace())
        && (value.starts_with("https://") || value.starts_with("http://"))
        && value
            .split_once("://")
            .is_some_and(|(_, v)| !v.split(['/', '?', '#']).next().unwrap_or("").is_empty() && !v.split(['/', '?', '#']).next().unwrap_or("").contains('@'))
}
fn helper() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("home-companion-podcast-video"))
        .filter(|p| p.is_file())
}
pub fn available() -> bool {
    helper().is_some()
}
fn youtube_tools() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("maintenance");
    let resolver = dir.join("yt-dlp");
    let quickjs = dir.join("qjs");
    (resolver.is_file() && quickjs.is_file()).then_some((resolver, quickjs))
}
pub fn youtube_available() -> bool {
    available() && youtube_tools().is_some()
}
struct Session {
    generation: u64,
    child: Child,
    input: ChildStdin,
    pcm: ChildStdout,
    stream: Option<Stream>,
    statuses: Receiver<Status>,
    status: Status,
    user_paused: bool,
    ducked: bool,
    last_delay: Instant,
    last_frame: Instant,
    pcm_bytes: u64,
    seek: u64,
    queued_seek: Option<Seek>,
    seek_started: Option<Instant>,
    mode_change: Option<(bool, Instant)>,
    _media: ResolvedMedia,
}
struct ResolvedMedia {
    endpoint: String,
    _relay: Option<MediaWorker>,
}

struct MediaWorker {
    child: Child,
    youtube: bool,
}

impl Drop for MediaWorker {
    fn drop(&mut self) {
        if self.youtube {
            // yt-dlp and its JavaScript runtime inherit this worker's process group.
            unsafe { libc::killpg(self.child.id() as libc::pid_t, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MediaMessage {
    Progress { progress: SourceProgress },
    Result { uri: Option<String>, hls: Option<bool>, error: Option<String> },
}

fn valid_relay(url: &str) -> bool {
    let Some((port, path)) = url.strip_prefix("http://127.0.0.1:").and_then(|v| v.split_once('/')) else {
        return false;
    };
    port.parse::<u16>().is_ok_and(|port| port > 0)
        && path.strip_suffix("/index.m3u8").is_some_and(|token| {
            token.len() == 24 && token.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

fn resolve(
    url: &str,
    generation: u64,
    mut report: impl FnMut(SourceProgress),
) -> Result<ResolvedMedia, &'static str> {
    if EPOCH.load(Ordering::Acquire) != generation {
        return Err("cancelled");
    }
    let video_id = crate::ha::music::youtube_video_id(url);
    let youtube = video_id.is_some();
    let unavailable = if youtube { "youtube_video" } else { "url" };
    let request = if let Some(id) = video_id {
        let (extractor, quickjs) = youtube_tools().ok_or("youtube_tools")?;
        serde_json::json!({"video_id":id,"extractor":extractor,"quickjs":quickjs})
    } else {
        if !valid_url(url) { return Err("url"); }
        serde_json::json!({"uri":url})
    }.to_string();
    let mut process = Process::new("python3");
    if youtube {
        process.process_group(0);
    }
    let child = process
        .arg("-c")
        .arg(include_str!("../../../web/home-companion-podcasts/query.py"))
        .arg(request)
        .arg(if youtube { "--resolve-youtube-video" } else { "--resolve-media" })
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| unavailable)?;
    let mut worker = MediaWorker { child, youtube };
    let output = worker.child.stdout.take().ok_or(unavailable)?;
    let (tx, rx) = mpsc::sync_channel(3);
    std::thread::spawn(move || {
        for line in BufReader::new(output.take(8192)).lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<MediaMessage>(&line) else { break; };
            let terminal = matches!(message, MediaMessage::Result { .. });
            if tx.send(message).is_err() || terminal {
                break;
            }
        }
    });
    let end = Instant::now() + if youtube { YOUTUBE_RESOLVE_DEADLINE } else { Duration::from_secs(12) };
    let (uri, hls, error) = loop {
        if EPOCH.load(Ordering::Acquire) != generation {
            return Err("cancelled");
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(MediaMessage::Progress { progress }) if youtube => report(progress),
            Ok(MediaMessage::Progress { .. }) => return Err(unavailable),
            Ok(MediaMessage::Result { uri, hls, error }) => break (uri, hls.unwrap_or(false), error),
            Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < end => (),
            Err(mpsc::RecvTimeoutError::Timeout) if youtube => return Err("youtube_timeout"),
            Err(_) => return Err(unavailable),
        }
    };
    let uri = uri.ok_or_else(|| match error.as_deref() {
        Some("media_format") => "media_format",
        Some("youtube_timeout") if youtube => "youtube_timeout",
        Some("youtube_format") if youtube => "youtube_format",
        Some("youtube_http") if youtube => "youtube_http",
        Some("youtube_network") if youtube => "youtube_network",
        _ => unavailable,
    })?;
    if hls && valid_relay(&uri) {
        return Ok(ResolvedMedia { endpoint: format!("HLS {uri}"), _relay: Some(worker) });
    }
    if hls || !valid_url(&uri) {
        return Err(unavailable);
    }
    Ok(ResolvedMedia { endpoint: uri, _relay: None })
}
impl Session {
    fn open(
        item: &Item, socket: &Path, generation: u64, audio_start: Option<u64>, video_source: bool, video_start: u64,
        report: impl FnMut(SourceProgress),
    ) -> Result<Self, &'static str> {
        let uri = if audio_start.is_none() || video_source { &item.metadata.video_uri } else { &item.uri };
        let media = resolve(uri, generation, report)?;
        if audio_start.is_some() && !video_source && !valid_url(&media.endpoint) {
            return Err("media_format");
        }
        if EPOCH.load(Ordering::Acquire) != generation {
            return Err("cancelled");
        }
        let parent = socket.parent().ok_or("helper")?;
        std::fs::create_dir_all(parent).map_err(|_| "helper")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .map_err(|_| "helper")?;
        }
        let _ = std::fs::remove_file(socket);
        let mut child = Process::new(helper().ok_or("helper")?)
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GST_DEBUG", "0")
            .spawn()
            .map_err(|_| "helper")?;
        let mut input = child.stdin.take().ok_or("helper")?;
        // The helper starts decoding as soon as it receives the source. Hold the
        // reservation across cancellation of this request and until child exit.
        VIDEO_DECODER_BUSY.store(audio_start.is_none(), Ordering::Release);
        if EPOCH.load(Ordering::Acquire) != generation {
            let _ = child.kill();
            let _ = child.wait();
            VIDEO_DECODER_BUSY.store(false, Ordering::Release);
            return Err("cancelled");
        }
        let initialized = if let Some(position) = audio_start {
            let mode = if video_source { "AUDIO_VIDEO" } else { "AUDIO" };
            writeln!(input, "{mode} {} {}", position.min(604800), media.endpoint)
        } else if video_start > 0 {
            writeln!(input, "VIDEO {} {}", video_start.min(604800), media.endpoint)
        } else {
            writeln!(input, "{}", media.endpoint)
        };
        if initialized.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            VIDEO_DECODER_BUSY.store(false, Ordering::Release);
            return Err("helper");
        }
        let pcm = child.stdout.take().ok_or("helper")?;
        unsafe {
            let fd = pcm.as_raw_fd();
            libc::fcntl(
                fd,
                libc::F_SETFL,
                libc::fcntl(fd, libc::F_GETFL) | libc::O_NONBLOCK,
            );
        }
        let (tx, statuses) = mpsc::sync_channel(8);
        let stderr = child.stderr.take().ok_or("helper")?;
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix("HC_VIDEO ") {
                    if let Ok(s) = serde_json::from_str::<Status>(v) {
                        if s.ended || !s.error.is_empty() {
                            let _ = tx.send(s);
                            break;
                        }
                        let _ = tx.try_send(s);
                    }
                } else if let Some(diagnostic) = line.strip_prefix("HC_VIDEO_DIAGNOSTIC ") {
                    log::warn!(event = "podcast_video_decoder"; "{diagnostic}");
                }
            }
        });
        BUSY.store(true, Ordering::Release);
        Ok(Self {
            generation,
            child,
            input,
            pcm,
            stream: None,
            statuses,
            status: Default::default(),
            user_paused: true,
            ducked: DUCK.load(Ordering::Acquire),
            last_delay: Instant::now(),
            last_frame: Instant::now(),
            pcm_bytes: 0,
            seek: 0,
            queued_seek: None,
            seek_started: None,
            mode_change: None,
            _media: media,
        })
    }
    fn send(&mut self, value: &str) {
        let _ = writeln!(self.input, "{value}");
    }
    fn gate(&mut self) {
        if self.ducked || self.user_paused {
            self.send("PAUSE");
            if let Some(s) = self.stream.take() {
                s.abort();
            }
        } else {
            self.send("PLAY");
            self.last_frame = Instant::now();
        }
    }
    fn queue_seek(&mut self, seek: Seek) {
        self.queued_seek = Some(match (self.queued_seek, seek) {
            (Some(Seek::Relative(previous)), Seek::Relative(delta)) =>
                Seek::Relative(previous.saturating_add(delta)),
            (Some(Seek::Absolute(previous)), Seek::Relative(delta)) =>
                Seek::Absolute(previous.saturating_add_signed(delta)),
            (_, seek) => seek,
        });
    }
    fn start_queued_seek(&mut self) {
        if self.mode_change.is_some() || self.seek_started.is_some() || !self.status.seekable {
            return;
        }
        let Some(seek) = self.queued_seek.take() else { return; };
        let target = seek.target(self.status.position, self.status.duration);
        self.seek += 1;
        self.seek_started = Some(Instant::now());
        self.last_frame = Instant::now();
        if let Some(stream) = self.stream.take() {
            stream.abort();
        }
        self.send(&format!("SEEK {target}"));
    }
    fn switch_mode(&mut self, audio: bool, position: Option<u64>) {
        if self.mode_change.is_some() || self.status.audio_only == Some(audio) {
            return;
        }
        if !audio {
            VIDEO_DECODER_BUSY.store(true, Ordering::Release);
        }
        if let Some(stream) = self.stream.take() {
            stream.abort();
        }
        let mode = if audio { "AUDIO" } else { "VIDEO" };
        if let Some(target) = position {
            self.send(&format!("MODE {mode} {}", target.min(604800)));
        } else {
            self.send(&format!("MODE {mode} -1"));
        }
        self.queued_seek = None;
        self.seek += 1;
        self.seek_started = None;
        self.last_frame = Instant::now();
        self.mode_change = Some((audio, Instant::now()));
    }
    fn pump(&mut self, player: &Player) {
        let mut bytes = [0u8; 8192];
        for _ in 0..4 {
            if self
                .stream
                .as_ref()
                .is_some_and(|s| s.queued() > Duration::from_millis(100))
            {
                break;
            }
            match self.pcm.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => {
                    if !self.ducked && !self.user_paused && self.mode_change.is_none() && self.seek_started.is_none() && self.status.frames > 0 {
                        let s = self.stream.get_or_insert_with(|| {
                            player.open_stream(StreamFormat {
                                rate: 48000,
                                width: 2,
                                channels: 2,
                            })
                        });
                        if s.push(&bytes[..n]).is_ok() {
                            self.pcm_bytes = self.pcm_bytes.saturating_add(n as u64);
                        } else {
                            self.stream = None;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        if self.last_delay.elapsed() >= Duration::from_millis(500) {
            let delay = self
                .stream
                .as_ref()
                .map_or(0, |s| s.queued().as_millis().min(300));
            self.send(&format!("DELAY {delay}"));
            self.last_delay = Instant::now();
        }
    }
    fn close(mut self, reason: &str) {
        self.send("QUIT");
        if let Some(s) = self.stream.take() {
            s.abort();
        }
        let started = Instant::now();
        let pid = self.child.id();
        let mut signalled = false;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    log::info!(event = "podcast_decoder_stopped", reason = reason, pid = pid as u64,
                        ms = started.elapsed().as_millis() as u64, status = status.to_string().as_str();
                        "Podcast decoder released");
                    break;
                }
                Ok(None) if started.elapsed() < Duration::from_secs(2) => {
                    if !signalled && started.elapsed() >= Duration::from_millis(350) {
                        unsafe { libc::kill(pid as _, libc::SIGTERM); }
                        signalled = true;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    log::warn!(event = "podcast_decoder_stop_timeout", reason = reason, pid = pid as u64;
                        "Terminating unresponsive podcast decoder");
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        VIDEO_DECODER_BUSY.store(false, Ordering::Release);
        BUSY.store(false, Ordering::Release);
    }
}
pub fn spawn(player: Player, state: PathBuf, stop: fn() -> bool) -> std::io::Result<Link> {
    let (tx, commands) = mpsc::sync_channel(8);
    let (events, rx) = mpsc::sync_channel(8);
    *REMOTE.lock().unwrap() = Some(tx.clone());
    std::thread::Builder::new()
        .name("podcast-video".into())
        .spawn(move || {
            let socket = state.join("podcast-video/frames.sock");
            let mut session: Option<Session> = None;
            while !stop() {
                // Cancellation is authoritative even when the bounded command queue is full.
                if session.as_ref().is_some_and(|s| s.generation != EPOCH.load(Ordering::Acquire)) {
                    if let Some(s) = session.take() {
                        let generation = s.generation;
                        s.close("cancelled");
                        let _ = events.try_send(Event::Stopped(generation));
                    }
                }
                if let Ok(command) =
                    commands.recv_timeout(Duration::from_millis(if session.is_some() {
                        10
                    } else {
                        250
                    }))
                {
                    match command {
                        Command::Open(item, generation, audio_start, video_source, video_start) => {
                            if generation != EPOCH.load(Ordering::Acquire) {
                                release_request(generation);
                                continue;
                            }
                            if let Some(old) = session.take() {
                                old.close("replaced");
                            }
                            let started = Instant::now();
                            let opened = Session::open(&item, &socket, generation, audio_start, video_source, video_start, |progress| {
                                log::info!(event = "podcast_video_progress", stage = progress.stage(),
                                    elapsed_ms = started.elapsed().as_millis() as u64; "Resolving YouTube video");
                                let _ = events.try_send(Event::Resolving(generation, progress));
                            });
                            release_request(generation);
                            match opened {
                                Ok(s) => {
                                    session = Some(s);
                                    let _ = events.send(Event::Opened(
                                        generation,
                                        item,
                                        socket.clone(),
                                    ));
                                }
                                Err(reason) => {
                                    if reason != "cancelled" {
                                        log::warn!(event = "podcast_video_failed", stage = reason,
                                            elapsed_ms = started.elapsed().as_millis() as u64;
                                            "Could not open podcast video");
                                        let _ = events.send(Event::Failed(generation, reason));
                                    }
                                }
                            }
                        }
                        Command::Mode { generation, audio, position } => {
                            if generation != EPOCH.load(Ordering::Acquire) {
                                continue;
                            }
                            if let Some(s) = session.as_mut().filter(|s| s.generation == generation) {
                                s.switch_mode(audio, position);
                            }
                        }
                        command => {
                            if let Some(s) = session.as_mut() {
                                match command {
                                    Command::Play => s.user_paused = false,
                                    Command::Pause => s.user_paused = true,
                                    Command::Toggle => s.user_paused = !s.user_paused,
                                    Command::Duck(value) => s.ducked = value,
                                    Command::Seek(seek) => s.queue_seek(seek),
                                    _ => {}
                                }
                                if !matches!(command, Command::Seek(_)) {
                                    s.gate();
                                }
                            }
                        }
                    }
                }
                let mut dead = false;
                if let Some(s) = session.as_mut() {
                    let duck = DUCK.load(Ordering::Acquire);
                    if s.ducked != duck {
                        s.ducked = duck;
                        s.gate();
                    }
                    s.pump(&player);
                    while let Ok(mut status) = s.statuses.try_recv() {
                        dead |= status.ended || !status.error.is_empty();
                        if status.seek != s.seek && !dead {
                            continue;
                        }
                        if let Some((audio, _)) = s.mode_change {
                            if status.audio_only != Some(audio) && !dead {
                                continue;
                            }
                            if status.audio_only == Some(audio) {
                                s.mode_change = None;
                                VIDEO_DECODER_BUSY.store(!audio, Ordering::Release);
                            }
                        }
                        if status.seek == s.seek && !status.preparing {
                            s.seek_started = None;
                        }
                        if !status.error.is_empty() {
                            log::warn!(event = "podcast_video_failed", stage = status.error.as_str(),
                                frames = s.status.frames, seek = s.seek; "Podcast video helper reported a playback failure");
                        }
                        if status.frames != s.status.frames || status.seek != s.status.seek {
                            s.last_frame = Instant::now();
                        }
                        status.pcm_bytes = s.pcm_bytes;
                        s.status = status.clone();
                        if dead {
                            let _ = events.send(Event::Status(s.generation, status));
                        } else {
                            let _ = events.try_send(Event::Status(s.generation, status));
                        }
                    }
                    if !dead {
                        s.start_queued_seek();
                    }
                    if !dead && !matches!(s.child.try_wait(), Ok(None)) {
                        log::warn!(event = "podcast_video_failed", frames = s.status.frames, seek = s.seek;
                            "Podcast video helper exited without a terminal status");
                        dead = true;
                        let _ = events.send(Event::Failed(s.generation, "helper_exited"));
                    }
                    let seek_timeout = !s.ducked && s.seek_started.is_some_and(|at| at.elapsed() > Duration::from_secs(15));
                    let mode_timeout = s.mode_change.is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(15));
                    if !dead && (mode_timeout || seek_timeout ||
                        (!s.user_paused && !s.ducked && s.last_frame.elapsed() > Duration::from_secs(20)))
                    {
                        dead = true;
                        let reason = if mode_timeout { "mode_timeout" } else if seek_timeout { "seek_timeout" } else { "timeout" };
                        log::warn!(event = "podcast_video_failed", stage = reason, frames = s.status.frames,
                            seek = s.seek; "Podcast video stopped making progress");
                        let _ = events.send(Event::Failed(s.generation, reason));
                    }
                }
                if dead {
                    if let Some(s) = session.take() {
                        let generation = s.generation;
                        s.close("playback ended or failed");
                        let _ = events.try_send(Event::Stopped(generation));
                    }
                }
            }
            if let Some(s) = session.take() {
                s.close("shutdown");
            }
        })
        .map(|_| ())?;
    Ok(Link { tx, rx })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeking_clamps_relative_and_absolute_positions() {
        assert_eq!(Seek::Relative(-15).target(3, 125), 0);
        assert_eq!(Seek::Relative(15).target(118, 125), 125);
        assert_eq!(Seek::Absolute(67).target(118, 125), 67);
        assert_eq!(Seek::Absolute(u64::MAX).target(0, 0), 604800);
    }

    #[test]
    fn only_explicit_web_media_is_accepted() {
        assert!(valid_url("https://video.example/episode.mp4"));
        assert!(valid_relay("http://127.0.0.1:5001/1234567890abcdef12345678/index.m3u8"));
        assert!(!valid_relay("http://video.example:5001/1234567890abcdef12345678/index.m3u8"));
        assert!(!valid_relay("http://127.0.0.1:5001/../index.m3u8"));
        for v in [
            "file:///etc/passwd",
            "https://user:pass@video.example/a",
            "https://video.example/a\nPLAY",
            "https://",
        ] {
            assert!(!valid_url(v));
        }
    }
}
