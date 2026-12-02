// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! The guide is generated from the same templates the local recognizer loads.
pub fn rows(text: &str, italian: bool) -> Result<Vec<(String, String)>, String> {
    let templates = reflex::grammar::templates(text)?;
    let order = [
        "open_music",
        "open_radio",
        "open_podcasts",
        "timer_start",
        "timer_cancel",
        "timer_left",
        "alarm_set",
        "alarm_cancel",
        "time",
        "volume_up",
        "volume_down",
        "volume_set",
        "volume_max",
        "volume_min",
        "music_pause",
        "music_play",
        "music_next",
        "music_previous",
        "silence",
    ];
    let mut templates: Vec<_> = templates.into_iter().collect();
    templates.sort_by_key(|(key, _)| order.iter().position(|k| *k == key).unwrap_or(order.len()));
    Ok(templates
        .into_iter()
        .map(|(key, phrases)| {
            let (it, en) = match key.as_str() {
                "open_music" => ("Apri Musica", "Open Music"),
                "open_radio" => ("Apri Radio", "Open Radio"),
                "open_podcasts" => ("Apri Podcast", "Open Podcasts"),
                "time" => ("Ora", "Time"),
                "timer_start" => ("Avvia un timer", "Start a timer"),
                "timer_cancel" => ("Annulla i timer", "Cancel timers"),
                "timer_left" => ("Tempo rimanente", "Time remaining"),
                "alarm_set" => ("Imposta una sveglia", "Set an alarm"),
                "alarm_cancel" => ("Annulla la prossima sveglia", "Cancel the next alarm"),
                "volume_up" => ("Alza il volume", "Volume up"),
                "volume_down" => ("Abbassa il volume", "Volume down"),
                "volume_set" => ("Imposta il volume", "Set volume"),
                "volume_max" => ("Volume massimo", "Maximum volume"),
                "volume_min" => ("Volume minimo", "Minimum volume"),
                "music_pause" => ("Metti in pausa", "Pause playback"),
                "music_play" => ("Riprendi la riproduzione", "Resume playback"),
                "music_next" => ("Brano successivo", "Next track"),
                "music_previous" => ("Brano precedente", "Previous track"),
                "silence" => ("Chiudi l’ascolto", "End listening"),
                _ => ("Altri comandi", "Other commands"),
            };
            let phrases = phrases
                .into_iter()
                .map(|p| {
                    let p = if italian {
                        p.replace("{duration}", "{durata}")
                            .replace("{time}", "{ora}")
                            .replace("{percent}", "{percentuale}")
                    } else {
                        p
                    };
                    format!("• {p}")
                })
                .collect::<Vec<_>>()
                .join("\n");
            ((if italian { it } else { en }).to_string(), phrases)
        })
        .collect())
}
#[cfg(test)]
mod tests {
    #[test]
    fn guide_contains_every_configured_alias_and_localized_slots() {
        let text = include_str!("../../../../characters/alfred/grammar/it.toml");
        let rows = super::rows(text, true).unwrap();
        let guide = rows
            .iter()
            .map(|(_, p)| p.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for phrases in reflex::grammar::templates(text).unwrap().values() {
            for p in phrases {
                assert!(
                    guide.contains(
                        &p.replace("{duration}", "{durata}")
                            .replace("{time}", "{ora}")
                            .replace("{percent}", "{percentuale}")
                    )
                );
            }
        }
        assert!(guide.contains("apri podcast"));
        assert!(guide.contains("{durata}"));
    }
}
