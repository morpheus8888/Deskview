// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Italian podcast discovery and RSS episodes, isolated from playback and the UI.
use super::music::{Item, PAGE_SIZE};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::sync::{atomic::{AtomicU64, Ordering}, mpsc};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const CATEGORY: i32 = 1;
pub const RECENT_LIMIT: usize = 24;
pub const MAX_FAVORITES: usize = 1000;
pub const MAX_DIRECT_FEEDS: usize = 32;
pub const GENRES: [&str; 9] = [
    "Tutti",
    "Storia",
    "Attualità",
    "Scienza",
    "Cronaca",
    "Intrattenimento",
    "Società",
    "Tecnologia",
    "Economia",
];
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Metadata {
    pub publisher: String,
    pub description: String,
    pub published: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub released_at: i64,
    pub latest: String,
    pub duration: u32,
    pub duration_estimated:bool,
    pub duration_pending: bool,
    pub cover: String,
    pub video_uri:String,
    pub show_id: String,
}
fn is_zero(value: &i64) -> bool { *value == 0 }

pub(super) fn publication(value: &str) -> Option<(i64, String)> {
    let day = |date: chrono::NaiveDate| (date.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp(), date.to_string());
    if value.len() == 10 {
        return chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()
            .filter(|date| date.to_string() == value).map(day);
    }
    let date = chrono::DateTime::parse_from_rfc3339(value).ok()?;
    Some((date.timestamp(), date.date_naive().to_string()))
}

pub fn date_label(value: &str, italian: bool) -> String {
    let b=value.as_bytes();
    if b.len()!=10 || b[4]!=b'-' || b[7]!=b'-' || b.iter().enumerate().any(|(i,v)|i!=4 && i!=7 && !v.is_ascii_digit()) { return String::new(); }
    let (Ok(year),Ok(month),Ok(day))=(value[..4].parse::<u32>(),value[5..7].parse::<usize>(),value[8..].parse::<u32>()) else {return String::new();};
    if year==0 || !(1..=12).contains(&month) || !(1..=31).contains(&day) {return String::new();}
    let months=if italian {["gen","feb","mar","apr","mag","giu","lug","ago","set","ott","nov","dic"]} else {["Jan","Feb","Mar","Apr","May","Jun","Jul","Aug","Sep","Oct","Nov","Dec"]};
    format!("{day} {} {year}",months[month-1])
}
pub fn duration_label(seconds: u32) -> String {
    if seconds==0 || seconds>604800 {return String::new();}
    let (h,m,s)=(seconds/3600,(seconds%3600)/60,seconds%60);
    if h>0 {if m>0 {format!("{h} h {m} min")} else {format!("{h} h")}}
    else if m>0 {format!("{m} min")} else {format!("{s} s")}
}
pub const MAX_CUSTOM_CATALOGS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CatalogFormat {
    Opml,
    Gpodder,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomCatalog {
    pub url: String,
    pub name: String,
    pub format: CatalogFormat,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub apple: bool,
    pub podcast_index: bool,
    pub gpodder: bool,
    pub peertube: bool,
    pub language: String,
    pub recent_limit: usize,
    pub custom: Vec<CustomCatalog>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            apple: true,
            podcast_index: true,
            gpodder: true,
            peertube: true,
            language: "all".into(),
            recent_limit: RECENT_LIMIT,
            custom: Vec::new(),
        }
    }
}

impl Preferences {
    pub fn sanitize(&mut self) {
        if !matches!(self.language.as_str(), "it" | "en" | "all") {
            self.language = "all".into();
        }
        if !matches!(self.recent_limit, 10 | RECENT_LIMIT | 40) {
            self.recent_limit = RECENT_LIMIT;
        }
        self.custom.retain(|catalog| crate::podcast_video::valid_url(&catalog.url));
        self.custom.truncate(MAX_CUSTOM_CATALOGS);
    }

