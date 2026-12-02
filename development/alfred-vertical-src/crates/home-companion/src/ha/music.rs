// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Small, on-demand Music Assistant catalog through the existing Home Assistant login.
//! No browser, additional credentials, async runtime or local library database.
use super::auth::{self, Auth};
use super::music_maintenance::Maintenance;
pub use super::music_maintenance::{Status as MaintenanceStatus, View as MaintenanceView};
pub use super::music_sources::YoutubeMusic;
pub use super::music_pairing::Step as PairingStep;
use crate::podcast_video::Seek;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, SyncSender},
};
use std::time::{Duration, Instant};

static REMOTE: std::sync::Mutex<Option<SyncSender<Command>>> = std::sync::Mutex::new(None);
static MASTER_VOLUME: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(255);
static REFRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn refresh() {
    REFRESH.store(true, std::sync::atomic::Ordering::Release);
}
/// The revision prevents an HTTP reply from overwriting a newer local choice.
pub fn volume_snapshot() -> u64 {
    MASTER_VOLUME.load(std::sync::atomic::Ordering::Acquire)
}
fn next_volume(snapshot: u64, p: u8) -> u64 {
    ((snapshot >> 8).wrapping_add(1) << 8) | u64::from(p.min(100))
}
pub fn publish_volume(p: u8) {
    let p = p.min(100);
    let mut old = volume_snapshot();
    while (old & 255) != u64::from(p) {
        match MASTER_VOLUME.compare_exchange_weak(
            old, next_volume(old, p),
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
        ) {
            Ok(_) => break,
            Err(current) => old = current,
        }
    }
}
pub fn remote(r: crate::airplay::Remote) -> bool {
    use crate::airplay::Remote as R;
    let action = match r {
        R::PlayPause => "media_play_pause",
        R::Pause => "media_pause",
        R::Play => "media_play",
        R::Next => "media_next_track",
        R::Previous => "media_previous_track",
        _ => return false,
    };
    REMOTE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|tx| tx.try_send(Command::Transport(action)).is_ok())
}
pub const PAGE_SIZE: usize = 8;
const YOUTUBE_PER_PAGE: usize = 3;
pub fn youtube_show(uri: &str) -> bool {
    super::music_sources::youtube_item(uri, "podcast").is_some()
}

