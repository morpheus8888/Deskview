// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera
//! One fresh headless process per view: snapshots include every unchanged scene item.
use home_companion::core::Phase;
use home_companion::ui::{
    Screen,
    frigate::View,
    renderer,
    screen::{Demo, ScreenOptions, Ui, UiOptions, save_png},
};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::{path::Path, rc::Rc};
fn qr(text: &str) -> Image {
    let (side, modules) = home_companion::ha::link::qr_modules(text).unwrap();
    let size = 264usize;
    let scale = size / side;
    let off = (size - side * scale) / 2;
    let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    for (i, p) in pixels.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % size, i / size);
        let dark = x >= off
            && y >= off
            && (x - off) / scale < side
            && (y - off) / scale < side
            && modules[(y - off) / scale * side + (x - off) / scale];
        let (r, g, b) = if dark { (3, 5, 13) } else { (239, 233, 223) };
        *p = Rgba8Pixel { r, g, b, a: 255 };
    }
    Image::from_rgba8(pixels)
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("settings");
    let output = args
        .get(2)
        .expect("usage: frigate_preview settings|address|qr|discovery|more OUTPUT [--exercise]");
    let prepared = renderer::prepare_fb(renderer::Kind::Headless, Path::new(""), 0).unwrap();
    let app = prepared.screen.clone_strong();
    let character = Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
    let (tx, _rx) = std::sync::mpsc::channel();
    let options = UiOptions {
        locales: locale::repo_locales(),
        language: "it".into(),
        sample_weather: false,
        demo: Demo::parse("frigate"),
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
    Screen::set_page(&app, if mode == "more" { "altro" } else { "frigate" });
    slint::platform::update_timers_and_animations();
    Screen::set_clock(&app, "14:32");
    let sample = "http://192.0.2.20:8124/frigate/0123456789abcdef0123456789abcdef";
    let view=View {
        italian:true,enabled:true,fps:15,latency:120,
        address:"rtsp://frigate.example:8554/birdseye".into(),
        status:if mode=="qr" {"Scansiona il QR per configurare Frigate dal telefono."}else if mode=="discovery" {"Frigate trovato. Scegli un indirizzo proposto, poi usa Verifica. La porta RTSP deve essere esposta sulla rete."}else{"Configura il flusso Birdseye o una singola telecamera."}.into(),
        editing:if mode=="address" {"address"}else{""}.into(),
        qr_url:if mode=="qr" {sample}else{""}.into(),
        candidates:if mode=="discovery" {vec!["rtsp://frigate.example:8554/birdseye".into(),"rtsp://ha.example:8554/birdseye · HA app".into()]}else{vec![]},
        ..Default::default()
    };
    app.set_frigate(&view, (mode == "qr").then(|| qr(sample)));
    save_png(&app, Path::new(output)).unwrap();
    if args.iter().any(|a| a == "--exercise") {
        use slint::platform::{PointerEventButton, WindowEvent};
        use std::cell::RefCell;
        let actions = Rc::new(RefCell::new(Vec::new()));
        let capture = actions.clone();
        app.on_frigate_action(move |action, index| {
            capture.borrow_mut().push((action.to_string(), index))
        });
        let keys = Rc::new(RefCell::new(Vec::new()));
        let capture = keys.clone();
        app.on_frigate_edit(move |key| capture.borrow_mut().push(key.to_string()));
        let tap = |x, y| {
            let position = slint::LogicalPosition::new(x, y);
            let button = PointerEventButton::Left;
            ComponentHandle::window(&app).dispatch_event(WindowEvent::PointerMoved { position });
            ComponentHandle::window(&app)
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ComponentHandle::window(&app)
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        };
        match mode {
            "settings" => {
                tap(400., 308.);
                tap(200., 400.);
                tap(570., 400.);
                tap(400., 626.);
                tap(480., 754.);
                tap(480., 878.);
                tap(400., 1160.);
                tap(630., 1160.);
                let got = actions.borrow();
                for expected in [
                    ("discover", 0),
                    ("edit", 0),
                    ("qr", 0),
                    ("enabled", 0),
                    ("fps", 15),
                    ("latency", 300),
                    ("check", 0),
                    ("preview", 0),
                ] {
                    assert!(
                        got.iter().any(|(a, i)| a == expected.0 && *i == expected.1),
                        "missing {expected:?}: {got:?}"
                    );
                }
            }
            "address" => {
                tap(88., 640.);
                tap(600., 900.);
                tap(580., 1160.);
                assert_eq!(keys.borrow().as_slice(), ["q", "backspace"]);
                assert!(actions.borrow().iter().any(|(a, _)| a == "save"));
            }
            "qr" => {
                tap(400., 1160.);
                assert!(actions.borrow().iter().any(|(a, _)| a == "qr-close"));
            }
            "discovery" => {
                tap(400., 968.);
                assert!(
                    actions
                        .borrow()
                        .iter()
                        .any(|(a, i)| a == "select" && *i == 0)
                );
            }
            "more" => {
                tap(220., 548.);
                assert_eq!(Screen::get_page(&app), "frigate");
            }
            _ => panic!("unknown preview mode"),
        }
    }
}
