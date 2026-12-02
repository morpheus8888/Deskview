// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Overview badges use typed check levels, never translated status text.
/// 0: no attention, 1: configuration/warning/unchecked, 2: failure.
/// Explicitly skipped or disabled capabilities (3) remain neutral.
pub fn badge(levels: impl IntoIterator<Item = i32>) -> i32 {
    levels.into_iter().map(|level| match level { 2 => 2, 1 | 4 => 1, _ => 0 }).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failures_win_warnings_and_disabled_features_are_neutral() {
        assert_eq!(badge([0, 3]), 0);
        assert_eq!(badge([0, 4]), 1);
        assert_eq!(badge([1, 0, 2, 3]), 2);
        assert_eq!(badge([2, 0]), 2);
        assert_eq!(badge([0]), 0);
        assert_eq!(badge([]), 0);
    }
}

/// First connection only: pending checks are neutral; a real failure ends the pending phase.
#[derive(Debug)]
pub struct Startup {
    started: std::time::Instant,
    ha_done: bool,
    calendar_done: bool,
    core_done: bool,
    finished: bool,
    expired: bool,
}
impl Startup {
    pub fn new(now: std::time::Instant) -> Self {
        Self { started: now, ha_done: false, calendar_done: false, core_done: false, finished: false, expired: false }
    }
    pub fn ha_done(&mut self, failed: bool) { self.ha_done=true;self.finished |= failed; }
    pub fn awaiting_ha(&self) -> bool { !self.ha_done }
    pub fn calendar_done(&mut self, failed: bool) { self.calendar_done=true;self.finished |= failed; }
    pub fn connected(&mut self) { self.core_done=true; }
    fn incomplete(&self) -> bool {
        !self.finished && !(self.ha_done && self.calendar_done && self.core_done)
    }
    pub fn pending(&self) -> bool { !self.expired && self.incomplete() }
    pub fn timed_out(&self) -> bool { self.expired && self.incomplete() }
    pub fn expire(&mut self, now: std::time::Instant) -> bool {
        if self.pending() && now.saturating_duration_since(self.started) >= crate::ha::setup::STARTUP_WINDOW {
            self.expired = true;
            true
        } else { false }
    }
}
#[cfg(test)]
mod startup_tests {
    use super::*;
    #[test]
    fn startup_is_neutral_until_checks_finish_or_an_attempt_fails() {
        let now=std::time::Instant::now();let mut s=Startup::new(now);
        assert!(s.pending());s.calendar_done(false);assert!(s.pending());s.ha_done(false);assert!(s.pending());s.connected();assert!(!s.pending());
        let mut s=Startup::new(now);s.ha_done(true);assert!(!s.pending(),"A real failure is not hidden by a grace period");
        let mut s=Startup::new(now);assert!(!s.expire(now+std::time::Duration::from_secs(29)));assert!(s.pending());
        assert!(s.expire(now+std::time::Duration::from_secs(30)));assert!(!s.pending());assert!(!s.expire(now+std::time::Duration::from_secs(60)));
        assert!(s.timed_out());
        s.ha_done(false);
        s.calendar_done(false);
        s.connected();
        assert!(!s.timed_out());
        assert!(!s.pending());
    }
}
