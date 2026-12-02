// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The native catalog controller. Only one bounded page lives on the device.
use crate::ha::music::{Command, Event, Item, KINDS, Link, PAGE_SIZE, Player, Query, YoutubeMusic, MaintenanceStatus, MaintenanceView};
use crate::ha::podcast::{self, show_id, show_uri};
use crate::podcast_video::Seek;
use std::time::{Duration, Instant};
use std::sync::{Arc, atomic::{AtomicU64, Ordering}, mpsc};

const RECENT_PAGE_SIZE: usize = 6;
#[derive(Default, Clone)]
pub struct View {
    pub rows: Vec<Item>,
    pub category: i32,
    pub page: String,
    pub status: String,
    pub busy: bool,
    pub loading: i32,
    pub loading_title: String,
    pub checks: Vec<super::HaLine>,
    pub check_busy: bool,
    pub connection: String,
    pub badge: i32,
    pub receiver_enabled: bool,
    pub receiver_available: bool,
    pub youtube_music: YoutubeMusic,
    pub youtube_maintenance: MaintenanceView,
    pub youtube_video: bool,
    pub youtube_video_available: bool,
    pub youtube_music_busy: bool,
    pub previous: bool,
    pub next: bool,
    pub query: String,
    pub player: Player,
    pub italian: bool,
    pub podcast_genre: i32,
    pub podcast_title: String,
    pub podcast_metadata: crate::ha::podcast::Metadata,
    pub podcast_favourites: bool,
    pub podcast_recent: bool,
    pub podcast_videos: bool,
    pub podcast_sources: Vec<Item>,
    pub podcast_preferences: podcast::Preferences,
    pub podcast_catalog_status: String,
    pub podcast_catalog_busy: bool,
    pub podcast_import_busy: bool,
    pub podcast_import_status: String,
    pub podcast_refreshing: bool,
    pub podcast_favourite: bool,
    pub podcast_external: bool,
    pub podcast_error:bool,
    pub podcast_audio_active: bool,
    pub podcast_audio_seek: Option<PendingSeek>,
    pub podcast_audio_recovery: bool,
    pub podcast_handoff_pending: bool,
    pub podcast_handoff_failed: bool,
    pub podcast_audio_status: String,
    pub podcast_local_player: Option<super::podcast_video::View>,
    pub podcast_music_assistant: bool,
    pub podcast_local_available: bool,
    pub podcast_favorite_uris:Vec<String>,
    pub radio_skin: i32,
    pub radio_night: bool,
    pub radio_list: bool,
    pub radio_genres: bool,
    pub radio_mode: i32,
    pub radio_cursor: i32,
    pub radio_dial_cursor: i32,
    pub radio_station: String,
    pub radio_detail: String,
    pub radio_position: String,
}
#[derive(Clone)]
pub struct PendingSeek {
    pub target: u64,
    pub duration: u64,
    request: u64,
    media_id: String,
    previous_anchor: Option<(u64, Option<i64>)>,
    acknowledged: bool,
    started: Instant,
}

impl PendingSeek {
    fn confirmed(&self, player: &Player) -> bool {
        self.acknowledged && player.session && player.media_id == self.media_id
            && player.position_anchor != self.previous_anchor
            && player.position_anchor.is_some_and(|(anchor, _)| anchor.abs_diff(self.target) <= 3)
    }
}

fn same_playback_uri(media_id: &str, uri: &str) -> bool {
    !media_id.is_empty() && (media_id == uri || media_id.strip_prefix("builtin://track/") == Some(uri)
        || crate::ha::music::youtube_video_id(uri).is_some_and(|id|
            crate::ha::music::youtube_video_id(media_id) == Some(id)))
}

pub struct Catalog {
    pub view: View,
    link: Option<Link>,
    generation: u64,
    offset: usize,
    loaded: bool,
    unified_volume: bool,
    volume_sync: crate::playback::VolumeStatus,
    remote_volume: Option<(u64, u8)>,
    pending_play: Option<(Item, std::time::Instant, bool, Player)>,
    podcast_audio_id: String,
    podcast_seek_request: u64,
    podcast_seek_error: bool,
    podcast_audio_item: Option<Item>,
    podcast_recovery_target: Option<u64>,
    podcast_handoff: Option<(u64, Instant)>,
    podcast_local_resume: Option<(Item, u64)>,
    diagnostics: Option<crate::ha::music::Diagnostics>,
    checked_at: Option<std::time::Instant>,
    check_requested: Option<std::time::Instant>,
    receiver: Option<bool>,
    connected: bool,
    library:super::podcast_library::Library,
    local_podcast: (mpsc::Sender<Event>, mpsc::Receiver<Event>),
    local_podcast_generation: Arc<AtomicU64>,
    pending_import: Option<mpsc::Receiver<Result<Item, &'static str>>>,
    pending_catalog: Option<mpsc::Receiver<Result<podcast::CustomCatalog, &'static str>>>,
    podcast_settings: Option<crate::settings::Settings>,
    language: String,
    catalog_visible: bool,
    video_refresh_at: Option<std::time::Instant>,
    podcast_feed: String,
    recent_episodes: Vec<Item>,
    youtube_recent: Vec<Item>,
    youtube_recent_status: RecentStatus,
    recent_status: RecentStatus,
    recent_limit_changed: bool,
    catalogue_refresh_at: Option<Instant>,
    catalogue_retry_pending: bool,
    podcast_parent: Option<(Vec<Item>, String, String, usize, bool)>,
    radio_tag: String,
    radio_auto_play: bool,
    radio_wrap: bool,
    radio_pending_tune: i32,
}
#[derive(Clone, Copy, Default)]
enum RecentStatus {
    #[default]
    Idle,
    Refreshing,
    Incomplete,
}
impl Catalog {
    pub fn direct_audio(&self, index: i32, prefer_remote: bool, available: bool) -> Option<Item> {
        if prefer_remote || !available || self.view.category != podcast::CATEGORY
            || self.view.busy || self.view.loading == 1
        {
            return None;
        }
        self.view.rows.get(usize::try_from(index).ok()?).filter(|item| {
            item.kind == "track" && !item.metadata.show_id.is_empty()
                && crate::podcast_video::valid_url(&item.uri)
        }).cloned()
    }

    pub fn new(italian: bool, link: Option<Link>) -> Self {
        let unified_volume = link.as_ref().is_some_and(|l| l.unified_volume);
        let mut this = Self {
            unified_volume,
            volume_sync: Default::default(),
            remote_volume: None,
            pending_play: None,
            podcast_audio_id: String::new(),
            podcast_seek_request: 0,
            podcast_seek_error: false,
            podcast_audio_item: None,
            podcast_recovery_target: None,
            podcast_handoff: None,
            podcast_local_resume: None,
            diagnostics: None,
            checked_at: None,
            check_requested: None,
            receiver: None,
            connected: false,
            library:Default::default(),
            local_podcast: mpsc::channel(),
            local_podcast_generation: Arc::default(),
            pending_import: None,
            pending_catalog: None,
            podcast_settings: None,
            language: if italian { "it" } else { "en" }.into(),
            catalog_visible: false,
            video_refresh_at: None,
            podcast_feed: String::new(),
            recent_episodes: Vec::new(),
            youtube_recent: Vec::new(),
            youtube_recent_status: RecentStatus::Idle,
            recent_status: RecentStatus::Idle,
            recent_limit_changed: false,
            catalogue_refresh_at: None,
            catalogue_retry_pending: false,
            podcast_parent: None,
            radio_tag: String::new(),
            radio_auto_play: false,
            radio_wrap: false,
            radio_pending_tune: 0,
            view: View {
                italian,
                ..Default::default()
            },
            link,
            generation: 0,
            offset: 0,
            loaded: false,
        };
        this.view.status = this
            .text(
                "Apri una categoria per vedere la tua musica",
                "Choose a category to browse your music",
            )
            .into();
        this.update_checks();
        this.refresh_radio();
        this
    }
    pub fn podcast_state(&mut self,state:&std::path::Path) {
        self.generation += 1;
        self.library = super::podcast_library::Library::load(state);
        let settings = crate::settings::Settings::in_dir(state);
        self.view.podcast_preferences = settings.podcast_preferences(&self.language);
        self.view.youtube_video = settings.youtube_podcast_video();
        self.view.youtube_video_available = crate::podcast_video::youtube_available();
        self.view.podcast_catalog_status.clear();
        self.view.podcast_catalog_busy = false;
        self.pending_catalog = None;
        self.podcast_settings = Some(settings);
        self.recent_episodes.clear();
        self.youtube_recent.clear();
        self.youtube_recent_status = RecentStatus::Idle;
        self.recent_status = RecentStatus::Idle;
        self.recent_limit_changed = false;
        self.catalogue_refresh_at = None;
        self.catalogue_retry_pending = false;
        self.refresh_favorites();
    }
    fn catalog_status(&mut self, error: &'static str) {
        self.view.podcast_catalog_status = match error {
            "added" => self.text("Catalogo aggiunto.", "Catalogue added."),
            "duplicate" => self.text("Questo catalogo è già presente.", "This catalogue is already added."),
            "invalid" => self.text("Indirizzo o formato del catalogo non valido.", "Invalid catalogue address or format."),
            "denied" => self.text("Il catalogo richiede l’accesso o ha negato la richiesta.", "The catalogue requires sign-in or denied the request."),
            "limit" => self.text("Puoi aggiungere fino a 8 cataloghi.", "You can add up to 8 catalogues."),
            "storage" => self.text("Impossibile salvare le impostazioni podcast.", "Could not save podcast settings."),
            _ => self.text("Il catalogo non risponde. Riprova.", "The catalogue could not be reached. Try again."),
        }.into();
    }

    fn save_podcast_preferences(&mut self, preferences: podcast::Preferences) -> bool {
        let Some(settings) = &self.podcast_settings else {
            self.catalog_status("storage");
            return false;
        };
        if let Err(error) = settings.save_podcast_preferences(&preferences) {
            log::warn!("saving podcast discovery preferences: {error}");
            self.catalog_status("storage");
            return false;
        }
        self.view.podcast_catalog_status.clear();
        let recent_changed = self.view.podcast_preferences.recent_limit != preferences.recent_limit;
        if recent_changed {
            self.recent_episodes.truncate(preferences.recent_limit);
            self.youtube_recent.truncate(preferences.recent_limit);
            self.recent_limit_changed = true;
        }
        self.view.podcast_preferences = preferences;
        self.catalogue_refresh_at = None;
        self.catalogue_retry_pending = false;
        self.video_refresh_at = None;
        if (self.on_recent() && recent_changed) || self.on_discovery_shelf() {
            self.loaded = false;
            self.view.busy = false;
            self.offset = 0;
            self.generation += 1;
            self.local_podcast_generation.store(self.generation, Ordering::Release);
        }
        true
    }

    pub fn toggle_youtube_video(&mut self) {
        let Some(settings) = &self.podcast_settings else { return; };
        if !self.view.youtube_video_available { return; }
        let enabled = !self.view.youtube_video;
        if settings.save_youtube_podcast_video(enabled).is_ok() {
            self.view.youtube_video = enabled;
        }
    }
    pub fn podcast_preference_action(&mut self, action: &str, index: i32) {
        let mut preferences = self.view.podcast_preferences.clone();
        match (action, index) {
            ("podcast-catalog-toggle", 0) => preferences.apple = !preferences.apple,
            ("podcast-catalog-toggle", 1) => preferences.podcast_index = !preferences.podcast_index,
            ("podcast-catalog-toggle", 2) => preferences.gpodder = !preferences.gpodder,
            ("podcast-catalog-toggle", 3) => preferences.peertube = !preferences.peertube,
            ("podcast-catalog-toggle", index) if index >= 4 => {
                let Some(catalog) = preferences.custom.get_mut(index as usize - 4) else { return };
                catalog.enabled = !catalog.enabled;
            }
            ("podcast-catalog-remove", index) if index >= 0 && (index as usize) < preferences.custom.len() => {
                preferences.custom.remove(index as usize);
            }
            ("podcast-language", 0..=2) => preferences.language = ["it", "en", "all"][index as usize].into(),
            ("podcast-recent-limit", 10 | 24 | 40) => preferences.recent_limit = index as usize,
            _ => return,
        }
        if preferences != self.view.podcast_preferences {
            self.save_podcast_preferences(preferences);
        }
    }

