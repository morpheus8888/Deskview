// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Receive per-turn recognition metadata from HA; original microphone audio stays on Wyoming.
use super::{
    auth::Auth,
    endpoint,
    ws::{Message, WebSocket},
};
use crate::core::CoreEvent;
use serde_json::{Value, json};
use std::{
    io,
    sync::{Arc, mpsc::Sender},
    thread::JoinHandle,
    time::{Duration, Instant},
};

fn parse(value: &Value) -> Option<(String, String)> {
    if value["type"] != "event" || value["event"]["event_type"] != "alfred_audio_transcript" {
        return None;
    }
    let data = &value["event"]["data"];
    let handoff = data["handoff"].as_str()?;
    let text = data["text"].as_str()?.trim();
    if handoff.len() > 80 || text.is_empty() || text.chars().count() > 2000 {
        return None;
    }
    Some((handoff.to_string(), text.to_string()))
}

pub fn spawn(
    url: String,
    auth: Arc<Auth>,
    tx: Sender<CoreEvent>,
    stop: fn() -> bool,
) -> io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("ha-audio-text".into()).spawn(move || {
        while !stop() {
            let result = (|| -> io::Result<()> {
                let ep = endpoint(&url).map_err(|_| io::Error::other("Invalid HA endpoint"))?;
                let token = auth.access_token().map_err(|_| io::Error::other("HA login unavailable"))?;
                let mut ws = WebSocket::connect(&ep.host, ep.port, &ep.path, Duration::from_secs(5))?;
                let deadline = Instant::now() + Duration::from_secs(10);
                let mut authenticated = false;
                while !stop() {
                    let value = match ws.read()? {
                        Some(Message::Text(text)) if text.len() <= 16384 => serde_json::from_str::<Value>(&text).unwrap_or(Value::Null),
                        Some(Message::Close) => return Err(io::Error::other("HA closed connection")),
                        _ => {
                            if !authenticated && Instant::now() >= deadline { return Err(io::Error::other("HA login timed out")); }
                            continue;
                        }
                    };
                    match value["type"].as_str() {
                        Some("auth_required") => ws.send_text(&json!({"type":"auth","access_token":token}).to_string())?,
                        Some("auth_ok") => {
                            authenticated = true;
                            ws.send_text(&json!({"id":1,"type":"subscribe_events","event_type":"alfred_audio_transcript"}).to_string())?;
                        }
                        Some("auth_invalid") => return Err(io::Error::other("HA login refused")),
                        Some("result") if value["id"] == 1 => {
                            if value["success"] != true { return Err(io::Error::other("HA audio subscription refused")); }
                            log::info!(event="audio_transcript_ready"; "HA audio recognition metadata connected");
                        }
                        _ => if let Some((handoff, text)) = parse(&value) {
                            if tx.send(CoreEvent::AudioTranscript { handoff, text }).is_err() { return Ok(()); }
                        }
                    }
                }
                Ok(())
            })();
            if result.is_err() { log::debug!("HA audio metadata connection lost; retrying"); }
            for _ in 0..50 {
                if stop() { return; }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::parse;
    use serde_json::json;
    #[test]
    fn only_bounded_recognition_events_are_forwarded() {
        let packet = json!({"type":"event","event":{"event_type":"alfred_audio_transcript","data":{"handoff":"one","text":" ciao "}}});
        assert_eq!(parse(&packet), Some(("one".into(), "ciao".into())));
        let mut other = packet.clone();
        other["event"]["event_type"] = json!("state_changed");
        assert!(parse(&other).is_none());
        let mut empty = packet.clone();
        empty["event"]["data"]["text"] = json!("");
        assert!(parse(&empty).is_none());
        let mut large = packet;
        large["event"]["data"]["text"] = json!("x".repeat(2001));
        assert!(parse(&large).is_none());
    }
}
