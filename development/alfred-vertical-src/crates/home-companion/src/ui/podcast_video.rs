// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! UI-side video state; GPU frames reuse the existing bounded mirroring importer.
use super::{Screen, mirror_video::Mirror};
use crate::{
    ha::music::Item,
    podcast_video::{self as backend, Command, Event, Link, Seek, SourceProgress},
};
use std::time::{Duration, Instant};
use std::path::PathBuf;

#[derive(Default, Clone)]
pub struct View {
    pub title: String,
    pub status: String,
    pub timeline: String,
    pub playing: bool,
    pub loading: bool,
    pub ready: bool,
    pub available: bool,
    pub rendered_frames: u64,
    pub pcm_bytes: u64,
    pub seek: u64,
    pub position: u64,
    pub duration: u64,
    pub seekable: bool,
    pub seek_target: Option<u64>,
    pub seek_message: String,
    pub audio_only: bool,
    pub ended: bool,
    pub minimized_video: bool,
}
#[derive(Default)]
pub struct Controller {
    pub view: View,
    link: Option<Link>,
    mirror: Option<Mirror>,
    pending: Option<Item>,
    selected: Option<Item>,
    generation: u64,
    active: bool,
    first_frame: bool,
    italian: bool,
    deadline: Option<Instant>,
    youtube_startup: Option<YoutubeStartup>,
    startup_retried: bool,
    seek_attempt: Option<(u64, Instant)>,
    video_available: bool,
    audio_start: Option<u64>,
    catalog_audio: bool,
    audio_resume_paused: bool,
    video_source: bool,
    video_start: u64,
    decoder_socket: Option<PathBuf>,
    requested_mode: Option<bool>,
    mirrored: bool,
    interrupted_since: Option<Instant>,
}
#[derive(Clone, Copy)]
enum YoutubeStartup {
    Queued,
    Extracting(Instant),
    Checking,
    FirstFrame,
}

