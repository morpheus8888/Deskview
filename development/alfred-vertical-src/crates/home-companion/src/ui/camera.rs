// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The default camera panel. Reuses the existing dma-buf/GPU consumer; no browser,
//! CPU colour conversion or additional Rust dependencies. Hidden panels own no decoder.
use super::{Screen, mirror_video::Mirror};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CameraCfg {
    pub enabled: bool,
    pub url: String,
    pub url_file: String,
    pub helper: String,
    pub latency_ms: u32,
    pub max_fps: u32,
}
impl Default for CameraCfg {
    fn default() -> Self {
        Self {
            enabled: true,
            url: String::new(),
            url_file: String::new(),
            helper: String::new(),
            latency_ms: 120,
            max_fps: 15,
        }
    }
}
impl CameraCfg {
    pub fn validate(&self) -> Result<(), String> {
        if !self.url.is_empty() && !valid_url(&self.url) {
            return Err("camera.url: an RTSP or RTSPS URL is required".into());
        }
        if !(50..=2000).contains(&self.latency_ms) || !(1..=30).contains(&self.max_fps) {
            return Err("camera: latency_ms must be 50..2000 and max_fps 1..30".into());
        }
        Ok(())
    }
    pub(super) fn stream_url(&self) -> Result<String, String> {
        let url = if self.url_file.is_empty() {
            self.url.clone()
        } else {
            std::fs::read_to_string(&self.url_file).map_err(|_| "camera URL file is unavailable")?
        };
        let url = url.trim().to_owned();
        if !valid_url(&url) {
            return Err("camera stream is not configured".into());
        }
        Ok(url)
    }
}
fn valid_url(url: &str) -> bool {
    (url.starts_with("rtsp://") || url.starts_with("rtsps://"))
        && !url.contains(['\r', '\n', '\0'])
        && url.len() < 8190
        && url
            .split_once("://")
            .is_some_and(|(_, host)| !host.is_empty())
}
fn retry_delay(failures: u32) -> Duration {
    Duration::from_secs(1u64 << failures.saturating_sub(1).min(5))
}

/// A joining client may need the next random-access picture from an existing encoder.
/// Once video is established, retain the short stall/reconnect deadline.
fn frame_stalled(received: bool, elapsed: Duration) -> bool {
    elapsed > Duration::from_secs(if received { 15 } else { 75 })
}