    pub fn has_directories(&self, video: bool) -> bool {
        self.apple || self.podcast_index || self.gpodder || (video && self.peertube)
            || self.custom.iter().any(|catalog| catalog.enabled)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Query {
    pub generation: u64,
    pub offset: usize,
    pub text: String,
    pub genre: usize,
    pub feed: String,
    pub ids: Vec<String>,
    pub recent: bool,
    #[serde(skip)]
    pub youtube: Option<(super::music::Account, Vec<String>)>,
    pub force: bool,
    pub video: bool,
    pub language: String,
    pub preferences: Preferences,
}
#[derive(Deserialize)]
struct Response {
    rows: Vec<Row>,
    more: bool,
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    failed: bool,
    #[serde(default)]
    partial: bool,
    #[serde(default)]
    error: String,
    #[serde(default)]
    catalog: Option<CustomCatalog>,
}
#[derive(Deserialize)]
struct Row {
    uri: String,
    name: String,
    detail: String,
    kind: String,
    #[serde(default)]
    metadata: Metadata,
}

fn directory_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_digit())
}

fn valid_id(id: &str) -> bool {
    directory_id(id)
        || id.strip_prefix("rss:").is_some_and(crate::podcast_video::valid_url)
}

pub fn show_id(uri: &str) -> Option<&str> {
    if let Some(id) = uri.strip_prefix("podcast://itunes/") {
        return directory_id(id).then_some(id);
    }
    let id = uri.strip_prefix("podcast://")?;
    (id.starts_with("rss:") && valid_id(id)).then_some(id)
}

pub fn show_uri(id: &str) -> String {
    if directory_id(id) { format!("podcast://itunes/{id}") } else { format!("podcast://{id}") }
}

fn run_worker(
    json: String,
    mode: &str,
    timeout: Duration,
    still_current: impl Fn() -> bool,
    mut consume: impl FnMut(Response) -> bool,
) -> Result<(), &'static str> {
    let child = Command::new("python3")
        .arg("-c")
        .arg(include_str!("../../../../web/home-companion-podcasts/query.py"))
        .arg(json).arg(mode)
        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = child.map_err(|_| "connection")?;
    let Some(output) = child.stdout.take() else { let _=child.kill(); let _=child.wait(); return Err("response"); };
    let (tx, rx) = mpsc::sync_channel(4);
    let reader = std::thread::spawn(move || {
        let mut reader = BufReader::new(output);
        loop {
            let mut line = String::new();
            match reader.by_ref().take(256 << 10).read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => if !line.ends_with('\n') || tx.send(line).is_err() { break; },
            }
        }
    });
    let end = Instant::now() + timeout;
    let result = loop {
        if !still_current() { break Ok(()); }
        if Instant::now() >= end { break Err("connection"); }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                let Ok(response) = serde_json::from_str::<Response>(&line) else { break Err("response"); };
                if !consume(response) { break Ok(()); }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {},
            Err(mpsc::RecvTimeoutError::Disconnected) => { break Err("connection"); }
        }
    };
    let _=child.kill(); let _=child.wait(); drop(rx); let _=reader.join();
    result
}

pub(super) fn cache_youtube_covers(rows: &mut [Item]) {
    let urls = rows.iter().filter_map(|row| (!row.metadata.cover.is_empty()).then_some(row.metadata.cover.as_str()))
        .collect::<Vec<_>>();
    if urls.is_empty() { return; }
    let request = serde_json::json!({"urls":urls}).to_string();
    let mut covers = Vec::new();
    let _ = run_worker(request, "--youtube-covers", Duration::from_secs(8), || true, |response| {
        covers = response.rows;
        false
    });
    for row in rows {
        row.metadata.cover = covers.iter().find(|cover| cover.uri == row.metadata.cover)
            .map(|cover| cover.metadata.cover.clone()).unwrap_or_default();
    }
}

pub(super) fn youtube_dates(ids: &[&str], still_current: impl Fn() -> bool)
    -> Result<(std::collections::HashMap<String, String>, bool), &'static str>
{
    if ids.is_empty() { return Ok(Default::default()); }
    let request = serde_json::json!({"ids":ids}).to_string();
    let mut dates = None;
    run_worker(request, "--youtube-dates", Duration::from_secs(13), still_current, |response| {
        dates = Some((response.rows.into_iter().map(|row| (row.uri, row.metadata.published)).collect(),
            response.partial));
        false
    })?;
    dates.ok_or("connection")
}

