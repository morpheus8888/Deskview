// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! Skin selection and a real mixer-output meter for the reused RetroDeck faceplate.
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
static VISIBLE: AtomicBool = AtomicBool::new(false);
static LEVEL: AtomicU8 = AtomicU8::new(0);
pub const DEFAULT_SKIN: usize = 7;
pub const SKIN_IDS: [&str; 35] = [
    "chrome65",
    "chrome65m",
    "b110factory71",
    "b110factory71m",
    "amber21",
    "heritage23",
    "hifi84",
    "classic85",
    "dab22",
    "tape87",
    "cd20",
    "digital96",
    "detach98",
    "bt16",
    "red19",
    "eqstack89",
    "z32factory90",
    "level91",
    "trio93",
    "a80factory94",
    "spectrum97",
    "r34factory99",
    "multi2000",
    "twin01",
    "rainbow02",
    "matrix04",
    "n70factory05",
    "e150factory08",
    "s35factory08",
    "resfactory08",
    "xp90factory09",
    "n70factory11",
    "n70factory12",
    "cp13",
    "modern",
];
pub fn index(id: &str) -> usize {
    SKIN_IDS
        .iter()
        .position(|s| *s == id)
        .unwrap_or(DEFAULT_SKIN)
}
pub fn visible(on: bool) {
    VISIBLE.store(on, Ordering::Relaxed);
    if !on {
        LEVEL.store(0, Ordering::Relaxed);
    }
}
pub fn wants_meter() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}
pub fn publish(level: audio::Level) {
    LEVEL.store(
        ((level.rms_dbfs + 60.0) / 60.0 * 100.0)
            .round()
            .clamp(0.0, 100.0) as u8,
        Ordering::Relaxed,
    );
}
pub fn level() -> u8 {
    LEVEL.load(Ordering::Relaxed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_skin_selection_and_unknown_saved_value() {
        assert_eq!(index("classic85"), DEFAULT_SKIN);
        assert_eq!(index("missing"), DEFAULT_SKIN);
        for (n, id) in SKIN_IDS.iter().enumerate() {
            assert_eq!(index(id), n);
        }
    }
}
