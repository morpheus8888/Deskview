// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The control center (pulled down from the top of the desk): one tile per thing
//! that can be on or off, what it is doing in one short line. Pure: the screen asks for the tiles
//! with the current state and the words of the locale.

/// One tile as the screen draws it (`ControlRow` in companion.slint).
#[derive(Debug, Clone, PartialEq)]
pub struct ControlTileView {
    /// Picks the icon: "wifi", "squeezelite", "airplay", "mic", "night", "motion".
    pub key: &'static str,
    pub label: String,
    pub status: String,
    pub on: bool,
    /// False: shown greyed, not touchable (no Squeezelite adapter yet).
    pub enabled: bool,
    /// False: the tile only reports status. Wi-Fi opens network settings.
    pub tappable: bool,
}

/// What the tiles show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControlState {
    /// The Wi-Fi network joined (None: not connected).
    pub wifi: Option<String>,
    /// None: no Squeezelite on this device (yet); Some(on).
    pub squeezelite: Option<bool>,
    /// None: AirPlay off; Some(""): on and waiting; Some(sender): playing from it.
    pub airplay: Option<String>,
    pub mic_on: bool,
    pub mic_hardware_blocked: bool,
    pub dnd_active: bool,
    pub dnd_status: String,
    pub motion: bool,
    pub motion_status: String,
}

pub fn tiles(s: &ControlState, w: &dyn Fn(&str) -> String) -> Vec<ControlTileView> {
    let tile = |key, label: &str, status: String, on, enabled| ControlTileView {
        key,
        label: w(label),
        status,
        on,
        enabled,
        tappable: true,
    };
    vec![
        tile(
            "wifi",
            "cc_wifi",
            s.wifi.clone().unwrap_or_else(|| w("cc_not_connected")),
            s.wifi.is_some(),
            true,
        ),
        match s.squeezelite {
            None => tile(
                "squeezelite",
                "cc_squeezelite",
                w("cc_unavailable"),
                false,
                false,
            ),
            Some(on) => tile(
                "squeezelite",
                "cc_squeezelite",
                w(if on { "cc_ready" } else { "cc_off" }),
                on,
                true,
            ),
        },
        match &s.airplay {
            None => tile("airplay", "cc_airplay", w("cc_off"), false, true),
            Some(src) if src.is_empty() => tile("airplay", "cc_airplay", w("cc_ready"), true, true),
            Some(src) => tile("airplay", "cc_airplay", src.clone(), true, true),
        },
        tile(
            "mic",
            "cc_mic",
            w(if s.mic_hardware_blocked {
                "mic_hardware_blocked"
            } else if s.mic_on {
                "cc_listening"
            } else {
                "cc_off"
            }),
            s.mic_on && !s.mic_hardware_blocked,
            true,
        ),
        tile("night", "cc_night", s.dnd_status.clone(), s.dnd_active, true),
        tile(
            "motion",
            "auto_screen_tile",
            s.motion_status.clone(),
            s.motion,
            true,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(k: &str) -> String {
        match k {
            "cc_off" => "Spento",
            "cc_on" => "Acceso",
            "cc_ready" => "Pronto",
            "cc_unavailable" => "Non c'è ancora",
            "cc_listening" => "In ascolto",
            "cc_linked" => "Collegato",
            k => k,
        }
        .to_string()
    }

    #[test]
    fn six_tiles_in_order() {
        let s = ControlState {
            wifi: Some("Casa".into()),
            airplay: Some("iPhone".into()),
            mic_on: true,
            dnd_status: "Spento · HA".into(),
            motion: true,
            motion_status: "Pronto".into(),
            ..Default::default()
        };
        let t = tiles(&s, &w);
        let keys: Vec<&str> = t.iter().map(|t| t.key).collect();
        assert_eq!(
            keys,
            ["wifi", "squeezelite", "airplay", "mic", "night", "motion"]
        );
        assert_eq!((t[0].status.as_str(), t[0].on), ("Casa", true));
        assert!(t[0].tappable && t[2].tappable);
        assert!(!t[1].enabled, "no Squeezelite yet");
        assert_eq!((t[2].status.as_str(), t[2].on), ("iPhone", true));
        assert_eq!(t[4].status, "Spento · HA");
        assert_eq!(t[5].status, "Pronto");
    }

    #[test]
    fn physical_mute_overrides_listening_but_keeps_guidance_touchable() {
        let mut s = ControlState {
            mic_on: true,
            mic_hardware_blocked: true,
            ..Default::default()
        };
        let t = tiles(&s, &w);
        assert!(!t[3].on);
        assert_eq!(t[3].status, "mic_hardware_blocked");
        assert!(t[3].enabled && t[3].tappable);
        s.mic_hardware_blocked = false;
        assert_eq!(tiles(&s, &w)[3].status, "In ascolto");
        s.mic_on = false;
        assert_eq!(tiles(&s, &w)[3].status, "Spento");
    }

    #[test]
    fn airplay_ready_and_off() {
        let mut s = ControlState {
            airplay: Some(String::new()),
            ..Default::default()
        };
        assert_eq!(tiles(&s, &w)[2].status, "Pronto");
        s.airplay = None;
        assert!(!tiles(&s, &w)[2].on);
    }
}