/// Deliver the local page first, then bounded updates. New navigation cancels an
/// obsolete process rather than waiting behind its slowest remote RSS publisher.
pub fn browse_stream(query: &Query, latest: &AtomicU64, mut emit: impl FnMut(Result<(Vec<Item>, bool), &'static str>, bool, bool)) {
    let video_shelf = query.video && query.feed.is_empty();
    let limit = if query.recent { MAX_FAVORITES } else if video_shelf { MAX_DIRECT_FEEDS } else { PAGE_SIZE };
    if query.ids.len() > limit || query.ids.iter().any(|id| !valid_id(id))
        || query.ids.iter().filter(|id| id.starts_with("rss:")).count() > MAX_DIRECT_FEEDS
        || (video_shelf && query.ids.iter().any(|id| !id.starts_with("rss:")))
        || query.language.len() > 35
        || query.genre >= GENRES.len() || query.offset > 10000
        || (query.recent && (query.offset != 0 || query.genre != 0 || !query.text.is_empty() || !query.feed.is_empty()))
        || query.text.chars().count() > 96
        || (!query.feed.is_empty() && !valid_id(&query.feed))
    {
        emit(Err("request"), false, false); return;
    }
    let Ok(json) = serde_json::to_string(query) else { emit(Err("request"), false, false); return; };
    let timeout = Duration::from_secs(if video_shelf { 35 } else { 25 });
    if let Err(error) = run_worker(json, "--stream", timeout, || latest.load(Ordering::Acquire) == query.generation, |response| {
        let pending = response.pending;
        let partial = response.partial;
        if response.failed { emit(Err("connection"), false, false); }
        else { emit(Ok(convert(response, query)), pending, partial); }
        pending
    }) {
        emit(Err(error), false, false);
    }
}

pub fn import_feed(url: &str, video_only: bool) -> Result<Item, &'static str> {
    if !crate::podcast_video::valid_url(url) { return Err("invalid"); }
    let mut result = Err("response");
    run_worker(serde_json::json!({"uri":url,"video_only":video_only}).to_string(), "--import-feed", Duration::from_secs(25), || true, |response| {
        result = match response.error.as_str() {
            "invalid" => Err("invalid"),
            "denied" => Err("denied"),
            "connection" => Err("connection"),
            "no-video" => Err("no-video"),
            "media-unavailable" => Err("media-unavailable"),
            _ => response.rows.into_iter().next().filter(|row|
                row.kind == "podcast" && row.uri.starts_with("podcast://rss:") && show_id(&row.uri).is_some()
                && !row.name.is_empty() && row.name.chars().count() <= 256
            ).map(item).ok_or("response"),
        };
        false
    })?;
    result
}

pub fn check_catalog(url: &str, format: CatalogFormat) -> Result<CustomCatalog, &'static str> {
    if !crate::podcast_video::valid_url(url) {
        return Err("invalid");
    }
    let mut result = Err("response");
    let request = serde_json::json!({"url": url, "format": format}).to_string();
    run_worker(request, "--check-catalog", Duration::from_secs(10), || true, |response| {
        result = match response.error.as_str() {
            "invalid" => Err("invalid"),
            "denied" => Err("denied"),
            "connection" => Err("connection"),
            _ => response.catalog.filter(|catalog| {
                catalog.format == format
                    && catalog.enabled
                    && !catalog.name.is_empty()
                    && catalog.name.chars().count() <= 128
                    && crate::podcast_video::valid_url(&catalog.url)
            }).ok_or("response"),
        };
        false
    })?;
    result
}

fn convert(response: Response, query: &Query) -> (Vec<Item>, bool) {
    let more = response.more;
    let limit = if query.recent { query.preferences.recent_limit } else { PAGE_SIZE };
    let items = response.rows.into_iter().take(limit).filter(|r| {
        r.name.chars().count() <= 256 && r.detail.chars().count() <= 256
        && if query.feed.is_empty() && !query.recent {
            r.kind == "podcast" && show_id(&r.uri).is_some()
        } else {
            (r.kind == "track" || r.kind == "video")
            && crate::podcast_video::valid_url(&r.uri)
            && (!query.recent || query.ids.contains(&r.metadata.show_id))
        }
    }).map(|mut row| {
        if !query.recent {
            row.metadata.show_id = query.feed.clone();
        }
        item(row)
    }).collect();
    (items, more)
}