pub struct Camera {
    cfg: CameraCfg,
    socket: PathBuf,
    child: Option<Child>,
    video: Option<Mirror>,
    next_try: Instant,
    next_poll: Instant,
    last_frame: Instant,
    received_frame: bool,
    failures: u32,
    italian: bool,
    draining: Arc<AtomicBool>,
}
impl Camera {
    pub fn new(cfg: CameraCfg, state_dir: &Path, language: &str) -> Self {
        let now = Instant::now();
        Self {
            cfg,
            socket: state_dir.join("camera/video.sock"),
            child: None,
            video: None,
            next_try: now,
            next_poll: now,
            last_frame: now,
            received_frame: false,
            failures: 0,
            italian: language == "it",
            draining: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn decoder_busy(&self)->bool {self.child.is_some()||self.draining.load(Ordering::Acquire)}
    pub fn reconfigure<S: Screen>(&mut self, cfg: CameraCfg, screen: &S) {
        screen.set_camera_frame(slint::Image::default());
        self.stop();
        self.cfg = cfg;
        self.failures = 0;
        self.next_try = Instant::now();
        screen.set_camera_enabled(self.cfg.enabled);
        screen.set_camera_health(-1);
    }
    fn text(&self, key: &str) -> &'static str {
        match (self.italian, key) {
            (true, "connecting") => "Collegamento alle telecamere…",
            (true, "unavailable") => "Flusso non disponibile · nuovo tentativo automatico",
            (true, _) => "Il video richiede il renderer GPU",
            (false, "connecting") => "Connecting to cameras…",
            (false, "unavailable") => "Camera stream unavailable · retrying",
            (false, _) => "Camera video requires the GPU renderer",
        }
    }
    fn start(&mut self) -> Result<(), String> {
        let url = self.cfg.stream_url()?;
        let dir = self.socket.parent().ok_or("camera socket directory")?;
        std::fs::create_dir_all(dir).map_err(|_| "cannot create camera directory")?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "camera directory permissions")?;
        let _ = std::fs::remove_file(&self.socket);
        let helper = if self.cfg.helper.is_empty() {
            std::env::current_exe()
                .map_err(|_| "camera helper path")?
                .with_file_name("home-companion-camera")
        } else {
            PathBuf::from(&self.cfg.helper)
        };
        let mut child = Command::new(helper)
            .arg(&self.socket)
            .arg(self.cfg.latency_ms.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .env("GST_DEBUG", "0")
            .spawn()
            .map_err(|_| "camera helper is unavailable")?;
        let write = child
            .stdin
            .take()
            .ok_or("camera helper stdin")?
            .write_all(format!("{url}\n").as_bytes());
        if write.is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("camera helper input failed".into());
        }
        log::info!(event = "camera_start", pid = child.id() as u64; "camera decoder started");
        self.child = Some(child);
        let mut video = Mirror::new(self.socket.clone());
        // Venus pads 600 visible rows to 608; crop only the small decoder padding.
        video.set_aspect(super::webview::controls::VIEW_W / super::webview::controls::VIEW_H);
        self.video = Some(video);
        self.last_frame = Instant::now();
        self.received_frame = false;
        Ok(())
    }
    fn stop(&mut self) {
        if let Some(mut video) = self.video.take() {
            video.disconnect("camera hidden or reconnecting");
        }
        if let Some(mut child) = self.child.take() {
            let pid = child.id();
            let draining = self.draining.clone();
            draining.store(true, Ordering::Release);
            // Driver teardown can sleep in the kernel. Never wait for it on the UI thread.
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
            std::thread::spawn(move || {
                let since = Instant::now();
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            log::info!(event = "camera_stop", pid = pid as u64, status = status.to_string().as_str(), ms = since.elapsed().as_millis() as u64; "camera decoder stopped");
                            break;
                        }
                        Err(_) => break,
                        Ok(None) if since.elapsed() >= Duration::from_secs(2) => {
                            log::warn!(event = "camera_stop_timeout", pid = pid as u64; "camera decoder did not stop in 2 s; terminating in background");
                            let _ = child.kill();
                            let _ = child.wait();
                            break;
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                    }
                }
                draining.store(false, Ordering::Release);
            });
        }
        let _ = std::fs::remove_file(&self.socket);
    }
    fn failed(&mut self, now: Instant) {
        self.stop();
        self.failures = self.failures.saturating_add(1);
        self.next_try = now + retry_delay(self.failures);
    }
    pub fn tick<S: Screen>(&mut self, screen: &S, gpu: bool, decoder_reserved: bool) {
        if !self.cfg.enabled { screen.set_camera_health(0); }
        if decoder_reserved || !self.cfg.enabled || !screen.get_camera_wanted() {
            if self.child.is_some() {
                screen.set_camera_frame(slint::Image::default());
                self.stop();
            }
            self.failures = 0;
            self.next_try = Instant::now();
            return;
        }
        if !gpu {
            screen.set_camera_health(2);
            screen.set_camera_status(self.text("gpu"));
            return;
        }
        let now = Instant::now();
        // Do not overlap hardware decoder instances while the previous one releases buffers.
        if self.draining.load(Ordering::Acquire) {
            return;
        }
        if let Some(child) = &mut self.child {
            if !matches!(child.try_wait(), Ok(None)) {
                log::warn!(event = "camera_exit", pid = child.id() as u64; "camera decoder exited; reconnect scheduled");
                screen.set_camera_frame(slint::Image::default());
                self.failed(now);
                screen.set_camera_health(2);
            screen.set_camera_status(self.text("unavailable"));
            }
        }
        if self.child.is_none() && now >= self.next_try {
            screen.set_camera_health(1);
            screen.set_camera_status(self.text("connecting"));
            if let Err(reason) = self.start() {
                log::warn!(event = "camera", reason = reason.as_str(); "camera: retry scheduled");
                self.failed(now);
                screen.set_camera_health(2);
            screen.set_camera_status(self.text("unavailable"));
                return;
            }
        }
        if now < self.next_poll {
            return;
        }
        self.next_poll = now + Duration::from_secs_f64(1.0 / self.cfg.max_fps as f64);
        if let Some((image, _, _)) = self.video.as_mut().and_then(Mirror::poll) {
            screen.set_camera_frame(image);
            screen.set_camera_health(0);
            screen.set_camera_status("");
            self.last_frame = now;
            self.received_frame = true;
            self.failures = 0;
        } else if self.child.is_some()
            && frame_stalled(self.received_frame, now.duration_since(self.last_frame))
        {
            screen.set_camera_frame(slint::Image::default());
            self.failed(now);
            screen.set_camera_health(2);
            screen.set_camera_status(self.text("unavailable"));
        }
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_configuration_is_bounded_and_credentials_are_not_errors() {
        let mut cfg = CameraCfg::default();
        assert!(cfg.enabled);
        assert!(cfg.validate().is_ok());
        assert!(valid_url("rtsp://frigate.example:8554/birdseye"));
        assert!(!valid_url("rtsp://"));
        cfg.url = "http://user:secret@camera.example/".into();
        assert!(!cfg.validate().unwrap_err().contains("secret"));
        cfg.url.clear();
        cfg.max_fps = 0;
        assert!(cfg.validate().is_err());
        assert!(!valid_url("rtsp://camera.example/a\nmalformed"));
    }
    #[test]
    fn a_join_waits_for_a_clean_picture_without_extending_stream_stalls() {
        assert!(!frame_stalled(false, Duration::from_secs(60)));
        assert!(frame_stalled(false, Duration::from_secs(76)));
        assert!(!frame_stalled(true, Duration::from_secs(14)));
        assert!(frame_stalled(true, Duration::from_secs(16)));
    }

    #[test]
    fn reconnection_backs_off_and_stays_bounded() {
        assert_eq!(retry_delay(1), Duration::from_secs(1));
        assert_eq!(retry_delay(2), Duration::from_secs(2));
        assert_eq!(retry_delay(100), Duration::from_secs(32));
    }
}

