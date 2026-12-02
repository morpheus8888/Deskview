// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! One fresh headless process per skin, so screenshots include unchanged scene items.
use home_companion::core::Phase;
use home_companion::ui::{
    Screen,
    music::View,
    renderer,
    screen::{Demo, ScreenOptions, Ui, UiOptions, save_png},
};
use slint::ComponentHandle;
use std::{path::Path, rc::Rc};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let skin = args
        .get(1)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(7)
        .clamp(0, 34);
    let night = args.get(2).is_some_and(|s| s == "night");
    let page = args.get(3).map(String::as_str).unwrap_or("music");
    let out = args
        .get(4)
        .map(String::as_str)
        .unwrap_or("/tmp/retrodeck.png");
    let prepared = renderer::prepare_fb(renderer::Kind::Headless, Path::new(""), 0).unwrap();
    let app = prepared.screen.clone_strong();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, _rx) = std::sync::mpsc::channel();
    let options = UiOptions {
        locales: locale::repo_locales(),
        language: "it".into(),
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
    let ui = Ui::new(prepared.screen, character, options, tx).unwrap();
    ui.show(Phase::Home);
    Screen::set_page(&app, page);
    slint::platform::update_timers_and_animations();
    Screen::set_clock(&app, "10:30");
    let mut view = View {
        italian: true,
        radio_dial_cursor: args
            .get(5)
            .and_then(|s| s.strip_prefix("--cursor="))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        radio_skin: skin,
        radio_night: night,
        radio_station: "RDS relax".into(),
        radio_detail: "Italia · Chill".into(),
        radio_position: "R 001".into(),
        status: "La tua radio digitale".into(),
        ..Default::default()
    };
    view.player.title = "RDS relax".into();
    view.player.artist = "Squeezelite · Music Assistant".into();
    view.player.playing = true;
    view.player.available = true;
    view.player.volume = 35;
    app.set_catalog(&view);
    app.set_radio_level(60);
    assert_eq!(app.get_radio_skin(), skin);
    assert_eq!(app.get_radio_night(), night);
    save_png(&app, Path::new(out)).unwrap();
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status
            .lines()
            .filter(|l| l.starts_with("VmRSS:") || l.starts_with("VmHWM:"))
        {
            eprintln!("{line}");
        }
    }
    if args.get(5).is_some_and(|s| s == "--exercise") {
        use slint::platform::{PointerEventButton, WindowEvent};
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let captured = events.clone();
        app.on_catalog_action(move |action, index| {
            captured.borrow_mut().push((action.to_string(), index))
        });
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
        };
        tap(400., 720.);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("tune-play".into(), 0)]
        );
        let start = slint::LogicalPosition::new(400., 620.);
        let end = slint::LogicalPosition::new(500., 720.);
        ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {
            position: start,
            button: PointerEventButton::Left,
        });
        ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position: end });
        ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {
            position: end,
            button: PointerEventButton::Left,
        });
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("tune".into(), 4)]
        );
        // Crossing atan2's -180/180 seam must remain a small rotation in either direction.
        let drag = |points: &[(f32, f32)]| {
            let first = slint::LogicalPosition::new(points[0].0, points[0].1);
            ComponentHandle::window(&app)
                .dispatch_event(WindowEvent::PointerMoved { position: first });
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerPressed {
                position: first,
                button: PointerEventButton::Left,
            });
            for &(x, y) in &points[1..] {
                ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(x, y),
                });
            }
            let end = points[points.len() - 1];
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(end.0, end.1),
                button: PointerEventButton::Left,
            });
        };
        drag(&[(300., 735.), (300., 705.)]);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("tune".into(), 1)]
        );
        drag(&[(300., 705.), (300., 735.)]);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("tune".into(), -1)]
        );
        drag(&[
            (400., 620.),
            (500., 720.),
            (400., 820.),
            (300., 720.),
            (400., 620.),
        ]);
        let revolution: Vec<_> = events.borrow_mut().drain(..).collect();
        assert!(revolution.iter().all(|(a, _)| a == "tune"));
        assert_eq!(revolution.iter().map(|(_, n)| n).sum::<i32>(), 15);
        for (x, y, mode) in [
            (250., 867., 6),
            (520., 867., 1),
            (250., 917., 2),
            (520., 917., 3),
            (250., 967., 4),
            (520., 967., 5),
        ] {
            tap(x, y);
            assert_eq!(
                events.borrow_mut().drain(..).collect::<Vec<_>>(),
                vec![("radio-mode".into(), mode)]
            );
        }
        app.set_radio_genres(true);
        tap(250., 867.);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("radio-genre".into(), 0)]
        );
        tap(300., 430.);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("radio-list".into(), 1)]
        );
        tap(688., 334.);
        assert_eq!(app.get_page(), "radio-appearance");
        slint::platform::update_timers_and_animations();
        app.set_radio_skin(7);
        events.borrow_mut().clear();
        tap(200., 340.);
        assert!(
            events.borrow().is_empty(),
            "browsing must not persist a skin"
        );
        tap(630., 1180.);
        tap(550., 340.);
        tap(570., 204.);
        assert!(
            events.borrow().is_empty(),
            "night preview must not write settings"
        );
        tap(400., 1180.);
        assert_eq!(
            events.borrow_mut().drain(..).collect::<Vec<_>>(),
            vec![("radio-apply".into(), 35 + 13)]
        );
        println!(
            "Touch checks passed: tap, drag without accidental play, six smart buttons, genres, list, appearance and skin selection"
        );
    }
}