pub enum Update {
    Opened(Item),
    Playing(bool),
    Closed,
}
pub(crate) fn time(value: u64) -> String {
    format!(
        "{}:{:02}:{:02}",
        value / 3600,
        (value / 60) % 60,
        value % 60
    )
}
impl Controller {
    pub fn configure(&mut self, link: Option<Link>, gpu: bool) {
        self.video_available = gpu && link.is_some();
        self.view.available = self.video_available;
        self.link = link;
    }
    pub fn local_audio_available(&self) -> bool {
        self.link.is_some()
    }
    pub fn catalog_audio(&self) -> Option<&View> {
        self.catalog_audio.then_some(&self.view)
    }
    pub fn select_catalog_audio(&mut self, item: Item, italian: bool) {
        self.select(item, italian, Some(0));
        self.catalog_audio = true;
    }
    pub fn stop_catalog_audio(&mut self) -> bool {
        if !self.catalog_audio && !self.view.minimized_video {
            return false;
        }
        self.deactivate();
        true
    }
    pub fn stop(&mut self) -> bool {
        if !self.active {
            return false;
        }
        self.deactivate();
        self.reset_progress();
        self.view.ended = true;
        self.view.status = if self.italian { "Riproduzione fermata" } else { "Playback stopped" }.into();
        true
    }
    pub fn minimize(&mut self) -> bool {
        if !self.active || self.selected.is_none() {
            return false;
        }
        if self.video_source {
            self.view.minimized_video = true;
        } else {
            self.catalog_audio = true;
        }
        true
    }
    pub fn restore(&mut self) -> bool {
        if !self.view.minimized_video {
            return false;
        }
        self.view.minimized_video = false;
        if self.generation == 0 {
            self.view.audio_only = false;
        }
        true
    }
    pub fn set_mirrored(&mut self, mirrored: bool) {
        self.mirrored = mirrored;
    }
    fn wants_audio(&self) -> bool {
        !self.video_source || self.view.minimized_video || self.mirrored
    }
    pub fn select(&mut self, item: Item, italian: bool, audio_start: Option<u64>) {
        if self.active {
            self.deactivate();
        }
        self.audio_start = audio_start;
        self.video_source = audio_start.is_none();
        self.video_start = 0;
        self.view.minimized_video = false;
        self.audio_resume_paused = false;
        self.view.audio_only = audio_start.is_some();
        self.view.available = if self.view.audio_only { self.local_audio_available() } else { self.video_available };
        self.active = true;
        self.italian = italian;
        self.generation = 0;
        self.view.title = item.name.clone();
        self.reset_progress();
        self.startup_retried = false;
        self.deadline = Some(Instant::now() + Duration::from_secs(24));
        self.first_frame = false;
        self.selected = Some(item.clone());
        self.view.ready = false;
        self.view.playing = false;
        self.view.loading = self.view.available;
        self.view.status = if !self.view.available {
            if italian {
                "Supporto nativo non disponibile"
            } else {
                "Native playback support unavailable"
            }
        } else if self.view.audio_only {
            if italian { "Apro l’audio sul Lenovo…" } else { "Opening local audio…" }
        } else if italian {
            "Preparo il video…"
        } else {
            "Preparing video…"
        }
        .into();
        self.pending = self.view.available.then_some(item);
        self.prepare_youtube();
    }
    fn prepare_youtube(&mut self) {
        self.youtube_startup = (self.view.loading && self.video_source
            && self.selected.as_ref().is_some_and(|item| {
                crate::ha::music::youtube_video_id(&item.metadata.video_uri).is_some()
            })).then_some(YoutubeStartup::Queued);
        self.refresh_youtube_status(Instant::now());
    }
    fn refresh_youtube_status(&mut self, now: Instant) {
        let Some(phase) = self.youtube_startup else { return; };
        let status = match (self.italian, phase) {
            (true, YoutubeStartup::Queued) => "Attendo che il lettore sia libero…",
            (false, YoutubeStartup::Queued) => "Waiting for the player…",
            (italian, YoutubeStartup::Extracting(started))
                if now.saturating_duration_since(started) >= Duration::from_secs(12) =>
            {
                if italian {
                    "La ricerca su YouTube sta impiegando più del previsto…"
                } else {
                    "Finding the video on YouTube is taking longer than expected…"
                }
            }
            (true, YoutubeStartup::Extracting(_)) => "Cerco un video compatibile su YouTube…",
            (false, YoutubeStartup::Extracting(_)) => "Finding a compatible video on YouTube…",
            (true, YoutubeStartup::Checking) => "Video trovato. Verifico che si possa riprodurre…",
            (false, YoutubeStartup::Checking) => "Video found. Checking that it can play…",
            (true, YoutubeStartup::FirstFrame) => "Apro il video. Attendo il primo fotogramma…",
            (false, YoutubeStartup::FirstFrame) => "Opening the video. Waiting for the first frame…",
        };
        if self.view.status != status {
            self.view.status = status.into();
        }
    }
    pub fn action(&mut self, action: &str) {
        if self.link.is_none() || !self.view.available {
            return;
        }
        let command = match action {
            "toggle" if self.view.ready => Some(Command::Toggle),
            "backward" | "forward" => {
                self.request_seek(Seek::Relative(if action == "backward" { -15 } else { 15 }));
                None
            }
            "toggle" if !self.view.loading => {
                if let Some(item) = self.selected.clone() {
                    let position = if self.view.ended { 0 } else { self.view.position };
                    self.video_start = position;
                    if self.wants_audio() {
                        self.audio_start = Some(position);
                    }
                    self.audio_resume_paused = false;
                    self.active = true;
                    self.pending = Some(item);
                    self.view.loading = true;
                    self.view.status = if self.italian { "Preparo la riproduzione…" } else { "Preparing playback…" }.into();
                    self.reset_progress();
                    self.startup_retried = false;
                    self.deadline = Some(Instant::now() + Duration::from_secs(24));
                    self.prepare_youtube();
                }
                None
            }
            _ => None,
        };
        if let Some(command) = command {
            if let Some(link) = &self.link {
                let _ = link.tx.try_send(command);
            }
        }
    }
    pub fn seek_to(&mut self, seconds: i32) {
        if self.view.duration > 0 && seconds >= 0 {
            self.request_seek(Seek::Absolute(seconds as u64));
        }
    }
    fn request_seek(&mut self, seek: Seek) {
        if !self.view.seekable || self.seek_attempt.is_some() {
            return;
        }
        let target = seek.target(self.view.position, self.view.duration);
        if target == self.view.position {
            return;
        }
        if self.view.ended && self.view.audio_only {
            if let Some(item) = self.selected.clone() {
                let timeline = self.view.duration;
                if self.catalog_audio {
                    self.select_catalog_audio(item, self.italian);
                } else {
                    self.select(item, self.italian, Some(target));
                }
                self.audio_start = Some(target);
                self.view.seek_target = Some(target);
                self.view.duration = timeline;
            }
            return;
        }
        if self.view.ended {
            return;
        }
        if self.link.as_ref().is_some_and(|link| link.tx.try_send(Command::Seek(Seek::Absolute(target))).is_ok()) {
            self.audio_resume_paused = !self.view.playing;
            self.seek_attempt = Some((self.view.seek, Instant::now()));
            self.view.seek_target = Some(target);
            self.view.seek_message = if self.italian { "Spostamento in corso…" } else { "Changing position…" }.into();
        } else {
            self.seek_failed();
        }
    }
    fn clear_seek(&mut self) {
        self.seek_attempt = None;
        self.view.seek_target = None;
        self.view.seek_message.clear();
    }
    fn seek_failed(&mut self) {
        self.clear_seek();
        self.view.seek_message = if self.italian { "Salto non confermato · riprova" } else { "Position not confirmed · retry" }.into();
    }
    fn reset_progress(&mut self) {
        self.clear_seek();
        self.view.timeline.clear();
        self.view.rendered_frames = 0;
        self.view.pcm_bytes = 0;
        self.view.seek = 0;
        self.view.position = 0;
        self.view.duration = 0;
        self.view.seekable = false;
        self.view.ended = false;
        self.first_frame = false;
    }
    fn failed(&mut self, reason: &str) {
        if self.view.audio_only
            && self.seek_attempt.is_some()
            && matches!(reason, "timeout" | "seek_timeout" | "network_or_device" | "helper_exited" | "first_frame_timeout")
            && let Some(target) = self.view.seek_target
        {
            if let Some(link) = &self.link {
                backend::cancel(link);
            }
            self.seek_attempt = None;
            self.generation = 0;
            self.audio_start = Some(target);
            self.pending = self.selected.clone();
            self.deadline = Some(Instant::now() + Duration::from_secs(24));
            self.first_frame = false;
            self.startup_retried = true;
            self.view.ready = false;
            self.view.loading = true;
            self.view.playing = false;
            self.view.seekable = false;
            self.view.seek_message = if self.italian {
                "Riconnetto dal punto scelto…"
            } else { "Reconnecting at the selected position…" }.into();
            return;
        }
        self.clear_seek();
        self.generation = 0;
        self.decoder_socket = None;
        self.requested_mode = None;
        self.deadline = None;
        let youtube_starting = self.youtube_startup.take().is_some();
        if let Some(link) = &self.link {
            backend::cancel(link);
        }
        if let Some(mut mirror) = self.mirror.take() {
            mirror.disconnect("podcast video failed");
        }
        self.view.ready = false;
        self.view.playing = false;
        self.view.seekable = false;
        if self.view.audio_only && self.first_frame {
            self.audio_start = Some(self.view.position);
        }
        if !youtube_starting && !self.first_frame && !self.startup_retried &&
            matches!(reason, "first_frame_timeout" | "render_timeout" | "timeout" | "decoder" | "network_or_device" | "url")
        {
            self.startup_retried = true;
            self.pending = self.selected.clone();
            if self.video_source && self.view.position > 0 {
                self.video_start = self.view.position;
                if self.wants_audio() {
                    self.audio_start = Some(self.view.position);
                }
            }
            self.reset_progress();
            self.deadline = Some(Instant::now() + Duration::from_secs(24));
            self.view.status = match (self.italian, self.view.audio_only) {
                (true, true) => "Riconnetto l’audio…",
                (false, true) => "Reconnecting audio…",
                (true, false) => "Riconnetto il video…",
                (false, false) => "Reconnecting video…",
            }.into();
            log::info!(event = "podcast_video_retry", stage = reason; "Retrying native podcast startup");
            return;
        }
        self.pending = None;
        self.view.loading = false;
        if matches!(reason, "mode_unavailable" | "mode_timeout") {
            self.view.status = if self.italian {
                "Passaggio audio/video non riuscito · riprova"
            } else {
                "Could not switch audio/video · retry"
            }.into();
            return;
        }
        if reason.starts_with("youtube_") {
            self.view.status = match (self.italian, reason) {
                (true, "youtube_timeout") => "YouTube non ha risposto in tempo. Riprova o torna agli episodi per ascoltare.",
                (false, "youtube_timeout") => "YouTube did not respond in time. Retry or return to the episodes to listen.",
                (true, "youtube_format") => "YouTube non offre un formato video compatibile. Torna agli episodi per ascoltare.",
                (false, "youtube_format") => "YouTube has no compatible video format. Return to the episodes to listen.",
                (true, "youtube_http") => "YouTube non ha reso disponibile il video. Riprova o torna agli episodi per ascoltare.",
                (false, "youtube_http") => "YouTube did not make the video available. Retry or return to the episodes to listen.",
                (true, "youtube_network") => "YouTube non è raggiungibile. Riprova o torna agli episodi per ascoltare.",
                (false, "youtube_network") => "YouTube could not be reached. Retry or return to the episodes to listen.",
                (true, "youtube_tools") => "Supporto video YouTube non disponibile su questo dispositivo.",
                (false, "youtube_tools") => "YouTube video support is unavailable on this device.",
                (true, _) => "Video YouTube non disponibile. Torna agli episodi per ascoltare.",
                (false, _) => "YouTube video unavailable. Return to the episodes to listen.",
            }.into();
            return;
        }
        if self.view.audio_only {
            self.view.status = match (self.italian, reason) {
                (true, "helper" | "missing_component" | "pipeline_setup") => "Supporto audio locale non disponibile",
                (false, "helper" | "missing_component" | "pipeline_setup") => "Local audio support unavailable",
                (true, "url" | "network_or_device") => "Sorgente audio non raggiungibile · riprova",
                (false, "url" | "network_or_device") => "Audio source unreachable · retry",
                (true, "media_format") => "Formato audio non compatibile",
                (false, "media_format") => "Unsupported audio format",
                (true, "seek_unavailable" | "seek_timeout") => "Impossibile raggiungere questa posizione · riprova",
                (false, "seek_unavailable" | "seek_timeout") => "Could not reach this position · retry",
                (true, _) => "Audio locale non disponibile · riprova",
                (false, _) => "Local audio unavailable · retry",
            }.into();
            return;
        }
        self.view.status = match (self.italian, reason) {
            (true, "helper" | "missing_component" | "pipeline_setup") => "Supporto video nativo non disponibile",
            (false, "helper" | "missing_component" | "pipeline_setup") => "Native video support unavailable",
            (true, "url" | "network_or_device") => "Sorgente video non raggiungibile · riprova",
            (false, "url" | "network_or_device") => "Video source unreachable · retry",
            (true, "missing_hls") => "Supporto PeerTube non disponibile su questo dispositivo",
            (false, "missing_hls") => "PeerTube playback unavailable on this device",
            (true, "player_busy") => "Lettore occupato · riprova",
            (false, "player_busy") => "Player busy · retry",
            (true, "media_format") => "Formato video non compatibile",
            (false, "media_format") => "Unsupported video format",
            (true, "seek_unavailable" | "seek_timeout") => "Impossibile raggiungere questa posizione · riprova",
            (false, "seek_unavailable" | "seek_timeout") => "Could not reach this position · retry",
            (true, "first_frame_timeout" | "render_timeout") => "Nessun fotogramma ricevuto · riprova",
            (false, "first_frame_timeout" | "render_timeout") => "No video frame received · retry",
            (true, _) => "Video non disponibile · riprova",
            (false, _) => "Video unavailable · retry",
        }.into();
    }
    fn mark_ready(&mut self) {
        self.first_frame = true;
        self.deadline = None;
        self.youtube_startup = None;
        self.view.ready = true;
        self.view.loading = false;
        self.view.status.clear();
    }
    fn deactivate(&mut self) {
        self.clear_seek();
        self.active = false;
        self.catalog_audio = false;
        self.view.minimized_video = false;
        self.decoder_socket = None;
        self.requested_mode = None;
        self.interrupted_since = None;
        self.pending = None;
        self.deadline = None;
        self.youtube_startup = None;
        self.generation = 0;
        if let Some(link) = &self.link {
            backend::cancel(link);
        }
        if let Some(mut mirror) = self.mirror.take() {
            mirror.disconnect("podcast closed");
        }
        self.view.ready = false;
        self.view.loading = false;
        self.view.playing = false;
        self.view.seekable = false;
    }
    pub fn tick<S: Screen>(
        &mut self,
        screen: &S,
        visible: bool,
        camera_busy: bool,
        italian: bool,
        ducked: bool,
    ) -> Vec<Update> {
        let mut updates = vec![];
        backend::duck(ducked);
        let now = Instant::now();
        if ducked {
            self.interrupted_since.get_or_insert(now);
        } else if let Some(since) = self.interrupted_since.take() {
            if let Some(end) = &mut self.deadline {
                *end += now.duration_since(since);
            }
            if let Some((_, started)) = &mut self.seek_attempt {
                *started += now.duration_since(since);
            }
        }
        if !visible && self.active && !self.catalog_audio && !self.view.minimized_video {
            self.deactivate();
            screen.set_podcast_video_frame(slint::Image::default());
            updates.push(Update::Closed);
        }
        let audio = self.wants_audio();
        if self.active && (audio || !camera_busy) && !backend::session_busy() {
            if let Some(item) = self.pending.take() {
                if let Some(link) = &self.link {
                    self.view.audio_only = audio;
                    let start = audio.then_some(self.audio_start.unwrap_or(self.video_start));
                    match backend::request(link, item, start, self.video_source, self.video_start) {
                        Ok(g) => {
                            self.generation = g;
                            if self.youtube_startup.is_some() {
                                self.deadline = Some(Instant::now()
                                    + backend::YOUTUBE_RESOLVE_DEADLINE + Duration::from_secs(2));
                            }
                        }
                        Err(_) => {
                            self.view.loading = false;
                            self.youtube_startup = None;
                            self.view.status = if italian {
                                "Lettore occupato · riprova"
                            } else {
                                "Player busy · retry"
                            }
                            .into();
                            updates.push(Update::Closed);
                        }
                    }
                }
            }
        }
        let incoming: Vec<_> = self
            .link
            .as_ref()
            .map(|l| l.rx.try_iter().collect())
            .unwrap_or_default();
        for event in incoming {
            if !self.active {
                continue;
            }
            match event {
                Event::Resolving(g, progress) if g == self.generation && self.youtube_startup.is_some() => {
                    self.youtube_startup = Some(match progress {
                        SourceProgress::Extracting => YoutubeStartup::Extracting(Instant::now()),
                        SourceProgress::Checking => YoutubeStartup::Checking,
                    });
                }
                Event::Opened(g, item, socket) if g == self.generation => {
                    if self.youtube_startup.is_some() {
                        self.youtube_startup = Some(YoutubeStartup::FirstFrame);
                        self.deadline = Some(Instant::now() + Duration::from_secs(12));
                    }
                    if !self.view.audio_only && !audio {
                        self.mirror = Some(Mirror::new(socket.clone()));
                    }
                    self.decoder_socket = Some(socket);
                    self.view.playing = !self.audio_resume_paused;
                    updates.push(Update::Opened(item));
                    if self.view.playing && let Some(link) = &self.link {
                        let _ = link.tx.try_send(Command::Play);
                    }
                }
                Event::Status(g, status) if g == self.generation => {
                    if !status.error.is_empty() {
                        self.failed(&status.error);
                        updates.push(Update::Closed);
                        continue;
                    }
                    if status.ended {
                        self.clear_seek();
                        self.view.ended = true;
                        self.youtube_startup = None;
                        self.deadline = None;
                        self.view.loading = false;
                        self.view.playing = false;
                        self.view.position = self.view.duration;
                        if self.view.audio_only { self.audio_start = Some(0); }
                        self.view.status = if italian { "Riproduzione terminata" } else { "Playback ended" }.into();
                        updates.push(Update::Playing(false));
                        continue;
                    }
                    if let Some(requested) = self.requested_mode {
                        if status.audio_only != Some(requested) {
                            continue;
                        }
                        self.requested_mode = None;
                        self.view.audio_only = requested;
                        self.view.ready = !status.playing;
                        if self.view.ready {
                            self.view.loading = false;
                            self.view.status.clear();
                        }
                        if !requested && !audio {
                            self.mirror = self.decoder_socket.clone().map(Mirror::new);
                        }
                        if let Some(item) = self.selected.clone() {
                            self.view.playing = status.playing;
                            updates.push(Update::Opened(item));
                        }
                    }
                    if self.seek_attempt.is_some_and(|(previous, _)| {
                        status.ended || (status.seek > previous && !status.preparing
                            && (status.frames > 0 || !self.view.audio_only && !status.playing))
                    }) {
                        self.clear_seek();
                    }
                    if self.view.audio_only && !self.first_frame && status.frames > 0 && !status.preparing {
                        self.mark_ready();
                        if self.seek_attempt.is_none() { self.clear_seek(); }
                    }
                    self.view.playing = status.playing;
                    self.view.position = status.position;
                    if status.duration > 0 || self.view.seek_target.is_none() {
                        self.view.duration = status.duration;
                    }
                    self.view.seekable = self.first_frame && !status.ended &&
                        (status.seekable || (self.view.seekable && status.frames == 0));
                    self.view.seek = status.seek;
                    self.view.pcm_bytes = status.pcm_bytes;
                    self.view.timeline = format!(
                        "{} / {}",
                        time(status.position),
                        if status.duration > 0 {
                            time(status.duration)
                        } else {
                            "—".into()
                        }
                    );
                    updates.push(Update::Playing(status.playing));
                }
                Event::Stopped(g) if g == self.generation => {
                    self.clear_seek();
                    self.deadline = None;
                    self.youtube_startup = None;
                    self.decoder_socket = None;
                    self.requested_mode = None;
                    self.view.seekable &= self.view.audio_only && self.view.ended;
                    self.view.ready = false;
                    self.view.loading = false;
                    self.view.playing = false;
                    if let Some(mut mirror) = self.mirror.take() {
                        mirror.disconnect("podcast video stopped");
                    }
                    updates.push(Update::Closed);
                }
                Event::Failed(g, reason) if g == self.generation => {
                    self.failed(reason);
                    updates.push(Update::Closed);
                }
                _ => {}
            }
        }
        if self.active && self.video_source && self.decoder_socket.is_some()
            && self.requested_mode.is_none() && self.view.audio_only != audio
            && (audio || !camera_busy)
            && self.link.as_ref().is_some_and(|link| link.tx.try_send(Command::Mode {
                generation: self.generation,
                audio,
                position: self.view.seek_target,
            }).is_ok())
        {
            self.requested_mode = Some(audio);
            self.video_start = self.view.seek_target.unwrap_or(self.view.position);
            self.first_frame = false;
            self.view.ready = false;
            self.view.loading = true;
            self.view.seekable = false;
            self.clear_seek();
            self.youtube_startup = None;
            self.deadline = Some(Instant::now() + Duration::from_secs(22));
            self.view.status = match (italian, audio) {
                (true, true) => "Passo all’audio…",
                (false, true) => "Switching to audio…",
                (true, false) => "Riapro il video…",
                (false, false) => "Reopening video…",
            }.into();
            if let Some(mut mirror) = self.mirror.take() {
                mirror.disconnect("podcast mode change");
            }
            screen.set_podcast_video_frame(slint::Image::default());
        }
        if self.active {
            if let Some((image, _, _)) = self.mirror.as_mut().and_then(Mirror::poll) {
                screen.set_podcast_video_frame(image);
                self.view.rendered_frames += 1;
                if !self.first_frame {
                    self.mark_ready();
                }
            }
        }
        let now = Instant::now();
        self.refresh_youtube_status(now);
        if !ducked && self.view.loading && self.deadline.is_some_and(|end| now >= end) {
            let reason = match self.youtube_startup {
                Some(YoutubeStartup::Queued) => "player_busy",
                Some(YoutubeStartup::Extracting(_) | YoutubeStartup::Checking) => "youtube_timeout",
                _ => "render_timeout",
            };
            log::warn!(event = "podcast_video_failed", stage = reason; "Podcast video startup timed out");
            self.failed(reason);
            updates.push(Update::Closed);
        }
        if !ducked && self.seek_attempt.is_some_and(|(_, started)| started.elapsed() >= Duration::from_secs(18)) {
            if self.view.audio_only {
                self.failed("seek_timeout");
                updates.push(Update::Closed);
            } else {
                self.seek_failed();
            }
            updates.push(Update::Playing(self.view.playing));
        }
        screen.set_podcast_video(&self.view);
        updates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn youtube_slow_extraction_and_timeout_are_distinct_from_other_startup_steps() {
        let mut player = Controller { video_available: true, ..Default::default() };
        for (italian, source, waiting, extracting, slow, checking, opening, failed) in [
            (true, "ytmusic_free--film-73://podcast_episode/PL_north|abc_def-365",
             "Attendo che il lettore sia libero", "Cerco un video compatibile", "più del previsto",
             "Video trovato", "primo fotogramma", "non ha risposto in tempo"),
            (false, "ytmusic_free--other-42://podcast_episode/PL_west|c_Dx-987654",
             "Waiting for the player", "Finding a compatible video", "longer than expected",
             "Video found", "first frame", "did not respond in time"),
        ] {
            let mut item = Item::default();
            item.metadata.video_uri = source.into();
            player.select(item, italian, None);
            assert!(player.view.status.contains(waiting));
            let now = Instant::now();
            for (phase, status) in [
                (YoutubeStartup::Extracting(now), extracting),
                (YoutubeStartup::Extracting(now - Duration::from_secs(13)), slow),
                (YoutubeStartup::Checking, checking),
                (YoutubeStartup::FirstFrame, opening),
            ] {
                player.youtube_startup = Some(phase);
                player.refresh_youtube_status(now);
                assert!(player.view.loading && player.view.status.contains(status));
            }
            player.failed("youtube_timeout");
            assert!(!player.view.loading && player.view.status.contains(failed));
            assert!(player.pending.is_none());
            assert!(player.youtube_startup.is_none());
            player.refresh_youtube_status(now);
            assert!(player.view.status.contains(failed));
        }
    }

    #[test]
    fn audio_seek_reconnects_once_at_the_requested_position_while_paused() {
        let mut player = Controller::default();
        player.select_catalog_audio(Item {
            uri: "https://journal.example/episode-470.mp3".into(),
            ..Default::default()
        }, true);
        player.view.duration = 3600;
        player.view.position = 37;
        player.view.seek_target = Some(1206);
        player.seek_attempt = Some((0, Instant::now()));
        player.audio_resume_paused = true;
        player.failed("network_or_device");
        assert_eq!(player.audio_start, Some(1206));
        assert_eq!(player.view.seek_target, Some(1206));
        assert_eq!(player.view.duration, 3600);
        assert!(player.audio_resume_paused);
        assert!(player.view.loading && player.pending.is_some());
        player.failed("network_or_device");
        assert!(!player.view.loading && player.pending.is_none());
        assert!(player.view.seek_target.is_none());
    }
}