// Called by the single existing headless UI test (Slint owns one UI thread per process).
#[cfg(test)]
pub(super) fn lifecycle_regression<S: Screen>(screen: &S, state_dir: &Path) {
    let helper = state_dir.join("camera-test-helper");
    std::fs::write(&helper, "#!/bin/sh\nread stream_url\nexec sleep 30\n").unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let cfg = CameraCfg {
        url: "rtsp://camera.example/birdseye".into(),
        helper: helper.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let mut camera = Camera::new(cfg, state_dir, "en");
    screen.set_camera_enabled(true);
    screen.set_camera_status("Collegamento alle telecamere…");
    camera.tick(screen, true, false);
    let first = camera.child.as_ref().unwrap().id();
    screen.set_control_open(true);
    assert!(screen.get_camera_wanted());
    camera.tick(screen, true, false);
    assert_eq!(
        camera.child.as_ref().unwrap().id(),
        first,
        "curtain must preserve the decoder process"
    );
    screen.set_control_open(false);
    screen.casa_set_visible(true);
    camera.tick(screen, true, false);
    assert!(camera.child.is_none(), "HA must release the hidden decoder");
    assert!(
        camera.video.is_none(),
        "hiding releases video GPU ownership after clearing the displayed image"
    );
    screen.casa_set_visible(false);
    let deadline = Instant::now() + Duration::from_secs(3);
    while camera.draining.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!camera.draining.load(Ordering::Acquire));
    camera.tick(screen, true, true);
    assert!(camera.child.is_none(), "the podcast reservation prevents a camera restart");
    camera.tick(screen, true, false);
    assert_ne!(
        camera.child.as_ref().unwrap().id(),
        first,
        "return from HA resumes the camera client"
    );
    screen.set_page("altro");
    camera.tick(screen, true, false);
    assert!(camera.child.is_none());
    screen.set_page("home");
}