    pub fn add_podcast_catalog(&mut self, url: &str, gpodder: bool) {
        if self.pending_catalog.is_some() { return; }
        if self.view.podcast_preferences.custom.len() >= podcast::MAX_CUSTOM_CATALOGS {
            self.catalog_status("limit");
            return;
        }
        let url = url.trim();
        if !crate::podcast_video::valid_url(url) {
            self.catalog_status("invalid");
            return;
        }
        let (tx, rx) = mpsc::channel();
        let url = url.to_owned();
        let format = if gpodder { podcast::CatalogFormat::Gpodder } else { podcast::CatalogFormat::Opml };
        if std::thread::Builder::new().name("podcast-catalog-check".into()).spawn(move || {
            let _ = tx.send(podcast::check_catalog(&url, format));
        }).is_err() {
            self.catalog_status("connection");
            return;
        }
        self.view.podcast_catalog_busy = true;
        self.view.podcast_catalog_status = self.text("Verifico il catalogo…", "Checking catalogue…").into();
        self.pending_catalog = Some(rx);
    }

    fn poll_podcast_catalog(&mut self) -> bool {
        let result = match self.pending_catalog.as_ref().map(mpsc::Receiver::try_recv) {
            Some(Ok(result)) => result,
            Some(Err(mpsc::TryRecvError::Disconnected)) => Err("connection"),
            _ => return false,
        };
        self.pending_catalog = None;
        self.view.podcast_catalog_busy = false;
        match result {
            Err(error) => self.catalog_status(error),
            Ok(catalog) => {
                let mut preferences = self.view.podcast_preferences.clone();
                if preferences.custom.iter().any(|saved| saved.url == catalog.url && saved.format == catalog.format) {
                    self.catalog_status("duplicate");
                } else {
                    preferences.custom.push(catalog);
                    if self.save_podcast_preferences(preferences) {
                        self.catalog_status("added");
                    }
                }
            }
        }
        true
    }

