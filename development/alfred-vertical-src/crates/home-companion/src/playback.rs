// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Common source arbitration and master-volume synchronization for all music receivers.
use crate::airplay::NowPlaying;
use std::time::{Duration, Instant};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    AirPlay,
    MusicAssistant,
    PodcastVideo,
}
#[derive(Default)]
pub struct Sessions {
    airplay: Option<NowPlaying>,
    assistant: Option<NowPlaying>,
    video:Option<NowPlaying>,
    active: Option<Source>,
}
impl Sessions {
    pub fn active(&self) -> Option<Source> {
        self.active
    }
    pub fn now(&self) -> Option<&NowPlaying> {
        self.active.and_then(|source| self.source_now(source))
    }
    pub fn source_now(&self, source: Source) -> Option<&NowPlaying> {
        match source {
            Source::AirPlay => self.airplay.as_ref(),
            Source::MusicAssistant => self.assistant.as_ref(),
            Source::PodcastVideo => self.video.as_ref(),
        }
    }
    /// A newly playing source takes focus; the caller pauses the previous receiver.
    pub fn update(&mut self, source: Source, now: Option<NowPlaying>) -> Option<Source> {
        let old = match source {
            Source::AirPlay => &self.airplay,
            Source::MusicAssistant => &self.assistant,
            Source::PodcastVideo => &self.video,
        };
        let starts =
            now.as_ref().is_some_and(|n| n.playing) && old.as_ref().is_none_or(|n| !n.playing);
        let present = now.is_some();
        let previous = self.active;
        match source {
            Source::AirPlay => self.airplay = now,
            Source::MusicAssistant => self.assistant = now,
            Source::PodcastVideo=>self.video=now,
        }
        if starts || (self.active.is_none() && present) {
            self.active = Some(source);
        }
        if self.active == Some(source) && !present {
            self.active = match source {
                Source::AirPlay => self.video.as_ref().map(|_|Source::PodcastVideo).or_else(||self.assistant.as_ref().map(|_| Source::MusicAssistant)),
                Source::MusicAssistant => self.video.as_ref().map(|_|Source::PodcastVideo).or_else(||self.airplay.as_ref().map(|_| Source::AirPlay)),
                Source::PodcastVideo=>self.airplay.as_ref().map(|_|Source::AirPlay).or_else(||self.assistant.as_ref().map(|_|Source::MusicAssistant)),
            };
        }
        previous.filter(|old| *old != source && starts && self.active == Some(source))
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumeStatus {
    #[default]
    Waiting,
    Syncing,
    Synced(u8),
    Failed(VolumeFailure),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VolumeFailure {
    Write,
    Confirmation,
}
/// Worker-owned reconciliation. Missing observations never become volume commands.
#[derive(Default)]
pub struct VolumeSync {
    local: Option<u8>,
    ready: bool,
    confirmed: bool,
    observed: Option<u8>,
    candidate: Option<(u8, Instant)>,
    attempts: u8,
    awaiting: bool,
    due: Option<Instant>,
    failure: Option<VolumeFailure>,
}
impl VolumeSync {
    pub fn local(&mut self, p: u8) {
        let p = p.min(100);
        if self.local != Some(p) {
            self.local = Some(p);
            self.retry();
        }
    }
    pub fn retry(&mut self) {
        self.confirmed = false;
        self.awaiting = false;
        self.attempts = 0;
        self.due = None;
        self.failure = None;
        self.candidate = None;
    }
    pub fn status(&self) -> VolumeStatus {
        if !self.ready || self.local.is_none() {
            VolumeStatus::Waiting
        } else if self.confirmed {
            VolumeStatus::Synced(self.local.unwrap())
        } else if self.attempts >= 3 && self.failure.is_some() {
            VolumeStatus::Failed(self.failure.unwrap())
        } else {
            VolumeStatus::Syncing
        }
    }
    /// Only a read after an accepted write confirms alignment. Once aligned, require
    /// two consistent remote observations, at least a second apart, before adoption.
    pub fn observe(&mut self, ready: bool, p: Option<u8>, now: Instant) -> Option<u8> {
        let ready = ready && p.is_some();
        if !ready {
            if self.ready {
                self.retry();
            }
            self.ready = false;
            self.observed = None;
            return None;
        }
        self.ready = true;
        let p = p.unwrap().min(100);
        if self.local.is_none() {
            return None;
        }
        if !self.confirmed {
            if self.awaiting
                && self.failure != Some(VolumeFailure::Write)
                && self.local.unwrap().abs_diff(p) <= 1
            {
                self.confirmed = true;
                self.awaiting = false;
                self.observed = Some(p);
                self.failure = None;
            } else if self.awaiting && self.due.is_some_and(|at| now >= at) {
                self.awaiting = false;
                self.failure = Some(VolumeFailure::Confirmation);
                self.schedule(now);
            }
            return None;
        }
        if self.observed == Some(p) || self.local == Some(p) {
            self.candidate = None;
            return None;
        }
        match self.candidate {
            Some((candidate, at))
                if candidate == p && now.duration_since(at) >= Duration::from_secs(1) =>
            {
                self.local = Some(p);
                self.observed = Some(p);
                self.candidate = None;
                Some(p)
            }
            Some((candidate, _)) if candidate == p => None,
            _ => {
                self.candidate = Some((p, now));
                None
            }
        }
    }
    fn schedule(&mut self, now: Instant) {
        let seconds = match self.attempts {
            0 => 0,
            1 => 1,
            2 => 3,
            _ => 30,
        };
        self.due = Some(now + Duration::from_secs(seconds));
    }
    pub fn write_due(&mut self, now: Instant) -> Option<u8> {
        if !self.ready || self.confirmed || self.awaiting || self.due.is_some_and(|at| now < at) {
            return None;
        }
        let p = self.local?;
        self.attempts = self.attempts.saturating_add(1).min(3);
        self.awaiting = true;
        Some(p)
    }
    pub fn written(&mut self, ok: bool, now: Instant) {
        if ok {
            self.failure = None;
            self.due = Some(now + Duration::from_secs(8));
        } else {
            self.awaiting = false;
            self.failure = Some(VolumeFailure::Write);
            self.schedule(now);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn playing(t: &str) -> Option<NowPlaying> {
        Some(NowPlaying {
            title: t.into(),
            playing: true,
            ..Default::default()
        })
    }
    #[test]
    fn sources_share_state_without_stale_focus_or_wrong_transport() {
        let mut s = Sessions::default();
        assert_eq!(s.update(Source::MusicAssistant, playing("Radio")), None);
        assert_eq!(
            s.update(Source::AirPlay, playing("Phone")),
            Some(Source::MusicAssistant)
        );
        assert_eq!(s.active(), Some(Source::AirPlay));
        assert_eq!(s.update(Source::MusicAssistant, playing("Radio")), None);
        assert_eq!(s.active(), Some(Source::AirPlay));
        s.update(Source::AirPlay, None);
        assert_eq!(s.now().unwrap().title, "Radio");
        s.update(Source::MusicAssistant, None);
        assert!(s.now().is_none());
    }
    #[test]
    fn native_video_arbitrates_receivers_and_releases_focus() {
        let mut sessions=Sessions::default();
        sessions.update(Source::MusicAssistant, playing("Unrelated audio show"));
        assert_eq!(sessions.update(Source::PodcastVideo, playing("Video episode")),Some(Source::MusicAssistant));
        assert_eq!(sessions.active(),Some(Source::PodcastVideo));
        // An unchanged observation cannot steal focus back from the new source.
        assert_eq!(sessions.update(Source::MusicAssistant, playing("Unrelated audio show")),None);
        assert_eq!(sessions.active(),Some(Source::PodcastVideo));
        assert_eq!(sessions.update(Source::AirPlay, playing("Another device")),Some(Source::PodcastVideo));
        sessions.update(Source::PodcastVideo,None);
        assert_eq!(sessions.active(),Some(Source::AirPlay));
        sessions.update(Source::AirPlay,None);
        assert_eq!(sessions.active(),Some(Source::MusicAssistant));
    }
    #[test]
    fn paused_video_state_survives_another_receivers_focus() {
        let mut sessions=Sessions::default();
        sessions.update(Source::PodcastVideo,playing("Video episode"));
        sessions.update(Source::AirPlay,playing("Unrelated receiver"));
        let mut paused=sessions.source_now(Source::PodcastVideo).unwrap().clone();
        paused.playing=false;
        sessions.update(Source::PodcastVideo,Some(paused));
        assert_eq!(sessions.active(),Some(Source::AirPlay));
        sessions.update(Source::AirPlay,None);
        assert_eq!(sessions.active(),Some(Source::PodcastVideo));
        assert!(!sessions.now().unwrap().playing);
    }
    #[test]
    fn volume_waits_for_reader_and_reconnect_preserves_local() {
        let mut s = VolumeSync::default();
        let n = Instant::now();
        s.local(40);
        assert_eq!(s.status(), VolumeStatus::Waiting);
        assert_eq!(s.write_due(n), None);
        s.observe(false, Some(80), n);
        assert_eq!(s.write_due(n), None);
        s.observe(true, Some(80), n);
        assert_eq!(s.status(), VolumeStatus::Syncing);
        assert_eq!(s.write_due(n), Some(40));
        s.written(true, n);
        assert_eq!(s.observe(true, Some(40), n), None);
        assert_eq!(s.status(), VolumeStatus::Synced(40));
        s.observe(false, None, n);
        s.local(35);
        assert_eq!(s.status(), VolumeStatus::Waiting);
        assert_eq!(s.observe(true, Some(80), n), None);
        assert_eq!(s.write_due(n), Some(35));
    }
    #[test]
    fn stale_volume_never_wins_after_confirmation_timeout() {
        let mut s = VolumeSync::default();
        let n = Instant::now();
        s.local(50);
        s.observe(true, Some(10), n);
        for (send, timeout) in [(0, 8), (9, 17), (20, 28)] {
            let at = n + Duration::from_secs(send);
            assert_eq!(s.write_due(at), Some(50));
            s.written(true, at);
            assert_eq!(
                s.observe(true, Some(10), n + Duration::from_secs(timeout)),
                None
            );
        }
        assert_eq!(
            s.status(),
            VolumeStatus::Failed(VolumeFailure::Confirmation)
        );
        assert_eq!(s.write_due(n + Duration::from_secs(57)), None);
        assert_eq!(s.write_due(n + Duration::from_secs(58)), Some(50));
        s.written(true, n + Duration::from_secs(58));
        s.observe(true, Some(50), n + Duration::from_secs(59));
        assert_eq!(s.status(), VolumeStatus::Synced(50));
    }
    #[test]
    fn write_failures_back_off_retry_and_do_not_fake_confirmation() {
        let mut s = VolumeSync::default();
        let n = Instant::now();
        s.local(0);
        s.observe(true, Some(0), n);
        for at in [0, 1, 4] {
            let at = n + Duration::from_secs(at);
            assert_eq!(s.write_due(at), Some(0));
            s.written(false, at);
            s.observe(true, Some(0), at);
            assert!(!matches!(s.status(), VolumeStatus::Synced(_)));
            assert_eq!(s.write_due(at), None);
        }
        assert_eq!(s.status(), VolumeStatus::Failed(VolumeFailure::Write));
        s.retry();
        assert_eq!(s.write_due(n + Duration::from_secs(5)), Some(0));
    }
    #[test]
    fn remote_changes_need_stability_and_new_local_changes_cancel_them() {
        let mut s = VolumeSync::default();
        let n = Instant::now();
        s.local(35);
        s.observe(true, Some(80), n);
        s.write_due(n);
        s.written(true, n);
        s.observe(true, Some(35), n);
        assert_eq!(s.observe(true, Some(60), n), None);
        assert_eq!(s.observe(true, Some(35), n + Duration::from_secs(2)), None);
        assert_eq!(s.observe(true, Some(60), n + Duration::from_secs(3)), None);
        assert_eq!(
            s.observe(true, Some(60), n + Duration::from_secs(5)),
            Some(60)
        );
        assert_eq!(s.status(), VolumeStatus::Synced(60));
        s.local(70);
        assert_eq!(s.observe(true, Some(60), n + Duration::from_secs(20)), None);
        assert_eq!(s.write_due(n + Duration::from_secs(20)), Some(70));
    }
}
