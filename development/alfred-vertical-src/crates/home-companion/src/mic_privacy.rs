// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! ThinkSmart hardware microphone interlock. The GPIO switch uses
//! SW_MICROPHONE_INSERT: set means live, clear means physically muted.
use std::os::fd::AsRawFd;

fn blocked(capabilities: &[u8; 8], switches: &[u8; 8]) -> Option<bool> {
    // Require the camera switch too: headset-jack devices also advertise bit 4.
    (capabilities[0] & 0x10 != 0 && capabilities[1] & 0x02 != 0).then_some(switches[0] & 0x10 == 0)
}

/// None on unsupported devices or a failed read. Callers retain the last known state.
pub fn read() -> Option<bool> {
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
        // SAFETY: both ioctls write at most eight bytes into their respective arrays.
        if unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                request(0x25) as _,
                capabilities.as_mut_ptr(),
            )
        } < 0
            || blocked(&capabilities, &switches).is_none()
        {
            continue;
        }
        if unsafe { libc::ioctl(file.as_raw_fd(), request(0x1b) as _, switches.as_mut_ptr()) } >= 0
        {
            return blocked(&capabilities, &switches);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_mute_polarity_and_unrelated_switches() {
        let mut caps = [0u8; 8];
        let mut state = [0u8; 8];
        caps[0] = 0x10;
        assert_eq!(
            blocked(&caps, &state),
            None,
            "headset is not the privacy switch"
        );
        caps[1] = 0x02;
        assert_eq!(blocked(&caps, &state), Some(true));
        state[0] = 0x10;
        assert_eq!(blocked(&caps, &state), Some(false));
        state[1] = 0x02;
        assert_eq!(
            blocked(&caps, &state),
            Some(false),
            "camera does not mute the mic"
        );
        state[0] = 0;
        assert_eq!(blocked(&caps, &state), Some(true));
    }
}