fn item(r: Row) -> Item {
    Item { uri:r.uri, name:r.name, detail:r.detail, kind:r.kind, metadata:Metadata {
        publisher:r.metadata.publisher.chars().take(256).collect(),
        description:r.metadata.description.chars().take(2400).collect(),
        released_at: if r.metadata.released_at > 0 { r.metadata.released_at }
            else { publication(&r.metadata.published).map_or(0, |(timestamp, _)| timestamp) },
        published:if r.metadata.published.len()==10 {r.metadata.published} else {String::new()},
        latest:if r.metadata.latest.len()==10 {r.metadata.latest} else {String::new()},
        duration_estimated:r.metadata.duration_estimated,
        duration_pending:r.metadata.duration_pending,
        duration:if r.metadata.duration<=604800 {r.metadata.duration} else {0},
        video_uri:if crate::podcast_video::valid_url(&r.metadata.video_uri) {r.metadata.video_uri} else {String::new()},
        cover:if r.metadata.cover.len()<=2048 {r.metadata.cover} else {String::new()},
        show_id: r.metadata.show_id,
    } }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn episode_labels_hide_technical_timestamps_and_seconds() {
        assert_eq!(date_label("2026-11-17",true),"17 nov 2026");assert_eq!(date_label("2026-11-17",false),"17 Nov 2026");
        assert!(date_label("1700188644",true).is_empty());assert!(date_label("2026-99-23",true).is_empty());assert!(date_label("éé-21-99",true).is_empty());
        assert_eq!(duration_label(5025),"1 h 23 min");assert_eq!(duration_label(2700),"45 min");assert!(duration_label(0).is_empty());
    }
    #[test]
    fn progressive_results_preserve_bounds_and_reject_invalid_identifiers() {
        let q=Query{generation:1,offset:0,text:String::new(),genre:0,feed:String::new(),ids:vec![],recent:false,youtube:None,force:false,video:false,language:"en".into(),preferences:Preferences::default()};
        let r:Response=serde_json::from_str(r#"{"rows":[{"uri":"podcast://itunes/243","name":"Synthetic show","detail":"Publisher","kind":"podcast"},{"uri":"file:///etc/passwd","name":"Invalid","detail":"","kind":"podcast"}],"more":true,"pending":true}"#).unwrap();
        assert!(r.pending);let (items,more)=convert(r,&q);assert_eq!(items.len(),1);assert!(more);
    }
    #[test]
    fn individual_episodes_keep_the_requested_show_for_audio_controls() {
        for feed in ["293724", "rss:https://library.example/wildlife-251.xml"] {
            let q = Query {
                generation: 7, offset: 0, text: String::new(), genre: 0, feed: feed.into(),
                ids: vec![], recent: false, youtube: None, force: false, video: false, language: "en".into(), preferences: Preferences::default(),
            };
            // Old cached rows can omit the identifier. A supplied identifier is
            // also overridden by the validated feed that owns the episode page.
            for metadata in ["{}", r#"{"show_id":"931882"}"#] {
                let response: Response = serde_json::from_str(&format!(
                    r#"{{"rows":[{{"uri":"https://cdn.example/e-64.mp3","name":"Synthetic episode","detail":"","kind":"track","metadata":{metadata}}}],"more":false}}"#
                )).unwrap();
                let (items, _) = convert(response, &q);
                assert_eq!(items[0].metadata.show_id, feed);
            }
        }
    }
    #[test]
    fn malformed_requests_never_start_discovery() {
        let q=Query{generation:2,offset:0,text:String::new(),genre:99,feed:String::new(),ids:vec![],recent:false,youtube:None,force:false,video:false,language:"en".into(),preferences:Preferences::default()};
        let latest=AtomicU64::new(2);let mut called=false;
        browse_stream(&q,&latest,|result,pending,partial|{assert_eq!(result.unwrap_err(),"request");assert!(!pending);assert!(!partial);called=true;});
        assert!(called);
    }
}
