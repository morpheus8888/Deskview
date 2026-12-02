// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Onboard-camera movement and the display inactivity deadline. No image enters the body.
use serde::Deserialize;
use std::time::{Duration, Instant};

pub const STATE_FILE: &str = "/run/thinksmart-motion/state.json";
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Sample {
    pub updated: f64,
    pub available: bool,
    pub covered: bool,
    pub motion: bool,
    pub last_motion: f64,
    pub last_raw_motion: f64,
    pub last_person_motion: f64,
    pub last_cat_motion: f64,
    pub raw_available: bool,
    pub raw_motion: bool,
    pub human_motion: bool,
    pub cat_motion: bool,
    pub object: String,
    pub confidence: f64,
    pub sensitivity: u32,
    pub changed_cells: u32,
    pub cluster: u32,
    pub score: f64,
    pub threshold: f64,
}
impl Sample {
    pub fn event_time(&self, mode: u32) -> f64 {
        if mode == 0 {
            if self.last_raw_motion > 0.0 {
                self.last_raw_motion
            } else {
                self.last_motion
            }
        } else if self.last_person_motion > 0.0 {
            self.last_person_motion
        } else if self.object == "P" {
            self.last_motion
        } else {
            0.0
        }
    }

    pub fn fresh(&self, now: f64) -> bool {
        self.updated.is_finite() && now >= self.updated && now - self.updated < 5.0
    }
}
pub fn monotonic() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe {
        libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts);
    }
    ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
}
pub fn read() -> Option<Sample> {
    let data = std::fs::read(STATE_FILE).ok()?;
    if data.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&data).ok()
}
/// Read the camera privacy switch directly when a user attempts to enable automation.
pub fn cover_closed() -> Option<bool> {
    use std::os::fd::AsRawFd;
    for entry in std::fs::read_dir("/dev/input").ok()?.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("event") {
            continue;
        }
        let Ok(file) = std::fs::File::open(entry.path()) else {
            continue;
        };
        let mut capabilities = [0u8; 8];
        let mut switches = [0u8; 8];
        let request = |nr: u64| (2u64 << 30) | (8 << 16) | ((b'E' as u64) << 8) | nr;
        // EVIOCGBIT(EV_SW, 8) and EVIOCGSW(8): SW_CAMERA_LENS_COVER is bit 9.
        let supports = unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                request(0x25) as _,
                capabilities.as_mut_ptr(),
            )
        };
        if supports < 0 || capabilities[1] & 2 == 0 {
            continue;
        }
        let result =
            unsafe { libc::ioctl(file.as_raw_fd(), request(0x1b) as _, switches.as_mut_ptr()) };
        if result >= 0 {
            return Some(switches[1] & 2 != 0);
        }
    }
    None
}

