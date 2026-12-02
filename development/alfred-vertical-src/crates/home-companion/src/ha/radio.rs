// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Discovery for the radio faceplate. Playback still uses Music Assistant's configured player.
use super::music::{Item, PAGE_SIZE};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const GENRES: [&str; 6] = ["jazz", "rock", "pop", "classical", "chillout", "electronic"];
#[derive(Clone, Debug, Serialize)]
pub struct Query {
    pub generation: u64,
    pub mode: usize,
    pub offset: usize,
    pub tag: String,
}
#[derive(Deserialize)]
struct Row {
    uri: String,
    name: String,
    detail: String,
    kind: String,
}

pub fn browse(query: &Query) -> Result<(Vec<Item>, bool), &'static str> {
    if !(1..=6).contains(&query.mode)
        || query.offset > 1_000_000
        || (query.mode == 5 && !GENRES.contains(&query.tag.as_str()))
    {
        return Err("request");
    }
    let json = serde_json::to_string(query).map_err(|_| "request")?;
    // Python is already required by the installed Wi-Fi helper; no TLS dependency is added to the body.
    let mut child = Command::new("python3")
        .arg("-c")
        .arg(include_str!(
            "../../../../web/home-companion-radio/query.py"
        ))
        .arg(json)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "connection")?;
    let output = child.stdout.take().ok_or("response")?;
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        output
            .take(64 << 10)
            .read_to_string(&mut text)
            .map(|_| text)
    });
    let end = Instant::now() + Duration::from_secs(18);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("connection");
            }
        }
    };
    if !status.success() {
        return Err("connection");
    }
    let output = reader
        .join()
        .map_err(|_| "response")?
        .map_err(|_| "response")?;
    let rows: Vec<Row> = serde_json::from_str(&output).map_err(|_| "response")?;
    let more = rows.len() > PAGE_SIZE;
    let items = rows
        .into_iter()
        .take(PAGE_SIZE)
        .filter(|r| {
            r.uri.starts_with("radiobrowser://radio/")
                && r.uri.len() < 100
                && r.name.chars().count() <= 256
                && r.kind == "radio"
        })
        .map(|r| Item {
            uri: r.uri,
            name: r.name,
            detail: r.detail,
            kind: r.kind,
            ..Default::default()
        })
        .collect();
    Ok((items, more))
}