pub fn youtube_video_id(uri: &str) -> Option<&str> {
    let (_, key) = super::music_sources::youtube_item(uri, "podcast_episode")?;
    let (_, id) = key.split_once('|')?;
    (id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
        .then_some(id)
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Account {
    pub home_assistant: String,
    pub entry: String,
    pub user: String,
}
pub const KINDS: [&str; 6] = ["radio", "podcast", "playlist", "album", "track", "artist"];
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub enabled: bool,
    pub unified_volume: bool,
    pub entity_id: String,
    pub config_entry_id: String,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            unified_volume: false,
            entity_id: String::new(),
            config_entry_id: String::new(),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub uri: String,
    pub name: String,
    pub detail: String,
    pub kind: String,
    pub metadata: super::podcast::Metadata,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    pub account_revision: u64,
    pub media_id: String,
    pub podcast: bool,
    pub position: Option<u64>,
    pub position_anchor: Option<(u64, Option<i64>)>,
    pub duration: u64,
    pub can_seek: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub session: bool,
    pub volume_known: bool,
    pub powered: bool,
    pub playing: bool,
    pub available: bool,
    pub volume: i32,
}
impl Player {
    pub fn seekable(&self) -> bool {
        self.session && self.available && self.can_seek && self.position.is_some() && !self.media_id.is_empty()
    }

    fn seek_target(&self, media_id: &str, seek: Seek) -> Option<u64> {
        (self.seekable() && self.media_id == media_id)
            .then(|| seek.target(self.position.unwrap_or(0), self.duration))
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Query {
    pub generation: u64,
    pub category: usize,
    pub offset: usize,
    pub text: String,
}
#[derive(Clone, Debug)]
pub enum Command {
    Check,
    CheckSources,
    SelectYoutubeMaintenance(String),
    GuideYoutubeMaintenance(bool),
    ToggleYoutubeMaintenance(bool),
    VerifyYoutubeMaintenance,
    InstallYoutubeSource,
    Radio(super::radio::Query),
    Podcast(super::podcast::Query),
    Visible(bool),
    Browse(Query),
    Play(Item),
    Seek { request: u64, account_revision: u64, media_id: String, seek: Seek },
    PodcastHandoff { request: u64, account_revision: u64, media_id: String },
    Transport(&'static str),
    Volume(i32),
    SetVolume(u8),
    RetryVolume,
}
#[derive(Debug)]
pub enum Event {
    Checked(Diagnostics),
    Account(Option<Account>),
    YoutubeSource(YoutubeMusic),
    YoutubeBusy,
    YoutubeActionComplete,
    YoutubeMaintenance(MaintenanceView),
    VolumeSync(u64, crate::playback::VolumeStatus, Option<u8>),
    PlayAccepted,
    SeekResult(u64, Result<u64, &'static str>),
    PodcastHandoff(u64, Result<(), &'static str>),
    Page(u64, Result<(Vec<Item>, bool), &'static str>),
    PodcastPage(u64, Result<(Vec<Item>, bool), &'static str>, bool, bool),
    YoutubeRecent(u64, Result<(Vec<Item>, bool), &'static str>),
    Player(Player),
    Failure(&'static str),
}
pub struct Link {
    pub tx: SyncSender<Command>,
    pub rx: Receiver<Event>,
    pub unified_volume: bool,
}

fn clipped(s: &str) -> String {
    s.chars().take(256).collect()
}

fn youtube_metadata(value: &Value) -> super::podcast::Metadata {
    let detail = &value["metadata"];
    let cover = detail["images"].as_array().into_iter().flatten()
        .filter(|image| image["type"] == "thumb")
        .find_map(|image| image["path"].as_str()).unwrap_or_default();
    super::podcast::Metadata {
        publisher: clipped(value["publisher"].as_str().unwrap_or_default()),
        description: detail["description"].as_str().unwrap_or_default().chars().take(2400).collect(),
        published: clipped(detail["release_date"].as_str().unwrap_or_default()),
        duration: value["duration"].as_u64().filter(|v| *v <= 604800).unwrap_or(0) as u32,
        cover: cover.into(),
        ..Default::default()
    }
}

fn youtube_episode_rows(list: &Value, show: &str, text: &str) -> Option<Vec<Item>> {
    let (source, show_id) = super::music_sources::youtube_item(show, "podcast")?;
    Some(list.as_array()?.iter().filter_map(|entry| {
        let uri = entry["uri"].as_str()?;
        let (provider, id) = super::music_sources::youtube_item(uri, "podcast_episode")?;
        let name = entry["name"].as_str()?.trim();
        if provider != source || id.split_once('|').map(|(show, _)| show) != Some(show_id)
            || name.is_empty() || (!text.is_empty()
                && !text.split_whitespace().all(|word| name.to_lowercase().contains(word))) {
            return None;
        }
        let mut metadata = youtube_metadata(entry);
        metadata.show_id = show.into();
        Some(Item { uri: uri.into(), name: clipped(name), kind: "podcast_episode".into(),
            metadata, ..Default::default() })
    }).collect())
}

fn dated_youtube_rows(mut candidates: Vec<Item>, dates: &std::collections::HashMap<String, String>,
    limit: usize, now: i64) -> Vec<Item>
{
    candidates.retain_mut(|row| {
        let reported = super::podcast::publication(&row.metadata.published);
        let date = reported.or_else(|| super::podcast::publication(dates.get(youtube_video_id(&row.uri)?)?));
        let Some((timestamp, label)) = date.filter(|(timestamp, _)| (1..=now).contains(timestamp)) else { return false; };
        row.metadata.published = label;
        row.metadata.released_at = timestamp;
        true
    });
    sort_releases(&mut candidates);
    let mut videos = std::collections::HashSet::new();
    candidates.retain(|row| youtube_video_id(&row.uri).is_none_or(|id| videos.insert(id.to_owned())));
    candidates.truncate(limit);
    candidates
}

pub(crate) fn sort_releases(rows: &mut [Item]) {
    rows.sort_by_key(|row| std::cmp::Reverse(row.metadata.released_at));
}

fn search_page(offset: usize, youtube: &[Item]) -> (usize, &[Item], bool) {
    let first = (offset / PAGE_SIZE * YOUTUBE_PER_PAGE).min(youtube.len());
    let end = (first + YOUTUBE_PER_PAGE).min(youtube.len());
    (offset.saturating_sub(first), &youtube[first..end], end < youtube.len())
}

fn merge_search_page(
    rss: Result<(Vec<Item>, bool), &'static str>, youtube: &[Item], more_youtube: bool,
) -> Result<(Vec<Item>, bool), &'static str> {
    if youtube.is_empty() && !more_youtube {
        return rss;
    }
    let (mut rss, more_rss) = rss.unwrap_or_default();
    let rss_room = PAGE_SIZE - youtube.len();
    let more = more_youtube || more_rss || rss.len() > rss_room;
    rss.truncate(rss_room);
    let split = usize::from(!rss.is_empty());
    rss.splice(split..split, youtube.iter().cloned());
    Ok((rss, more))
}
pub fn items(value: &Value, kind: &str) -> Vec<Item> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| {
            let uri = v.get("uri")?.as_str()?;
            let name = v.get("name")?.as_str()?;
            if uri.is_empty()
                || uri.len() > 2048
                || name.trim().is_empty()
                || v.get("available") == Some(&Value::Bool(false))
            {
                return None;
            }
            let artist = v
                .get("artists")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            Some(Item {
                uri: uri.into(),
                name: clipped(name),
                detail: clipped(&artist),
                kind: v
                    .get("media_type")
                    .and_then(Value::as_str)
                    .unwrap_or(kind)
                    .into(),
                ..Default::default()
            })
        })
        .collect()
}
pub fn library_data(entry: &str, q: &Query) -> Value {
    json!({"config_entry_id":entry,"media_type":KINDS[q.category.min(KINDS.len()-1)],
        "limit":PAGE_SIZE+1,"offset":q.offset,"order_by":"name"})
}
pub fn parse_page(v: &Value, q: &Query) -> (Vec<Item>, bool) {
    let kind = KINDS[q.category.min(KINDS.len() - 1)];
    let body = v.get("service_response").unwrap_or(v);
    let list = if q.text.is_empty() {
        body.get("items")
    } else {
        body.get(if kind == "radio" {
            "radio".to_string()
        } else {
            format!("{kind}s")
        })
        .or_else(|| body.get("items"))
    };
    let mut rows = items(list.unwrap_or(&Value::Null), kind);
    if !q.text.is_empty() {
        rows = rows.into_iter().skip(q.offset).collect();
    }
    let more = rows.len() > PAGE_SIZE;
    rows.truncate(PAGE_SIZE);
    (rows, more)
}
#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    /// None means a prerequisite failed, so this check was not attempted.
    pub login: Option<bool>,
    pub integration: Option<bool>,
    pub catalog: Option<bool>,
    pub player: Option<bool>,
}
fn optional_media_text(value:&Value)->String {
    let text=value.as_str().unwrap_or("").trim();
    if text.eq_ignore_ascii_case("[unknown]") {String::new()} else {clipped(text)}
}
pub fn parse_player(v: &Value) -> Player {
    parse_player_at(v, auth::now_secs() as i64)
}

fn parse_player_at(v: &Value, now: i64) -> Player {
    const SEEK_FEATURE: u64 = 2; // Home Assistant MediaPlayerEntityFeature::SEEK
    let a = &v["attributes"];
    let seconds = |name: &str| {
        a[name].as_f64().filter(|n| (0.0..=604800.0).contains(n)).map(|n| n as u64)
    };
    let duration = seconds("media_duration").unwrap_or(0);
    let playing = v["state"] == "playing";
    // Home Assistant reports an anchor and its timestamp, which can stay
    // unchanged throughout playback. Pausing freezes the reported position.
    let timestamp = a["media_position_updated_at"].as_str()
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok());
    let reported_position = seconds("media_position");
    let elapsed = if playing {
        timestamp.map_or(0, |anchor| now.saturating_sub(anchor.timestamp()).clamp(0, 604800) as u64)
    } else {
        0
    };
    let position_limit = if duration > 0 { duration } else { 604800 };
    let media_id = a["media_content_id"].as_str().filter(|id| id.len() <= 2048).unwrap_or("");
    Player {
        account_revision: 0,
        media_id: media_id.into(),
        podcast: matches!(a["media_content_type"].as_str(), Some("podcast" | "episode" | "podcast_episode"))
            || super::music_sources::is_podcast_uri(media_id),
        duration,
        position: reported_position.map(|position| (position + elapsed).min(position_limit)),
        position_anchor: reported_position.map(|position| (position, timestamp.map(|anchor| anchor.timestamp_millis()))),
        can_seek: a["supported_features"].as_u64().is_some_and(|bits| bits & SEEK_FEATURE != 0),
        title: clipped(a["media_title"].as_str().unwrap_or("")),
        artist: optional_media_text(&a["media_artist"]),
        album: optional_media_text(&a["media_album_name"]),
        session: matches!(v["state"].as_str(), Some("playing" | "paused")),
        volume_known: a["volume_level"]
            .as_f64()
            .is_some_and(|p| p.is_finite() && (0.0..=1.0).contains(&p)),
        powered: !matches!(
            v["state"].as_str(),
            None | Some("off" | "unavailable" | "unknown")
        ),
        playing,
        available: !matches!(v["state"].as_str(), None | Some("unavailable" | "unknown")),
        volume: (a["volume_level"].as_f64().unwrap_or(0.5).clamp(0.0, 1.0) * 100.0).round() as i32,
    }
}
#[derive(Clone)]
struct Client {
    url: String,
    auth: Arc<Auth>,
    cfg: Config,
}
impl Client {
    fn account(&self, expected: &auth::CredentialScope) -> Option<Account> {
        use super::setup::Api;
        let (token, scope) = self.auth.scoped_access_token().ok()?;
        if &scope != expected || self.cfg.config_entry_id.is_empty() { return None; }
        let mut api = super::setup::HaApi::connect_for_catalogue(&self.url, &token).ok()?;
        let reply = api.ws(json!({"type":"auth/current_user"})).ok()?;
        let user = reply["id"].as_str().filter(|id| !id.is_empty() && id.len() <= 128)?;
        self.auth.scoped_access_token().ok().filter(|(_, current)| current == expected)?;
        Some(Account { home_assistant:self.url.clone(), entry:self.cfg.config_entry_id.clone(), user:user.into() })
    }
    fn youtube_details(&self, token: &str, rows: &mut [Item]) {
        if rows.is_empty() { return; }
        let Some(request) = super::music_sources::ingress(
            &self.url, token, &self.cfg.config_entry_id, &self.cfg.entity_id,
        ) else { return; };
        for row in &mut *rows {
            let Some((provider, id)) = super::music_sources::youtube_item(&row.uri, "podcast") else { continue; };
            if let Some(detail) = request("music/podcasts/get", json!({
                "item_id":id, "provider_instance_id_or_domain":provider
            })).filter(|detail| detail["uri"] == row.uri) {
                row.metadata = youtube_metadata(&detail);
            }
        }
        super::podcast::cache_youtube_covers(rows);
    }

    fn youtube_search(&self, token: &str, text: &str) -> Result<Vec<Item>, &'static str> {
        if self.cfg.config_entry_id.is_empty() { return Err("setup"); }
        let response = self.request_as(token, "/api/services/music_assistant/search?return_response",
            Some(json!({"config_entry_id":self.cfg.config_entry_id,"name":text,
                "media_type":["podcast"],"limit":36,"library_only":false})))?;
        let body = response.get("service_response").unwrap_or(&response);
        let list = body.get("podcasts").filter(|list| list.is_array()).ok_or("response")?;
        let mut seen = std::collections::HashSet::new();
        Ok(items(list, "podcast").into_iter()
            .filter(|row| row.kind == "podcast" && youtube_show(&row.uri) && seen.insert(row.uri.clone()))
            .map(|mut row| {
                row.detail = "YouTube Music (Free)".into();
                row
            }).collect())
    }

    fn youtube_episodes(&self, q: &super::podcast::Query)
        -> Result<(Vec<Item>, bool), &'static str>
    {
        let (token, scope) = self.auth.scoped_access_token().map_err(|_| "login")?;
        let list = super::music_sources::episodes(&self.url, &token, &self.cfg.config_entry_id,
            &self.cfg.entity_id, &q.feed);
        if !self.auth.scoped_access_token().is_ok_and(|(_, current)| current == scope) {
            return Err("account_changed");
        }
        let Some(list) = list.filter(|v| v.is_array()) else {
            // The HA integration can still play the newest episode on servers
            // that do not expose the app's episode-list API to this account.
            return Ok((if q.offset == 0 && q.text.is_empty() {
                vec![Item { uri: q.feed.clone(),
                    name: if q.language == "it" { "Riproduci l’ultimo episodio" } else { "Play the latest episode" }.into(),
                    kind: "podcast_latest".into(), ..Default::default() }]
            } else { Vec::new() }, false));
        };
        let text = q.text.to_lowercase();
        let mut rows = youtube_episode_rows(&list, &q.feed, &text).ok_or("response")?
            .into_iter().skip(q.offset).take(PAGE_SIZE + 1).collect::<Vec<_>>();
        let more = rows.len() > PAGE_SIZE;
        rows.truncate(PAGE_SIZE);
        super::podcast::cache_youtube_covers(&mut rows);
        self.podcast_token(Some(&scope))?;
        Ok((rows, more))
    }

    fn youtube_recent(&self, q: &super::podcast::Query, current: impl Fn() -> bool)
        -> Result<(Vec<Item>, bool), &'static str>
    {
        let Some((account, shows)) = &q.youtube else { return Ok((Vec::new(), false)); };
        let (token, scope) = self.auth.scoped_access_token().map_err(|_| "login")?;
        if self.account(&scope).as_ref() != Some(account) { return Err("account_changed"); }
        let still_current = || current() && self.podcast_token(Some(&scope)).is_ok();
        let request = super::music_sources::ingress(&self.url, &token, &self.cfg.config_entry_id,
            &self.cfg.entity_id).ok_or("connection")?;
        let inventory = request("providers", json!({})).filter(Value::is_array).ok_or("response")?;
        let limit = q.preferences.recent_limit;
        let deadline = Instant::now() + Duration::from_secs(18);
        let mut grouped = Vec::new();
        let mut partial = false;
        for chunk in shows.chunks(4) {
            if !current() { return Err("account_changed"); }
            if Instant::now() >= deadline { partial = true; break; }
            std::thread::scope(|scope| {
                let jobs = chunk.iter().map(|show| scope.spawn(|| {
                    let episodes = super::music_sources::provider_episodes(&request, &inventory, show)?;
                    let mut rows = youtube_episode_rows(&episodes, show, "")?;
                    rows.truncate(limit);
                    Some(rows.into_iter())
                })).collect::<Vec<_>>();
                for job in jobs {
                    if let Ok(Some(rows)) = job.join() { grouped.push(rows); }
                    else { partial = true; }
                }
            });
        }
        let candidates = (0..limit).flat_map(|_| {
            grouped.iter_mut().filter_map(Iterator::next).collect::<Vec<_>>()
        }).take(80).collect::<Vec<_>>();
        let ids = candidates.iter().filter(|row| super::podcast::publication(&row.metadata.published).is_none())
            .filter_map(|row| youtube_video_id(&row.uri)).collect::<Vec<_>>();
        let (dates, date_failures) = super::podcast::youtube_dates(&ids, &still_current)
            .unwrap_or_else(|_| (Default::default(), true));
        if !still_current() { return Err("account_changed"); }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let mut rows = dated_youtube_rows(candidates, &dates, limit, now);
        super::podcast::cache_youtube_covers(&mut rows);
        if !still_current() { return Err("account_changed"); }
        Ok((rows, partial || date_failures))
    }

    fn check_youtube_source(&self, maintenance: &mut Maintenance, automatic: bool) -> (YoutubeMusic, MaintenanceView) {
        let Ok((token, scope)) = self.auth.scoped_access_token() else {
            return (YoutubeMusic::Unverified, maintenance.view(None));
        };
        let account = self.account(&scope);
        let (mut source, container) = super::music_sources::inspect(
            &self.url, &token, &self.cfg.config_entry_id, &self.cfg.entity_id,
        );
        if self.podcast_token(Some(&scope)).is_err() {
            return (YoutubeMusic::Unchecked, maintenance.view(None));
        }
        if matches!(source, YoutubeMusic::Available | YoutubeMusic::SetupRequired | YoutubeMusic::Disabled)
            && let Some(account) = &account {
            maintenance.source_available(account);
        } else if automatic && source == YoutubeMusic::Missing
            && let (Some(account), Some(container)) = (&account, container)
            && maintenance.repair(account, &container, || self.podcast_token(Some(&scope)).is_ok())
        {
            source = super::music_sources::inspect(&self.url, &token, &self.cfg.config_entry_id, &self.cfg.entity_id).0;
        }
        if self.podcast_token(Some(&scope)).is_err() {
            return (YoutubeMusic::Unchecked, maintenance.view(None));
        }
        (source, maintenance.view(account.as_ref()))
    }

    fn guide_youtube(&self, maintenance: &mut Maintenance, confirmed: Option<&super::music_pairing::Guide>) -> super::music_pairing::Guide {
        use super::music_pairing::{self, Guide, Step};
        let sign_in = || Guide {step:Step::SignIn, ..Default::default()};
        let Ok((token, scope)) = self.auth.scoped_access_token() else { return sign_in(); };
        if self.cfg.config_entry_id.is_empty() || self.cfg.entity_id.is_empty() {
            return Guide {step: Step::NoPlayer, ..Default::default()};
        }
        let Some(account) = self.account(&scope) else { return sign_in(); };
        let (_, container) = super::music_sources::inspect(
            &self.url, &token, &self.cfg.config_entry_id, &self.cfg.entity_id,
        );
        music_pairing::guide(&account, &token, container, maintenance, confirmed,
            || self.podcast_token(Some(&scope)).is_ok())
    }

    fn configure_youtube(&self, maintenance: &mut Maintenance, action: &SourceCommand)
        -> super::music_pairing::Guide
    {
        use super::music_pairing::{Guide, Step};
        let scoped = self.auth.scoped_access_token().ok()
            .and_then(|(token, scope)| self.account(&scope).map(|account| (token, scope, account)));
        let Some((token, scope, account)) = scoped else {
            return Guide {step: Step::SignIn, ..Default::default()};
        };
        let run = || -> Result<Step, Step> {
            if !matches!(action, SourceCommand::Toggle(false)) {
                if !Maintenance::local_tools() { return Err(Step::LocalTools); }
                let (source, container) = super::music_sources::inspect(
                    &self.url, &token, &self.cfg.config_entry_id, &self.cfg.entity_id,
                );
                let container = container.ok_or(Step::Unsupported)?;
                self.podcast_token(Some(&scope)).map_err(|_| Step::SignIn)?;
                let name = match action {
                    SourceCommand::Select(name) => name.clone(),
                    _ => maintenance.selected_name(&account).ok_or(Step::KeyRejected)?,
                };
                maintenance.check_profile(&name, &account, &container).map_err(Step::from)?;
                self.podcast_token(Some(&scope)).map_err(|_| Step::SignIn)?;
                match action {
                    SourceCommand::Select(_) => maintenance.remember(&account, &name).map_err(|_| Step::Storage)?,
                    SourceCommand::Verify => {},
                    SourceCommand::Toggle(true) => maintenance.toggle(&account, true).map_err(|_| Step::Storage)?,
                    SourceCommand::Install => {
                        if source != YoutubeMusic::Missing {
                            return Err(Step::InstallUnavailable);
                        }
                        maintenance.install(&account, &container).map_err(|error| match error {
                            super::music_maintenance::Probe::Network => Step::InstallFailed,
                            _ => Step::from(error),
                        })?;
                        return Ok(Step::Installed);
                    }
                    _ => unreachable!(),
                }
            } else {
                self.podcast_token(Some(&scope)).map_err(|_| Step::SignIn)?;
                maintenance.toggle(&account, false).map_err(|_| Step::Storage)?;
            }
            Ok(Step::Paired)
        };
        let mut run = run;
        Guide {step: run().unwrap_or_else(|error| error), owner: Some(account), ..Default::default()}
    }

    fn request(&self, path: &str, data: Option<Value>) -> Result<Value, &'static str> {
        let token = self.auth.access_token().map_err(|_| "login")?;
        self.request_as(&token, path, data)
    }
    fn request_as(&self, token: &str, path: &str, data: Option<Value>) -> Result<Value, &'static str> {
        let body = data.map(|v| v.to_string());
        let r = auth::http(
            &self.url,
            if body.is_some() { "POST" } else { "GET" },
            path,
            Some(token),
            body.as_ref().map(|b| ("application/json", b.as_bytes())),
            512 << 10,
            Duration::from_secs(8),
        )
        .map_err(|_| "connection")?;
        if r.status == 401 || r.status == 403 {
            return Err("login");
        }
        if r.status != 200 {
            return Err("request");
        }
        serde_json::from_str(&r.body).map_err(|_| "response")
    }
    fn service(
        &self,
        domain: &str,
        name: &str,
        data: Value,
        response: bool,
    ) -> Result<Value, &'static str> {
        self.request(
            &format!(
                "/api/services/{domain}/{name}{}",
                if response { "?return_response" } else { "" }
            ),
            Some(data),
        )
    }
    fn browse(&self, q: &Query) -> Result<(Vec<Item>, bool), &'static str> {
        if self.cfg.config_entry_id.is_empty() || self.cfg.entity_id.is_empty() {
            return Err("setup");
        }
        let data = if q.text.is_empty() {
            library_data(&self.cfg.config_entry_id, q)
        } else {
            json!({"config_entry_id":self.cfg.config_entry_id,"name":q.text,"media_type":[KINDS[q.category.min(KINDS.len()-1)]],"limit":100,"library_only":false})
        };
        let v = self.service(
            "music_assistant",
            if q.text.is_empty() {
                "get_library"
            } else {
                "search"
            },
            data,
            true,
        )?;
        Ok(parse_page(&v, q))
    }
    fn player(&self) -> Result<Player, &'static str> {
        let token = self.auth.access_token().map_err(|_| "login")?;
        self.player_as(&token)
    }
    fn player_as(&self, token: &str) -> Result<Player, &'static str> {
        if !self.cfg.entity_id.starts_with("media_player.") {
            return Err("setup");
        }
        self.request_as(token, &format!("/api/states/{}", self.cfg.entity_id), None)
            .map(|v| parse_player(&v))
    }
    fn observed_player(&self) -> Result<(Player, auth::CredentialScope), &'static str> {
        let (token, scope) = self.auth.scoped_access_token().map_err(|_| "login")?;
        Ok((self.player_as(&token)?, scope))
    }
    fn diagnostics(&self) -> Diagnostics {
        let mut d = Diagnostics::default();
        d.login = Some(self.request("/api/", None).is_ok());
        if d.login != Some(true) {
            return d;
        }
        d.integration = Some(self.request("/api/services", None).is_ok_and(|v| {
            v.as_array().is_some_and(|services| {
                services.iter().any(|s| {
                    s["domain"] == "music_assistant" && s["services"].get("get_library").is_some()
                })
            })
        }));
        if d.integration == Some(true) {
            d.catalog = Some(!self.cfg.config_entry_id.is_empty() && self.service(
                "music_assistant", "get_library",
                json!({"config_entry_id":self.cfg.config_entry_id,"media_type":"radio","limit":1,"offset":0}), true
            ).is_ok());
        }
        d.player = Some(self.player().is_ok_and(|p| p.available));
        d
    }
    fn podcast_token(&self, expected: Option<&auth::CredentialScope>) -> Result<String, &'static str> {
        let (token, scope) = self.auth.scoped_access_token().map_err(|_| "login")?;
        (Some(&scope) == expected).then_some(token).ok_or("account_changed")
    }
    fn seek(&self, expected: Option<&auth::CredentialScope>, media_id: &str, seek: Seek) -> Result<u64, &'static str> {
        let token = self.podcast_token(expected)?;
        let current = self.player_as(&token)?;
        // Keep the identity read and its following action on one credential.
        let target = current.seek_target(media_id, seek).ok_or("seek_unavailable")?;
        self.request_as(&token, "/api/services/media_player/media_seek",
            Some(json!({"entity_id":self.cfg.entity_id,"seek_position":target})))?;
        Ok(target)
    }
    fn podcast_handoff(&self, expected: Option<&auth::CredentialScope>, media_id: &str) -> Result<(), &'static str> {
        let token = self.podcast_token(expected)?;
        let check = |player: &Player| {
            if !player.available {
                return Err("connection");
            }
            if (player.session || !player.media_id.is_empty()) && player.media_id != media_id {
                return Err("episode_changed");
            }
            Ok(player.playing)
        };
        if check(&self.player_as(&token)?)? {
            self.request_as(&token, "/api/services/media_player/media_pause",
                Some(json!({"entity_id":self.cfg.entity_id})))?;
            if check(&self.player_as(&token)?)? {
                return Err("pause_unconfirmed");
            }
        }
        // The screen only starts the local decoder after this confirmation.
        self.podcast_token(expected)?;
        Ok(())
    }
    fn control(&self, cmd: Command, p: &Player) -> Result<(), &'static str> {
        let (domain, action, data) = match cmd {
            Command::Play(item) => {
                let mut data = json!({"entity_id":self.cfg.entity_id,"media_id":item.uri,"enqueue":"replace"});
                match item.kind.as_str() {
                    "podcast_episode" => {} // HA infers the type from the Music Assistant URI.
                    "podcast_latest" => {
                        data["media_type"] = json!("podcast");
                        data["start_item"] = json!("latest");
                    }
                    kind => data["media_type"] = json!(kind),
                }
                ("music_assistant", "play_media", data)
            }
            Command::Transport(action)
                if [
                    "media_play_pause",
                    "media_play",
                    "media_pause",
                    "media_next_track",
                    "media_previous_track",
                ]
                .contains(&action) =>
            {
                (
                    "media_player",
                    action,
                    json!({"entity_id":self.cfg.entity_id}),
                )
            }
            Command::SetVolume(p) => (
                "media_player",
                "volume_set",
                json!({"entity_id":self.cfg.entity_id,"volume_level":p.min(100) as f64/100.0}),
            ),
            Command::Volume(delta) => (
                "media_player",
                "volume_set",
                json!({"entity_id":self.cfg.entity_id,"volume_level":(p.volume+delta).clamp(0,100) as f64/100.0}),
            ),
            _ => return Ok(()),
        };
        self.service(domain, action, data, false).map(|_| ())
    }
}
enum SourceCommand { Check, Automatic, Select(String), Guide(bool), Toggle(bool), Verify, Install }

