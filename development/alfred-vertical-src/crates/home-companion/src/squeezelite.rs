// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Squeezelite feeds PCM into the existing mixer: the body remains the only ALSA owner.
use audio::{Player, Stream, StreamFormat};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

static EXPECTED_PCM: AtomicBool = AtomicBool::new(false);
pub fn expect_audio(on: bool) {
    EXPECTED_PCM.store(on, Ordering::Relaxed);
}
static CONNECTED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(0); // unavailable, off, running
static DUCK: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(true);
pub fn focus(on: bool) {
    FOCUSED.store(on, Ordering::Release);
}
static COMMANDS: Mutex<Option<mpsc::Sender<Control>>> = Mutex::new(None);
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SqueezeliteCfg {
    pub enabled: bool,
    pub managed_volume: bool,
    pub helper: String,
    pub server: String,
    pub name: String,
    pub mac: String,
}
impl Default for SqueezeliteCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            managed_volume: false,
            helper: "/usr/bin/squeezelite".into(),
            server: String::new(),
            name: String::new(),
            mac: String::new(),
        }
    }
}
#[derive(Clone, Copy)]
enum Control {
    Toggle,
    Quit,
}
pub fn status() -> Option<bool> {
    match STATE.load(Ordering::Acquire) {
        0 => None,
        1 => Some(false),
        _ => Some(true),
    }
}
pub fn connected() -> bool {
    CONNECTED.load(Ordering::Acquire)
}
fn connection_event(line: &str) -> Option<bool> {
    if line.contains("slimproto:") && line.ends_with(" connected") {
        Some(true)
    } else if line.contains("error reading from socket:")
        || line.contains("unable to connect to server")
        || line.contains("failed writing to socket:")
    {
        Some(false)
    } else {
        None
    }
}
pub fn toggle() {
    if let Some(tx) = COMMANDS.lock().unwrap().as_ref() {
        let _ = tx.send(Control::Toggle);
    }
}
pub fn duck(on: bool) {
    DUCK.store(on, Ordering::Release);
}
fn master_volume_event(line: &str) -> bool {
    line.trim() == "@hc master-volume"
}
fn arguments(cfg: &SqueezeliteCfg, fallback_name: &str) -> Vec<String> {
    let mut args = [
        "-o",
        "-",
        "-a",
        "16",
        "-r",
        "48000-48000",
        "-R",
        "qX",
        "-b",
        // The resampler reserves its worst-case output block before decoding.
        // 256 KiB leaves too little headroom at 44.1 -> 48 kHz: each MP3
        // block is followed by the decoder's 100 ms wait, stretching playback.
        "256:4096",
        "-n",
        if cfg.name.is_empty() {
            fallback_name
        } else {
            &cfg.name
        },
        "-d",
        "slimproto=info",
    ]
    .map(str::to_owned)
    .to_vec();
    if !cfg.server.is_empty() {
        args.extend(["-s".into(), cfg.server.clone()]);
    }
    if !cfg.mac.is_empty() {
        args.extend(["-m".into(), cfg.mac.clone()]);
    }
    args
}
struct Process {
    child: Child,
    output: ChildStdout,
    stream: Option<Stream>,
    last_pcm: Instant,
    pcm_window: Instant,
    pcm_bytes: usize,
    zero_frames: usize,
    gap_reported: bool,
    last_ducked: bool,
}
impl Process {
    fn start(cfg: &SqueezeliteCfg, name: &str) -> std::io::Result<Self> {
        let mut child = Command::new(&cfg.helper)
            .args(arguments(cfg, name))
            .env(
                "HOME_COMPANION_MASTER_VOLUME",
                if cfg.managed_volume { "1" } else { "0" },
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let output = child.stdout.take().unwrap();
        let fd = output.as_raw_fd();
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        if let Some(stderr) = child.stderr.take() {
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if let Some(on) = connection_event(&line) {
                        CONNECTED.store(on, Ordering::Release);
                    }
                    if master_volume_event(&line) {
                        crate::ha::music::refresh();
                    } else {
                        log::info!(target: "squeezelite", "{}", line);
                    }
                }
            });
        }
        log::info!(event = "squeezelite_start", pid = child.id() as u64; "Squeezelite started: PCM 48000 Hz S16LE stereo into the body mixer");
        STATE.store(2, Ordering::Release);
        Ok(Self {
            child,
            output,
            stream: None,
            last_pcm: Instant::now(),
            pcm_window: Instant::now(),
            pcm_bytes: 0,
            zero_frames: 0,
            gap_reported: false,
            last_ducked: false,
        })
    }
    fn audio(&mut self, player: &Player) {
        let ducked = DUCK.load(Ordering::Acquire) || !FOCUSED.load(Ordering::Acquire);
        if ducked != self.last_ducked {
            log::info!(event="squeezelite_audio_gate", muted=ducked, conversation=DUCK.load(Ordering::Relaxed), focused=FOCUSED.load(Ordering::Relaxed); "Music audio gate changed");
            self.last_ducked = ducked;
        }
        if ducked {
            if let Some(stream) = self.stream.take() {
                stream.abort();
            }
        }
        let mut buf = [0u8; 8192];
        for _ in 0..4 {
            if self
                .stream
                .as_ref()
                .is_some_and(|s| s.queued() > Duration::from_millis(200))
            {
                break;
            }
            match self.output.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if EXPECTED_PCM.load(Ordering::Relaxed) {
                        self.pcm_bytes += n;
                        self.zero_frames += buf[..n]
                            .chunks_exact(4)
                            .filter(|f| f.iter().all(|b| *b == 0))
                            .count();
                    }
                    self.last_pcm = Instant::now();
                    self.gap_reported = false;
                    if !ducked {
                        let stream = self.stream.get_or_insert_with(|| {
                            player.open_stream(StreamFormat {
                                rate: 48000,
                                width: 2,
                                channels: 2,
                            })
                        });
                        if stream.push(&buf[..n]).is_err() {
                            self.stream = None;
                        }
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        if !EXPECTED_PCM.load(Ordering::Relaxed)
            || self.pcm_window.elapsed() >= Duration::from_secs(10)
        {
            if EXPECTED_PCM.load(Ordering::Relaxed) && self.pcm_bytes > 0 {
                log::info!(event="squeezelite_pcm_rate", bytes_per_second=(self.pcm_bytes as f64/self.pcm_window.elapsed().as_secs_f64()) as u64, zero_percent=400.0*self.zero_frames as f64/self.pcm_bytes as f64; "PCM bridge throughput (192000 bytes/s expected at 48k stereo S16LE)");
            }
            self.pcm_window = Instant::now();
            self.pcm_bytes = 0;
            self.zero_frames = 0;
        }
        if !ducked && EXPECTED_PCM.load(Ordering::Relaxed) && !self.gap_reported {
            if let Some(stream) = &self.stream {
                let gap = self.last_pcm.elapsed();
                let queued = stream.queued();
                if gap >= Duration::from_millis(120) && queued < Duration::from_millis(20) {
                    log::warn!(event="squeezelite_pcm_gap", gap_ms=gap.as_millis() as u64, queued_ms=queued.as_millis() as u64; "Playing source did not supply PCM before the mixer buffer ran dry");
                    self.gap_reported = true;
                }
            }
        }
        if self.last_pcm.elapsed() > Duration::from_millis(1500) {
            if let Some(stream) = self.stream.take() {
                stream.finish();
            }
        }
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        CONNECTED.store(false, Ordering::Release);
        if let Some(stream) = self.stream.take() {
            stream.abort();
        }
        unsafe {
            libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                STATE.store(1, Ordering::Release);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        STATE.store(1, Ordering::Release);
    }
}
pub struct Receiver {
    tx: mpsc::Sender<Control>,
}
impl Receiver {
    pub fn start(
        cfg: SqueezeliteCfg,
        name: String,
        state_dir: PathBuf,
        player: Player,
    ) -> Option<Self> {
        if !Path::new(&cfg.helper).is_file() {
            STATE.store(0, Ordering::Release);
            return None;
        }
        let (tx, rx) = mpsc::channel();
        *COMMANDS.lock().unwrap() = Some(tx.clone());
        STATE.store(1, Ordering::Release);
        std::thread::spawn(move || {
            let saved = state_dir.join("squeezelite-enabled");
            let mut enabled =
                std::fs::read_to_string(&saved).map_or(cfg.enabled, |s| s.trim() == "true");
            let mut process: Option<Process> = None;
            let mut retry = Instant::now();
            loop {
                while let Ok(command) = rx.try_recv() {
                    match command {
                        Control::Quit => {
                            drop(process.take());
                            return;
                        }
                        Control::Toggle => {
                            enabled = !enabled;
                            let _ =
                                std::fs::write(&saved, if enabled { "true\n" } else { "false\n" });
                            let _ = std::fs::set_permissions(
                                &saved,
                                std::fs::Permissions::from_mode(0o600),
                            );
                            retry = Instant::now();
                            if !enabled {
                                drop(process.take());
                            }
                            log::info!(event = "squeezelite_switch", on = enabled; "Squeezelite switch changed");
                        }
                    }
                }
                if let Some(p) = process.as_mut() {
                    if !matches!(p.child.try_wait(), Ok(None)) {
                        log::warn!(event = "squeezelite_exit"; "Squeezelite exited; retry in 5 s");
                        drop(process.take());
                        retry = Instant::now() + Duration::from_secs(5);
                    }
                }
                if enabled && process.is_none() && Instant::now() >= retry {
                    match Process::start(&cfg, &name) {
                        Ok(p) => process = Some(p),
                        Err(error) => {
                            log::warn!(event = "squeezelite_error"; "Squeezelite: {error}");
                            retry = Instant::now() + Duration::from_secs(5);
                        }
                    }
                }
                if let Some(p) = process.as_mut() {
                    p.audio(&player);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Some(Self { tx })
    }
}
impl Drop for Receiver {
    fn drop(&mut self) {
        let _ = self.tx.send(Control::Quit);
        *COMMANDS.lock().unwrap() = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receiver_connection_status_uses_real_protocol_events() {
        assert_eq!(
            connection_event("[12:00] slimproto:951 connected"),
            Some(true)
        );
        assert_eq!(
            connection_event("[12:00] slimproto:578 error reading from socket: closed"),
            Some(false)
        );
        assert_eq!(
            connection_event("[12:00] slimproto:937 unable to connect to server 1"),
            Some(false)
        );
        assert_eq!(connection_event("a track called connected"), None);
    }
    #[test]
    fn volume_events_are_distinct_from_receiver_logs() {
        assert!(master_volume_event("@hc master-volume"));
        assert!(!master_volume_event("arbitrary volume log"));
    }
    #[test]
    fn output_never_opens_alsa_and_has_one_fixed_pcm_format() {
        let cfg = SqueezeliteCfg::default();
        let args = arguments(&cfg, "Companion");
        assert!(args.windows(2).any(|a| a == ["-o", "-"]));
        assert!(args.windows(2).any(|a| a == ["-r", "48000-48000"]));
        assert!(args.windows(2).any(|a| a == ["-a", "16"]));
        assert!(!args.iter().any(|a| a == "default" || a.starts_with("hw:")));
    }
    #[test]
    fn server_and_name_are_separate_arguments() {
        let cfg = SqueezeliteCfg {
            server: "music.example:3483".into(),
            name: "Desk speaker".into(),
            ..Default::default()
        };
        let args = arguments(&cfg, "Companion");
        assert!(args.windows(2).any(|a| a == ["-n", "Desk speaker"]));
        assert!(args.windows(2).any(|a| a == ["-s", "music.example:3483"]));
    }
}
