// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! Fresh-process native screenshots and touch checks; no live services or audio.
use home_companion::core::Phase;
use home_companion::ha::music::Item;
use home_companion::ui::{
    Screen,
    music::View,
    screen::{Demo, ScreenOptions, Ui, UiOptions, save_png},
};
use slint::{
    Model, ComponentHandle,
    platform::{PointerEventButton, WindowEvent},
};
use std::{path::Path, rc::Rc, time::{Duration, Instant}};
use slint::platform::{Platform, WindowAdapter, software_renderer::{MinimalSoftwareWindow, RepaintBufferType}};
struct PreviewPlatform { window: Rc<MinimalSoftwareWindow>, start: Instant }
impl Platform for PreviewPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> { Ok(self.window.clone()) }
    fn duration_since_start(&self) -> Duration { self.start.elapsed() }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut preview_catalog:Option<View>=None;
    let state = args.get(1).map(String::as_str).unwrap_or("podcasts");
    let english_gallery = matches!(state, "calendar-choose-en" | "podcast-rss-en" | "youtube-podcast-episodes-en");
    let state = if english_gallery { state.trim_end_matches("-en") } else { state };
    let output = args.get(2).expect("output PNG path");
    // Snapshots allocate a fresh buffer: mark the whole scene dirty for every image.
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(PreviewPlatform { window:window.clone(), start:Instant::now() })).unwrap();
    window.set_size(slint::PhysicalSize::new(800,1280));
    let screen = <home_companion::ui::sw::CompanionWindow as Screen>::create().unwrap();
    let app = screen.clone_strong();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, _rx) = std::sync::mpsc::channel();
    let options = UiOptions {
        locales: locale::repo_locales(),
        language: if english_gallery || state == "help-en" { "en" } else { "it" }.into(),
        sample_weather: false,
        demo: Demo::parse("music"),
        screen: ScreenOptions {
            animations: false,
            ..Default::default()
        },
        state_dir: None,
        ha_linked: true,
        ha_host: None,
        setup_at_start: false,
        first_start: home_companion::settings::FirstStart {
            language: false,
            home_assistant: false,
        },
        link: None,
    };
    let ui = Ui::new(screen, character, options, tx).unwrap();
    ui.show(Phase::Home);
    Screen::set_clock(&app, "16:30");
    if state == "youtube-podcast-episodes" {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "music");
        Screen::set_catalog(&app, &View {
            italian: !english_gallery, category: 1, page: "1".into(),
            podcast_title: "A Walk Through Utrecht".into(), podcast_external: true, youtube_video:true, youtube_video_available:true,
            rows: vec![Item {
                uri: "ytmusic_free--film-73://podcast_episode/PL_example_272|abc_def-365".into(),
                name: "The Old Railway".into(), kind: "podcast_episode".into(),
                metadata: home_companion::ha::podcast::Metadata { duration: 1452, ..Default::default() },
                ..Default::default()
            }],
            ..Default::default()
        });
    } else if state == "youtube-podcast-search" {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "music");
        Screen::set_catalog(&app, &View {
            italian: true, category: 1, query: "Dutch history".into(), page: "1".into(),
            rows: vec![
                Item { uri: "podcast://itunes/10227".into(), name: "Coast Stories".into(),
                    kind: "podcast".into(), ..Default::default() },
                Item { uri: "ytmusic_free--film-73://podcast/PL_example_272".into(),
                    name: "A Walk Through Utrecht".into(), detail: "YouTube Music (Free)".into(),
                    kind: "podcast".into(), ..Default::default() },
            ],
            ..Default::default()
        });
    } else if let Some(sample) = state.strip_prefix("music-youtube-") {
        use home_companion::ha::music::YoutubeMusic;
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "music-settings");
        app.set_ha_linked(true);
        Screen::set_catalog(&app, &View {
            italian: true,
            receiver_enabled: true,
            receiver_available: true,
            youtube_video_available: true,
            youtube_music: match sample {
                "available" => YoutubeMusic::Available,
                "missing" => YoutubeMusic::Missing,
                _ => panic!("Unknown source preview"),
            },
            ..Default::default()
        });
    } else if matches!(state, "podcast-rss" | "podcast-catalogues") {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, if state == "podcast-rss" { "podcast-sources" } else { "settings" });
        let sources = [
            ("Tern Dispatch", "https://tern.example/programme?channel=764"),
            ("Fog Atlas", "https://atlas.example/recordings.xml"),
        ];
        Screen::set_catalog(&app, &View {
            italian: !english_gallery,
            podcast_local_available: true,
            podcast_preferences: home_companion::ha::podcast::Preferences {
                custom: vec![home_companion::ha::podcast::CustomCatalog {
                    url: "https://archive.example/programmes.opml".into(),
                    name: "Tern Archive".into(),
                    format: home_companion::ha::podcast::CatalogFormat::Opml,
                    enabled: false,
                }],
                ..Default::default()
            },
            podcast_sources: sources.into_iter().map(|(name, url)| Item {
                uri: format!("podcast://rss:{url}"),
                name: name.into(),
                kind: "podcast".into(),
                ..Default::default()
            }).collect(),
            ..Default::default()
        });
    } else if matches!(state, "podcast-audio" | "podcast-audio-recovery" | "podcast-audio-local") {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "music");
        slint::platform::update_timers_and_animations();
        Screen::set_catalog(&app, &home_companion::ui::music::View {
            category: 1,
            podcast_title: "Storie dall’oceano".into(),
            podcast_metadata: home_companion::ha::podcast::Metadata {
                publisher: "Osservatorio dell’oceano".into(),
                description: "Storie e ricerche sulla vita in mare.".into(),
                ..Default::default()
            },
            rows: vec![Item {
                uri: "https://audio.example/ep-391.mp3".into(),
                name: "Nel cuore della barriera corallina".into(),
                kind: "track".into(),
                metadata: home_companion::ha::podcast::Metadata { duration: 1800, ..Default::default() },
                ..Default::default()
            }],
            italian: true,
            page: "1 / 1".into(),
            podcast_audio_active: true,
            podcast_audio_recovery: state == "podcast-audio-recovery",
            podcast_local_player: (state == "podcast-audio-local").then_some(home_companion::ui::podcast_video::View {
                audio_only: true, ready: true, seekable: true, playing: true,
                title: "Nel cuore della barriera corallina".into(), duration: 1800, position: 185,
                ..Default::default()
            }),
            player: home_companion::ha::music::Player {
                media_id: "https://audio.example/ep-391.mp3".into(),
                title: "Nel cuore della barriera corallina".into(),
                artist: "Storie dall’oceano".into(),
                position: Some(185),
                duration: 1800,
                available: true,
                session: true,
                playing: true,
                can_seek: true,
                ..Default::default()
            },
            ..Default::default()
        });
    } else if state == "youtube-video-progress" {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "podcast-video");
        Screen::set_volume(&app, 50, false);
        app.set_catalog_italian(true);
    } else if state == "podcast-video" {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "podcast-video");
        Screen::set_volume(&app, 50, false);
        Screen::set_podcast_video(&app, &home_companion::ui::podcast_video::View {
            title: "Scienza in immagini · Episodio di esempio".into(),
            status: "Anteprima dei controlli · nessun video in riproduzione".into(),
            timeline: "0:02:15 / 0:34:20".into(),
            available: true, ready: true, seekable: true, position: 135, duration: 2060,
            ..Default::default()
        });
    } else if state.starts_with("home-v2-") {
        use home_companion::ui::home_calendar::{Data,Event};
        let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let mode=state.trim_start_matches("home-v2-");
        app.set_page("home".into());app.set_camera_enabled(mode!="no-camera");
        app.set_camera_status("Anteprima nativa · area video 800×600".into());
        app.set_weather_shown(mode=="weather");app.set_temperature("28°".into());
        app.set_clock("22:49".into());Screen::set_home_date(&app,"lunedì","16 novembre");
        app.set_music_playing(mode!="no-player");app.set_music_paused(mode=="paused");
        app.set_music_title("RDS Relax".into());app.set_music_source("Music Assistant".into());app.set_music_artist("".into());
        Screen::set_cards(&app,&[]);
        let mut data=Data {events:vec![Event {start:now-86400,end:now+14*86400,all_day:true,text:"Pratica da completare".into(),first_day:"2026-11-16".into(),last_day:"2026-11-30".into()},Event {start:now+12*3600,end:now+13*3600,text:"Dentista".into(),..Default::default()}]};
        if mode=="all-day-only" {data.events.truncate(1);}
        if mode=="empty" {data.events.clear();}
        if mode=="long" {
            data.events[0].text="Conferenza internazionale e riunione di coordinamento del progetto".into();
            data.events[1].text="Visita specialistica e controllo documenti presso lo studio associato".into();
            for i in 0..3 {data.events.push(Event {start:now+1800+i*100,end:now+2400+i*100,text:format!("Altro appuntamento {i}"),..Default::default()});}
            app.set_music_title("Un titolo musicale particolarmente lungo con artista e versione dal vivo".into());
            app.set_music_artist("Nome artista lungo · Album completo".into());
        }
        let view=data.summarize(now,true,|_|"Domani 09:30".into(),|_|"30 nov".into());
        app.set_home_calendar(&view);
        if mode=="urgent" || mode=="no-camera" {
            Screen::set_cards(&app,&[home_companion::ui::CardView {kind:"timer",title:"Pasta".into(),text:"".into(),left:"02:45".into(),remaining:0.5,paused:false}]);
        }
    } else     if state == "ha-settings-audit" {
        // Keep the real Ui page callback: the regression must exercise the actual navigation.
        app.set_ha_linked(true);app.set_ha_status("Collegato".into());
        app.set_page("ha-settings".into());
    } else if state == "reminders-ongoing" {
        app.set_page("reminders".into());
        app.set_memories(&home_companion::ui::MemoriesView {
            present:true,
            calendar_events:vec![(0,"In corso · 16 nov – 30 nov · Tutto il giorno".into(),"Periodo di lavoro condiviso".into()),(7,"18 nov 10:00".into(),"Appuntamento futuro".into())],
            jobs:vec![(8,"17 nov 18:00".into(),"Promemoria locale".into())],
            ..Default::default()
        });
    } else if state == "music-standby-audit" {
        app.set_page("music-connection".into());
        app.set_catalog(&View {
            italian:true,connection:"Pronto · lettore in standby".into(),badge:0,
            checks:vec![home_companion::ui::HaLine {id:"receiver".into(),label:"Squeezelite".into(),detail:"Collegato al server musicale".into(),level:0,repair:false},home_companion::ui::HaLine{id:"volume".into(),label:"Volume unico".into(),detail:"Lettore in standby · volume al prossimo avvio".into(),level:3,repair:false}],
            ..Default::default()
        });
    } else if state.starts_with("frigate-check-") {
        // Synthetic observations: navigation keeps the shared native page controls.
        Screen::on_page_changed(&app, |_| {});
        let mode=state.trim_start_matches("frigate-check-");
        app.set_frigate(&home_companion::ui::frigate::View {
            italian:mode!="english",enabled:mode!="disabled",configured:mode!="fresh",
            badge:match mode {"fresh"|"auth"=>1,"failed"=>2,_=>0},
            address:if mode=="fresh" {"Nessun indirizzo configurato"} else if mode=="english" {"rtsp://archive.example:9554/camera_z91"} else {"rtsp://video.example:8554/shared_42"}.into(),
            diagnostic:match mode {
                "fresh"=>"Configura un indirizzo video nelle Impostazioni.",
                "auth"=>"Autenticazione RTSP richiesta: verifica le credenziali nelle Impostazioni o prova Anteprima.",
                "failed"=>"Flusso non raggiungibile: controlla rete, host e porta RTSP.",
                "disabled"=>"Video disattivato",
                "english"=>"RTSP stream reachable. Preview also checks video decoding.",
                _=>"Flusso RTSP raggiungibile. Anteprima verifica anche le immagini."
            }.into(),..Default::default()
        },None);
        app.set_camera_badge(if mode=="decoder-failed" {2} else if mode=="healthy" {0} else if mode=="suspended" {1} else {-1});
        app.set_camera_status("Telecamere non disponibili · nuovo tentativo in corso".into());
        app.set_ha_status("Collegato".into());app.set_music_connection("Collegato".into());
        app.set_ha_badge(0);app.set_music_badge(0);
        app.set_page(if mode=="more" {"altro"} else {"frigate"}.into());
    } else if state.starts_with("diagnostics-") || state == "settings-connections" || state == "frigate-settings" {
        Screen::on_page_changed(&app, |_| {});
        let healthy=state=="diagnostics-healthy";
        let warning=state=="diagnostics-warning";
        let level=if healthy {0} else if warning {1} else {2};
        app.set_ha_badge(level);app.set_music_badge(if healthy {0} else {1});
        app.set_frigate_badge(level);app.set_frigate_diagnostic(if healthy {"Collegamento verificato"} else {"Collegamento da controllare"}.into());
        app.set_frigate_enabled(true);app.set_frigate_configured(true);app.set_camera_badge(-1);
        app.set_ha_status(if healthy {"Collegato"} else {"Da controllare"}.into());
        app.set_music_connection(if healthy {"Collegato"} else {"Da verificare"}.into());
        app.set_frigate_address("rtsp://video.example:8554/shared_42".into());
        Screen::set_page(&app,if state=="settings-connections" {"settings"} else if state=="frigate-settings" {"frigate-settings"} else if state=="diagnostics-frigate" {"frigate"} else {"altro"});
    } else if state == "calendar-choose" || state == "calendar-empty" {
        Screen::on_page_changed(&app, |_| {});Screen::set_page(&app,"calendars");
        let l=locale::load(&locale::repo_locales(),if english_gallery {"en"} else {"it"}).unwrap();
        let mut view=home_companion::ui::calendars::View {title:l.text("calendar_title").into(),account:"Account: Example user".into(),intro:l.text("calendar_intro").into(),status:l.text(if state=="calendar-empty" {"calendar_empty"} else {"calendar_hint"}).into(),refresh:l.text("calendar_refresh").into(),save:l.text("calendar_save").into(),ready:true,..Default::default()};
        if state!="calendar-empty" {
            view.rows=vec![home_companion::ui::calendars::Row {id:"calendar.work_42".into(),name:(if english_gallery {"Work"} else {"Lavoro"}).into(),detail:"calendar.work_42".into(),selected:true,available:true,..Default::default()},home_companion::ui::calendars::Row {id:"calendar.family_8".into(),name:(if english_gallery {"Family and shared events"} else {"Famiglia e appuntamenti condivisi"}).into(),detail:"calendar.family_8".into(),available:true,..Default::default()},home_companion::ui::calendars::Row {id:"calendar.external_17".into(),name:(if english_gallery {"External calendar"} else {"Calendario esterno"}).into(),detail:l.text("calendar_unavailable").into(),..Default::default()}];
        }
        Screen::set_calendar_settings(&app,&view);
    } else if state == "calendar-ok" || state == "calendar-error" {
        Screen::on_page_changed(&app, |_| {});
        Screen::set_page(&app, "ha");
        let status = if state == "calendar-ok" { serde_json::json!({"code":"ok", "checked_at":home_companion::ha::auth::now_secs(), "calendars":1, "events":3}) }
            else {serde_json::json!({"code":"unavailable"})};
        let row=home_companion::ha::setup::calendar_row(Some(&status));
        let l=locale::load(&locale::repo_locales(), "it").unwrap();
        Screen::set_ha_page(&app,&home_companion::ui::HaPageView {
            rows:vec![home_companion::ui::HaLine {id:row.id.clone(), label:l.text("ha_row_calendar").into(), detail:row.detail(|k|l.text(k).into()),
                level:if state=="calendar-ok" {0} else {2},repair:row.repair}],
            configured:true, ..Default::default()
        });
    } else if state == "help" || state.starts_with("help-") {
        // Synthetic grammars must not be replaced by the real controller's file read.
        if matches!(state, "help-empty" | "help-long") { Screen::on_page_changed(&app, |_| {}); }
        Screen::set_page(&app, "voice-help");
        let italian = state != "help-en";
        app.set_catalog_italian(italian);
        let grammar = if italian { include_str!("../../../characters/alfred/grammar/it.toml") }
            else { include_str!("../../../characters/alfred/grammar/en.toml") };
        let mut rows = home_companion::ui::voice_help::rows(grammar, italian).unwrap();
        let wake = if state == "help-long" { "Hello Companion Aurora" } else { "Okay Alfred" };
        if state == "help-empty" { rows.clear(); }
        if state == "help-long" {
            // An unrelated character/installation with long Unicode titles and many aliases.
            rows = (0..4).map(|i| (format!("Comando personalizzato {i} · più parole nel titolo"),
                (0..18).map(|j| format!("• frase alternativa {j}: riapri la raccolta delle registrazioni della conferenza internazionale di domani mattina – Zürich Québec"))
                    .collect::<Vec<_>>().join("\n"))).collect();
        }
        app.set_voice_help(wake, &rows);
    } else {
        Screen::set_page(&app, "music");
        slint::platform::update_timers_and_animations();
        let mut view = View {
            category: 1,
            italian: true,
            page: "1".into(),
            status: "Podcast in italiano · tocca per gli episodi".into(),
            ..Default::default()
        };
        view.rows = [
            ("Alessandro Barbero", "Storia"),
            ("Ci vuole una scienza", "Il Post · Scienze"),
            ("Indagini", "Il Post · Cronaca"),
            ("Morning", "Il Post · Attualità"),
            ("Scientificast", "Scientificast · Scienze"),
            ("Stories", "Società"),
            ("Digitalia", "Tecnologia"),
            ("Tintoria", "Intrattenimento"),
        ]
        .into_iter()
        .map(|(name, detail)| Item {
            uri: "podcast://itunes/123".into(),
            name: name.into(),
            detail: detail.into(),
            kind: "podcast".into(),
            metadata:home_companion::ha::podcast::Metadata {published:"2026-11-17".into(),publisher:detail.into(),description:"Una descrizione del podcast, disponibile nella sua pagina con autore e copertina.".into(),..Default::default()},
        })
        .collect();
        if let Ok(path)=std::env::var("ALFRED_PODCAST_PREVIEW_ROWS") {
            view.rows=serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        }
        if state=="podcast-favorites" {view.podcast_favourites=true;view.next=true;view.podcast_favorite_uris=view.rows.iter().map(|r|r.uri.clone()).chain((100..111).map(|id|format!("podcast://itunes/{id}"))).collect();}
        if state == "podcast-videos" {
            view.podcast_videos = true;
            for (row, title) in view.rows.iter_mut().zip([
                "Science in Pictures", "Città in movimento", "A Visual History", "Wildlife Field Notes",
                "Il laboratorio", "Architecture on Screen", "Spacewatch", "Making Books",
            ]) {
                row.name = title.into();
            }
        }
        if state.starts_with("podcast-recent") {
            view.podcast_recent = true;
            view.status.clear();
            view.podcast_favorite_uris = view.rows.iter().map(|r|r.uri.clone()).collect();
            let episodes = [
                ("La vita segreta delle stelle", "2026-11-24", 2510),
                ("Una domanda di scienza per tutti", "2026-11-23", 2170),
                ("L’ultimo indizio", "2026-11-22", 3470),
                ("Le notizie di lunedì", "2026-11-21", 1560),
                ("La fisica delle onde", "2026-11-20", 2730),
                ("Una conversazione a teatro", "2026-11-19", 5390),
            ];
            view.rows.truncate(6);
            for (i, (row, (title, date, duration))) in view.rows.iter_mut().zip(episodes).enumerate() {
                row.detail = std::mem::replace(&mut row.name, title.into());
                row.kind = "track".into();
                row.uri = format!("https://audio.example/episode-{i}.mp3");
                row.metadata.published = date.into();
                row.metadata.duration = duration;
                row.metadata.duration_estimated = i == 0;
                row.metadata.duration_pending = i == 2;
                if i == 2 { row.metadata.duration = 0; }
            }
            if let Some(row) = view.rows.get_mut(1) {
                row.metadata.video_uri = "https://video.example/episode.mp4".into();
            }
            if let Some(row) = view.rows.get_mut(3) {
                row.kind = "podcast_episode".into();
                row.uri = "ytmusic_free--hill_43://podcast_episode/PL_woods|abc_def-365".into();
            }
            view.page = "1 / 4".into();
            view.next = true;
            if state == "podcast-recent-empty" {
                view.rows.clear();
                view.podcast_favorite_uris.clear();
                view.next = false;
                view.status = "Nessun preferito · aggiungilo con il cuore".into();
            }
        }
        if state=="podcast-detail" {
            view.podcast_title="Un podcast da ascoltare".into();view.podcast_metadata=home_companion::ha::podcast::Metadata {publisher:"Autore del podcast".into(),description:"La descrizione completa e le informazioni sull’autore sono all’interno del podcast. I dati tecnici non compaiono nella lista.".into(),..Default::default()};
            if std::env::var_os("ALFRED_PODCAST_PREVIEW_ROWS").is_some() {view.podcast_title=view.rows[0].name.clone();view.podcast_metadata=view.rows[0].metadata.clone();}
            for (i,row) in view.rows.iter_mut().enumerate() {row.kind="track".into();row.name=format!("Episodio {} · Una storia da ascoltare",i+1);row.metadata.duration=2700;}
        }
        view.player.volume = 40;
        app.set_catalog(&view);preview_catalog=Some(view);
    }
    let shot = |path: &Path| {
        ComponentHandle::window(&app).set_size(slint::PhysicalSize::new(801,1280));
        ComponentHandle::window(&app).set_size(slint::PhysicalSize::new(800,1280));
        if state.starts_with("frigate-check-") {
            // Snapshot into a fresh buffer: invalidate cached rendering for unchanged icons too.
            window.request_redraw();
            window.draw_if_needed(|renderer| {
                renderer.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
                renderer.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            });
        }
        save_png(&app,path).unwrap();
    };
    if state == "youtube-video-progress" {
        use home_companion::podcast_video::{Command, Event, Link, SourceProgress};
        use home_companion::ui::podcast_video::Controller;
        use std::sync::mpsc;

        let (command_tx, commands) = mpsc::sync_channel(8);
        let (events, event_rx) = mpsc::channel();
        let mut player = Controller::default();
        player.configure(Some(Link { tx: command_tx, rx: event_rx }), true);
        let mut item = Item { name: "Scienza in immagini · Episodio di esempio".into(), ..Default::default() };
        item.metadata.video_uri = "ytmusic_free--sample-73://podcast_episode/PL_mock|abc_def-365".into();
        player.select(item.clone(), true, None);
        player.tick(&app, true, false, true, false);
        let Command::Open(_, generation, None, _, _) = commands.try_recv().unwrap() else {
            panic!("Video must request a native session");
        };
        events.send(Event::Resolving(generation.wrapping_add(1), SourceProgress::Checking)).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(player.view.status.starts_with("Attendo"));
        events.send(Event::Resolving(generation, SourceProgress::Extracting)).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(player.view.status.starts_with("Cerco"));
        shot(Path::new(output));
        events.send(Event::Resolving(generation, SourceProgress::Checking)).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(player.view.status.starts_with("Video trovato"));
        shot(&Path::new(output).with_extension("checking.png"));
        events.send(Event::Opened(generation, item, "/run/example-video-preview/frames.sock".into())).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(player.view.status.contains("primo fotogramma"));
        shot(&Path::new(output).with_extension("opening.png"));

        let actions = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let record = actions.clone();
        Screen::on_podcast_video_action(&app, move |action| record.borrow_mut().push(action));
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            let window = ComponentHandle::window(&app);
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        tap(400., 1180.);
        tap(90., 64.);
        assert_eq!(*actions.borrow(), ["back"]);
        events.send(Event::Failed(generation, "render_timeout")).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(!player.view.loading && player.view.status.starts_with("Nessun fotogramma"));
        tap(400., 1180.);
        assert_eq!(*actions.borrow(), ["back", "toggle"]);
        player.action("toggle");
        player.tick(&app, true, false, true, false);
        let new_generation = commands.try_iter().find_map(|command| match command {
            Command::Open(_, generation, None, _, _) => Some(generation),
            _ => None,
        }).unwrap();
        events.send(Event::Failed(new_generation, "youtube_timeout")).unwrap();
        player.tick(&app, true, false, true, false);
        assert!(!player.view.loading && player.view.status.contains("non ha risposto in tempo"));
        shot(&Path::new(output).with_extension("timeout.png"));
        return;
    }
    shot(Path::new(output));
    if english_gallery { return; }
    if state == "podcast-video" {
        let actions = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let record = actions.clone();
        Screen::on_podcast_video_action(&app, move |action| record.borrow_mut().push(action));
        let seeks = Rc::new(std::cell::RefCell::new(Vec::<i32>::new()));
        let record = seeks.clone();
        Screen::on_podcast_video_seek(&app, move |seconds| record.borrow_mut().push(seconds));
        let window = ComponentHandle::window(&app);
        let button = PointerEventButton::Left;
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        for (x, y) in [(168., 1180.), (400., 1180.), (632., 1180.), (150., 990.), (640., 990.), (90., 64.)] {
            tap(x, y);
        }
        tap(180., 500.);
        assert_eq!(actions.borrow().len(), 6);
        tap(180., 500.);
        tap(600., 500.);
        tap(600., 500.);
        tap(400., 922.);
        let start = slint::LogicalPosition::new(150., 922.);
        let end = slint::LogicalPosition::new(800., 922.);
        window.dispatch_event(WindowEvent::PointerMoved { position: start });
        window.dispatch_event(WindowEvent::PointerPressed { position: start, button });
        window.dispatch_event(WindowEvent::PointerMoved { position: end });
        assert_eq!(*seeks.borrow(), [1030], "drag waits for release");
        window.dispatch_event(WindowEvent::PointerReleased { position: end, button });
        assert_eq!(*seeks.borrow(), [1030, 2060]);
        assert_eq!(*actions.borrow(), ["backward", "toggle", "forward", "volume-down", "volume-up", "back", "backward", "forward"]);

    }

    if state == "help" || state.starts_with("help-") {
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed { position, button });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        let check = Path::new(output).with_extension("check.png");
        let snapshot = || { shot(&check); std::fs::read(&check).unwrap() };
        let first = snapshot();
        if state == "help-empty" { assert_eq!(app.get_voice_help_rows().row_count(), 0); }
        if state == "help-long" { assert_eq!(app.get_voice_help_rows().row_count(), 4); }
        tap(168., 1180.);
        assert!(snapshot() == first, "Up at the beginning must be disabled");
        if state == "help-empty" {
            tap(632., 1180.);
            shot(&Path::new(output).with_extension("end.png"));
            let end = snapshot();
            tap(632., 1180.);
            assert!(snapshot() == end, "An empty guide clamps after its usage information");
            tap(168., 1180.);
            assert!(snapshot() == first, "The empty guide returns to its message");
        } else {
            // Match the physical fbdev input path: left-pointer down, motion, then release.
            let button = PointerEventButton::Left;
            let position = slint::LogicalPosition::new(340., 1000.);
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed { position, button });
            for y in [940., 880., 820., 760., 700., 640.] {
                std::thread::sleep(Duration::from_millis(16));
                ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(340., y) });
                slint::platform::update_timers_and_animations();
            }
            assert!(snapshot() != first, "Pointer dragging must scroll the actual native guide");
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(340., 640.), button });
            std::thread::sleep(Duration::from_millis(500));
            slint::platform::update_timers_and_animations();
            shot(&Path::new(output).with_extension("drag.png"));
            // Buttons cover the whole guide, overlap by 96 px, and clamp at both boundaries.
            let mut last = snapshot();
            let mut pages = 0;
            loop {
                tap(632., 1180.);
                let next = snapshot();
                if next == last { break; }
                pages += 1;
                assert!(pages < 128, "Down must reach a stable end");
                if pages == 1 { shot(&Path::new(output).with_extension("middle.png")); }
                last = next;
            }
            assert!(pages > 1, "Fixtures must exercise multiple screenfuls");
            if state == "help-long" { assert!(pages >= 8, "Wrapped aliases must contribute their full rendered height"); }
            shot(&Path::new(output).with_extension("end.png"));
            for _ in 0..pages + 3 { tap(168., 1180.); }
            assert!(snapshot() == first, "Every guide must return exactly to its beginning");
            println!("voice-help: pointer drag, {pages} button advances, end clamp and return passed");
        }
        tap(80., 64.);
        assert_eq!(app.get_page(), "altro", "Back returns to More with the real page callback");
        app.set_page("voice-help".into());
        slint::platform::update_timers_and_animations();
        let reopened = snapshot();
        tap(168., 1180.);
        assert!(snapshot() == reopened, "Reopening the guide starts at the top");
        std::fs::remove_file(check).unwrap();
    }
    if state.starts_with("home-v2-") {
        let mode=state.trim_start_matches("home-v2-");
        let actions=Rc::new(std::cell::RefCell::new(Vec::new()));let captured=actions.clone();
        app.on_music_toggle(move||captured.borrow_mut().push("pause"));let captured=actions.clone();app.on_music_next(move||captured.borrow_mut().push("next"));
        let tap=|x,y| {let position=slint::LogicalPosition::new(x,y);let button=PointerEventButton::Left;ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});};
        if mode!="no-player" {tap(600.,444.);assert!(actions.borrow().contains(&"pause"));tap(688.,444.);assert!(actions.borrow().contains(&"next"));}
        if mode=="urgent" {tap(300.,308.);assert_eq!(app.get_page(),"timers");}
        else if mode!="empty" {tap(300.,308.);assert_eq!(app.get_page(),"reminders");assert_eq!(app.get_page_back(),"home");}
        app.set_page("home".into());tap(632.,572.);assert_eq!(app.get_page(),"altro");
    }
    if state.starts_with("frigate-check-") {
        let mode=state.trim_start_matches("frigate-check-");
        let tap=|x,y| {let position=slint::LogicalPosition::new(x,y);let button=PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});};
        let expected=match mode {"fresh"=>"Da configurare","auth"=>"Da verificare","failed"|"decoder-failed"=>"Non collegato","disabled"=>"Disattivato","english"=>"Connected",_=>"Collegato"};
        assert_eq!(app.get_frigate_connection(),expected);
        let attention=app.get_frigate_attention();
        if mode=="more" {tap(240.,540.);assert_eq!(app.get_page(),"frigate");}
        let actions=Rc::new(std::cell::RefCell::new(Vec::new()));let capture=actions.clone();
        app.on_frigate_action(move |a,_|capture.borrow_mut().push(a.to_string()));
        tap(168.,1160.);
        if attention>0 {
            assert_eq!(app.get_page(),"frigate-settings");
            tap(80.,64.);assert_eq!(app.get_page(),"frigate");
        } else {assert_eq!(app.get_page(),"frigate","Healthy/disabled diagnostics have no routine Settings action");}
        tap(400.,1160.);assert!(actions.borrow().iter().any(|a|a=="check"));
        tap(632.,1160.);assert_eq!(actions.borrow().iter().any(|a|a=="preview"),mode!="disabled");
        tap(80.,64.);assert_eq!(app.get_page(),"altro");
        // Observations update overview health without opening the diagnostic page.
        app.set_frigate_enabled(true);app.set_frigate_configured(true);app.set_frigate_italian(true);
        app.set_camera_badge(1);app.set_frigate_badge(2);
        assert_eq!(app.get_frigate_attention(),2,"Failure takes precedence over a warning");
        app.set_frigate_badge(0);app.set_camera_badge(1);
        assert_eq!(app.get_frigate_attention(),0,"Navigation suspends a pending decoder without a stale warning");
        assert_eq!(app.get_frigate_connection(),"Collegato");
        app.set_camera_badge(2);assert_eq!(app.get_frigate_attention(),2,"A real decoder failure remains visible while suspended");
        app.set_camera_badge(0);
        assert_eq!(app.get_frigate_attention(),0);assert_eq!(app.get_frigate_connection(),"Collegato");
        app.set_frigate_badge(2);app.set_frigate_enabled(false);
        assert_eq!(app.get_frigate_attention(),0);assert_eq!(app.get_frigate_connection(),"Disattivato");
        app.set_page("settings".into());tap(300.,700.);assert_eq!(app.get_page(),"frigate-settings","Settings remains permanently available");
        tap(80.,64.);assert_eq!(app.get_page(),"settings");
    }
    if state == "ha-settings-audit" {
        let tap=|x,y| {let position=slint::LogicalPosition::new(x,y);let button=PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});};
        for y in [250.,280.,310.] {app.set_page("ha-settings".into());tap(300.,y);assert_eq!(app.get_page(),"ha","The entire first row has its own target: y={y}");}
        for y in [326.,356.,388.] {app.set_page("ha-settings".into());tap(300.,y);assert_eq!(app.get_page(),"listening","The entire second row has its own target: y={y}");}
        tap(80.,64.);assert_eq!(app.get_page(),"ha-settings","Listening returns to its actual parent settings page");
        tap(80.,64.);assert_eq!(app.get_page(),"settings");
    }
    if state.starts_with("diagnostics-") || state == "settings-connections" {
        let tap=|x,y| {let position=slint::LogicalPosition::new(x,y);let button=PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});};
        if state=="settings-connections" {
            // Permanent settings links are available independently of health.
            tap(300.,548.); assert_eq!(app.get_page(),"ha-settings");
            app.set_page("settings".into());tap(300.,624.);assert_eq!(app.get_page(),"calendars");
            assert_eq!(app.get_calendar_back(),"settings");
            app.set_page("settings".into());tap(300.,700.);assert_eq!(app.get_page(),"frigate-settings");
            app.set_page("settings".into());tap(300.,776.);assert_eq!(app.get_page(),"music-settings");
        } else if state != "diagnostics-frigate" {
            tap(250.,420.); assert!(matches!(app.get_page().as_str(),"ha"|"setup"));
            app.set_page("altro".into());tap(560.,420.);assert_eq!(app.get_page(),"music-connection");
            app.set_page("altro".into());tap(240.,540.);assert_eq!(app.get_page(),"frigate");
        }
    }
    if state.starts_with("music-youtube-") {
        let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = actions.clone();
        Screen::on_catalog_action(&app, move |action, index| record.borrow_mut().push((action, index)));
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            for event in [WindowEvent::PointerMoved { position },
                WindowEvent::PointerPressed { position, button },
                WindowEvent::PointerReleased { position, button }] {
                ComponentHandle::window(&app).dispatch_event(event);
            }
        };
        tap(645., 1150.);
        assert!(actions.borrow().iter().any(|(action,_)| action == "check-youtube-music"));
        tap(300., 741.);
        assert_eq!(app.get_page(), "music-youtube-maintenance");
        shot(&Path::new(output).with_extension("guide.png"));
        tap(400., 305.);
        assert!(actions.borrow().iter().any(|(action,index)| action == "youtube-maintenance-guide" && *index == 0));
        app.set_music_guide_confirm(true);
        app.set_music_guide_message("Alfred aggiungerà la chiave pubblica e avvierà o riavvierà l’app SSH. La chiave consente operazioni amministrative tramite Docker. Autorizza solo su un server che amministri.".into());
        shot(&Path::new(output).with_extension("authorize.png"));
        tap(400., 401.);
        assert!(actions.borrow().iter().any(|(action,index)| action == "youtube-maintenance-guide" && *index == 1));
        app.set_music_guide_confirm(false);
        app.set_music_maintenance_selected("Chiave del Lenovo".into());
        app.set_music_maintenance_can_select(true);
        app.set_music_youtube_missing(true);
        app.set_music_guide_message("Chiave verificata. Puoi installare la sorgente o attivare la reinstallazione automatica.".into());
        shot(&Path::new(output).with_extension("authorized.png"));
        tap(400., 360.);
        tap(400., 580.);
        tap(702., 729.);
        assert!(actions.borrow().contains(&("youtube-maintenance-verify".into(), 0)));
        assert!(actions.borrow().contains(&("youtube-source-install".into(), 0)));
        assert!(actions.borrow().contains(&("youtube-maintenance-toggle".into(), 1)));
        app.set_music_maintenance_enabled(true);
        tap(702., 729.);
        assert!(actions.borrow().contains(&("youtube-maintenance-toggle".into(), 0)));
        tap(90., 64.);
        assert_eq!(app.get_page(), "music-settings");
    }
    if state == "calendar-choose" {
        let got=Rc::new(std::cell::RefCell::new(Vec::new()));let capture=got.clone();
        app.on_calendar_action(move |a,i|capture.borrow_mut().push((a.to_string(),i)));
        let tap=|x,y| {let position=slint::LogicalPosition::new(x,y);let button=PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});};
        tap(300.,495.);tap(400.,1160.);tap(160.,1160.);
        assert!(got.borrow().contains(&("toggle".into(),1)),"Shared calendar can be selected by touch: {:?}",got.borrow());
        assert!(got.borrow().iter().any(|(a,_)|a=="save"));assert!(got.borrow().iter().any(|(a,_)|a=="refresh"));
    }
    if matches!(state, "podcast-rss" | "podcast-catalogues") {
        let chosen = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = chosen.clone();
        Screen::on_catalog_action(&app, move |name, choice| record.borrow_mut().push((name, choice)));
        let added = Rc::new(std::cell::RefCell::new(Vec::new()));
        let record = added.clone();
        Screen::on_podcast_catalog_add(&app, move |url, gpodder| record.borrow_mut().push((url, gpodder)));
        let window = ComponentHandle::window(&app);
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
            slint::platform::update_timers_and_animations();
        };
        if state == "podcast-catalogues" {
            tap(300., 852.);
            assert_eq!(app.get_page(), "podcast-sources", "Podcast stays in Settings");
        }
        tap(400., 144.);
        shot(&Path::new(output).with_extension("catalogues.png"));
        tap(664., 377.);
        tap(500., 753.);
        tap(654., 753.);
        tap(654., 753.);
        tap(554., 234.);
        shot(&Path::new(output).with_extension("add.png"));
        tap(552., 226.);
        tap(172., 480.);
        shot(&Path::new(output).with_extension("keyboard.png"));
        tap(418., 888.);
        tap(94., 659.);
        tap(575., 480.);
        assert_eq!(*added.borrow(), [("https://q".into(), true)]);
        tap(616., 144.);
        shot(&Path::new(output).with_extension("preferences.png"));
        tap(416., 292.);
        tap(398., 450.);
        tap(575., 606.);
        assert_eq!(*chosen.borrow(), [
            ("podcast-catalog-toggle".into(), 0),
            ("podcast-catalog-toggle".into(), 4),
            ("podcast-catalog-remove".into(), 0),
            ("podcast-language".into(), 1),
            ("podcast-recent-limit".into(), 24),
            ("podcast-output".into(), 1),
        ]);
        tap(81., 64.);
        assert_eq!(app.get_page(), "settings");
    }
    if matches!(state, "podcast-audio" | "podcast-audio-recovery" | "podcast-audio-local") {
        let observed = Rc::new(std::cell::RefCell::new(Vec::<(String, i32)>::new()));
        let record = observed.clone();
        Screen::on_catalog_action(&app, move |name, value| record.borrow_mut().push((name, value)));
        let window = ComponentHandle::window(&app);
        let button = PointerEventButton::Left;
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            window.dispatch_event(WindowEvent::PointerMoved { position });
            window.dispatch_event(WindowEvent::PointerPressed { position, button });
            window.dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        if state == "podcast-audio-recovery" {
            tap(400., 1007.);
            assert_eq!(*observed.borrow(), [("podcast-local-audio".into(), 0)]);
            return;
        }
        tap(400., 1041.);
        tap(168., 1180.);
        tap(632., 1180.);
        tap(170., 1080.);
        tap(170., 1080.);
        tap(390., 1080.);
        tap(390., 1080.);
        assert_eq!(*observed.borrow(), [
            ("podcast-seek".into(), 900), ("podcast-jump".into(), -15), ("podcast-jump".into(), 15),
            ("podcast-jump".into(), -15), ("podcast-jump".into(), 15),
        ]);
    }

    if matches!(state, "podcasts" | "podcast-recent" | "podcast-videos") {
        let actions = Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = actions.clone();
        app.on_catalog_action(move |a, i| captured.borrow_mut().push((a.to_string(), i)));
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            ComponentHandle::window(&app)
                .dispatch_event(WindowEvent::PointerMoved { position });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
        };
        if state == "podcast-videos" {
            tap(690., 280.);
            tap(200., 433.);
            assert_eq!(*actions.borrow(), [("podcast-shelf".into(), 3), ("play".into(), 0)]);
            tap(642., 338.);
            assert_eq!(app.get_page(), "podcast-sources");
            shot(&Path::new(output).with_extension("add.png"));
            tap(90., 64.);
            assert_eq!(app.get_page(), "music");
            return;
        }
        if state == "podcast-recent" {
            tap(250., 280.);
            tap(424., 280.);
            tap(640., 342.);
            for i in 0..6 {
                tap(235., 416. + i as f32 * 94.);
            }
            tap(680., 510.);
            tap(660., 978.);
            let mut expected = vec![("podcast-shelf".into(), 1), ("podcast-shelf".into(), 2)];
            expected.push(("podcast-refresh".into(), 0));
            expected.extend((0..6).map(|i| ("play".into(), i)));
            expected.extend([("video".into(), 1), ("page".into(), 1)]);
            assert_eq!(*actions.borrow(), expected);
            return;
        }
        // Simulate a player poll between pointer down/up. Unchanged rows must keep
        // their model, otherwise Slint discards the pressed tile and loses the tap.
        let mut view=preview_catalog.as_ref().unwrap().clone();
        for i in 0..8 {
            let position=slint::LogicalPosition::new(200.+(i%2) as f32*344.,430.+(i/2) as f32*142.);
            let button=PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {position});
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {position,button});
            view.rows[i as usize].metadata.published="2026-11-16".into();
            app.set_catalog(&view);
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {position,button});
            assert!(actions.borrow().iter().any(|(a,index)|a=="play" && *index==i),"A player refresh must preserve the press on tile {}",i);
            actions.borrow_mut().clear();
        }
        tap(250.,280.);assert!(actions.borrow().iter().any(|(a,i)|a=="podcast-shelf" && *i==1));actions.borrow_mut().clear();
        tap(362.,476.);assert!(actions.borrow().iter().any(|(a,i)|a=="podcast-favorite" && *i==0));assert!(!actions.borrow().iter().any(|(a,_)|a=="play"));actions.borrow_mut().clear();
        tap(590., 280.);
        shot(&Path::new(output).with_extension("genres.png"));
        tap(160., 410.);
        assert!(
            actions
                .borrow()
                .iter()
                .any(|(a, i)| a == "podcast-genre" && *i == 3),
            "category picker is usable by touch: {:?}", actions.borrow()
        );
        actions.borrow_mut().clear();
        tap(300., 400.);
        assert!(
            actions.borrow().iter().any(|(a, i)| a == "play" && *i == 0),
            "show opens its episodes"
        );
        actions.borrow_mut().clear();
        tap(200., 1060.);
        assert_eq!(
            app.get_page(),
            "now-playing",
            "the old playback view remains reachable"
        );
        app.set_page("home".into());
        slint::platform::update_timers_and_animations();
        app.set_camera_enabled(true);
        app.set_music_playing(true);
        app.set_music_title("A session".into());
        shot(&Path::new(output).with_extension("home.png"));
        tap(400., 440.);
        assert_eq!(app.get_page(), "music", "home opens the custom catalog");
    }
}