pub struct Presence {
    pub enabled: bool,
    pub mode: u32,
    pub latest: Option<Sample>,
    pub timeout_minutes: u32,
    pub dimming: bool,
    pub available: bool,
    pub covered: bool,
    pub moving: bool,
    last_camera_motion: f64,
    last_activity: Instant,
    pub sleeping: bool,
}
impl Presence {
    pub fn new(enabled: bool, minutes: u32, dimming: bool, now: Instant) -> Self {
        Self {
            enabled,
            mode: 0,
            latest: None,
            timeout_minutes: minutes.clamp(1, 60),
            dimming,
            available: false,
            covered: false,
            moving: false,
            last_camera_motion: 0.0,
            last_activity: now,
            sleeping: false,
        }
    }
    pub fn activity(&mut self, now: Instant) {
        self.last_activity = now;
        self.sleeping = false;
    }
    pub fn feed(&mut self, sample: Option<Sample>, mono: f64, now: Instant) -> bool {
        let was_available = self.available;
        self.latest = sample.clone();
        self.available = sample
            .as_ref()
            .is_some_and(|s| s.fresh(mono) && (s.available || (self.mode == 0 && s.raw_available)));
        self.covered = sample.as_ref().is_some_and(|s| s.fresh(mono) && s.covered);
        self.moving = self.available
            && sample.as_ref().is_some_and(|s| {
                if self.mode == 0 {
                    s.raw_motion || s.motion
                } else {
                    s.human_motion || (s.object == "P" && s.motion)
                }
            });
        if self.available && !was_available {
            self.activity(now);
        }
        let event = sample.filter(|s| {
            self.available
                && s.event_time(self.mode).is_finite()
                && s.event_time(self.mode) > self.last_camera_motion
                && s.event_time(self.mode) <= mono
                && mono - s.event_time(self.mode) < 5.0
        });
        if let Some(s) = event {
            self.last_camera_motion = s.event_time(self.mode);
            if self.enabled {
                self.activity(now);
                return true;
            }
        }
        false
    }
    pub fn expired(&self, now: Instant) -> bool {
        self.enabled
            && self.available
            && !self.covered
            && now.saturating_duration_since(self.last_activity)
                >= Duration::from_secs(self.timeout_minutes as u64 * 60)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn five_minutes_without_activity_and_motion_wakes_again() {
        let t = Instant::now();
        let mut p = Presence::new(true, 5, true, t);
        p.available = true;
        assert!(!p.expired(t + Duration::from_secs(299)));
        assert!(p.expired(t + Duration::from_secs(300)));
        let s = Sample {
            updated: 301.,
            last_motion: 301.,
            available: true,
            motion: true,
            ..Default::default()
        };
        assert!(p.feed(Some(s.clone()), 302., t + Duration::from_secs(302)));
        assert!(!p.expired(t + Duration::from_secs(601)));
        assert!(
            !p.feed(Some(s), 303., t + Duration::from_secs(303)),
            "same event must not extend deadline"
        );
        assert!(p.expired(t + Duration::from_secs(602)));
    }
    #[test]
    fn stale_covered_disabled_and_touch() {
        let t = Instant::now();
        let mut p = Presence::new(false, 1, false, t);
        assert!(!p.expired(t + Duration::from_secs(600)));
        assert!(!p.feed(
            Some(Sample {
                updated: 1.,
                last_motion: 1.,
                available: true,
                ..Default::default()
            }),
            20.,
            t
        ));
        assert!(!p.available);
        p.enabled = true;
        p.activity(t + Duration::from_secs(600));
        assert!(!p.expired(t + Duration::from_secs(659)));
        assert!(!p.feed(
            Some(Sample {
                updated: 20.,
                covered: true,
                ..Default::default()
            }),
            21.,
            t
        ));
        assert!(p.covered);
        assert!(!p.available);
        assert!(
            !p.expired(t + Duration::from_secs(660)),
            "closed camera suspends automatic power-off"
        );
    }
}

#[cfg(test)]
mod mode_tests {
    use super::*;
    #[test]
    fn human_mode_ignores_cat_and_generic_but_wakes_for_person() {
        let now = Instant::now();
        let mut p = Presence::new(true, 5, false, now);
        p.mode = 1;
        let mut s = Sample {
            updated: 10.,
            available: true,
            raw_available: true,
            last_motion: 10.,
            last_raw_motion: 10.,
            last_cat_motion: 10.,
            object: "C".into(),
            ..Default::default()
        };
        assert!(!p.feed(Some(s.clone()), 10., now));
        s.last_person_motion = 11.;
        s.updated = 11.;
        s.object = "P".into();
        assert!(p.feed(Some(s.clone()), 11., now));
        assert!(!p.feed(Some(s), 12., now));
    }
    #[test]
    fn generic_mode_uses_raw_motion_even_when_vision_is_unavailable() {
        let now = Instant::now();
        let mut p = Presence::new(true, 5, false, now);
        let s = Sample {
            updated: 10.,
            raw_available: true,
            last_raw_motion: 10.,
            object: "E".into(),
            ..Default::default()
        };
        assert!(p.feed(Some(s.clone()), 10., now));
        assert!(p.available);
        p.mode = 1;
        assert!(!p.feed(Some(s), 11., now));
        assert!(!p.available);
    }
}