    fn refresh_favorites(&mut self) {
        self.view.podcast_favorite_uris=self.library.favorites().map(|r|r.uri.clone()).collect();
        self.view.podcast_favourite=self.library.contains(&self.open_show_uri());
        self.view.podcast_external = crate::ha::music::youtube_show(&self.podcast_feed);
        self.view.podcast_sources = self.library.sources().to_vec();
    }
    pub fn set_locale(&mut self, language: &str) {
        if self.language != language {
            self.language = language.into();
            if let Some(settings) = &self.podcast_settings {
                self.view.podcast_preferences = settings.podcast_preferences(language);
            }
            self.view.italian = language == "it";
            self.loaded = false;
            self.view.busy = false;
            self.offset = 0;
            self.generation += 1;
            self.local_podcast_generation.store(self.generation, Ordering::Release);
        }
    }
    pub fn add_podcast_source(&mut self, url: &str, video_only: bool) {
        if self.pending_import.is_some() { return; }
        let url = url.trim();
        if !crate::podcast_video::valid_url(url) {
            self.podcast_import_status(Err("invalid"));
            return;
        }
        let (tx, rx) = mpsc::channel();
        let url = url.to_owned();
        if std::thread::Builder::new().name("podcast-import".into()).spawn(move || {
            let _ = tx.send(podcast::import_feed(&url, video_only));
        }).is_err() {
            self.podcast_import_status(Err("connection"));
            return;
        }
        self.view.podcast_import_busy = true;
        self.view.podcast_import_status = self.text("Verifico il feed…", "Checking feed…").into();
        self.pending_import = Some(rx);
    }
    fn podcast_import_status(&mut self, result: Result<(), &'static str>) {
        self.view.podcast_import_status = match result {
            Ok(()) => self.text("Feed aggiunto.", "Feed added."),
            Err("duplicate") => self.text("Questa sorgente è già presente.", "This source is already added."),
            Err("limit") => self.text("Puoi salvare fino a 32 sorgenti.", "You can save up to 32 sources."),
            Err("invalid") => self.text("Inserisci un feed RSS pubblico.", "Enter a public RSS feed."),
            Err("denied") => self.text("Il server richiede l’accesso o ha negato la richiesta.", "The server requires sign-in or denied the request."),
            Err("no-video") => self.text("Il feed non contiene video compatibili.", "This feed has no compatible video episodes."),
            Err("media-unavailable") => self.text("Non riesco a leggere il video di questo feed. Riprova.", "Could not read this feed’s video. Try again."),
            Err("storage") => self.text("Impossibile salvare le fonti podcast.", "Could not save podcast sources."),
            _ => self.text("Il feed non risponde. Riprova.", "The feed could not be reached. Try again."),
        }.into();
    }
    fn podcast_source_changed(&mut self, removed: Option<&str>) {
        if removed == Some(self.podcast_feed.as_str()) {
            self.generation += 1;
            self.podcast_feed.clear();
            self.podcast_parent = None;
            self.view.podcast_title.clear();
            self.view.podcast_metadata = Default::default();
            self.view.query.clear();
            self.view.busy = false;
            self.offset = 0;
        }
        self.recent_episodes.clear();
        self.youtube_recent.clear();
        self.youtube_recent_status = RecentStatus::Idle;
        self.recent_status = RecentStatus::Idle;
        self.loaded = false;
        self.refresh_favorites();
        if self.on_recent() { self.refresh_recent(false); }
        else if self.on_video_shelf() { self.browse(); }
        else if self.view.category == podcast::CATEGORY && self.podcast_feed.is_empty()
            && self.view.podcast_favourites {
            self.local_podcast_page();
        }
    }
    fn poll_podcast_import(&mut self) -> bool {
        let Some(rx) = &self.pending_import else { return false; };
        let result = match rx.try_recv() {
            Ok(result) => result.and_then(|item| self.library.add_source(item)),
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(mpsc::TryRecvError::Disconnected) => Err("connection"),
        };
        self.pending_import = None;
        self.view.podcast_import_busy = false;
        if result.is_ok() { self.podcast_source_changed(None); }
        self.podcast_import_status(result);
        true
    }
    fn send_podcast(&mut self, query: podcast::Query) -> bool {
        if self.link.is_some() { return self.send(Command::Podcast(query)); }
        let tx = self.local_podcast.0.clone();
        let latest = self.local_podcast_generation.clone();
        latest.store(query.generation, Ordering::Release);
        std::thread::Builder::new().name("local-podcast".into()).spawn(move || {
            podcast::browse_stream(&query, &latest, |result, pending, partial| {
                let _ = tx.send(Event::PodcastPage(query.generation, result, pending, partial));
            });
        }).is_ok()
    }
    fn on_recent(&self) -> bool {
        self.view.category == crate::ha::podcast::CATEGORY && self.view.podcast_recent
    }
    fn on_discovery_shelf(&self) -> bool {
        self.view.category == podcast::CATEGORY && self.podcast_feed.is_empty()
            && !self.view.podcast_favourites && !self.on_recent()
    }
    fn on_video_shelf(&self) -> bool {
        self.view.category == crate::ha::podcast::CATEGORY && self.view.podcast_videos && self.podcast_feed.is_empty()
    }
    fn page_size(&self) -> usize {
        if self.on_recent() { RECENT_PAGE_SIZE } else { PAGE_SIZE }
    }
    fn open_show_uri(&self) -> String {
        if crate::ha::music::youtube_show(&self.podcast_feed) {
            self.podcast_feed.clone()
        } else {
            show_uri(&self.podcast_feed)
        }
    }
    fn local_podcast_page(&mut self) {
        let recent = self.on_recent();
        let mut releases = Vec::new();
        let source: Vec<_> = if recent {
            releases.extend(self.recent_episodes.iter().chain(&self.youtube_recent).cloned());
            crate::ha::music::sort_releases(&mut releases);
            releases.truncate(self.view.podcast_preferences.recent_limit);
            releases.iter().collect()
        } else { self.library.favorites().collect() };
        let recent_status = if matches!(self.recent_status, RecentStatus::Refreshing)
            || matches!(self.youtube_recent_status, RecentStatus::Refreshing) {
            RecentStatus::Refreshing
        } else if matches!(self.recent_status, RecentStatus::Incomplete)
            || matches!(self.youtube_recent_status, RecentStatus::Incomplete) {
            RecentStatus::Incomplete
        } else { RecentStatus::Idle };
        let text = self.view.query.to_lowercase();
        let rows: Vec<_> = source.iter().copied().filter(|row| {
            let label = format!("{} {} {}", row.name, row.detail, row.metadata.publisher).to_lowercase();
            text.split_whitespace().all(|word| label.contains(word))
        }).collect();
        let size = self.page_size();
        if self.offset >= rows.len() {
            self.offset = rows.len().saturating_sub(1) / size * size;
        }
        self.view.rows = rows.iter().skip(self.offset).take(size).map(|row| (*row).clone()).collect();
        self.view.previous = self.offset > 0;
        self.view.next = rows.len() > self.offset + size;
        self.view.page = if recent {
            format!("{} / {}", self.offset / size + 1, rows.len().div_ceil(size).max(1))
        } else {
            (self.offset / size + 1).to_string()
        };
        self.view.podcast_refreshing = recent && matches!(recent_status, RecentStatus::Refreshing);
        self.view.busy = self.view.podcast_refreshing && source.is_empty();
        self.view.podcast_error = !self.library.available();
        self.view.status = if self.view.podcast_error {
            self.text("Preferiti non disponibili · file da verificare", "Favorites unavailable · check saved file")
        } else if self.library.favorites().next().is_none() {
            self.text("Nessun preferito · aggiungilo con il cuore", "No favorites · use the heart to add one")
        } else if recent && matches!(recent_status, RecentStatus::Refreshing) {
            self.text("Cerco le ultime uscite…", "Checking for the latest episodes…")
        } else if recent && matches!(recent_status, RecentStatus::Incomplete) && source.is_empty() {
            self.text("Impossibile caricare gli episodi · riprova", "Could not load episodes · retry")
        } else if rows.is_empty() && !text.is_empty() {
            self.text("Nessun risultato", "No matching results")
        } else if recent && matches!(recent_status, RecentStatus::Incomplete) {
            self.text("Alcuni podcast non sono aggiornati", "Some podcasts could not be refreshed")
        } else if recent && source.is_empty() {
            self.text("Nessun episodio con una data di uscita", "No episodes with a release date")
        } else {
            ""
        }.into();
        self.refresh_favorites();
    }
    fn refresh_recent(&mut self, force: bool) {
        self.recent_limit_changed = false;
        self.generation += 1;
        let ids: Vec<_> = self.library.rows().iter()
            .filter_map(|row| show_id(&row.uri).map(String::from))
            .collect();
        let youtube = self.library.account().filter(|_| !self.library.youtube_rows().is_empty())
            .map(|account| (account.clone(), self.library.youtube_rows().iter()
                .map(|row| row.uri.clone()).collect()));
        self.recent_status = if ids.is_empty() { RecentStatus::Idle } else { RecentStatus::Refreshing };
        self.youtube_recent_status = if youtube.is_none() { RecentStatus::Idle } else { RecentStatus::Refreshing };
        if (!ids.is_empty() || youtube.is_some()) && !self.send_podcast(podcast::Query {
            generation: self.generation, offset: 0, text: String::new(),
            genre: 0, feed: String::new(), ids, recent: true, youtube, force, video: false,
            language: self.language.clone(), preferences: self.view.podcast_preferences.clone(),
        }) {
            self.recent_status = RecentStatus::Incomplete;
            self.youtube_recent_status = RecentStatus::Idle;
        }
        self.local_podcast_page();
    }
    fn text(&self, it: &'static str, en: &'static str) -> &'static str {
        if self.view.italian { it } else { en }
    }
    fn send(&mut self, cmd: Command) -> bool {
        if let Some(link) = &self.link {
            if link.tx.try_send(cmd).is_ok() {
                return true;
            }
            self.view.status = self
                .text(
                    "Attendi un momento e riprova",
                    "Please wait a moment and retry",
                )
                .into();
        } else {
            self.view.status = self
                .text(
                    "Collega Music Assistant nelle impostazioni del dispositivo",
                    "Configure Music Assistant on this device",
                )
                .into();
        }
        false
    }
    pub fn local_volume(&mut self, p: u8) {
        if !self.unified_volume {
            return;
        }
        self.view.player.volume = p as i32;
        self.remote_volume = None;
        crate::ha::music::publish_volume(p);
        if matches!(self.volume_sync, crate::playback::VolumeStatus::Synced(v) if v != p) {
            self.volume_sync = crate::playback::VolumeStatus::Syncing;
        }
        self.update_checks();
    }
    pub fn take_remote_volume(&mut self) -> Option<u8> {
        self.remote_volume.take()
            .filter(|(revision, _)| *revision == crate::ha::music::volume_snapshot())
            .map(|(_, volume)| volume)
    }
    pub fn cancel_radio_autoplay(&mut self) {
        self.radio_auto_play = false;
    }
    pub fn unified_volume(&self) -> bool {
        self.unified_volume
    }
    pub fn visible(&mut self, on: bool) {
        let opening = on && !self.catalog_visible;
        self.catalog_visible = on;
        if !on {
            self.cancel_podcast_handoff();
        }
        self.send(Command::Visible(on));
        if on && self.on_recent() && self.recent_limit_changed {
            self.refresh_recent(false);
        } else if on && !self.view.busy && !self.loaded && !self.on_recent() {
            self.browse();
        } else if opening && !self.view.busy && self.on_discovery_shelf()
            && self.catalogue_refresh_at.is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.browse_with_cache(true);
        }
    }
    fn browse(&mut self) {
        self.browse_with_cache(false);
    }
    fn browse_with_cache(&mut self, preserve_rows: bool) {
        if self.on_recent() {
            self.local_podcast_page();
            return;
        }
        self.generation += 1;
        if self.view.category == 1 && self.view.podcast_favourites && self.podcast_feed.is_empty() {
            self.local_podcast_page();
            let ids=self.view.rows.iter().filter_map(|r|show_id(&r.uri).map(String::from)).collect::<Vec<_>>();
            if !ids.is_empty() {
                self.send_podcast(podcast::Query {
                    generation: self.generation, offset: 0, text: String::new(),
                    genre: 0, feed: String::new(), ids, recent: false, youtube: None, force: false, video: false, language: self.language.clone(), preferences: self.view.podcast_preferences.clone(),
                });
            }
            return;
        }
        self.catalogue_refresh_at = None;
        self.catalogue_retry_pending = false;
        self.view.podcast_error = false;
        if !preserve_rows {
            self.view.rows.clear();
            self.view.next = false;
        }
        self.view.previous = self.offset > 0;
        self.view.page = format!("{}", self.offset / PAGE_SIZE + 1);
        let q = Query {
            generation: self.generation,
            category: self.view.category as usize,
            offset: self.offset,
            text: self.view.query.trim().into(),
        };
        self.view.busy = if self.view.category == crate::ha::podcast::CATEGORY {
            let video = self.on_video_shelf();
            if self.podcast_feed.is_empty() {
                let prefs = &self.view.podcast_preferences;
                let remote_search = !video && self.view.podcast_genre == 0 && !q.text.is_empty()
                    && self.link.is_some();
                let reason = if !remote_search && !prefs.has_directories(video) && (!video || self.library.sources().is_empty()) {
                    Some(self.text("Nessun catalogo attivo", "No active catalogues"))
                } else if !video && self.view.podcast_genre == 0 && q.text.is_empty()
                    && !prefs.apple && !prefs.gpodder && !prefs.custom.iter().any(|catalog| catalog.enabled) {
                    Some(self.text("Cerca un titolo in Podcast Index", "Search for a title in Podcast Index"))
                } else if !video && self.view.podcast_genre != 0 && !prefs.apple {
                    Some(self.text("Gli argomenti sono disponibili con Apple Podcasts", "Topics are available with Apple Podcasts"))
                } else {
                    None
                };
                if let Some(reason) = reason {
                    self.view.status = reason.into();
                    self.view.busy = false;
                    self.view.next = false;
                    self.loaded = true;
                    return;
                }
            }
            let ids = if video {
                self.video_refresh_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(75));
                self.library.sources().iter().filter_map(|item| show_id(&item.uri).map(String::from)).collect()
            } else {
                Vec::new()
            };
            self.send_podcast(podcast::Query {
                generation: q.generation, offset: q.offset, text: q.text,
                genre: self.view.podcast_genre as usize, feed: self.podcast_feed.clone(), ids,
                recent: false, youtube: None, force: false, video, language: self.language.clone(), preferences: self.view.podcast_preferences.clone(),
            })
        } else if self.view.category == 0 && q.text.is_empty() && self.view.radio_mode > 0
        {
            self.send(Command::Radio(crate::ha::radio::Query {
                generation: q.generation,
                mode: self.view.radio_mode as usize,
                offset: q.offset,
                tag: self.radio_tag.clone(),
            }))
        } else {
            self.send(Command::Browse(q))
        };
        if self.view.busy {
            self.view.status = self.text("Caricamento…", "Loading…").into();
        }
    }
    pub fn edit(&mut self, key: &str) {
        match key {
            "backspace" => {
                self.view.query.pop();
            }
            "clear" => self.view.query.clear(),
            _ if self.view.query.chars().count() < 96 => self.view.query.push_str(key),
            _ => {}
        }
    }
    pub fn action(&mut self, action: &str, index: i32) {
        if matches!(
            action,
            "search" | "category" | "transport" | "play" | "tune-play" | "radio-genre" | "page"
        ) {
            self.radio_auto_play = false;
        }
        if matches!(action, "search" | "category" | "radio-mode" | "radio-genre") {
            self.radio_wrap = false;
            self.radio_pending_tune = 0;
        }
        match action {
            "podcast-source-remove" if !self.view.podcast_import_busy && index >= 0 => {
                let removed = self.library.sources().get(index as usize)
                    .and_then(|item| show_id(&item.uri)).map(str::to_owned);
                let result = self.library.remove_source(index as usize);
                if result.is_ok() {
                    self.podcast_source_changed(removed.as_deref());
                    self.view.podcast_import_status = self.text("Feed rimosso.", "Feed removed.").into();
                } else { self.podcast_import_status(result); }
            }
            "podcast-shelf" if self.view.category == 1 && self.podcast_feed.is_empty() && (0..=3).contains(&index) => {
                self.view.podcast_favourites = index == 1;
                self.view.podcast_recent = index == 2;
                self.view.podcast_videos = index == 3;
                self.view.podcast_genre = 0;
                self.view.query.clear();
                self.offset = 0;
                if self.on_recent() { self.refresh_recent(false); } else { self.browse(); }
            }
            "podcast-refresh" if self.on_recent() && !self.view.podcast_refreshing => {
                self.refresh_recent(true);
            }
            "podcast-favorite" if self.view.category == 1 && !self.on_recent() => {
                let item=if self.podcast_feed.is_empty() {self.view.rows.get(index as usize).cloned()}
                else {Some(Item {uri:self.open_show_uri(),name:self.view.podcast_title.clone(),kind:"podcast".into(),detail:if self.view.podcast_external {"YouTube Music (Free)".into()} else {String::new()},metadata:self.view.podcast_metadata.clone(),..Default::default()})};
                if let Some(item)=item.filter(|item| show_id(&item.uri).is_some() || crate::ha::music::youtube_show(&item.uri)) {
                    if self.library.toggle(item).is_err() {self.view.podcast_error=true;self.view.status=self.text("Impossibile salvare i preferiti","Could not save favorites").into();}
                    else {
                        self.recent_episodes.clear();
                        self.youtube_recent.clear();
                        self.youtube_recent_status = RecentStatus::Idle;
                        if self.view.podcast_favourites && self.podcast_feed.is_empty() {
                            self.local_podcast_page();
                        }
                    }
                    self.refresh_favorites();
                }
            }
            "podcast-genre" if self.view.category == crate::ha::podcast::CATEGORY && self.podcast_feed.is_empty() && (0..crate::ha::podcast::GENRES.len() as i32).contains(&index) => {
                self.view.podcast_favourites = false;
                self.view.podcast_recent = false;
                self.view.podcast_videos = false;
                self.view.podcast_genre = index;
                self.offset = 0;
                self.browse();
            }
            "podcast-back" => {
                if let Some((rows, query, status, offset, next)) = self.podcast_parent.take() {
                    self.generation += 1;
                    self.podcast_feed.clear(); self.view.podcast_title.clear();
                    self.view.rows = rows; self.view.query = query; self.view.status = status;
                    self.offset = offset; self.view.next = next; self.view.previous = offset > 0;
                    self.view.page = format!("{}", offset / PAGE_SIZE + 1); self.view.busy = false;
                    if self.view.podcast_favourites { self.local_podcast_page(); }
                    self.refresh_favorites();
                }
            }
            "radio-list" => {
                self.view.radio_list = index != 0;
            }
            "radio-mode" if !self.view.busy && (0..=6).contains(&index) => {
                if index == 5 {
                    self.view.radio_genres = !self.view.radio_genres;
                } else {
                    self.view.radio_mode = index;
                    self.view.radio_genres = false;
                    self.view.radio_list = false;
                    self.view.query.clear();
                    self.offset = 0;
                    self.view.radio_cursor = 0;
                    self.radio_auto_play = index == 1;
                    self.browse();
                }
            }
            "radio-genre" if !self.view.busy && (0..6).contains(&index) => {
                self.radio_tag = crate::ha::radio::GENRES[index as usize].into();
                self.view.radio_mode = 5;
                self.view.radio_genres = false;
                self.view.radio_list = false;
                self.view.query.clear();
                self.offset = 0;
                self.view.radio_cursor = 0;
                self.browse();
            }
            "tune" => {
                self.radio_auto_play = false;
                if self.view.busy {
                    self.radio_pending_tune = (self.radio_pending_tune + index).clamp(-128, 128);
                } else {
                    self.tune(index);
                }
            }
            "tune-play" if !self.view.busy && self.view.loading != 1 => {
                if let Some(item) = self.view.rows.get(self.view.radio_cursor as usize).cloned() {
                    self.start_play(item);
                }
            }
            "receiver-toggle" => { crate::squeezelite::toggle(); }
            "receiver" => {
                if crate::squeezelite::status() == Some(false) {
                    crate::squeezelite::toggle();
                }
            }
            "volume-retry" => {
                self.send(Command::RetryVolume);
            }
            "check" => {
                self.check();
            }
            "check-youtube-music" => self.check_youtube_music(),
            "dismiss" => {
                self.view.loading = 0;
            }
            "retry" => {
                if let Some((item, _, _, _)) = self.pending_play.clone() {
                    self.start_play(item);
                }
            }
            "category" if index >= 0 && (index as usize) < KINDS.len() => {
                if index != 1 {
                    self.cancel_podcast_handoff();
                }
                self.view.category = index;
                self.podcast_feed.clear(); self.view.podcast_title.clear(); self.podcast_parent = None;
                self.view.query.clear();
                self.view.radio_genres = false;
                self.view.radio_cursor = 0;
                self.offset = 0;
                if self.on_recent() { self.refresh_recent(false); } else { self.browse(); }
            }
            "search" => {
                if self.view.category == 0 {
                    self.view.radio_list = true;
                }
                self.offset = 0;
                self.browse();
            }
            "page"
                if !self.view.busy
                    && ((index < 0 && self.view.previous) || (index > 0 && self.view.next)) =>
            {
                self.offset = if index < 0 {
                    self.offset.saturating_sub(self.page_size())
                } else {
                    self.offset + self.page_size()
                };
                self.browse();
            }
            "play" if !self.view.busy && self.view.loading != 1 => {
                if let Some(item) = self.view.rows.get(index as usize).cloned() {
                    if item.kind == "podcast" {
                        if let Some(id) = show_id(&item.uri).or_else(||
                            crate::ha::music::youtube_show(&item.uri).then_some(item.uri.as_str())) {
                            self.podcast_parent = Some((self.view.rows.clone(), self.view.query.clone(), self.view.status.clone(), self.offset, self.view.next));
                            self.podcast_feed = id.to_string(); self.view.podcast_metadata=item.metadata;self.view.podcast_title = item.name;self.refresh_favorites();
                            self.view.query.clear(); self.offset = 0; self.browse();
                        }
                    } else {
                        self.view.radio_cursor = index;
                        self.view.radio_list = false;
                        self.start_play(item);
                    }
                }
            }
            "podcast-seek" if index >= 0 && self.view.player.duration > 0 => {
                self.seek_podcast(Seek::Absolute(index as u64));
            }
            "podcast-jump" if matches!(index, -15 | 15) => {
                self.seek_podcast(Seek::Relative(i64::from(index)));
            }
            "transport" => {
                self.send(Command::Transport(match index {
                    0 => "media_previous_track",
                    2 => "media_next_track",
                    _ => "media_play_pause",
                }));
            }
            "volume" => {
                self.send(Command::Volume(index.clamp(-10, 10)));
            }
            _ => {}
        }
        self.refresh_radio();
    }
    fn tune(&mut self, delta: i32) {
        if self.view.rows.is_empty() {
            return;
        }
        let cursor = self.view.radio_cursor + delta.clamp(-128, 128);
        if cursor >= self.view.rows.len() as i32 && self.view.next {
            self.radio_pending_tune = cursor - self.view.rows.len() as i32;
            self.offset += PAGE_SIZE;
            self.view.radio_cursor = 0;
            self.browse();
        } else if cursor < 0 && self.offset > 0 {
            self.radio_pending_tune = cursor + 1;
            self.offset = self.offset.saturating_sub(PAGE_SIZE);
            self.radio_wrap = true;
            self.browse();
        } else {
            self.view.radio_cursor = cursor.clamp(0, self.view.rows.len().saturating_sub(1) as i32);
        }
    }
    fn refresh_radio(&mut self) {
        self.view.radio_dial_cursor = self.offset as i32 + self.view.radio_cursor;
        if let Some(row) = self.view.rows.get(self.view.radio_cursor.max(0) as usize) {
            self.view.radio_station = row.name.clone();
            self.view.radio_detail = row.detail.clone();
            self.view.radio_position = format!(
                "R {:03}",
                self.offset + self.view.radio_cursor.max(0) as usize + 1
            );
        } else {
            self.view.radio_station = self.text("Scegli una stazione", "Choose a station").into();
            self.view.radio_detail = self
                .text(
                    "Cerca oppure scegli una selezione",
                    "Search or choose a station group",
                )
                .into();
            self.view.radio_position = "—".into();
        }
    }
    fn seek_podcast(&mut self, seek: Seek) {
        let player = &self.view.player;
        if self.view.category != 1 || !self.view.podcast_audio_active
            || !player.seekable() || self.view.podcast_audio_seek.is_some() || self.view.podcast_handoff_pending
        {
            return;
        }
        let position = player.position.unwrap_or(0);
        let target = seek.target(position, player.duration);
        if target == position {
            return;
        }
        let pending = PendingSeek {
            target,
            duration: player.duration,
            request: self.podcast_seek_request.wrapping_add(1),
            media_id: player.media_id.clone(),
            previous_anchor: player.position_anchor,
            acknowledged: false,
            started: Instant::now(),
        };
        let account_revision = player.account_revision;
        if self.send(Command::Seek { request: pending.request, account_revision, media_id: pending.media_id.clone(), seek }) {
            self.clear_podcast_request();
            self.podcast_seek_request = pending.request;
            self.view.podcast_audio_seek = Some(pending);
            self.view.podcast_audio_status = self.text("Spostamento in corso…", "Changing position…").into();
        } else {
            self.podcast_seek_failed();
        }
    }
    fn podcast_seek_failed(&mut self) {
        self.podcast_seek_error = true;
        self.podcast_recovery_target = self.view.podcast_audio_seek.take().map(|pending| pending.target);
        self.view.podcast_audio_recovery = self.podcast_recovery_target.is_some()
            && self.podcast_audio_item.as_ref().is_some_and(|item| crate::podcast_video::valid_url(&item.uri));
        self.view.podcast_audio_status = self.text(
            "Salto non confermato · riprova", "Position not confirmed · retry",
        ).into();
    }
    pub fn request_local_podcast(&mut self) {
        if self.view.category != 1 || !self.view.podcast_audio_recovery || self.podcast_audio_id.is_empty() {
            return;
        }
        let request = self.podcast_seek_request.wrapping_add(1);
        if self.send(Command::PodcastHandoff {
            request,
            account_revision: self.view.player.account_revision,
            media_id: self.podcast_audio_id.clone(),
        }) {
            self.podcast_seek_request = request;
            self.podcast_handoff = Some((request, Instant::now()));
            self.view.podcast_handoff_pending = true;
            self.view.podcast_handoff_failed = false;
            self.view.podcast_audio_recovery = false;
            self.view.podcast_audio_status = self.text("Preparo l’audio locale…", "Preparing local audio…").into();
        }
    }
    pub fn take_local_podcast(&mut self) -> Option<(Item, u64)> {
        self.podcast_local_resume.take().filter(|_| self.view.category == 1)
    }
    fn clear_podcast_request(&mut self) {
        self.podcast_seek_error = false;
        self.podcast_recovery_target = None;
        self.podcast_handoff = None;
        self.podcast_local_resume = None;
        self.view.podcast_audio_recovery = false;
        self.view.podcast_handoff_pending = false;
        self.view.podcast_handoff_failed = false;
        self.view.podcast_audio_seek = None;
        self.view.podcast_audio_status.clear();
    }
    fn handoff_failed(&mut self, reason: &'static str) {
        self.podcast_handoff = None;
        self.view.podcast_handoff_pending = false;
        match reason {
            "account_changed" | "episode_changed" => self.clear_podcast_request(),
            _ => {
                self.view.podcast_audio_recovery = true;
                self.view.podcast_handoff_failed = true;
                self.view.podcast_audio_status = self.text(
                    "Audio locale non avviato · riprova",
                    "Local audio did not start · retry",
                ).into();
            }
        }
    }
    fn cancel_podcast_handoff(&mut self) {
        if self.podcast_handoff.take().is_some() {
            self.view.podcast_handoff_pending = false;
            self.view.podcast_audio_recovery = true;
            self.view.podcast_audio_status = self.text("Ripresa locale annullata", "Local playback canceled").into();
        }
        self.podcast_local_resume = None;
    }
    fn start_play(&mut self, item: Item) {
        if self.send(Command::Play(item.clone())) {
            self.clear_podcast_request();
            self.view.loading_title = item.name.clone();
            self.view.loading = 1;
            self.pending_play = Some((
                item,
                std::time::Instant::now(),
                false,
                self.view.player.clone(),
            ));
            self.view.status = self.text("Caricamento…", "Loading…").into();
        }
    }
    pub fn check(&mut self) {
        if self.view.check_busy {
            return;
        }
        self.check_requested = Some(std::time::Instant::now());
        if self.send(Command::Check) {
            self.view.check_busy = true;
        }
        self.update_checks();
    }
    pub fn check_on_open(&mut self) {
        if self
            .checked_at
            .is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(15))
        {
            self.check();
        }
    }
    fn youtube_action(&mut self, command: Command) {
        if self.view.youtube_music_busy { return; }
        self.view.youtube_music_busy = self.link.as_ref()
            .is_some_and(|link| link.tx.try_send(command).is_ok());
        if !self.view.youtube_music_busy {
            self.view.youtube_maintenance.guide.step = if self.link.is_some() {
                crate::ha::music::PairingStep::Busy
            } else {
                crate::ha::music::PairingStep::NoPlayer
            };
        }
    }

    pub fn guide_youtube_maintenance(&mut self, confirm: bool) {
        self.youtube_action(Command::GuideYoutubeMaintenance(confirm));
    }

    pub fn select_youtube_maintenance(&mut self, index: i32) {
        if let Some(name) = self.view.youtube_maintenance.profiles.get(index as usize).cloned() {
            self.youtube_action(Command::SelectYoutubeMaintenance(name));
        }
    }

    pub fn toggle_youtube_maintenance(&mut self, enabled: bool) {
        self.youtube_action(Command::ToggleYoutubeMaintenance(enabled));
    }

    pub fn verify_youtube_maintenance(&mut self) {
        self.youtube_action(Command::VerifyYoutubeMaintenance);
    }

    pub fn install_youtube_source(&mut self) {
        self.youtube_action(Command::InstallYoutubeSource);
    }

    pub fn check_youtube_music(&mut self) {
        if self.view.youtube_music_busy {
            return;
        }
        if self.link.is_none() {
            self.view.youtube_music = YoutubeMusic::Unconfigured;
        }
        self.view.youtube_music_busy = self.link.as_ref()
            .is_some_and(|link| link.tx.try_send(Command::CheckSources).is_ok());
        if self.link.is_some() && !self.view.youtube_music_busy {
            self.view.youtube_music = YoutubeMusic::Unverified;
        }
    }
    fn update_checks(&mut self) {
        let mut rows = Vec::new();
        let d = self.diagnostics.clone().unwrap_or_default();
        let mut row = |id: &str,
                       it: &'static str,
                       en: &'static str,
                       on: Option<bool>,
                       yes_it: &'static str,
                       yes_en: &'static str,
                       no_it: &'static str,
                       no_en: &'static str| {
            rows.push(super::HaLine {
                id: id.into(),
                label: self.text(it, en).into(),
                detail: match on {
                    Some(true) => self.text(yes_it, yes_en),
                    Some(false) => self.text(no_it, no_en),
                    None => self.text("Da verificare", "Not checked"),
                }
                .into(),
                level: match on {
                    Some(true) => 0,
                    Some(false) => 2,
                    None => 3,
                },
                repair: false,
            });
        };
        row(
            "login",
            "Home Assistant",
            "Home Assistant",
            d.login,
            "Accesso riuscito",
            "Access verified",
            "Non raggiungibile o accesso scaduto",
            "Unreachable or sign-in expired",
        );
        row(
            "integration",
            "Music Assistant",
            "Music Assistant",
            d.integration,
            "Integrazione disponibile",
            "Integration available",
            "Integrazione non disponibile in Home Assistant",
            "Integration unavailable in Home Assistant",
        );
        row(
            "catalog",
            "Libreria musicale",
            "Music library",
            d.catalog,
            "Catalogo accessibile · anche una libreria vuota è valida",
            "Catalog accessible · an empty library is valid",
            "Impossibile leggere il catalogo configurato",
            "Cannot read the configured catalog",
        );
        let player = if d.player == Some(true) {
            Some(self.view.player.available)
        } else {
            d.player
        };
        row(
            "player",
            "Lettore del Lenovo",
            "Lenovo player",
            player,
            "Raggiungibile da Music Assistant",
            "Reachable from Music Assistant",
            "Lettore assente o non disponibile",
            "Player missing or unavailable",
        );
        let receiver = self.receiver.map(|on| on && self.connected);
        row(
            "receiver",
            "Squeezelite",
            "Squeezelite",
            receiver,
            "Collegato al server musicale",
            "Connected to the music server",
            if self.receiver == Some(false) {
                "Ricevitore spento"
            } else {
                "Nessun collegamento al server"
            },
            if self.receiver == Some(false) {
                "Receiver off"
            } else {
                "No connection to the server"
            },
        );
        use crate::playback::{VolumeFailure, VolumeStatus};
        let (detail, level, repair) = if !self.unified_volume || self.receiver == Some(false) {
            (
                self.text("Volume unico disattivato", "Unified volume disabled")
                    .into(),
                3,
                false,
            )
        } else {
            match self.volume_sync {
                VolumeStatus::Waiting => {
                    let (it,en,level,repair)=if self.receiver==Some(true) && !self.connected {
                        ("Ricevitore non collegato al server", "Receiver disconnected from server",2,true)
                    } else if !self.view.player.available {
                        ("Lettore non disponibile", "Player unavailable",2,true)
                    } else if !self.view.player.powered && !self.view.player.session {
                        ("Lettore in standby · volume al prossimo avvio", "Player in standby · volume syncs on start",3,false)
                    } else if !self.view.player.volume_known {
                        ("Lettore attivo: volume non disponibile", "Player active: volume unavailable",1,true)
                    } else {
                        ("Verifica del volume in corso…", "Checking volume…",1,true)
                    };
                    (self.text(it,en).into(),level,repair)
                },
                VolumeStatus::Syncing => (
                    self.text("Sincronizzazione in corso…", "Synchronizing…")
                        .into(),
                    1,
                    false,
                ),
                VolumeStatus::Synced(p) => (
                    format!(
                        "{} · {p}%",
                        self.text("Volume sincronizzato", "Volume synchronized")
                    ),
                    0,
                    false,
                ),
                VolumeStatus::Failed(VolumeFailure::Write) => (
                    self.text("Invio del volume fallito", "Volume command failed")
                        .into(),
                    2,
                    true,
                ),
                VolumeStatus::Failed(VolumeFailure::Confirmation) => (
                    self.text(
                        "Volume non confermato dal lettore",
                        "Volume not confirmed by the player",
                    )
                    .into(),
                    2,
                    true,
                ),
            }
        };
        rows.push(super::HaLine {
            id: "volume".into(),
            label: self.text("Volume unico", "Unified volume").into(),
            detail,
            level,
            repair,
        });
        let (it, en, level) = match self.view.youtube_music {
            YoutubeMusic::Available => ("Disponibile", "Available", 0),
            YoutubeMusic::Missing => ("Sorgente mancante", "Source missing", 1),
            YoutubeMusic::SetupRequired => ("Da aggiungere in Music Assistant", "Add in Music Assistant", 1),
            YoutubeMusic::Offline => ("Sorgente non disponibile", "Source unavailable", 2),
            YoutubeMusic::Disabled => ("Disattivata", "Disabled", 3),
            YoutubeMusic::Unverified => ("Inventario non accessibile", "Provider inventory unavailable", 3),
            _ => ("Da verificare", "Not checked", 3),
        };
        rows.push(super::HaLine {
            id: "youtube-music".into(), label: "YouTube Music (Free)".into(),
            detail: self.text(it, en).into(), level, repair: false,
        });
        let (it, en, level) = match self.view.youtube_maintenance.status {
            MaintenanceStatus::Off => ("Disattivato", "Off", 3),
            MaintenanceStatus::Ready => ("Profilo SSH selezionato", "SSH profile selected", 0),
            MaintenanceStatus::Unavailable => ("Profilo o script mancante", "Profile or script missing", 1),
            MaintenanceStatus::Failed => ("Verifica profilo, chiave e accesso al server", "Check profile, key and server access", 2),
        };
        if self.view.youtube_maintenance.status != MaintenanceStatus::Off {
            rows.push(super::HaLine {
                id: "youtube-maintenance".into(),
                label: self.text("Reinstallazione YouTube Music", "YouTube Music reinstallation").into(),
                detail: self.text(it, en).into(), level, repair: false,
            });
        }
        if self.receiver == Some(false) {
            for r in rows.iter_mut().filter(|r| matches!(r.id.as_str(), "receiver" | "player" | "volume")) {
                r.level = 3;
                r.repair = false;
                r.detail = self.text("Ricevitore disattivato", "Receiver disabled").into();
            }
        }
        self.view.receiver_enabled = self.receiver == Some(true);
        self.view.receiver_available = self.receiver.is_some();
        self.view.badge = if self.diagnostics.is_none() { 1 } else { super::diagnostics::badge(rows.iter().map(|r|r.level)) };
        self.view.checks = rows;
        self.view.connection = if self.view.check_busy {
            self.text("Verifica in corso…", "Checking…")
        } else if self.diagnostics.is_none() {
            self.text("Da verificare", "Not checked")
        } else if self.view.checks.iter().any(|r| r.level == 2) {
            self.text("Da controllare", "Needs attention")
        } else if self.receiver==Some(false) {
            self.text("Ricevitore disattivato", "Receiver disabled")
        } else if self.view.player.available && !self.view.player.powered && !self.view.player.session {
            self.text("Pronto · lettore in standby", "Ready · player in standby")
        } else if self.unified_volume && self.volume_sync == VolumeStatus::Waiting {
            self.text("Volume da verificare", "Volume needs checking")
        } else if self.unified_volume && self.volume_sync == VolumeStatus::Syncing {
            self.text("Sincronizzazione in corso…", "Synchronizing…")
        } else if self.view.checks.iter().all(|r| matches!(r.level,0|3)) {
            self.text("Collegato", "Connected")
        } else {
            self.text("Da verificare", "Not checked")
        }
        .into();
    }
    pub fn accept(&mut self, event: Event) {
        match event {
            Event::VolumeSync(revision, status, remote) => {
                if revision == crate::ha::music::volume_snapshot() {
                    self.volume_sync = status;
                    if let Some(volume) = remote {
                        self.remote_volume = Some((revision, volume));
                    }
                    self.update_checks();
                }
            }
            Event::Account(account) => {
                let changed = self.library.set_account(account);
                if changed {
                    let refresh = !self.youtube_recent.is_empty() || !self.library.youtube_rows().is_empty()
                        || matches!(self.youtube_recent_status, RecentStatus::Refreshing);
                    self.youtube_recent.clear();
                    self.youtube_recent_status = RecentStatus::Idle;
                    if refresh && self.on_recent() { self.refresh_recent(false); }
                }
                if self.view.category == 1 && self.view.podcast_favourites && self.podcast_feed.is_empty() {
                    self.local_podcast_page();
                }
                self.refresh_favorites();
            }
            Event::YoutubeMaintenance(status) => {
                self.view.youtube_maintenance = status;
                self.update_checks();
            }
            Event::YoutubeBusy => {
                self.view.youtube_music_busy = false;
                self.view.youtube_maintenance.guide.step = crate::ha::music::PairingStep::Busy;
            }
            Event::YoutubeActionComplete => self.view.youtube_music_busy = false,
            Event::YoutubeSource(source) => {
                self.view.youtube_music = source;
                self.update_checks();
            }
            Event::Checked(d) => {
                self.diagnostics = Some(d);
                self.checked_at = Some(std::time::Instant::now());
                self.view.check_busy = false;
                self.update_checks();
            }
            Event::SeekResult(request, result) => {
                if let Some(pending) = self.view.podcast_audio_seek.as_mut().filter(|pending| pending.request == request) {
                    if let Ok(target) = result {
                        pending.target = target;
                        pending.acknowledged = true;
                    } else if result == Err("account_changed") {
                        self.clear_podcast_request();
                    } else {
                        self.podcast_seek_failed();
                    }
                }
            }
            Event::PodcastHandoff(request, result) => {
                if self.podcast_handoff.is_some_and(|(id, _)| id == request) {
                    if let Err(reason) = result {
                        self.handoff_failed(reason);
                    } else {
                        let resume = self.podcast_audio_item.clone().zip(self.podcast_recovery_target);
                        self.clear_podcast_request();
                        self.podcast_local_resume = resume;
                    }
                }
            }
            Event::PlayAccepted => {
                if let Some((_, _, ready, _)) = &mut self.pending_play {
                    *ready = true;
                }
            }
            Event::YoutubeRecent(g, result) if g == self.generation && self.on_recent() => {
                self.youtube_recent_status = match result {
                    Ok((rows, partial)) => {
                        let mut received = rows.into_iter().filter_map(|mut row| {
                            let show = self.library.youtube_rows().iter()
                                .find(|show| show.uri == row.metadata.show_id)?;
                            row.detail = show.name.clone();
                            if row.metadata.cover.is_empty() { row.metadata.cover = show.metadata.cover.clone(); }
                            Some(row)
                        }).collect::<Vec<_>>();
                        if partial {
                            let ids = received.iter().map(|row| row.uri.clone()).collect::<std::collections::HashSet<_>>();
                            received.extend(self.youtube_recent.drain(..).filter(|row| !ids.contains(&row.uri)));
                            crate::ha::music::sort_releases(&mut received);
                            received.truncate(self.view.podcast_preferences.recent_limit);
                        }
                        self.youtube_recent = received;
                        if partial { RecentStatus::Incomplete } else { RecentStatus::Idle }
                    }
                    Err("account_changed") => {
                        self.youtube_recent.clear();
                        RecentStatus::Idle
                    }
                    Err(_) => RecentStatus::Incomplete,
                };
                self.local_podcast_page();
            }
            Event::PodcastPage(g, result, pending, _) if g == self.generation && self.on_recent() => {
                self.recent_status = match result {
                    Ok((rows, _)) => {
                        self.recent_episodes = rows.into_iter().filter_map(|mut row| {
                            let show = self.library.rows().iter().find(|show|
                                show_id(&show.uri) == Some(row.metadata.show_id.as_str())
                            )?;
                            row.detail = show.name.clone();
                            row.metadata.cover = show.metadata.cover.clone();
                            Some(row)
                        }).collect();
                        if pending { RecentStatus::Refreshing } else { RecentStatus::Idle }
                    }
                    Err(_) => {
                        for row in &mut self.recent_episodes {
                            row.metadata.duration_pending = false;
                        }
                        RecentStatus::Incomplete
                    }
                };
                self.local_podcast_page();
            }
            Event::PodcastPage(g, result, pending, partial) if g == self.generation => {
                if let Ok((rows,_))=&result {
                    if !self.on_video_shelf() {
                        self.library.refresh(rows);
                        self.refresh_favorites();
                    }
                    if !self.podcast_feed.is_empty() && !self.view.podcast_external {
                        if let Some(row)=rows.first() {
                            self.view.podcast_metadata=row.metadata.clone();
                            self.view.podcast_metadata.published=row.metadata.latest.clone();self.view.podcast_metadata.duration=0;
                            self.library.refresh(&[Item {uri:show_uri(&self.podcast_feed),name:self.view.podcast_title.clone(),kind:"podcast".into(),metadata:self.view.podcast_metadata.clone(),..Default::default()}]);
                        }
                    }
                }
                if self.view.podcast_favourites && self.podcast_feed.is_empty() {
                    if let Ok((rows,_))=result {for old in &mut self.view.rows {if let Some(row)=rows.iter().find(|r|r.uri==old.uri) {*old=row.clone();}}}
                    return;
                }
                // Cached rows stay touchable while discovery refreshes independently.
                if !pending && self.on_discovery_shelf() && !self.on_video_shelf() {
                    self.catalogue_retry_pending = partial || result.is_err();
                    let wait = if self.catalogue_retry_pending { 30 } else { 900 };
                    self.catalogue_refresh_at = Some(Instant::now() + Duration::from_secs(wait));
                }
                if result.is_err() && !self.view.rows.is_empty() {
                    for row in &mut self.view.rows {
                        row.metadata.duration_pending = false;
                    }
                    self.view.busy=false;
                    self.view.status=self.text("Catalogo salvato · rete non disponibile", "Saved catalog · network unavailable").into();
                } else {
                    self.accept(Event::Page(g,result));
                    if partial && !pending {
                        self.view.status = self.text("Alcuni cataloghi non sono aggiornati", "Some catalogues could not be refreshed").into();
                    } else if pending && self.view.rows.is_empty() {
                        self.view.status = if self.on_video_shelf() {
                            self.text("Cerco feed RSS video…", "Looking for video RSS feeds…")
                        } else {
                            self.text("Aggiorno i podcast… puoi cambiare argomento", "Updating podcasts… you can change topic")
                        }.into();
                    }
                }
            }
            Event::Page(g, r) if g == self.generation => {
                self.view.busy = false;
                match r {
                    Ok((rows, more)) => {
                        self.loaded = true;
                        self.view.rows = rows;
                        self.view.radio_cursor = if self.radio_wrap {
                            self.radio_wrap = false;
                            self.view.rows.len().saturating_sub(1) as i32
                        } else {
                            self.view
                                .radio_cursor
                                .clamp(0, self.view.rows.len().saturating_sub(1) as i32)
                        };
                        self.view.next = more;
                        self.view.status = if self.view.rows.is_empty() && self.on_video_shelf() {
                            self.text("Nessun feed RSS video trovato",
                                      "No video RSS feeds found").into()
                        } else if self.view.rows.is_empty() {
                            self.text(
                                "Nessun risultato · prova un’altra categoria o una ricerca",
                                "No results · try another category or a search",
                            )
                            .into()
                        } else if self.view.category == crate::ha::podcast::CATEGORY {
                            if self.podcast_feed.is_empty() {
                                self.text("Tocca un podcast per vedere gli episodi", "Tap a podcast to see its episodes").into()
                            } else {
                                self.text("Scegli un episodio da ascoltare", "Choose an episode to play").into()
                            }
                        } else if self.view.query.trim().is_empty() {
                            self.text(
                                "La tua libreria · tocca per ascoltare",
                                "Your library · tap to play",
                            )
                            .into()
                        } else {
                            self.text(
                                "Risultati dai servizi musicali · tocca per ascoltare",
                                "Music service results · tap to play",
                            )
                            .into()
                        };
                    }
                    Err(e) => {
                        self.radio_auto_play = false;
                        self.radio_pending_tune = 0;
                        if self.on_video_shelf() {
                            self.view.status = self.text("Catalogo video non disponibile · riprova",
                                                         "Video catalogue unavailable · retry").into();
                        } else {
                            self.error(e);
                        }
                    }
                }
                if !self.view.busy && self.radio_pending_tune != 0 {
                    let pending = std::mem::take(&mut self.radio_pending_tune);
                    self.tune(pending);
                }
                if self.radio_auto_play {
                    self.radio_auto_play = false;
                    if let Some(item) = self.view.rows.first().cloned() {
                        self.start_play(item);
                    }
                }
            }
            Event::Player(mut p) => {
                if p.account_revision != self.view.player.account_revision {
                    self.view.youtube_music = YoutubeMusic::Unchecked;
                    self.view.youtube_maintenance = Default::default();
                    if self.view.category == 1 && self.view.podcast_external {
                        self.podcast_feed.clear();
                        self.podcast_parent = None;
                        self.view.podcast_title.clear();
                        self.view.podcast_metadata = Default::default();
                        self.view.query.clear();
                        self.offset = 0;
                        self.refresh_favorites();
                        self.browse();
                    } else if self.view.category == 1 && !self.view.query.is_empty() && self.on_discovery_shelf() && !self.on_video_shelf() {
                        self.browse();
                    }
                    self.clear_podcast_request();
                    self.podcast_audio_id.clear();
                    self.podcast_audio_item = None;
                    if self.pending_play.take().is_some() {
                        self.view.loading = 0;
                        self.view.loading_title.clear();
                    }
                }
                // The service reply and the player state are independent.
                // Confirm a late start even when a timeout is already visible.
                if self.pending_play.as_ref().is_some_and(|(item, _, accepted, old)| {
                    let exact = same_playback_uri(&p.media_id, &item.uri);
                    let changed = !old.playing || p.media_id != old.media_id || p.title != old.title;
                    p.playing && (exact
                        || (*accepted && changed && (self.view.loading == 1 || p.title == item.name)))
                }) {
                    if let Some((item, _, _, _)) = self.pending_play.take() {
                        self.podcast_audio_item = (!item.metadata.show_id.is_empty()
                            && same_playback_uri(&p.media_id, &item.uri))
                            .then_some(item);
                        self.podcast_audio_id = if self.podcast_audio_item.is_some() { p.media_id.clone() } else { String::new() };
                    }
                    self.view.loading = 0;
                    self.view.loading_title.clear();
                    self.view.status = self.text("In riproduzione", "Playing").into();
                }
                if self.unified_volume {
                    p.volume = self.view.player.volume;
                }
                if self.view.podcast_audio_seek.as_ref().is_some_and(|pending|
                    (!p.media_id.is_empty() && p.media_id != pending.media_id) || pending.confirmed(&p))
                {
                    self.view.podcast_audio_seek = None;
                    self.view.podcast_audio_status.clear();
                }
                if !p.media_id.is_empty() && self.podcast_audio_id != p.media_id
                    && p.media_id != self.view.player.media_id
                {
                    self.clear_podcast_request();
                }
                if !p.media_id.is_empty() && self.podcast_audio_id != p.media_id {
                    self.podcast_audio_id.clear();
                    self.podcast_audio_item = None;
                }
                let pending = self.view.podcast_audio_seek.is_some() || self.view.podcast_handoff_pending;
                self.view.podcast_audio_active = pending || self.view.podcast_audio_recovery || ((p.session || self.podcast_seek_error) &&
                    (p.podcast || (!p.media_id.is_empty() && self.podcast_audio_id == p.media_id)));
                if self.view.podcast_audio_active && !pending && !self.podcast_seek_error && !p.seekable() {
                    self.view.podcast_audio_status = self.text(
                        "Posizione non modificabile sul lettore",
                        "Seeking unavailable on this player",
                    ).into();
                }
                self.view.player = p;
                self.update_checks();
            }
            Event::Failure(e) if !self.on_recent() || self.view.loading != 0 => self.error(e),
            _ => {} // A reply to an older category must never replace the current page.
        }
        self.refresh_radio();
    }
    fn error(&mut self, e: &str) {
        if self.view.loading == 1 {
            self.view.loading = 2;
        }
        if self.view.check_busy {
            self.view.check_busy = false;
        }
        self.view.status = match e {
            "login" => self.text(
                "Ricollega Home Assistant per accedere alla musica",
                "Reconnect Home Assistant to access music",
            ),
            "setup" => self.text(
                "Music Assistant non è configurato sul dispositivo",
                "Music Assistant is not configured on this device",
            ),
            _ => self.text(
                "Musica non disponibile · tocca una categoria per riprovare",
                "Music unavailable · choose a category to retry",
            ),
        }
        .into();
    }
    pub fn poll(&mut self) -> bool {
        let imported = self.poll_podcast_import();
        let catalogs_changed = self.poll_podcast_catalog();
        let due = self.link.is_some() && !self.view.busy && !self.view.check_busy
            && self.check_requested.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(60));
        if due {
            self.check();
            if self.view.youtube_music != YoutubeMusic::Unchecked {
                self.check_youtube_music();
            }
        }
        let mut events = self
            .link
            .as_ref()
            .map(|l| l.rx.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        events.extend(self.local_podcast.1.try_iter());
        let mut changed = imported || catalogs_changed || due || !events.is_empty();
        let receiver = crate::squeezelite::status();
        let connected = crate::squeezelite::connected();
        if self.receiver != receiver || self.connected != connected {
            self.receiver = receiver;
            self.connected = connected;
            self.update_checks();
            changed = true;
        }
        for e in events {
            self.accept(e);
        }
        if self.view.loading == 1
            && self
                .pending_play
                .as_ref()
                .is_some_and(|(_, at, _, _)| at.elapsed() >= std::time::Duration::from_secs(45))
        {
            self.view.loading = 2;
            self.view.status = self
                .text(
                    "Avvio non ancora confermato. Puoi riprovare.",
                    "Playback has not been confirmed yet. You can retry.",
                )
                .into();
            changed = true;
        }
        if self.view.podcast_audio_seek.as_ref().is_some_and(|pending|
            pending.started.elapsed() >= Duration::from_secs(20))
        {
            self.podcast_seek_failed();
            changed = true;
        }
        if self.podcast_handoff.is_some_and(|(_, started)| started.elapsed() >= Duration::from_secs(36)) {
            self.handoff_failed("timeout");
            changed = true;
        }
        if self.catalog_visible && self.on_discovery_shelf() && !self.on_video_shelf()
            && self.catalogue_retry_pending && self.offset == 0 && self.view.query.trim().is_empty()
            && !self.view.busy && self.view.loading == 0
            && self.catalogue_refresh_at.is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.browse_with_cache(true);
            changed = true;
        }
        if self.catalog_visible && self.on_video_shelf() && self.offset == 0
            && self.view.query.trim().is_empty() && !self.view.busy && self.view.loading == 0
            && self.video_refresh_at.is_some_and(|deadline| std::time::Instant::now() >= deadline)
        {
            self.browse_with_cache(true);
            changed = true;
        }
        changed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    #[test]
    fn catalogues_and_preferences_survive_a_restart_in_their_own_profile() {
        let root = std::env::temp_dir().join(format!("podcast-directories-{}", std::process::id()));
        let first = root.join("lighthouse-248");
        let second = root.join("mountain-839");
        let records = [
            (&first, "https://archive.example/radio-248.opml", podcast::CatalogFormat::Opml, 40, "en"),
            (&second, "https://directory.example/summit-839", podcast::CatalogFormat::Gpodder, 10, "all"),
        ];
        for (state, url, format, limit, language) in records {
            let mut catalog = Catalog::new(true, None);
            catalog.podcast_state(state);
            assert_eq!(catalog.view.podcast_preferences, podcast::Preferences {
                language: "it".into(), ..Default::default()
            });
            catalog.podcast_preference_action("podcast-catalog-toggle", 0);
            catalog.podcast_preference_action("podcast-catalog-toggle", 1);
            catalog.podcast_preference_action("podcast-language", if language == "en" { 1 } else { 2 });
            catalog.podcast_preference_action("podcast-recent-limit", limit);
            let (tx, rx) = mpsc::channel();
            tx.send(Ok(podcast::CustomCatalog {
                url: url.into(), name: "External catalogue".into(), format, enabled: true,
            })).unwrap();
            catalog.pending_catalog = Some(rx);
            assert!(catalog.poll_podcast_catalog());
            catalog.podcast_preference_action("podcast-catalog-toggle", 4);
            assert_eq!(catalog.view.podcast_preferences.custom.len(), 1);
        }
        for (state, url, format, limit, language) in records {
            let mut restarted = Catalog::new(false, None);
            restarted.podcast_state(state);
            let prefs = &restarted.view.podcast_preferences;
            assert_eq!(prefs.recent_limit, limit as usize);
            assert_eq!(prefs.language, language);
            assert_eq!(prefs.custom[0].url, url);
            assert_eq!(prefs.custom[0].format, format);
            assert!(!prefs.apple && !prefs.podcast_index && !prefs.custom[0].enabled);
            restarted.podcast_preference_action("podcast-catalog-toggle", 2);
            restarted.podcast_preference_action("podcast-catalog-toggle", 3);
            restarted.view.category = podcast::CATEGORY;
            restarted.browse();
            assert_eq!(restarted.view.status, "No active catalogues");
            assert!(!restarted.view.busy);
            restarted.podcast_preference_action("podcast-catalog-remove", 0);
            assert!(crate::settings::Settings::in_dir(state).podcast_preferences("en").custom.is_empty());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn direct_podcast_output_respects_device_profiles_and_episode_types() {
        use crate::settings::Settings;
        let profile = |number| std::env::temp_dir().join(format!("podcast-output-{}-{number}", std::process::id()));
        let first = profile(401);
        let second = profile(722);
        for (dir, host) in [(&first, "harbor.example"), (&second, "archive.example")] {
            std::fs::create_dir(dir).unwrap();
            let preferences = Settings::in_dir(dir);
            assert!(!preferences.podcast_music_assistant());
            let mut catalog = Catalog::new(false, None);
            catalog.podcast_state(dir);
            assert!(catalog.view.podcast_favorite_uris.is_empty());
            catalog.view.category = podcast::CATEGORY as i32;
            let uri = format!("https://{host}/episode.mp3");
            catalog.view.rows = vec![Item {
                uri: uri.clone(), kind: "track".into(),
                metadata: podcast::Metadata {show_id: format!("rss:https://{host}/feed.xml"), ..Default::default()},
                ..Default::default()
            }];
            assert_eq!(catalog.direct_audio(0, preferences.podcast_music_assistant(), true).unwrap().uri, uri);
            assert!(catalog.direct_audio(0, false, false).is_none());
            assert!(catalog.direct_audio(-1, false, true).is_none());
            catalog.view.rows[0].kind = "video".into();
            assert!(catalog.direct_audio(0, false, true).is_none());
            catalog.view.rows[0].kind = "track".into();
            catalog.view.rows[0].uri = "file:///episode.mp3".into();
            assert!(catalog.direct_audio(0, false, true).is_none());
            catalog.view.rows[0].uri = uri;
            if dir == &first {
                preferences.save_podcast_music_assistant(true).unwrap();
                assert!(Settings::in_dir(dir).podcast_music_assistant());
                assert!(catalog.direct_audio(0, Settings::in_dir(dir).podcast_music_assistant(), true).is_none());
            }
        }
        for dir in [first, second] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }
    #[test]
    fn favorites_button_opens_the_whole_library_and_paginates_after_a_search() {
        let mut c=Catalog::new(true,None);
        for n in 800..819 {c.library.toggle(Item {uri:format!("podcast://itunes/{n}"),name:format!("Test show {n}"),kind:"podcast".into(),..Default::default()}).unwrap();}
        c.view.category=1;c.view.podcast_genre=3;c.view.query="previous unrelated search".into();
        c.action("podcast-shelf",1);
        assert!(c.view.podcast_favourites);assert!(c.view.query.is_empty());assert_eq!(c.view.podcast_genre,0);
        assert_eq!(c.view.rows.len(),8);assert!(c.view.next);assert_eq!(c.view.podcast_favorite_uris.len(),19);
        c.action("page",1);assert_eq!(c.view.rows[0].name,"Test show 808");
        c.action("page",1);assert_eq!(c.view.rows.len(),3);assert!(!c.view.next);
        c.action("podcast-favorite",0);assert_eq!(c.view.podcast_favorite_uris.len(),18);assert_eq!(c.view.rows.len(),2);
        c.action("podcast-genre",2);assert!(!c.view.podcast_favourites);
    }
    #[test]
    fn recent_releases_merge_youtube_favorites_without_crossing_accounts() {
        let (tx, commands) = mpsc::sync_channel(32);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(false, Some(Link { tx, rx, unified_volume: false }));
        let root = std::env::temp_dir().join(format!("mixed-releases-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        c.podcast_state(&root);
        c.view.category = 1;
        let accounts = [
            ("https://hill.example", "entry-53", "user-84", "ytmusic_free--hill_43", "PL_woods"),
            ("https://coast.example", "entry-24", "user-21", "ytmusic_free--sea_91", "MPSP_PL_dunes"),
        ];
        c.library.toggle(Item { uri: "podcast://itunes/51394".into(), name: "RSS Show".into(),
            kind: "podcast".into(), ..Default::default() }).unwrap();
        let mut old_generation = 0;
        for (revision, (host, entry, user, provider, show_id)) in accounts.into_iter().enumerate() {
            let account = crate::ha::music::Account {
                home_assistant: host.into(), entry: entry.into(), user: user.into(),
            };
            c.accept(Event::Account(Some(account.clone())));
            let show = format!("{provider}://podcast/{show_id}");
            c.library.toggle(Item {uri:show.clone(), name: "YouTube Show".into(),
                kind: "podcast".into(), ..Default::default()}).unwrap();
            c.action("podcast-shelf", 2);
            let pending = commands.try_iter().filter_map(|command| match command {
                Command::Podcast(q) if q.recent => Some(q), _ => None,
            }).last().unwrap();
            assert_eq!(pending.youtube, Some((account, vec![show.clone()])));
            let episode = Item { uri:format!("{provider}://podcast_episode/{show_id}|abc_def-365"),
                name:"YouTube release".into(), kind:"podcast_episode".into(),
                metadata:podcast::Metadata {released_at:250,show_id:show,..Default::default()},
                ..Default::default() };
            c.accept(Event::PodcastPage(pending.generation, Ok((vec![
                Item {uri:"https://rss.example/ep.mp3".into(), name:"RSS release".into(), kind:"track".into(),
                    metadata:podcast::Metadata {released_at:200,show_id:"51394".into(),..Default::default()},
                    ..Default::default()}
            ], false)), false, false));
            assert_eq!(c.view.rows[0].name, "RSS release");
            c.accept(Event::YoutubeRecent(old_generation, Ok((vec![episode.clone()], false))));
            assert_eq!(c.view.rows.len(), 1);
            c.accept(Event::YoutubeRecent(pending.generation, Ok((vec![episode], false))));
            assert_eq!(c.view.rows[0].name, "YouTube release");
            c.action("play", 0);
            assert!(commands.try_iter().any(|command| matches!(command,
                Command::Play(row) if row.kind == "podcast_episode")));
            c.accept(Event::Account(None));
            c.accept(Event::Player(Player { account_revision: revision as u64 + 1, ..Default::default() }));
            assert!(c.view.rows.iter().all(|row| row.kind != "podcast_episode"));
            old_generation = pending.generation;
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recent_episodes_use_all_saved_feeds_and_play_from_a_local_page() {
        let (tx, commands) = mpsc::sync_channel(16);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(false, Some(Link { tx, rx, unified_volume: false }));
        let root = std::env::temp_dir().join(format!("podcast-recent-{}", std::process::id()));
        let first = root.join("profile-orchid");
        let second = root.join("profile-river");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        c.action("category", 1);
        c.podcast_state(&second);
        c.action("podcast-shelf", 2);
        assert_eq!(c.view.status, "No favorites · use the heart to add one");
        c.library.toggle(Item {
            name: "River Dispatch".into(), uri: "podcast://itunes/938452".into(),
            kind: "podcast".into(), ..Default::default()
        }).unwrap();

        c.podcast_state(&first);
        for id in 48371..48394 {
            c.library.toggle(Item {
                name: format!("Orchid Radio {id}"), uri: format!("podcast://itunes/{id}"),
                kind: "podcast".into(), ..Default::default()
            }).unwrap();
        }
        c.podcast_state(&first);
        c.view.query = "older search".into();
        c.action("podcast-shelf", 2);
        let query = commands.try_iter().find_map(|command| match command {
            Command::Podcast(q) if q.recent => Some(q),
            _ => None,
        }).unwrap();
        assert_eq!(query.ids.len(), 23);
        assert!(query.ids.contains(&"48393".into()));
        assert!(c.view.query.is_empty() && c.view.busy);

        let generation = query.generation;
        assert_eq!(query.preferences.recent_limit, 24);
        let episodes = (0..24).map(|i| Item {
            kind: "track".into(),
            uri: format!("https://audio.example/{i}.mp3"),
            name: format!("Episode {i}"),
            metadata: crate::ha::podcast::Metadata {
                show_id: "48393".into(), ..Default::default()
            },
            ..Default::default()
        }).collect();
        c.accept(Event::PodcastPage(generation, Ok((episodes, false)), true, false));
        assert_eq!(c.view.page, "1 / 4");
        assert!(!c.view.busy);
        assert_eq!(c.view.rows[0].detail, "Orchid Radio 48393");
        for _ in 0..3 { c.action("page", 1); }
        assert_eq!(c.view.page, "4 / 4");
        assert_eq!(c.view.rows.len(), 6);
        assert_eq!(c.view.rows.last().unwrap().name, "Episode 23");
        c.accept(Event::PodcastPage(generation, Err("connection"), false, false));
        assert_eq!(c.view.rows[0].name, "Episode 18");
        c.action("play", 0);
        assert!(commands.try_iter().any(|cmd| matches!(cmd, Command::Play(item) if item.name == "Episode 18")));
        c.view.query = "episode 5".into();
        c.action("search", 0);
        assert_eq!(c.view.rows[0].name, "Episode 5");
        c.action("podcast-refresh", 0);
        assert!(commands.try_iter().any(|cmd| matches!(cmd, Command::Podcast(q) if q.force)));

        c.podcast_state(&second);
        c.action("podcast-shelf", 2);
        assert!(c.view.rows.is_empty());
        c.accept(Event::PodcastPage(generation, Err("connection"), false, false));
        assert!(c.view.busy, "Old-profile replies cannot change the current view");
        assert!(commands.try_iter().any(|cmd| matches!(cmd, Command::Podcast(q) if q.recent && q.ids == ["938452"])));
        c.action("podcast-genre", 3);
        assert!(!c.view.podcast_recent);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn video_shelf_uses_discovery_and_returns_to_its_page_after_episodes() {
        let (tx, commands) = mpsc::sync_channel(8);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(true, Some(Link { tx, rx, unified_volume: false }));
        c.view.category = 1;
        c.action("podcast-shelf", 3);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.video && !q.recent && q.feed.is_empty() && q.language == "it"));
        let show = Item {
            kind: "podcast".into(), name: "Synthetic video programme".into(),
            uri: "podcast://itunes/98763".into(), ..Default::default()
        };
        c.accept(Event::PodcastPage(c.generation, Ok((vec![show], false)), false, false));
        c.action("play", 0);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.feed == "98763"));
        c.action("podcast-back", 0);
        assert!(c.on_video_shelf());
        assert_eq!(c.view.rows[0].name, "Synthetic video programme");
        c.action("podcast-genre", 3);
        assert!(!c.on_video_shelf());
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if !q.video && q.genre == 3));
        c.set_locale("en-GB");
        c.action("podcast-shelf", 3);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.video && q.language == "en-GB"));
    }
    #[test]
    fn video_shelf_resumes_only_while_visible_without_clearing_rows() {
        let (tx, commands) = mpsc::sync_channel(8);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(false, Some(Link { tx, rx, unified_volume: false }));
        c.check_requested = Some(std::time::Instant::now());
        c.view.category = 1;
        c.action("podcast-shelf", 3);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.video));
        let row = Item { kind: "podcast".into(), name: "Field studio".into(),
            uri: "podcast://itunes/4319".into(), ..Default::default() };
        c.accept(Event::PodcastPage(c.generation, Ok((vec![row], true)), false, false));
        c.video_refresh_at = Some(std::time::Instant::now());
        c.poll();
        assert!(commands.try_iter().all(|cmd| !matches!(cmd, Command::Podcast(_))));
        c.catalog_visible = true;
        assert!(c.poll());
        assert!(commands.try_iter().any(|cmd| matches!(cmd, Command::Podcast(q) if q.video && q.offset == 0)));
        assert_eq!(c.view.rows[0].name, "Field studio");
        assert!(c.view.next);
    }
    #[test]
    fn cached_podcasts_stay_usable_during_refresh_and_network_failure() {
        let mut c=Catalog::new(true,None);
        c.view.category=crate::ha::podcast::CATEGORY;
        c.accept(Event::PodcastPage(c.generation,Ok((vec![Item {uri:"podcast://itunes/678".into(),name:"Synthetic local podcast".into(),kind:"podcast".into(),..Default::default()}],true)),true, false));
        assert!(!c.view.busy);assert!(!c.view.rows.is_empty());assert!(c.view.next);
        let name=c.view.rows[0].name.clone();
        c.accept(Event::PodcastPage(c.generation,Err("connection"),false, false));
        assert_eq!(c.view.rows[0].name,name);assert!(!c.view.busy);
        c.accept(Event::PodcastPage(c.generation+1,Ok((vec![],false)),false, false));
        assert_eq!(c.view.rows[0].name,name);
    }
    #[test]
    fn podcast_drilldown_back_and_category_changes_reject_stale_pages() {
        let (tx, commands) = mpsc::sync_channel(16);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(true, Some(Link { tx, rx, unified_volume: false }));
        c.action("category", crate::ha::podcast::CATEGORY);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.feed.is_empty() && q.genre == 0));
        c.accept(Event::Page(c.generation, Ok((vec![Item { uri:"podcast://itunes/123".into(), name:"A podcast".into(), kind:"podcast".into(), ..Default::default() }], true))));
        c.action("play", 0);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.feed == "123"));
        assert_eq!(c.view.podcast_title, "A podcast");
        let episode_generation = c.generation;
        c.action("podcast-back", 0);
        assert_eq!(c.view.rows[0].name, "A podcast");
        assert!(c.view.podcast_title.is_empty());
        c.accept(Event::Page(episode_generation, Ok((vec![], false))));
        assert_eq!(c.view.rows.len(), 1);
        c.view.query = "science".into();
        c.action("podcast-genre", 3);
        assert!(matches!(commands.try_recv().unwrap(), Command::Podcast(q) if q.genre == 3 && q.text == "science"));
        c.action("category", 0);
        assert!(c.view.podcast_title.is_empty());
        assert!(c.view.query.is_empty());
    }

    #[test]
    fn radio_tuning_modes_search_and_random_keep_generation_and_selected_station() {
        let (tx, commands) = mpsc::sync_channel(16);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(
            true,
            Some(Link {
                tx,
                rx,
                unified_volume: true,
            }),
        );
        let rows = || {
            (0..8)
                .map(|i| Item {
                    uri: format!("radiobrowser://radio/station-{i}"),
                    name: format!("Radio {i}"),
                    kind: "radio".into(),
                    ..Default::default()
                })
                .collect()
        };
        c.action("radio-mode", 2);
        let q = commands.try_recv().unwrap();
        assert!(matches!(q,Command::Radio(ref q) if q.mode==2 && q.offset==0));
        c.accept(Event::Page(c.generation, Ok((rows(), true))));
        c.action("tune", 3);
        assert_eq!(c.view.radio_station, "Radio 3");
        c.action("tune-play", 0);
        assert!(matches!(commands.try_recv().unwrap(),Command::Play(i) if i.name=="Radio 3"));
        c.view.loading = 0;
        c.action("tune", 8);
        assert!(matches!(commands.try_recv().unwrap(),Command::Radio(q) if q.offset==8));
        c.accept(Event::Page(c.generation - 1, Ok((vec![], false))));
        assert!(c.view.busy);
        c.accept(Event::Page(c.generation, Ok((rows(), true))));
        assert_eq!(c.view.radio_position, "R 012");
        c.action("tune", 5);
        assert!(matches!(commands.try_recv().unwrap(),Command::Radio(q) if q.offset==16));
        c.action("tune", 2); // Keep turns made while the next page is arriving.
        c.accept(Event::Page(c.generation, Ok((rows(), true))));
        assert_eq!(c.view.radio_position, "R 019");
        assert_eq!(c.view.radio_dial_cursor, 18);
        c.action("tune", -4);
        assert!(matches!(commands.try_recv().unwrap(),Command::Radio(q) if q.offset==8));
        c.accept(Event::Page(c.generation, Ok((rows(), true))));
        assert_eq!(c.view.radio_position, "R 015");

        c.action("radio-mode", 5);
        assert!(c.view.radio_genres);
        c.action("radio-genre", 0);
        assert!(
            matches!(commands.try_recv().unwrap(),Command::Radio(q) if q.mode==5 && q.tag=="jazz")
        );
        c.accept(Event::Page(c.generation, Ok((rows(), false))));
        c.action("radio-mode", 1);
        assert!(matches!(commands.try_recv().unwrap(),Command::Radio(q) if q.mode==1));
        c.accept(Event::Page(c.generation, Ok((rows(), true))));
        assert!(matches!(commands.try_recv().unwrap(),Command::Play(i) if i.name=="Radio 0"));
        c.edit("Jazz");
        c.action("search", 0);
        assert!(c.view.radio_list);
        assert!(matches!(commands.try_recv().unwrap(),Command::Browse(q) if q.text=="Jazz"));
        c.action("radio-list", 0);
        assert!(!c.view.radio_list);
        c.accept(Event::Page(c.generation, Ok((rows(), false))));
        c.view.loading = 0;
        c.action("radio-mode", 1);
        assert!(matches!(commands.try_recv().unwrap(), Command::Radio(_)));
        let stale = c.generation;
        c.edit("Jazz");
        c.action("search", 0);
        assert!(matches!(commands.try_recv().unwrap(), Command::Browse(_)));
        c.accept(Event::Page(stale, Ok((rows(), true))));
        assert!(c.view.busy);
        c.accept(Event::Page(c.generation, Ok((rows(), false))));
        assert!(
            commands.try_recv().is_err(),
            "search cancels a pending random autoplay"
        );
    }
    #[test]
    fn podcast_seek_holds_the_target_until_the_position_is_confirmed() {
        let (tx, commands) = mpsc::sync_channel(8);
        let (_events, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(false, Some(Link { tx, rx, unified_volume: false }));
        c.view.category = 1;
        let initial = Player {
            media_id: "rss://sample/episode-204".into(),
            podcast: true,
            position: Some(41),
            position_anchor: Some((40, Some(12345))),
            duration: 3000,
            available: true,
            session: true,
            can_seek: true,
            ..Default::default()
        };
        c.accept(Event::Player(initial.clone()));
        c.action("podcast-seek", 1300);
        let Ok(Command::Seek { request, .. }) = commands.try_recv() else { panic!("missing seek"); };
        assert_eq!(c.view.podcast_audio_seek.as_ref().unwrap().target, 1300);
        c.accept(Event::Player(Player { session: false, ..initial.clone() }));
        assert!(c.view.podcast_audio_active);
        c.accept(Event::SeekResult(request, Ok(1300)));
        c.accept(Event::Player(initial.clone()));
        assert_eq!(c.view.podcast_audio_seek.as_ref().unwrap().target, 1300);
        c.accept(Event::Player(Player {
            position: Some(1302),
            position_anchor: Some((1300, Some(12800))),
            ..initial.clone()
        }));
        assert!(c.view.podcast_audio_seek.is_none());
        assert!(c.view.podcast_audio_status.is_empty());

        c.action("podcast-seek", 1800);
        c.accept(Event::SeekResult(request, Err("request")));
        assert_eq!(c.view.podcast_audio_seek.as_ref().unwrap().target, 1800);
        c.view.podcast_audio_seek.as_mut().unwrap().started -= Duration::from_secs(21);
        assert!(c.poll());
        assert!(c.view.podcast_audio_seek.is_none());
        assert!(c.view.podcast_audio_status.contains("not confirmed"));
        c.accept(Event::Player(Player {
            media_id: "rss://other/episode-611".into(),
            podcast: false,
            ..initial
        }));
        assert!(!c.view.podcast_audio_active);
        assert!(c.view.podcast_audio_status.is_empty());
    }

    #[test]
    fn playback_loading_waits_for_ack_and_requested_track_and_handles_failure() {
        let (tx, commands) = mpsc::sync_channel(8);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(
            true,
            Some(Link {
                tx,
                rx,
                unified_volume: true,
            }),
        );
        c.view.player = Player {
            playing: true,
            title: "Old track".into(),
            media_id: "library://track/old".into(),
            ..Default::default()
        };
        c.view.rows = vec![Item {
            uri: "library://track/new".into(),
            name: "New track".into(),
            kind: "track".into(),
            ..Default::default()
        }];
        c.action("play", 0);
        c.action("play", 0);
        assert_eq!(commands.try_iter().count(), 1);
        assert_eq!(c.view.loading, 1);
        assert_eq!(c.view.loading_title, "New track");
        c.accept(Event::Player(c.view.player.clone()));
        assert_eq!(c.view.loading, 1);
        c.accept(Event::PlayAccepted);
        c.accept(Event::Player(c.view.player.clone()));
        assert_eq!(c.view.loading, 1);
        c.accept(Event::Player(Player {
            playing: true,
            title: "New track".into(),
            media_id: "library://track/new".into(),
            ..Default::default()
        }));
        assert_eq!(c.view.loading, 0);
        c.action("play", 0);
        c.accept(Event::Failure("connection"));
        assert_eq!(c.view.loading, 2);
        c.action("retry", 0);
        assert_eq!(c.view.loading, 1);
        c.pending_play.as_mut().unwrap().1 =
            std::time::Instant::now() - std::time::Duration::from_secs(46);
        c.poll();
        assert_eq!(c.view.loading, 2);
        assert!(c.view.status.contains("non ancora confermato"));
        c.accept(Event::Player(Player {
            playing: true, title: "Other playback".into(), media_id: "library://track/other".into(),
            ..Default::default()
        }));
        assert_eq!(c.view.loading, 2, "an unrelated late event cannot confirm this request");
        c.accept(Event::Player(Player {
            playing: true, title: "New track".into(), media_id: "library://track/new".into(),
            ..Default::default()
        }));
        assert_eq!(c.view.loading, 0);
        assert!(c.view.loading_title.is_empty());
        assert_eq!(c.view.status, "In riproduzione");
        c.action("dismiss", 0);
        assert_eq!(c.view.loading, 0);
    }
    #[test]
    fn diagnostics_refresh_without_opening_the_page_and_do_not_flood_the_worker() {
        use std::sync::mpsc;
        let (tx, commands) = mpsc::sync_channel(8);
        let (_events, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(false, Some(Link {tx, rx, unified_volume:false}));
        assert!(c.poll());
        assert!(matches!(commands.try_recv(),Ok(Command::Check)));
        c.accept(Event::Checked(crate::ha::music::Diagnostics {login:Some(false),..Default::default()}));
        assert_eq!(c.view.badge,2);
        c.poll();
        assert!(commands.try_recv().is_err());
        c.check_requested=Some(std::time::Instant::now()-std::time::Duration::from_secs(61));
        assert!(c.poll());
        assert!(matches!(commands.try_recv(),Ok(Command::Check)));
        assert_eq!(c.view.badge,2,"A pending retry retains the failure badge");
        c.receiver=Some(true);c.connected=true;c.view.player.available=true;
        c.accept(Event::Checked(crate::ha::music::Diagnostics {login:Some(true),integration:Some(true),catalog:Some(true),player:Some(true)}));
        assert_eq!(c.view.badge,0);
    }
    #[test]
    fn connection_checks_distinguish_missing_prerequisites_and_real_receiver() {
        let mut c = Catalog::new(true, None);
        assert_eq!(c.view.connection, "Da verificare");
        c.accept(Event::Checked(crate::ha::music::Diagnostics {
            login: Some(false),
            ..Default::default()
        }));
        assert_eq!(c.view.checks[0].level, 2);
        assert_eq!(c.view.checks[1].level, 3);
        c.unified_volume = true;
        c.receiver = Some(true);
        c.connected = true;
        c.view.player.available = true;
        c.view.player.volume_known = true;
        c.view.player.powered = true;
        c.volume_sync = crate::playback::VolumeStatus::Synced(35);
        c.accept(Event::Checked(crate::ha::music::Diagnostics {
            login: Some(true),
            integration: Some(true),
            catalog: Some(true),
            player: Some(true),
        }));
        assert_eq!(c.view.connection, "Collegato");
        assert_eq!(c.view.checks.iter().find(|r| r.id == "youtube-music").unwrap().level, 3);
        c.accept(Event::YoutubeSource(YoutubeMusic::Available));
        assert!(c.view.checks.iter().all(|r| r.level == 0));
        c.connected = false;
        c.update_checks();
        assert_eq!(c.view.connection, "Da controllare");
        assert_eq!(c.view.checks[4].level, 2);
        c.receiver = Some(false);
        c.update_checks();
        assert!(!c.view.checks[4].repair);
        assert_eq!(c.view.checks[4].level, 3);
        assert_eq!(c.view.badge, 0);
        c.accept(Event::Checked(crate::ha::music::Diagnostics {login:Some(true),integration:Some(true),catalog:Some(true),player:Some(false)}));
        assert_eq!(c.view.badge,0,"An intentionally disabled receiver does not cause a missing-player failure");
    }
    #[test]
    fn category_switch_discards_old_results_and_bounds_navigation() {
        let (tx, cmds) = mpsc::sync_channel(4);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(
            true,
            Some(Link {
                tx,
                rx,
                unified_volume: false,
            }),
        );
        c.action("category", 2);
        c.action("category", 3);
        c.accept(Event::Page(
            1,
            Ok((
                vec![Item {
                    name: "stale".into(),
                    ..Default::default()
                }],
                true,
            )),
        ));
        assert!(c.view.rows.is_empty());
        assert!(c.view.busy);
        c.accept(Event::Page(
            2,
            Ok((
                vec![Item {
                    name: "fresh".into(),
                    ..Default::default()
                }],
                true,
            )),
        ));
        assert_eq!(c.view.rows[0].name, "fresh");
        assert!(!c.view.busy);
        c.action("page", -1);
        assert_eq!(c.offset, 0);
        c.action("page", 1);
        assert_eq!(c.offset, 8);
        assert!(cmds.try_iter().count() >= 3);
    }
    #[test]
    fn unified_catalog_uses_worker_confirmation_and_rejects_stale_replies() {
        use crate::playback::{VolumeFailure, VolumeStatus};
        let (tx, commands) = mpsc::sync_channel(4);
        let (_, rx) = mpsc::sync_channel(4);
        let mut c = Catalog::new(
            true,
            Some(Link {
                tx,
                rx,
                unified_volume: true,
            }),
        );
        c.local_volume(35);
        c.receiver=Some(true);c.connected=true;
        c.accept(Event::Player(Player {
            available:true,
            volume: 80,
            volume_known: true,
            ..Default::default()
        }));
        assert_eq!(c.view.player.volume, 35);
        assert_eq!(c.take_remote_volume(), None);
        assert_eq!(c.view.checks[5].detail, "Lettore in standby · volume al prossimo avvio");
        let old = crate::ha::music::volume_snapshot();
        c.accept(Event::VolumeSync(old, VolumeStatus::Synced(35), None));
        assert_eq!(c.view.checks[5].detail, "Volume sincronizzato · 35%");
        c.local_volume(50);
        c.accept(Event::VolumeSync(old, VolumeStatus::Synced(80), Some(80)));
        assert_eq!(c.take_remote_volume(), None);
        assert_eq!(c.view.player.volume, 50);
        assert_eq!(c.view.checks[5].level, 1);
        let current = crate::ha::music::volume_snapshot();
        c.accept(Event::VolumeSync(
            current,
            VolumeStatus::Failed(VolumeFailure::Confirmation),
            None,
        ));
        assert_eq!(c.view.checks[5].level, 2);
        assert!(c.view.checks[5].repair);
        c.action("volume-retry", 0);
        assert!(matches!(commands.try_recv().unwrap(), Command::RetryVolume));
        c.accept(Event::VolumeSync(current, VolumeStatus::Synced(50), Some(50)));
        c.accept(Event::VolumeSync(current, VolumeStatus::Waiting, None));
        assert_eq!(c.take_remote_volume(), Some(50), "a following status must not drop an accepted remote command");
        assert_eq!(c.view.checks[5].level, 3);
        assert!(!c.view.checks[5].repair);
    }
    #[test]
    fn standby_is_ready_and_active_missing_volume_or_connection_are_actionable() {
        let mut c=Catalog::new(false,None);
        c.unified_volume=true;c.receiver=Some(true);c.connected=true;
        c.view.player.available=true;
        c.accept(Event::Checked(crate::ha::music::Diagnostics {login:Some(true),integration:Some(true),catalog:Some(true),player:Some(true)}));
        assert_eq!(c.view.connection,"Ready · player in standby");
        assert_eq!(c.view.badge,0);
        assert!(!c.view.checks[5].repair);
        c.view.player.powered=true;c.update_checks();
        assert_eq!(c.view.badge,1);
        assert!(c.view.checks[5].repair);
        assert!(c.view.checks[5].detail.contains("volume unavailable"));
        c.volume_sync=crate::playback::VolumeStatus::Synced(40);c.update_checks();
        assert_eq!(c.view.badge,0);
        c.connected=false;c.volume_sync=crate::playback::VolumeStatus::Waiting;c.update_checks();
        assert_eq!(c.view.badge,2);
        assert_ne!(c.view.connection,"Ready · player in standby");
    }
    #[test]
    fn unicode_search_and_missing_setup_are_recoverable() {
        let mut c = Catalog::new(true, None);
        c.edit("caffè");
        c.edit("backspace");
        assert_eq!(c.view.query, "caff");
        c.visible(true);
        assert!(!c.view.busy);
        assert!(c.view.status.contains("Collega"));
        c.edit("clear");
        assert!(c.view.query.is_empty());
    }
}