pub fn spawn(
    url: String,
    auth: Arc<Auth>,
    cfg: Config,
    state: std::path::PathBuf,
    stop: fn() -> bool,
) -> std::io::Result<Link> {
    let (tx, commands) = mpsc::sync_channel::<Command>(4);
    let (events, rx) = mpsc::sync_channel::<Event>(4);
    let (radio_tx, radio_commands) = mpsc::sync_channel::<super::radio::Query>(1);
    let radio_events = events.clone();
    std::thread::Builder::new()
        .name("radio-discovery".into())
        .spawn(move || {
            while !stop() {
                match radio_commands.recv_timeout(Duration::from_millis(250)) {
                    Ok(q) => {
                        let generation = q.generation;
                        let result = super::radio::browse(&q);
                        if radio_events.send(Event::Page(generation, result)).is_err() {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        })?;
    let (podcast_tx, podcast_commands) = mpsc::sync_channel::<super::podcast::Query>(1);
    let podcast_events = events.clone();
    let podcast_latest = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let worker_latest = podcast_latest.clone();
    let catalogue = Client { url: url.clone(), auth: auth.clone(), cfg: cfg.clone() };
    std::thread::Builder::new().name("podcast-discovery".into()).spawn(move || {
        let mut search = None::<(String, auth::CredentialScope, Instant, Vec<Item>)>;
        while !stop() {
            match podcast_commands.recv_timeout(Duration::from_millis(250)) {
                Ok(mut q) => {
                    while let Ok(newest) = podcast_commands.try_recv() { q = newest; }
                    if youtube_show(&q.feed) {
                        let rows = catalogue.youtube_episodes(&q);
                        let _ = podcast_events.send(Event::Page(q.generation, rows));
                        continue;
                    }
                    if q.recent && q.youtube.is_some() {
                        let current = || worker_latest.load(std::sync::atomic::Ordering::Acquire) == q.generation;
                        std::thread::scope(|scope| {
                            scope.spawn(|| {
                                let result = catalogue.youtube_recent(&q, current);
                                if current() { let _ = podcast_events.send(Event::YoutubeRecent(q.generation, result)); }
                            });
                            super::podcast::browse_stream(&q, &worker_latest, |result, pending, partial| {
                                let _ = podcast_events.send(Event::PodcastPage(q.generation, result, pending, partial));
                            });
                        });
                        continue;
                    }
                    let search_youtube = q.feed.is_empty() && q.genre == 0 && !q.video && !q.recent
                        && q.ids.is_empty() && !q.text.is_empty();
                    let original_offset = q.offset;
                    let mut youtube = Vec::new();
                    let mut more_youtube = false;
                    if search_youtube && let Ok((token, current)) = catalogue.auth.scoped_access_token() {
                        if !search.as_ref().is_some_and(|(text, scope, at, _)| {
                            text == &q.text && scope == &current && at.elapsed() < Duration::from_secs(120)
                        }) {
                            search = catalogue.youtube_search(&token, &q.text).ok()
                                .filter(|_| catalogue.auth.scoped_access_token()
                                    .is_ok_and(|(_, scope)| scope == current))
                                .map(|rows| (q.text.clone(), current, Instant::now(), rows));
                        }
                        if let Some((_, scope, _, rows)) = &search {
                            let (rss_offset, page, more) = search_page(q.offset, rows);
                            q.offset = rss_offset;
                            youtube = page.to_vec();
                            more_youtube = more;
                            catalogue.youtube_details(&token, &mut youtube);
                            if catalogue.podcast_token(Some(scope)).is_err() {
                                youtube.clear();
                                more_youtube = false;
                                q.offset = original_offset;
                            }
                        }
                    }
                    if search_youtube && !q.preferences.has_directories(false) {
                        let rows = merge_search_page(Ok((Vec::new(), false)), &youtube, more_youtube);
                        let _ = podcast_events.send(Event::Page(q.generation, rows));
                        continue;
                    }
                    super::podcast::browse_stream(&q, &worker_latest, |result, pending, partial| {
                        let result = merge_search_page(result, &youtube, more_youtube);
                        let _ = podcast_events.send(Event::PodcastPage(q.generation, result, pending, partial));
                    });
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    })?;
    let (source_tx, source_commands) = mpsc::sync_channel::<SourceCommand>(2);
    let source_events = events.clone();
    let probe = Client { url:url.clone(), auth:auth.clone(), cfg:cfg.clone() };
    std::thread::Builder::new().name("ma-sources".into()).spawn(move || {
        let mut maintenance = Maintenance::new(&state);
        let mut next = Instant::now() + Duration::from_secs(10);
        let mut guide = super::music_pairing::Guide::default();
        while !stop() {
            let action = match source_commands.recv_timeout(Duration::from_secs(1)) {
                Ok(action) => action,
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() >= next && maintenance.opted_in() => SourceCommand::Automatic,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let automatic = matches!(action, SourceCommand::Automatic);
            match action {
                SourceCommand::Check | SourceCommand::Automatic => {}
                SourceCommand::Guide(confirm) => {
                    guide = probe.guide_youtube(&mut maintenance, confirm.then_some(&guide));
                    log::info!(event = "music_ssh_setup", step = format!("{:?}", guide.step).as_str(); "Music Assistant SSH setup");
                }
                action => {
                    guide = probe.configure_youtube(&mut maintenance, &action);
                    log::info!(event = "music_ssh_action", step = format!("{:?}", guide.step).as_str(); "Music Assistant SSH action");
                }
            }
            let (source, mut status) = probe.check_youtube_source(&mut maintenance, automatic);
            status.guide = guide.clone();
            if source_events.send(Event::YoutubeMaintenance(status)).is_err()
                || source_events.send(Event::YoutubeSource(source)).is_err()
                || (!automatic && source_events.send(Event::YoutubeActionComplete).is_err()) { break; }
            next = Instant::now() + Duration::from_secs(60);
        }
    })?;
    let unified_volume = cfg.unified_volume;
    *REMOTE.lock().unwrap() = Some(tx.clone());
    std::thread::Builder::new().name("ha-music".into()).spawn(move || {
        use crate::playback::{VolumeStatus, VolumeSync};
        let client = Client { url, auth, cfg };
        let mut visible = false;
        let mut player = Player::default();
        let mut scope = None;
        let mut account = None;
        let mut account_checked = None::<Instant>;
        let mut account_revision = 0u64;
        let mut next = Instant::now();
        let mut failures = 0u8;
        let mut sync = VolumeSync::default();
        let mut revision = volume_snapshot();
        let mut reported = None;
        while !stop() {
            match commands.recv_timeout(Duration::from_millis(250)) {
                Ok(command @ (Command::CheckSources | Command::SelectYoutubeMaintenance(_)
                    | Command::GuideYoutubeMaintenance(_) | Command::ToggleYoutubeMaintenance(_)
                    | Command::VerifyYoutubeMaintenance | Command::InstallYoutubeSource)) => {
                    let action = match command {
                        Command::CheckSources => SourceCommand::Check,
                        Command::SelectYoutubeMaintenance(name) => SourceCommand::Select(name),
                        Command::GuideYoutubeMaintenance(confirm) => SourceCommand::Guide(confirm),
                        Command::ToggleYoutubeMaintenance(enabled) => SourceCommand::Toggle(enabled),
                        Command::VerifyYoutubeMaintenance => SourceCommand::Verify,
                        Command::InstallYoutubeSource => SourceCommand::Install,
                        _ => unreachable!(),
                    };
                    if source_tx.try_send(action).is_err() && events.send(Event::YoutubeBusy).is_err() { break; }
                }
                Ok(Command::Check) => {
                    if matches!(sync.status(), VolumeStatus::Failed(_)) { sync.retry(); }
                    if events.send(Event::Checked(client.diagnostics())).is_err() { break; }
                    next = Instant::now();
                }
                Ok(Command::RetryVolume) => { sync.retry(); next = Instant::now(); }
                Ok(Command::Visible(on)) => { visible = on; next = Instant::now(); }
                Ok(Command::Radio(q)) => {
                    podcast_latest.store(q.generation, std::sync::atomic::Ordering::Release);
                    if let Err(e) = radio_tx.try_send(q) {
                        let q = match e { mpsc::TrySendError::Full(q) | mpsc::TrySendError::Disconnected(q) => q };
                        if events.send(Event::Page(q.generation, Err("busy"))).is_err() { break; }
                    }
                }
                Ok(Command::Podcast(q)) => {
                    podcast_latest.store(q.generation, std::sync::atomic::Ordering::Release);
                    if let Err(e) = podcast_tx.try_send(q) {
                        let q = match e { mpsc::TrySendError::Full(q) | mpsc::TrySendError::Disconnected(q) => q };
                        if q.youtube.is_some() && events.send(Event::YoutubeRecent(q.generation, Err("busy"))).is_err() { break; }
                        if events.send(Event::PodcastPage(q.generation, Err("busy"), false, false)).is_err() { break; }
                    }
                }
                Ok(Command::Browse(q)) => {
                    podcast_latest.store(q.generation, std::sync::atomic::Ordering::Release);
                    let r = client.browse(&q);
                    log::info!(event="music_catalog", count=r.as_ref().map_or(0, |v|v.0.len()) as u64, ok=r.is_ok(); "music catalog page received");
                    if events.send(Event::Page(q.generation, r)).is_err() { break; }
                }
                Ok(Command::Seek { request, account_revision: requested, media_id, seek }) => {
                    let result = if requested == account_revision {
                        client.seek(scope.as_ref(), &media_id, seek)
                    } else {
                        Err("account_changed")
                    };
                    if let Err(reason) = result {
                        log::warn!(event = "podcast_audio_seek_failed", stage = reason; "Music Assistant could not change the podcast position");
                    }
                    if events.send(Event::SeekResult(request, result)).is_err() { break; }
                    next = Instant::now();
                }
                Ok(Command::PodcastHandoff { request, account_revision: requested, media_id }) => {
                    let result = if requested == account_revision {
                        client.podcast_handoff(scope.as_ref(), &media_id)
                    } else {
                        Err("account_changed")
                    };
                    if events.send(Event::PodcastHandoff(request, result)).is_err() { break; }
                    next = Instant::now();
                }
                Ok(cmd) => {
                    let play = matches!(cmd, Command::Play(_));
                    let result = client.control(cmd, &player);
                    if play && let Err(reason) = result {
                        log::warn!(event = "music_play_failed", stage = reason; "Music Assistant rejected the playback request");
                    }
                    match result {
                        Err(e) => { if events.send(Event::Failure(e)).is_err() { break; } }
                        Ok(()) if play => { if events.send(Event::PlayAccepted).is_err() { break; } }
                        _ => {}
                    }
                    next = Instant::now();
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let current = volume_snapshot();
            if current != revision || (revision & 255) <= 100 {
                if (current & 255) <= 100 { sync.local((current & 255) as u8); }
                revision = current;
            }
            if unified_volume && !crate::squeezelite::connected() {
                sync.observe(false, None, Instant::now());
            }
            if REFRESH.swap(false, std::sync::atomic::Ordering::AcqRel) { next = Instant::now(); }
            let mut remote = None;
            if Instant::now() >= next {
                let before_read = revision;
                match client.observed_player() {
                    Ok((mut p, current_scope)) => {
                        if scope.as_ref().is_some_and(|old| old != &current_scope) {
                            account_revision = account_revision.wrapping_add(1);
                            account_checked = None;
                            if account.take().is_some() && events.send(Event::Account(None)).is_err() { break; }
                        }
                        if account.is_none() && account_checked.is_none_or(|at| at.elapsed() >= Duration::from_secs(30)) {
                            account_checked = Some(Instant::now());
                            account = client.account(&current_scope);
                            if let Some(current) = &account && events.send(Event::Account(Some(current.clone()))).is_err() { break; }
                        }
                        scope = Some(current_scope);
                        p.account_revision = account_revision;
                        crate::squeezelite::expect_audio(p.playing);
                        failures = 0;
                        if unified_volume && before_read == volume_snapshot() {
                            let ready = p.available && p.powered && p.volume_known && crate::squeezelite::connected();
                            if let Some(value) = sync.observe(ready, p.volume_known.then_some(p.volume as u8), Instant::now()) {
                                let updated = next_volume(revision, value);
                                if MASTER_VOLUME.compare_exchange(revision, updated,
                                    std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire).is_ok() {
                                    revision = updated;
                                    remote = Some(value);
                                } else {
                                    revision = volume_snapshot();
                                    sync.local((revision & 255) as u8);
                                }
                            }
                        }
                        player = p.clone();
                        if events.send(Event::Player(p)).is_err() { break; }
                    }
                    Err(e) => {
                        sync.observe(false, None, Instant::now());
                        failures = failures.saturating_add(1);
                        if visible && events.send(Event::Failure(e)).is_err() { break; }
                        // An in-flight GET can use the previous access token during refresh.
                        // A different link invalidates immediately. Allow one retry for the same link.
                        let account_lost = e == "login" && scope.is_some()
                            && (client.auth.credential_scope() != scope || failures >= 2);
                        if account_lost {
                            scope = None;
                            account_revision = account_revision.wrapping_add(1);
                            account_checked = None;
                            if account.take().is_some() && events.send(Event::Account(None)).is_err() { break; }
                        }
                        if account_lost || failures == 3 {
                            player = Player { account_revision, ..Default::default() };
                            if events.send(Event::Player(player.clone())).is_err() { break; }
                        }
                    }
                }
                next = Instant::now() + Duration::from_secs(if visible || player.session || matches!(sync.status(), VolumeStatus::Syncing) { 2 } else { 5 });
            }
            // A new local choice made during an HTTP call invalidates its old result.
            let current = volume_snapshot();
            if current != revision {
                revision = current;
                if (current & 255) <= 100 { sync.local((current & 255) as u8); }
                remote = None;
            }
            if unified_volume {
                if let Some(p) = sync.write_due(Instant::now()) {
                    let ok = client.control(Command::SetVolume(p), &player).is_ok();
                    if revision == volume_snapshot() { sync.written(ok, Instant::now()); }
                    next = Instant::now();
                }
                let status = sync.status();
                if revision == volume_snapshot() && (reported != Some((revision, status)) || remote.is_some()) {
                    log::info!(event="music_volume_sync", state=format!("{status:?}").as_str(); "Music volume reconciliation state");
                    if events.send(Event::VolumeSync(revision, status, remote)).is_err() { break; }
                    reported = Some((revision, status));
                }
            }
        }
    })?;
    Ok(Link {
        tx,
        rx,
        unified_volume,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn youtube_release_dates_require_the_selected_show_and_a_verified_past_date() {
        for (provider, playlist, video) in [
            ("ytmusic_free--coast_41", "PL_harbor", "abc_def-365"),
            ("ytmusic_free--orchard_7", "PL_grove", "def_ghi-092"),
        ] {
            let show = format!("{provider}://podcast/{playlist}");
            let episode = format!("{provider}://podcast_episode/{playlist}|{video}");
            let wrong_show = format!("{provider}://podcast_episode/PL_other|{video}");
            let list = json!([
                {"uri":episode,"name":"Pilot","metadata":{"release_date":"32K views"}},
                {"uri":wrong_show,"name":"Wrong show"},
                {"uri":format!("{provider}://podcast_episode/{playlist}|ghi_jkl-950"),"name":"Undated"},
                {"uri":format!("{provider}://podcast_episode/{playlist}|klo_mnp-098"),"name":"Future",
                    "metadata":{"release_date":"2090-03-11"}}
            ]);
            let candidates = youtube_episode_rows(&list, &show, "").unwrap();
            assert_eq!(candidates.len(), 3);
            let dates = [(video.into(), "2025-05-03T01:20:00+02:00".into())].into();
            let rows = dated_youtube_rows(candidates, &dates, 24, 1_760_000_000);
            assert_eq!(rows.len(), 1);
            assert_eq!((&rows[0].uri, &rows[0].metadata.show_id), (&episode, &show));
            assert_eq!(rows[0].metadata.published, "2025-05-03");
            assert_eq!(rows[0].metadata.released_at, 1746228000);
        }
    }

    #[test]
    fn mixed_search_pages_each_source_without_skips_or_duplicates() {
        use super::*;
        for (rss_count, youtube_count) in [(13, 2), (8, 10), (0, 9), (20, 0)] {
            let fixture = |prefix: &str, count| {
                (0..count).map(|n| Item { uri: format!("{prefix}-{n}"), ..Default::default() }).collect::<Vec<_>>()
            };
            let rss = fixture("rss", rss_count);
            let youtube = fixture("youtube", youtube_count);
            let mut received = Vec::new();
            for offset in (0..80).step_by(PAGE_SIZE) {
                let (rss_offset, youtube, more_youtube) = search_page(offset, &youtube);
                let rows = rss.iter().skip(rss_offset).take(PAGE_SIZE).cloned().collect();
                let (page, more) = merge_search_page(
                    Ok((rows, rss_offset + PAGE_SIZE < rss_count)), youtube, more_youtube,
                ).unwrap();
                received.extend(page.into_iter().map(|row| row.uri));
                if !more { break; }
            }
            let first = |prefix: &str| received.iter().filter(|id| id.starts_with(prefix)).cloned().collect::<Vec<_>>();
            assert_eq!(first("rss"), rss.into_iter().map(|row| row.uri).collect::<Vec<_>>());
            assert_eq!(first("youtube"), youtube.into_iter().map(|row| row.uri).collect::<Vec<_>>());
        }
    }

    #[test]
    fn rss_only_results_keep_the_full_recent_shelf() {
        use super::{Item, merge_search_page};
        for (host, limit) in [("orchid.example", 24), ("river.example", 40)] {
            let rows = (0..limit).map(|i| Item {
                uri: format!("https://{host}/{i}.mp3"), name: format!("Episode {i}"),
                kind: "track".into(), ..Default::default()
            }).collect::<Vec<_>>();
            assert_eq!(merge_search_page(Ok((rows.clone(), false)), &[], false), Ok((rows, false)));
        }
        assert_eq!(merge_search_page(Err("connection"), &[], false), Err("connection"));
    }

    #[test]
    fn provider_podcast_uris_use_the_podcast_timeline_even_when_ha_reports_music() {
        for provider in ["ytmusic_free--river-7", "podcasts--coast-42"] {
            let attributes = serde_json::json!({
                "media_content_type":"music",
                "media_content_id":format!("{provider}://podcast_episode/show|episode"),
                "media_duration":720, "media_position":30, "supported_features":2
            });
            let state = serde_json::json!({"state":"playing","attributes":attributes});
            let player = super::parse_player(&state);
            assert!(player.podcast && player.seekable());
        }
        let track = serde_json::json!({"state":"playing","attributes":{
            "media_content_type":"music","media_content_id":"provider://track/episode-title"}});
        assert!(!super::parse_player(&track).podcast);
    }

    #[test]
    fn podcast_position_advances_from_an_ha_anchor_only_while_playing() {
        let mut state = serde_json::json!({"state":"playing","attributes":{
            "media_content_id":"url://sample-821","media_duration":300,"media_position":37,
            "media_position_updated_at":"2026-11-25T10:00:00.728+01:00","supported_features":2
        }});
        let anchor = chrono::DateTime::parse_from_rfc3339("2026-11-25T09:00:00Z").unwrap().timestamp();
        assert_eq!(super::parse_player_at(&state, anchor + 62).position, Some(99));
        assert_eq!(super::parse_player_at(&state, anchor + 400).position, Some(300));
        assert_eq!(super::parse_player_at(&state, anchor - 10).position, Some(37));
        state["state"] = "paused".into();
        assert_eq!(super::parse_player_at(&state, anchor + 62).position, Some(37));
        state["state"] = "playing".into();
        state["attributes"]["media_position_updated_at"] = "invalid".into();
        assert_eq!(super::parse_player_at(&state, anchor + 62).position, Some(37));
    }

    #[test]
    fn podcast_seek_requires_capability_and_the_same_episode() {
        for (entity, media) in [
            ("media_player.sample_kitchen", "url://an-episode-417"),
            ("media_player.test_studio", "rss://provider/another-episode"),
        ] {
            let mut state = serde_json::json!({"entity_id":entity, "state":"paused", "attributes":{
                "media_content_id":media,"media_content_type":"episode","supported_features":2050,
                "media_duration":300,"media_position":294.2
            }});
            let player = super::parse_player(&state);
            assert!(player.podcast);
            assert_eq!(player.seek_target(media, super::Seek::Relative(15)), Some(300));
            assert_eq!(player.seek_target(media, super::Seek::Absolute(42)), Some(42));
            assert_eq!(player.seek_target("another-id", super::Seek::Absolute(42)), None);
            state["attributes"]["supported_features"] = 2048.into();
            assert!(!super::parse_player(&state).seekable());
            state["attributes"]["supported_features"] = 2050.into();
            state["attributes"]["media_position"] = serde_json::Value::Null;
            assert!(!super::parse_player(&state).seekable());
            state["attributes"]["media_position"] = 90.into();
            state["state"] = "unavailable".into();
            assert!(!super::parse_player(&state).seekable());
        }
    }

    #[test]
    fn absent_artist_placeholder_is_hidden_without_hiding_real_names() {
        for artist in ["[unknown]", " [UNKNOWN] ", ""] {
            let value = parse_player(&serde_json::json!({"state":"playing","attributes":{"media_artist":artist,"media_album_name":"[unknown]"}}));
            assert!(value.artist.is_empty());
            assert!(value.album.is_empty());
        }
        let value = parse_player(&serde_json::json!({"state":"playing","attributes":{"media_artist":"Unknown","media_album_name":"Unrelated show"}}));
        assert_eq!(value.artist,"Unknown");
        assert_eq!(value.album,"Unrelated show");
    }
    use super::*;
    #[test]
    fn podcast_recovery_isolated_across_servers_accounts_and_restarts() {
        use crate::ui::music::Catalog;
        use std::{io::{Read, Write}, net::TcpListener, sync::{Mutex, atomic::{AtomicBool, Ordering}}};

        struct Remote {
            account: String,
            state: &'static str,
            media: String,
            deny_pause: bool,
            seeks: Vec<u64>,
            pauses: usize,
        }
        static STOP: AtomicBool = AtomicBool::new(false);
        fn stopped() -> bool { STOP.load(Ordering::Relaxed) }
        #[track_caller]
        fn wait(catalog: &mut Catalog, ready: impl Fn(&Catalog) -> bool) {
            let until = Instant::now() + Duration::from_secs(8);
            loop {
                catalog.poll();
                if ready(catalog) { return; }
                assert!(Instant::now() < until, "{} / {} / playback stage {}",
                        catalog.view.status, catalog.view.podcast_audio_status, catalog.view.loading);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        STOP.store(false, Ordering::Relaxed);
        for (index, (entity, feed, position, deny_pause)) in [
            ("media_player.slate_421", "https://press.example/listen/51.xml", 795, false),
            ("media_player.amber_816", "https://journal.example/rss/field-notes.xml", 1237, true),
        ].into_iter().enumerate() {
            let suffix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("podcast-scope-{}-{index}-{suffix}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            let episode = Item {
                uri: format!("https://audio-{index}.example/recordings/{}.mp3", index + 36),
                name: format!("Episode {}", index + 36),
                kind: "track".into(),
                metadata: super::super::podcast::Metadata {show_id: format!("rss:{feed}"), ..Default::default()},
                ..Default::default()
            };
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let origin = format!("http://{}", listener.local_addr().unwrap());
            let state = Arc::new(Mutex::new(Remote {
                account: format!("synthetic-{index}"), state: "idle", media: String::new(),
                deny_pause, seeks: Vec::new(), pauses: 0,
            }));
            let remote = Arc::clone(&state);
            let server_alive = Arc::new(AtomicBool::new(true));
            let run_server = Arc::clone(&server_alive);
            let server = std::thread::spawn(move || {
                while run_server.load(Ordering::Relaxed) && !stopped() {
                    let (mut socket, _) = match listener.accept() {
                        Ok(conn) => conn,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        Err(e) => panic!("{e}"),
                    };
                    socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let mut raw = Vec::new();
                    let mut byte = [0];
                    while !raw.ends_with(b"\r\n\r\n") {
                        socket.read_exact(&mut byte).unwrap();
                        raw.push(byte[0]);
                    }
                    let header = std::str::from_utf8(&raw).unwrap();
                    let size = header.lines().find_map(|line| line.strip_prefix("Content-Length: "))
                        .map(|length| length.parse().unwrap()).unwrap_or(0);
                    let mut body = vec![0; size];
                    socket.read_exact(&mut body).unwrap();
                    let mut remote = remote.lock().unwrap();
                    let authorized = header.lines().any(|line|
                        line.strip_prefix("Authorization: Bearer ") == Some(remote.account.as_str()));
                    let path = header.lines().next().unwrap().split_ascii_whitespace().nth(1).unwrap();
                    let (status, answer) = if !authorized {
                        (401, json!({}))
                    } else if path == format!("/api/states/{entity}") {
                        (200, json!({"state":remote.state, "attributes":{
                            "media_content_id":remote.media, "media_title":"A different display title",
                            "supported_features":2, "media_duration":3400, "media_position":25}}))
                    } else if path == "/api/services/music_assistant/play_media" {
                        let params: Value = serde_json::from_slice(&body).unwrap();
                        assert_eq!(params["entity_id"], entity);
                        remote.media = format!("builtin://track/{}", params["media_id"].as_str().unwrap());
                        remote.state = "playing";
                        (200, json!([]))
                    } else if path == "/api/services/media_player/media_seek" {
                        let params: Value = serde_json::from_slice(&body).unwrap();
                        assert_eq!(params["entity_id"], entity);
                        remote.seeks.push(params["seek_position"].as_u64().unwrap());
                        (500, json!({}))
                    } else if path == "/api/services/media_player/media_pause" {
                        let params: Value = serde_json::from_slice(&body).unwrap();
                        assert_eq!(params["entity_id"], entity);
                        if remote.deny_pause { (403, json!({})) } else {
                            remote.pauses += 1;
                            remote.state = "paused";
                            (200, json!([]))
                        }
                    } else { (200, json!({})) };
                    let answer = answer.to_string();
                    write!(socket, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                           answer.len()).unwrap();
                }
            });
            let token_file = dir.join("token");
            let login = |account: &str, refresh: &str| auth::save(&dir.join(auth::AUTH_FILE), &auth::Tokens {
                hass_url: origin.clone(), client_id: "http://device.example/".into(),
                access_token: account.into(), refresh_token: refresh.into(),
                expires_at: auth::now_secs() + 3600,
            }).unwrap();
            login(&state.lock().unwrap().account, "linked-a");
            let other_server = Auth::new("http://another-server.example:8123", &token_file, &dir);
            assert!(matches!(other_server.access_token(), Err(auth::TokenError::Refused(_))));
            let auth = Arc::new(Auth::new(&origin, &token_file, &dir));
            let link = spawn(origin.clone(), auth, Config {
                entity_id: entity.into(), config_entry_id: format!("entry-{index}-711"), ..Default::default()
            }, dir.clone(), stopped).unwrap();
            let commands = link.tx.clone();
            let mut catalog = Catalog::new(false, Some(link));
            catalog.podcast_state(&dir);
            assert!(catalog.view.podcast_favorite_uris.is_empty());
            assert!(catalog.take_local_podcast().is_none());
            let source = Item {
                uri: format!("podcast://rss:{feed}"), name: format!("Show {index}"),
                kind: "podcast".into(), ..Default::default()
            };
            crate::ui::podcast_library::Library::load(&dir).add_source(source.clone()).unwrap();
            catalog.podcast_state(&dir);
            assert_eq!(catalog.view.podcast_favorite_uris, [source.uri.clone()]);
            catalog.view.category = 1;
            catalog.view.rows = vec![episode.clone()];
            wait(&mut catalog, |c| c.view.player.available);

            let launch = |catalog: &mut Catalog| {
                catalog.action("play", 0);
                wait(catalog, |c| c.view.loading == 0 && c.view.podcast_audio_active && c.view.player.seekable());
            };
            let reject = |catalog: &mut Catalog| {
                catalog.action("podcast-seek", position);
                assert_eq!(catalog.view.podcast_audio_seek.as_ref().unwrap().target, position as u64);
                wait(catalog, |c| c.view.podcast_audio_recovery);
            };
            launch(&mut catalog);
            reject(&mut catalog);
            catalog.request_local_podcast();
            assert!(catalog.take_local_podcast().is_none());
            if deny_pause {
                wait(&mut catalog, |c| c.view.podcast_handoff_failed);
                assert!(catalog.take_local_podcast().is_none());
                state.lock().unwrap().deny_pause = false;
                catalog.request_local_podcast();
            }
            wait(&mut catalog, |c| !c.view.podcast_handoff_pending);
            let (recovered, target) = catalog.take_local_podcast().expect("confirmed handoff");
            assert_eq!((recovered.uri, target), (episode.uri.clone(), position as u64));
            assert!(catalog.take_local_podcast().is_none());
            assert_eq!(state.lock().unwrap().pauses, 1);

            launch(&mut catalog);
            reject(&mut catalog);
            state.lock().unwrap().media = "library://track/replacement".into();
            catalog.request_local_podcast();
            wait(&mut catalog, |c| !c.view.podcast_handoff_pending && !c.view.podcast_audio_recovery);
            assert!(catalog.take_local_podcast().is_none());
            assert_eq!(state.lock().unwrap().pauses, 1);

            launch(&mut catalog);
            reject(&mut catalog);
            let previous = catalog.view.player.account_revision;
            // Refreshing an access token preserves the linked account identity.
            state.lock().unwrap().account = format!("renewed-{index}");
            login(&state.lock().unwrap().account, "linked-a");
            commands.send(Command::Visible(true)).unwrap();
            catalog.request_local_podcast();
            wait(&mut catalog, |c| !c.view.podcast_handoff_pending);
            assert_eq!(catalog.take_local_podcast().unwrap().1, position as u64);
            assert_eq!(catalog.view.player.account_revision, previous);

            launch(&mut catalog);
            reject(&mut catalog);
            // The next account can see exactly the same player and content ID.
            state.lock().unwrap().account = format!("other-{index}");
            login(&state.lock().unwrap().account, "linked-b");
            catalog.request_local_podcast();
            wait(&mut catalog, |c| c.view.player.account_revision != previous);
            assert!(catalog.take_local_podcast().is_none());
            assert!(!catalog.view.podcast_audio_recovery);
            assert_eq!(catalog.view.podcast_favorite_uris, [source.uri.clone()]);
            assert_eq!(state.lock().unwrap().pauses, 2);
            assert_eq!(state.lock().unwrap().seeks, vec![position as u64; 4]);

            drop(catalog);
            let mut reopened = Catalog::new(false, None);
            reopened.podcast_state(&dir);
            assert!(reopened.take_local_podcast().is_none());
            assert_eq!(reopened.view.podcast_favorite_uris, [source.uri]);
            server_alive.store(false, Ordering::Relaxed);
            server.join().unwrap();
            std::fs::remove_dir_all(dir).unwrap();
        }
        STOP.store(true, Ordering::Relaxed);
        *REMOTE.lock().unwrap() = None;
    }
    #[test]
    fn real_http_payloads_use_existing_login_and_the_configured_player() {
        use std::{
            io::{Read, Write},
            net::TcpListener,
        };
        let dir = std::env::temp_dir().join(format!("catalog-http-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_file = dir.join("token");
        std::fs::write(&token_file, "test-token").unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let task = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for _ in 0..8 {
                let (mut sock, _) = server.accept().unwrap();
                sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut raw = Vec::new();
                let mut byte = [0; 1];
                while !raw.ends_with(b"\r\n\r\n") {
                    sock.read_exact(&mut byte).unwrap();
                    raw.push(byte[0]);
                }
                let head = String::from_utf8(raw).unwrap();
                assert!(head.contains("Authorization: Bearer test-token"));
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .unwrap_or("0")
                    .parse()
                    .unwrap();
                let mut body = vec![0; len];
                sock.read_exact(&mut body).unwrap();
                requests.push((
                    head.lines().next().unwrap().to_string(),
                    if body.is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_slice::<Value>(&body).unwrap()
                    },
                ));
                let answer = if head.starts_with("GET /api/services ") {
                    r#"[{"domain":"music_assistant","services":{"get_library":{}}}]"#
                } else if head.starts_with("GET /api/states/") {
                    r#"{"state":"idle","attributes":{"volume_level":0.2}}"#
                } else {
                    r#"{"service_response":{"items":[]}}"#
                };
                write!(
                    sock,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    answer.len(),
                    answer
                )
                .unwrap();
            }
            requests
        });
        let client = Client {
            auth: Arc::new(Auth::new(&url, &token_file, &dir)),
            url,
            cfg: Config {
                entity_id: "media_player.test".into(),
                config_entry_id: "test-entry".into(),
                ..Default::default()
            },
        };
        let mut q = Query {
            generation: 0,
            category: 0,
            offset: 16,
            text: String::new(),
        };
        client.browse(&q).unwrap();
        q.text = "jazz".into();
        client.browse(&q).unwrap();
        client
            .control(
                Command::Play(Item {
                    uri: "library://radio/3".into(),
                    kind: "radio".into(),
                    ..Default::default()
                }),
                &Player::default(),
            )
            .unwrap();
        client
            .control(
                Command::Volume(10),
                &Player {
                    volume: 97,
                    ..Default::default()
                },
            )
            .unwrap();
        let diagnostics = client.diagnostics();
        assert_eq!(diagnostics.login, Some(true));
        assert_eq!(diagnostics.integration, Some(true));
        assert_eq!(diagnostics.catalog, Some(true));
        assert_eq!(diagnostics.player, Some(true));
        let r = task.join().unwrap();
        assert!(r[0].0.contains("get_library?return_response"));
        assert_eq!(r[0].1["offset"], 16);
        assert!(r[1].0.contains("/search?return_response"));
        assert_eq!(r[1].1["name"], "jazz");
        assert_eq!(r[2].1["entity_id"], "media_player.test");
        assert_eq!(r[2].1["media_id"], "library://radio/3");
        assert_eq!(r[3].1["volume_level"], 1.0);
        assert!(r[4].0.starts_with("GET /api/ "));
        assert!(r[5].0.starts_with("GET /api/services "));
        assert!(r[6].0.contains("get_library?return_response"));
        assert_eq!(r[6].1["limit"], 1);
        assert!(r[7].0.starts_with("GET /api/states/media_player.test "));
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn radio_search_uses_singular_key_and_paginates_without_repeating() {
        let list = (0..20)
            .map(|i| json!({"uri":format!("library://radio/{i}"),"name":format!("Radio {i}")}))
            .collect::<Vec<_>>();
        let q = Query {
            generation: 0,
            category: 0,
            offset: 8,
            text: "radio".into(),
        };
        let (rows, more) = parse_page(&json!({"service_response":{"radio":list}}), &q);
        assert_eq!(rows[0].name, "Radio 8");
        assert_eq!(rows.len(), 8);
        assert!(more);
    }
    #[test]
    fn bounded_pages_and_library_offsets() {
        let q = Query {
            generation: 3,
            category: 3,
            offset: 16,
            text: String::new(),
        };
        assert_eq!(library_data("entry", &q)["offset"], 16);
        assert_eq!(library_data("entry", &q)["limit"], 9);
        let list = (0..12)
            .map(|i| json!({"uri":format!("library://album/{i}"),"name":format!("Album {i}")}))
            .collect::<Vec<_>>();
        let (rows, more) = parse_page(&json!({"service_response":{"items":list}}), &q);
        assert_eq!(rows.len(), 8);
        assert!(more);
        assert_eq!(rows[0].kind, "album");
    }
    #[test]
    fn search_response_and_unavailable_filter() {
        let q = Query {
            generation: 0,
            category: 4,
            offset: 0,
            text: "song".into(),
        };
        let (rows, more) = parse_page(
            &json!({"service_response":{"tracks":[{"uri":"x://track/1","name":"Song","artists":[{"name":"Artist"}]},{"uri":"x://track/2","name":"Unavailable","available":false}]}}),
            &q,
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].detail, "Artist");
        assert!(!more);
        assert_eq!(parse_page(&json!({}), &q).0.len(), 0);
    }
    #[test]
    fn player_off_is_available_and_volume_is_bounded() {
        let p = parse_player(&json!({"state":"off","attributes":{"volume_level":1.7}}));
        assert!(p.available);
        assert!(!p.playing);
        assert!(!p.powered);
        assert!(!p.volume_known);
        assert_eq!(p.volume, 100);
        let idle = parse_player(&json!({"state":"idle","attributes":{"volume_level":0.4}}));
        assert!(idle.powered && idle.volume_known);
        for state in ["off", "unknown", "unavailable"] {
            let p = parse_player(&json!({"state":state,"attributes":{}}));
            assert!(!p.powered && !p.volume_known);
        }
        for value in [json!(null), json!(-0.1), json!(1.1), json!("0.4")] {
            assert!(
                !parse_player(&json!({"state":"idle","attributes":{"volume_level":value}}))
                    .volume_known
            );
        }
        assert!(!parse_player(&json!({"state":"unavailable"})).available);
    }
}
