// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The UI thread's side of the body: character and language on the screen, the commands of
//! the core applied to it, the clock. `load_pose`, `set_character`, `set_language`,
//! `set_mouth`, `set_body_text`, `local_now` and `save_png` are copied from
//! crates/spike-ui/src/bin/companion-sim.rs (a binary: copying is the only way to share them),
//! made generic over [`Screen`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use character::{Animation, Character, Crop, Rgb, State};
use locale::Locale;
use slint::{Color, Image, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode};

use super::anim::{self, Clip, Mode, Playhead, Sequencer, Show, Timing};
use super::backlight::{Awake, Backlight, Fade, Levels, WakeSource};
use super::cards::{self, Alive, CardWords};
use super::light::{Auto, Curve};
use super::{AlarmLineView, MemoriesView, MusicView, Screen, SettingsView, TimerLineView};
use crate::alarms::Alarm;
use crate::brain_link::{BrainLink, BrainMsg};
use crate::core::{CoreEvent, MirrorInfo, Phase, UiCommand, UiEvent};
use crate::ha::weather::Weather;
use crate::history::History;
use crate::settings::Settings;
use crate::timers::{TimerView, now_unix};
use serde_json::json;

fn color(c: Rgb) -> Color {
    Color::from_rgb_u8(c.0, c.1, c.2)
}

/// How far (per channel) a pose's background may be from the character's and still count as it.
pub const PLATE_TOLERANCE: u8 = 6;

/// A pose picture cropped to `crop`, as a Slint image (RGBA). Pixels within
/// [`PLATE_TOLERANCE`] of `bg` become exactly `bg`: the pictures' backgrounds are a shade off
/// the window's, which shows as a faint rectangle around the stage on the panel in the dark.
pub fn load_pose(path: &Path, crop: Crop, bg: Rgb) -> Result<Image, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = vec![0; reader.output_buffer_size().ok_or("png too large")?];
    let info = reader
        .next_frame(&mut data)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let channels = info.color_type.samples();
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(crop.width(), crop.height());
    let out = buf.make_mut_slice();
    for y in 0..crop.height() {
        let row = &data[(crop.y0 + y) as usize * info.line_size..];
        for x in 0..crop.width() {
            let p = &row[(crop.x0 + x) as usize * channels..];
            let a = if channels == 4 { p[3] } else { 255 };
            let mut px = [p[0], p[1], p[2], a];
            character::flatten(&mut px, bg, PLATE_TOLERANCE);
            out[(y * crop.width() + x) as usize] = Rgba8Pixel {
                r: px[0],
                g: px[1],
                b: px[2],
                a,
            };
        }
    }
    Ok(Image::from_rgba8(buf))
}

/// The link's QR code as a picture of the page's 264 px square: dark modules on ivory, each
/// module a whole number of pixels (centred; the quiet zone takes the rest), so no module is
/// drawn wider than another.
pub(super) fn qr_image(text: &str) -> Option<Image> {
    const SIZE: usize = 264;
    let (side, modules) = crate::ha::link::qr_modules(text)?;
    let k = (SIZE / side).max(1);
    let size = SIZE.max(side * k);
    let off = (size - side * k) / 2;
    let (dark, light) = ([0x03, 0x05, 0x0d], [0xef, 0xe9, 0xdf]);
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(size as u32, size as u32);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i % size, i / size);
        let on = x >= off
            && y >= off
            && (x - off) / k < side
            && (y - off) / k < side
            && modules[(y - off) / k * side + (x - off) / k];
        let c = if on { dark } else { light };
        *px = Rgba8Pixel {
            r: c[0],
            g: c[1],
            b: c[2],
            a: 255,
        };
    }
    Some(Image::from_rgba8(buf))
}

/// A word of the locale with `{name}` filled in.
fn word(t: &Locale, key: &str, name: &str) -> String {
    t.text(key).replace("{name}", name)
}

/// The body's words of a language (locales/<code>.toml).
pub fn set_body_text<S: Screen>(app: &S, t: &Locale, name: &str, wake_word: &str) {
    app.set_words(&|k| word(t, k, name).replace("{wake_word}", wake_word));
    app.set_phrase_starting(t.text("starting"));
    // Monday first, one letter (L M M G V S D).
    let letters: Vec<String> = (1..=7)
        .map(|i| {
            t.days[i % 7]
                .chars()
                .next()
                .map_or(String::new(), |c| c.to_uppercase().collect())
        })
        .collect();
    app.set_day_letters(&letters);
}

pub fn set_character<S: Screen>(app: &S, c: &Character, lang: &str) {
    let p = c.phrases(lang);
    app.set_character_name(&c.name);
    app.set_character_background(color(c.background));
    app.set_color_listening(color(c.color(State::Listening)));
    app.set_color_thinking(color(c.color(State::Thinking)));
    app.set_color_speaking(color(c.color(State::Speaking)));
    app.set_color_error(color(c.color(State::Error)));
    app.set_phrase_listening(&p.listening);
    app.set_phrase_thinking(&p.thinking);
    app.set_phrase_error(&p.error);
    app.set_phrase_idle(&p.idle.replace("{wake_word}", &c.wake_word));
}

/// Everything that depends on the language; returns the locale in use (English if `lang`
/// has none).
pub fn set_language<S: Screen>(
    app: &S,
    c: &Character,
    locales: &Path,
    lang: &str,
) -> Result<Locale, String> {
    let text = locale::load_or_english(locales, lang).map_err(|e| e.join("; "))?;
    set_character(app, c, lang);
    set_body_text(app, &text, &c.name, &c.wake_word);
    let rows: Vec<(String, String, bool)> = c
        .languages()
        .map(|code| {
            let name = locale::load(locales, code).map_or_else(|_| code.to_uppercase(), |l| l.name);
            (code.to_string(), name, code == lang)
        })
        .collect();
    app.set_languages(&rows);
    Ok(text)
}

/// The mouth's box on screen, scaled and placed like the idle pose.
pub fn set_mouth<S: Screen>(app: &S, c: &Character) {
    let (_, crop) = c.pose(State::Idle);
    let scale = app.get_character_height() / crop.height() as f32;
    let left = app.get_character_cx() - crop.width() as f32 * scale / 2.0;
    let top = app.get_character_top();
    app.set_mouth(
        left + (c.mouth.x0 - crop.x0) as f32 * scale,
        top + (c.mouth.y0 - crop.y0) as f32 * scale,
        c.mouth.width() as f32 * scale,
        c.mouth.height() as f32 * scale,
    );
}

/// Local time as (day of week 0 = Sunday, day, month 0-11, hour, minute).
pub fn local_now() -> (usize, i32, usize, i32, i32) {
    // SAFETY: time(NULL) and localtime_r only write into the struct we pass.
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (
            tm.tm_wday as usize,
            tm.tm_mday,
            tm.tm_mon as usize,
            tm.tm_hour,
            tm.tm_min,
        )
    }
}

pub fn save_png<S: Screen>(app: &S, path: &Path) -> Result<(), String> {
    let buf = app
        .window()
        .take_snapshot()
        .map_err(|e| format!("take_snapshot: {e}"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), buf.width(), buf.height());
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| format!("png: {e}"))?;
    w.write_image_data(buf.as_bytes())
        .map_err(|e| format!("png: {e}"))?;
    log::info!(event = "screenshot", path = path.to_string_lossy().as_ref(); "screenshot {}", path.display());
    Ok(())
}

/// Screen state and pose of a phase.
fn view(p: Phase) -> (&'static str, State) {
    match p {
        Phase::Home => ("home", State::Idle),
        Phase::Offline => ("home", State::Offline),
        Phase::Ringing => ("ringing", State::TimerFinished),
        Phase::Listening => ("listening", State::Listening),
        Phase::Thinking => ("thinking", State::Thinking),
        Phase::Speaking => ("speaking", State::Speaking),
        Phase::Error => ("error", State::Error),
    }
}

/// Screen state (companion.slint) → pose, for the debug keys 1-5.
fn character_state(screen: &str) -> State {
    match screen {
        "listening" => State::Listening,
        "thinking" => State::Thinking,
        "speaking" => State::Speaking,
        "error" => State::Error,
        "ringing" => State::TimerFinished,
        _ => State::Idle,
    }
}

/// Fixed data for `--state` (golden screenshots and docs): nothing from the core is shown.
#[derive(Debug, Clone, Default)]
pub struct Demo {
    pub phase: Phase,
    /// The volume HUD shown at this percentage (`--state volume`).
    pub volume: Option<u8>,
    /// A desk page ("altro", "chat", "timers", "settings", "music", "setup", "screen").
    pub page: &'static str,
    /// A dialog over it ("suspend", "new-timer", "new-alarm").
    pub dialog: &'static str,
    pub cards: bool,
    pub night: bool,
    pub starting: bool,
    /// The Home Assistant page: 1 = a run in progress, 2 = "All set".
    pub ha: u8,
    /// `--state cards-setup`: the "Complete" card of the setup in Home Assistant on top.
    pub setup_card: bool,
    /// `--state reminder-due`: a reminder due now, full screen.
    pub notice: bool,
    /// `--state control` / `control-music`: the control center pulled down.
    pub control: bool,
    /// `--state mirror-*` / `home-mirroring`: a screen mirrored, its frame's size.
    pub mirror: Option<(u32, u32)>,
    /// `--state mirror-opening-NN`: the page's opening frozen at NN % (animation frames).
    pub mirror_at: Option<f32>,
    /// `--state first-ha-*`: the first start's Home Assistant page ("searching", "found", "none").
    pub find: &'static str,
}

/// The screens `--state` knows, for the golden screenshots (tools/shoot-golden.sh).
pub const DEMO_STATES: [&str; 44] = [
    "home",
    "cards",
    "cards-setup",
    "listening",
    "thinking",
    "speaking",
    "error",
    "offline",
    "ringing",
    "reminder-due",
    "volume",
    "altro",
    "chat",
    "timers",
    "settings",
    "language",
    "wake-settings",
    "screen",
    "motion",
    "frigate",
    "music",
    "setup",
    "ha",
    "ha-working",
    "ha-done",
    "memories",
    "shopping",
    "reminders",
    "night",
    "starting",
    "suspend",
    "new-timer",
    "new-alarm",
    "control",
    "control-music",
    "mirror-portrait",
    "mirror-landscape",
    "mirror-ipad",
    "mirror-listening",
    "home-mirroring",
    "first-language",
    "first-ha-searching",
    "first-ha-found",
    "first-ha-none",
];

impl Demo {
    /// `--state S`: a phase, a page, a dialog or a system state on fixed sample data.
    pub fn parse(s: &str) -> Option<Demo> {
        let home = Demo {
            phase: Phase::Home,
            page: "home",
            ..Default::default()
        };
        let page = |page: &'static str| Demo {
            page,
            ..home.clone()
        };
        let d = match s {
            "volume" => Demo {
                volume: Some(40),
                ..home.clone()
            },
            "cards" => Demo {
                cards: true,
                ..home.clone()
            },
            "reminder-due" => Demo {
                notice: true,
                ..home.clone()
            },
            "control" => Demo {
                control: true,
                ..home.clone()
            },
            "control-music" => Demo {
                control: true,
                cards: true,
                ..home.clone()
            },
            "mirror-portrait" => Demo {
                mirror: Some((368, 800)),
                ..page("mirror")
            },
            "mirror-landscape" => Demo {
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "mirror-ipad" => Demo {
                mirror: Some((1066, 800)),
                ..page("mirror")
            },
            "mirror-listening" => Demo {
                phase: Phase::Listening,
                mirror: Some((368, 800)),
                ..page("mirror")
            },
            // Not a golden one: the conversation bar over a landscape sender.
            "mirror-landscape-speaking" => Demo {
                phase: Phase::Speaking,
                mirror: Some((1280, 592)),
                ..page("mirror")
            },
            "home-mirroring" => Demo {
                mirror: Some((368, 800)),
                ..home.clone()
            },
            // Frames of the opening (not golden screenshots): mirror-opening-40 = 40 %, a
            // portrait phone; mirror-opening-landscape-40 the same with a landscape one.
            s if s.starts_with("mirror-opening-") => {
                let rest = &s["mirror-opening-".len()..];
                let (size, pct) = match rest.strip_prefix("landscape-") {
                    Some(p) => ((1280, 592), p),
                    None => ((368, 800), rest),
                };
                let pct: f32 = pct.parse().ok()?;
                Demo {
                    mirror: Some(size),
                    mirror_at: Some((pct / 100.0).clamp(0.0, 1.0)),
                    ..page("mirror")
                }
            }
            "cards-setup" => Demo {
                cards: true,
                setup_card: true,
                ..home.clone()
            },
            "night" => Demo {
                night: true,
                ..home.clone()
            },
            "starting" => Demo {
                starting: true,
                phase: Phase::Offline,
                ..home.clone()
            },
            "altro" | "chat" | "timers" | "settings" | "language" | "wake-settings" | "screen" | "motion"
            | "frigate" | "music" | "setup" | "ha" | "memories" | "reminders" | "shopping" => {
                page(DEMO_STATES.into_iter().find(|x| *x == s)?)
            }
            "first-language" => page("welcome"),
            "first-ha-searching" => Demo {
                find: "searching",
                ..page("find-ha")
            },
            "first-ha-found" => Demo {
                find: "found",
                ..page("find-ha")
            },
            "first-ha-none" => Demo {
                find: "none",
                ..page("find-ha")
            },
            "ha-working" => Demo {
                ha: 1,
                ..page("ha")
            },
            "ha-done" => Demo {
                ha: 2,
                ..page("ha")
            },
            "suspend" => Demo {
                dialog: "suspend",
                ..page("settings")
            },
            "new-timer" => Demo {
                dialog: "new-timer",
                ..page("timers")
            },
            "new-alarm" => Demo {
                dialog: "new-alarm",
                ..page("timers")
            },
            _ => Demo {
                phase: Phase::parse(s)?,
                ..home
            },
        };
        Some(d)
    }
}

/// How long the volume HUD stays after the last key.
pub const VOLUME_BAR: Duration = Duration::from_secs(2);
/// The controls over a mirrored screen that fills the panel stay this long after a touch
/// (as the home button over Home Assistant's view).
pub const MIRROR_CHROME: Duration = Duration::from_secs(4);
/// Mirroring on and no frame for this long: the decoder is stuck, the session is closed.
pub const MIRROR_NO_FRAME: Duration = Duration::from_secs(8);
/// A desk page left alone goes back home after this.
pub const PAGE_IDLE: Duration = Duration::from_secs(60);
/// The "Annulla" chip after a timer or an alarm is removed.
pub const UNDO: Duration = Duration::from_secs(5);
/// The last long answer stays as a card this long.
pub const ANSWER_CARD: Duration = Duration::from_secs(5 * 60);

/// Backlight, awake period and animations (config `[screen]`).
#[derive(Debug, Clone)]
pub struct ScreenOptions {
    /// `screen.backlight`: "" = none (the level is only logged).
    pub backlight: String,
    pub levels: Levels,
    /// Legacy configuration, retained for compatibility; DND never applies these caps.
    pub night_levels: Levels,
    /// Automatic brightness from the light sensor (light.rs): its curve; None = fixed levels.
    pub auto: Option<Curve>,
    pub awake_seconds: f32,
    pub animations: bool,
    pub loading_seconds: f32,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        ScreenOptions {
            backlight: String::new(),
            levels: Levels {
                idle: 600,
                active: 4095,
            },
            night_levels: Levels {
                idle: 40,
                active: 400,
            },
            auto: None,
            awake_seconds: 16.0,
            animations: true,
            loading_seconds: 30.0,
        }
    }
}

pub struct UiOptions {
    pub locales: PathBuf,
    pub language: String,
    /// Simulator: the sample weather is shown while Home Assistant gives none.
    pub sample_weather: bool,
    pub demo: Option<Demo>,
    pub screen: ScreenOptions,
    /// Where the conversations and the settings are kept (None: nowhere, as in `--state`).
    pub state_dir: Option<PathBuf>,
    /// A Home Assistant token is configured (else the setup page, at the first start).
    pub ha_linked: bool,
    /// Home Assistant's host, for the setup page.
    pub ha_host: Option<String>,
    /// Show the setup page at start when not linked (the device, not the simulator); the
    /// first-start pages too.
    pub setup_at_start: bool,
    /// What the first start still has to ask (the language, Home Assistant's address).
    pub first_start: crate::settings::FirstStart,
    /// The QR-code link of the setup page (None: no Home Assistant address, or `--state`). Its
    /// words are filled in when the page opens.
    pub link: Option<crate::ha::link::LinkSetup>,
}

/// The animation side of the UI.
struct Motion {
    seq: Sequencer,
    clips: HashMap<&'static str, Arc<Clip>>,
    incoming: Option<Receiver<Clip>>,
    playhead: Option<Playhead>,
    shown: Show,
    awake: Awake,
    backlight: Backlight,
    /// Start-up: until when the loading animation may play (None = over).
    loading_until: Option<Instant>,
    /// Frames presented and their CPU time, for the stats line.
    presented: u64,
    present_time: Duration,
}

/// Something removed by touch, kept for [`UNDO`] before it is really gone.
#[derive(Debug, Clone)]
enum Undo {
    Timer(String),
    Alarm(u32),
}

/// Freed sheets are many small blocks: glibc keeps them for later unless asked (`malloc_trim`).
fn give_back_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim only releases free heap memory; no pointer is involved.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// The night's animations: decoded from a little before the night to a little after it, freed
/// by day (their sheet is the largest).
const NIGHT_CLIPS: [&str; 3] = ["fall_asleep", "sleeping", "wake_from_sleep"];
/// How long before and after the night hours its animations are kept.

/// A reminder full screen: its id, since when, the time it was for ("15:00").
struct Notice {
    id: i64,
    since: Instant,
    when: String,
    /// The last time it sounded.
    sounded: Instant,
}

/// The screen stays bright this long for it, and again after each reminding sound (then it
/// dims like the home, the words stay until OK or "in 10 min").
pub const NOTICE_BRIGHT: Duration = Duration::from_secs(60);
/// Until OK (or "stop"), the reminder sounds again this often for its first minutes, then
/// every NOTICE_AGAIN_LATER (nobody home: not every 20 s for hours). By day only; the brain
/// also says it once after two minutes through Home Assistant.
pub const NOTICE_AGAIN: Duration = Duration::from_secs(15);
pub const NOTICE_AGAIN_FOR: Duration = Duration::from_secs(5 * 60);
pub const NOTICE_AGAIN_LATER: Duration = Duration::from_secs(3 * 60);
/// "In 10 min".
pub const NOTICE_SNOOZE_MIN: i64 = 10;

/// What the desk shows besides the core's phase.
#[derive(Default)]
struct Desk {
    /// (name, kind) of what rings.
    ringing: Vec<(String, String)>,
    ringing_since: Option<Instant>,
    timers: Vec<TimerView>,
    alarms: Vec<Alarm>,
    undo: Option<Undo>,
    /// The sentence heard in the conversation going on, and the answer.
    heard: String,
    answer: String,
    last_answer: Option<(String, Instant)>,
    /// When a page was last touched (a page left alone goes home).
    touched: Option<Instant>,
    /// Night mode is on now (the schedule).
    /// The night layout is on screen (the dimmed pose with it).
    music: Option<MusicView>,
    /// Reminder cards from home-companion-brain (id, title, text), oldest first; the first is on the home.
    reminders: Vec<(i64, String, String)>,
    /// The due reminder shown full screen (one of `reminders`), until OK or "in 10 min"
    /// (sounding again every NOTICE_AGAIN).
    notice: Option<Notice>,
    /// The "Ricordi" page as last received.
    memories: MemoriesView,
    /// The shopping list's open items (uid, text); None = not configured or not received yet.
    shopping: Option<Vec<(String, String)>>,
    /// home-companion-brain's reminders still to come (due, seconds since the epoch; text), soonest first.
    upcoming: Vec<(i64, String)>,
    home_calendar: super::home_calendar::Data,
    calendar_scope:String,
    /// The core's tiles of the control center (UiCommand::Control).
    control_airplay: Option<Option<String>>,
    mic_on: bool,
    mic_hardware_blocked: bool,
    /// The control center's Notte: night now (true) or day now (false) against the schedule,
    /// until the schedule itself comes to the same.
    /// The control center's brightness by hand, in percent (None: automatic).
    brightness_manual: Option<u8>,
    music_paused: bool,
    /// A phone or a tablet mirrors its screen (UiCommand::Mirror), and the page it opened over.
    mirror: Option<MirrorInfo>,
    mirror_back: String,
    /// The first setup is done: the home's card that opens Home Assistant (closed with its X).
    setup_ready: bool,
}

/// The UI controller (UI thread only).
pub struct Ui<S: Screen> {
    pub screen: S,
    /// AirPlay screen mirroring: the video socket's client while a sender mirrors.
    mirror: RefCell<Option<super::mirror_video::Mirror>>,
    /// The sender's picture's aspect ratio: UxPlay reports it before mirroring starts.
    mirror_aspect: Cell<Option<f32>>,
    character: Rc<Character>,
    opts: UiOptions,
    locale: RefCell<Locale>,
    /// The character at night (its sleeping pose, or idle dimmed).
    do_not_disturb: RefCell<crate::dnd::Handle>,
    dnd_snapshot: Cell<Option<crate::dnd::Snapshot>>,
    /// The memory of the start-up animation given back once (give_back_memory).
    trimmed: Cell<bool>,
    /// The core knows a reminder is full screen (UiEvent::Notice, for the stop word).
    notice_told: Cell<bool>,
    view: Cell<Phase>,
    core: Sender<CoreEvent>,
    motion: RefCell<Motion>,
    presence: RefCell<super::presence::Presence>,
    motion_debug_history: RefCell<Vec<String>>,
    motion_debug_key: RefCell<String>,
    /// Runs while the character moves (one tick per frame at the animations' fps).
    frame_timer: Timer,
    /// Hides the volume HUD.
    volume_timer: Timer,
    /// Hides the controls over a mirrored screen that fills the panel.
    mirror_timer: Timer,
    /// Ends the undo chip.
    undo_timer: Timer,
    /// The backlight's fade, and its 25 Hz steps while it runs.
    fade: Cell<Option<Fade>>,
    fade_timer: Timer,
    /// Automatic brightness (None: the configured levels).
    auto: RefCell<Option<Auto>>,
    lux_seq: Cell<u32>,
    /// The percentage on the HUD.
    volume: Cell<u8>,
    remote: Option<Receiver<super::remote::Request>>,
    remote_screen_off: Cell<bool>,
    /// The weather from Home Assistant (None = no real data: the box is hidden).
    weather: RefCell<Option<Weather>>,
    music_catalog: RefCell<super::music::Catalog>,
    podcast_video:RefCell<super::podcast_video::Controller>,
    podcast_music_assistant: Cell<bool>,
    wifi: RefCell<super::wifi::Wifi>,
    calendars:RefCell<super::calendars::Settings>,
    home_summary:RefCell<super::home_calendar::View>,
    frigate: RefCell<super::frigate::Frigate>,
    playback: RefCell<crate::playback::Sessions>,
    desk: RefCell<Desk>,
    history: RefCell<History>,
    settings: Option<Settings>,
    /// Linked to Home Assistant (a token of either kind); starts as `opts.ha_linked`.
    ha_linked: Cell<bool>,
    /// The back of a page was just pressed: the next page change makes the home or tap sound.
    back_pending: Cell<Option<Instant>>,
    /// The link in progress while the setup page is shown.
    link: RefCell<Option<crate::ha::link::Link>>,
    /// Just linked: when "linked" gives way to "opening Home Assistant…".
    link_done: Cell<Option<Instant>>,
    /// The Wi-Fi network's name, read when the setup page opens.
    wifi_name: RefCell<Option<String>>,
    /// home-companion-brain's control socket (None in demos).
    brain: Option<BrainLink>,
    /// Ticks of the shopping list, to its thread (crate::ha::todo).
    shop_tx: RefCell<Option<Sender<crate::ha::todo::ShopCmd>>>,
    /// The setup of Home Assistant (crate::ha::setup) and what its page shows.
    ha_setup: RefCell<Option<crate::ha::setup::Setup>>,
    ha_page: RefCell<HaPage>,
    /// The last "keep bright" while the QR code page listens.
    ha_keep: Cell<Option<Instant>>,
    /// The first start's welcome page is still to be answered.
    language_pending: Cell<bool>,
    /// The first start's search for Home Assistant on the network, while it runs.
    find: RefCell<Option<Receiver<crate::ha::discover::Outcome>>>,
    /// Home Assistant picked: the restart after "saving" has been on screen a moment.
    restart_timer: Timer,
    wake_choices: RefCell<Vec<crate::wake_choices::Choice>>,
    this: RefCell<Weak<Self>>,
}

/// Settings → Home Assistant, as the setup thread last told it.
#[derive(Default)]
struct HaPage {
    startup: Option<super::diagnostics::Startup>,
    check_failed: bool,
    pending_mode: Option<crate::ha::setup::listening::Mode>,
    rows: Vec<crate::ha::setup::Row>,
    status: String,
    busy: bool,
    /// The page opened right after the QR link: "All set" opens Home Assistant's view.
    after_link: bool,
    /// "All set" is on screen, waiting for its OK (then, after the link, the view opens).
    done: bool,
    /// The last run asked by the user (to say "All set" only after one).
    asked: bool,
    /// Something needs the user (checked by itself): a line on Settings.
    attention: bool,
    /// `--state ha`: set up already (no state file).
    demo_configured: bool,
}

impl HaPage {
    fn startup_timed_out(&self) -> bool {
        self.startup.as_ref().is_some_and(|startup| startup.timed_out())
    }

    fn needs_attention(&self) -> bool {
        self.attention || self.startup_timed_out()
    }
}

/// The nightly tidy-up's line on the "Ricordi" page.
fn tidy_line(l: &Locale, tidy: &serde_json::Value) -> String {
    match tidy.get("at").and_then(serde_json::Value::as_i64) {
        Some(at) if tidy["skipped"].as_str().unwrap_or("").is_empty() => {
            let n = |k: &str| tidy[k].as_u64().unwrap_or(0).to_string();
            l.text("tidy_line")
                .replace("{t}", &local_hm(at).0)
                .replace("{merged}", &n("merged"))
                .replace("{updated}", &n("updated"))
                .replace("{retired}", &n("invalidated"))
        }
        _ => l.text("tidy_none").to_string(),
    }
}

/// "5 nov" (the locale's month, three letters).
fn short_date(l: &Locale, ts: i64) -> String {
    let t = ts as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into `tm` only.
    if ts <= 0 || unsafe { libc::localtime_r(&t, &mut tm) }.is_null() {
        return String::new();
    }
    let month: String = l
        .months
        .get(tm.tm_mon as usize)
        .map(|m| m.chars().take(3).collect())
        .unwrap_or_default();
    format!("{} {month}", tm.tm_mday)
}

/// Wall clock for the bounded live motion event log.
fn motion_clock() -> String {
    // SAFETY: localtime_r only writes to the initialized local structure.
    unsafe {
        let time = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&time, &mut tm);
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

/// "14:02" of a time in seconds since the epoch, and the day it is on (days since the epoch, local).
fn local_hm(t: i64) -> (String, i64) {
    // SAFETY: localtime_r only writes into the struct we pass.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let tt = t as libc::time_t;
        libc::localtime_r(&tt, &mut tm);
        tm
    };
    let day = (t + tm.tm_gmtoff) / 86400;
    (format!("{:02}:{:02}", tm.tm_hour, tm.tm_min), day)
}

/// Whether `hour` is in the night hours `start..end` (they may cross midnight).
pub fn is_night(hour: u32, on: bool, start: u32, end: u32) -> bool {
    on && if start <= end {
        hour >= start && hour < end
    } else {
        hour >= start || hour < end
    }
}

impl<S: Screen> Ui<S> {
    /// Sets the character, the language, the callbacks and the first view (offline until
    /// Home Assistant connects).
    pub fn new(
        screen: S,
        character: Rc<Character>,
        mut opts: UiOptions,
        core: Sender<CoreEvent>,
    ) -> Result<Rc<Self>, String> {
        opts.screen.animations = false;
        let locale = set_language(&screen, &character, &opts.locales, &opts.language)?;
        set_mouth(&screen, &character);
        screen.set_notifications_hidden(false);
        let now = Instant::now();
        let demo = opts.demo.is_some();
        // This fork keeps voice/character metadata, but never decodes character artwork.
        let animated = false;
        // The loading animation first, then what the home needs, then the states.
        let mut wanted: Vec<Animation> = Vec::new();
        if animated {
            // The night's sheet (~19 MB decoded) only around the night: Ui::night_sheets.
            for name in character::ANIMATIONS
                .iter()
                .filter(|n| !NIGHT_CLIPS.contains(n))
            {
                if let Some(a) = character.animation(name) {
                    wanted.push(a.clone());
                }
            }
        }
        let loading = animated && character.animation("loading").is_some();
        let motion = Motion {
            seq: Sequencer::new(now),
            clips: HashMap::new(),
            incoming: (!wanted.is_empty())
                .then(|| anim::load_in_background(wanted, character.background)),
            playhead: None,
            shown: Show::Pose,
            awake: Awake::new(opts.screen.awake_seconds),
            backlight: Backlight::open(if demo { "" } else { &opts.screen.backlight }),
            loading_until: loading
                .then(|| now + Duration::from_secs_f32(opts.screen.loading_seconds)),
            presented: 0,
            present_time: Duration::ZERO,
        };
        let settings = opts.state_dir.as_deref().map(Settings::in_dir);
        let do_not_disturb = crate::dnd::Handle::load(false, settings.clone());
        let mut presence = super::presence::Presence::new(
            settings.as_ref().is_none_or(Settings::motion_screen),
            settings
                .as_ref()
                .map_or(5, Settings::motion_timeout_minutes),
            settings.as_ref().is_none_or(Settings::dimming),
            now,
        );
        presence.mode = settings.as_ref().map_or(1, Settings::motion_mode);
        if let Some(settings) = &settings {
            if let Err(error) = settings.sync_motion_sensitivity() {
                log::warn!("motion settings: {error}");
            }
        }
        let history = match (&opts.state_dir, &settings) {
            (Some(dir), Some(s)) => History::load(
                &dir.join("conversations.json"),
                s.keep_conversations(),
                now_unix() as i64,
            ),
            _ => History::in_memory(),
        };
        let opts_auto = opts.screen.auto.filter(|_| !demo).map(Auto::new);
        let opts_linked = opts.ha_linked;
        let opts_first = opts.first_start;
        let catalog_italian = opts.language == "it";
        let remote = if !demo && opts.state_dir.is_some() {
            super::remote::start()
                .map_err(|e| log::warn!("local control unavailable: {e}"))
                .ok()
        } else {
            None
        };
        let mut music_catalog = super::music::Catalog::new(catalog_italian, None);
        music_catalog.set_locale(&locale.code);
        if let Some(state) = opts.state_dir.as_deref() {
            music_catalog.podcast_state(state);
        }
        let ui = Rc::new(Ui {
            screen,
            mirror: RefCell::new(None),
            mirror_aspect: Cell::new(None),
            character,
            opts,
            locale: RefCell::new(locale),
            do_not_disturb: RefCell::new(do_not_disturb),
            dnd_snapshot: Cell::new(None),
            trimmed: Cell::new(false),
            notice_told: Cell::new(false),
            view: Cell::new(Phase::Offline),
            core,
            motion: RefCell::new(motion),
            presence: RefCell::new(presence),
            motion_debug_history: RefCell::new(Vec::new()),
            motion_debug_key: RefCell::new(String::new()),
            frame_timer: Timer::default(),
            volume_timer: Timer::default(),
            mirror_timer: Timer::default(),
            undo_timer: Timer::default(),
            fade: Cell::new(None),
            fade_timer: Timer::default(),
            auto: RefCell::new(opts_auto),
            lux_seq: Cell::new(0),
            volume: Cell::new(0),
            remote,
            remote_screen_off: Cell::new(false),
            weather: RefCell::new(None),
            music_catalog: RefCell::new(music_catalog),
            podcast_video:RefCell::new(Default::default()),
            podcast_music_assistant: Cell::new(settings.as_ref().is_some_and(Settings::podcast_music_assistant)),
            wifi: RefCell::new(super::wifi::Wifi::new(catalog_italian)),
            calendars:RefCell::new(super::calendars::Settings::default()),
            home_summary:RefCell::new(super::home_calendar::View::default()),
            frigate: RefCell::new(super::frigate::Frigate::new(
                Default::default(),
                None,
                None,
                catalog_italian,
            )),

            playback: RefCell::new(Default::default()),
            desk: RefCell::new(Desk {
                ..Default::default()
            }),
            history: RefCell::new(history),
            settings,
            ha_linked: Cell::new(opts_linked),
            back_pending: Cell::new(None),
            link: RefCell::new(None),
            link_done: Cell::new(None),
            wifi_name: RefCell::new(None),
            brain: (!demo).then(BrainLink::start),
            shop_tx: RefCell::new(None),
            ha_setup: RefCell::new(None),
            ha_page: RefCell::new(HaPage::default()),
            ha_keep: Cell::new(None),
            language_pending: Cell::new(opts_first.language),
            find: RefCell::new(None),
            restart_timer: Timer::default(),
            wake_choices: RefCell::new(Vec::new()),
            this: RefCell::new(Weak::new()),
        });
        *ui.this.borrow_mut() = Rc::downgrade(&ui);
        ui.set_welcome();
        ui.wire();
        ui.screen.set_error_pose(ui.pose(State::Error));
        match ui.opts.demo.clone() {
            Some(d) => ui.show_demo(d),
            None => {
                ui.screen.set_heard("");
                ui.screen.set_answer("");
                ui.screen.set_wave(&[0.0; 72]);
                ui.screen.set_music(None);
                ui.render_weather();
                ui.refresh_desk();
                ui.show(Phase::Offline);
                ui.tick_clock();
                if let Some(page) = ui.first_page() {
                    if matches!(page, "welcome" | "find-ha") {
                        // Nothing to wait for: the start-up animation would hide the page.
                        ui.end_loading();
                    }
                    log::info!(event = "first_start", page = page; "first start: page {page}");
                    ui.screen.set_page(page);
                    ui.on_page(page);
                }
            }
        }
        Ok(ui)
    }

    /// The tap sound for a control the UI drives itself (the home button over Home Assistant's
    /// view, whose touches never reach a Slint control).
    pub fn tap_sound(&self) {
        self.send(UiEvent::Tap);
    }

    /// Back home from Home Assistant's view, by the user (button, swipe, Vol+ Vol−).
    pub fn home_sound(&self) {
        self.send(UiEvent::Home);
    }

    /// A screenshot of the screen as it is (SIGUSR2): the core names the file.
    pub fn request_screenshot(&self) {
        self.send(UiEvent::Screenshot);
    }

    fn send(&self, e: UiEvent) {
        let _ = self.core.send(CoreEvent::Ui(e));
    }

    pub fn set_podcast_video(&self,link:Option<crate::podcast_video::Link>,gpu:bool){self.podcast_video.borrow_mut().configure(link,gpu);self.screen.set_podcast_video(&self.podcast_video.borrow().view);}
    pub fn poll_podcast_video(&self,_gpu:bool,camera_busy:bool){
        let page = self.screen.get_page();
        let mirror_over_podcast = page == super::mirror::PAGE
            && self.desk.borrow().mirror_back == "podcast-video";
        let interrupted = self.phase().in_conversation()
            || matches!(self.phase(), Phase::Ringing | Phase::Error)
            || self.noticing() || mirror_over_podcast;
        let updates = {
            let mut podcast = self.podcast_video.borrow_mut();
            podcast.set_mirrored(mirror_over_podcast);
            podcast.tick(&self.screen, page == "podcast-video" || mirror_over_podcast,
                camera_busy, self.locale.borrow().code == "it", interrupted)
        };
        let refresh_catalog = !updates.is_empty() && self.screen.get_page() == "music"
            && self.podcast_video.borrow().catalog_audio().is_some();
        for update in updates {match update {
            super::podcast_video::Update::Opened(item)=>{
                let (audio, playing) = {
                    let p = self.podcast_video.borrow();
                    (p.view.audio_only, p.view.playing)
                };
                self.update_playback(crate::playback::Source::PodcastVideo,Some(crate::airplay::NowPlaying {
                    title:item.name, artist:item.metadata.publisher, playing,
                    source:if audio {"Podcast audio"} else {"Podcast video"}.into(), ..Default::default()
                }));
            },
            super::podcast_video::Update::Playing(playing)=>{let now={let s=self.playback.borrow();s.source_now(crate::playback::Source::PodcastVideo).cloned()};if let Some(mut now)=now{now.playing=playing;self.update_playback(crate::playback::Source::PodcastVideo,Some(now));}},
            super::podcast_video::Update::Closed=>self.update_playback(crate::playback::Source::PodcastVideo,None),
        }}
        if refresh_catalog {
            self.render_catalog();
        }
        self.sync_podcast_chip();
    }
    fn sync_podcast_chip(&self) {
        let minimized = self.podcast_video.borrow().view.minimized_video;
        let focus = self.playback.borrow().active();
        self.screen.set_minimized_podcast(minimized
            && matches!(focus, None | Some(crate::playback::Source::PodcastVideo)));
    }
    fn stop_podcast(&self) -> bool {
        if !self.podcast_video.borrow_mut().stop() {
            return false;
        }
        self.screen.set_podcast_video_frame(Image::default());
        self.screen.set_podcast_video(&self.podcast_video.borrow().view);
        self.update_playback(crate::playback::Source::PodcastVideo, None);
        self.sync_podcast_chip();
        true
    }
    fn go_home(&self) {
        if self.screen.get_page() == "podcast-video" && self.podcast_video.borrow_mut().minimize() {
            self.sync_podcast_chip();
        }
        self.screen.set_page("home");
    }
    fn open_podcast_video(&self, index: i32) {
        let catalog = self.music_catalog.borrow();
        let Some(mut item) = catalog.view.rows.get(index as usize).cloned() else { return; };
        if catalog.view.youtube_video && catalog.view.youtube_video_available
            && crate::ha::music::youtube_video_id(&item.uri).is_some()
        {
            item.metadata.video_uri = item.uri.clone();
        } else if item.kind == "video" && item.metadata.video_uri.is_empty() {
            item.metadata.video_uri = item.uri.clone();
        }
        drop(catalog);
        if item.metadata.video_uri.is_empty() { return; }
        self.screen.set_podcast_video_frame(Image::default());
        self.podcast_video.borrow_mut().select(item, self.locale.borrow().code == "it", None);
        self.screen.set_page("podcast-video");
        self.on_page("podcast-video");
    }
    pub fn set_music_catalog(&self, link: crate::ha::music::Link) {
        let locale = self.locale.borrow();
        let mut catalog = super::music::Catalog::new(locale.code == "it", Some(link));
        catalog.set_locale(&locale.code);
        if let Some(state) = self.opts.state_dir.as_deref() { catalog.podcast_state(state); }
        catalog.check_on_open();
        *self.music_catalog.borrow_mut() = catalog;
        self.render_catalog();
    }
    fn render_catalog(&self) {
        let mut view = self.music_catalog.borrow().view.clone();
        let (local_available, local_player) = {
            let player = self.podcast_video.borrow();
            (player.local_audio_available(), player.catalog_audio().cloned())
        };
        view.podcast_local_available = local_available;
        view.podcast_music_assistant = self.podcast_music_assistant.get();
        view.podcast_audio_recovery &= local_available;
        if let Some(now) = self.playback.borrow().now() {
            if matches!(self.playback.borrow().active(), Some(crate::playback::Source::AirPlay | crate::playback::Source::PodcastVideo)) {
                view.podcast_audio_active = false;
            }
            view.player.title = now.title.clone();
            let source =
                if self.playback.borrow().active() == Some(crate::playback::Source::AirPlay) {
                    "AirPlay"
                } else if self.playback.borrow().active()==Some(crate::playback::Source::PodcastVideo) {now.source.as_str()} else {
                    "Squeezelite · Music Assistant"
                };
            view.player.artist = if now.artist.is_empty() {
                source.into()
            } else {
                format!("{} · {}", source, now.artist)
            };
            view.player.playing = now.playing;
            view.player.available = true;
        }
        if view.category == crate::ha::podcast::CATEGORY as i32
            && let Some(local) = local_player
        {
            view.podcast_audio_active = true;
            view.podcast_audio_recovery = false;
            view.player.title.clone_from(&local.title);
            view.player.artist = if view.italian { "Audio sul dispositivo" } else { "On this device" }.into();
            view.player.available = local.available && !local.loading;
            view.player.playing = local.playing;
            view.player.volume = i32::from(self.volume.get());
            view.podcast_local_player = Some(local);
        }
        let (skin, night) = self
            .settings
            .as_ref()
            .map(|s| s.radio_appearance())
            .unwrap_or_else(|| ("classic85".into(), false));
        view.radio_skin = super::retrodeck::index(&skin) as i32;
        view.radio_night = night;
        super::retrodeck::visible(
            self.screen.get_page() == "music" && view.category == 0 && !view.radio_list,
        );
        self.screen.set_catalog(&view);
    }
    pub fn configure_frigate(
        &self,
        cfg: super::camera::CameraCfg,
        state_dir: &Path,
        ha: Option<super::frigate::HaConnection>,
    ) -> super::camera::CameraCfg {
        let mut frigate = super::frigate::Frigate::new(
            cfg,
            Some(state_dir),
            ha,
            self.locale.borrow().code == "it",
        );
        frigate.view.italian = self.locale.borrow().code == "it";
        let cfg = frigate.config();
        *self.frigate.borrow_mut() = frigate;
        self.render_frigate(None);
        cfg
    }
    pub fn take_camera_config(&self) -> Option<super::camera::CameraCfg> {
        self.frigate.borrow_mut().take_config()
    }
    fn render_frigate(&self, qr: Option<Image>) {
        let f = self.frigate.borrow();
        let qr = qr.or_else(|| {
            if f.view.qr_url.is_empty() {
                None
            } else {
                qr_image(&f.view.qr_url)
            }
        });
        self.screen.set_frigate(&f.view, qr);
    }
    fn frigate_action(&self, action: &str, index: i32) {
        self.desk.borrow_mut().touched = Some(Instant::now());
        match action {
            "preview" => {
                if self.frigate.borrow().view.enabled {
                    self.screen.set_page("home");
                } else {
                    let mut f = self.frigate.borrow_mut();
                    f.view.status = if f.view.italian {
                        "Attiva Video nella Home per aprire l'anteprima."
                    } else {
                        "Enable Home video to open the preview."
                    }
                    .into();
                    drop(f);
                    self.render_frigate(None);
                }
            }
            "qr" => {
                let (route, port) = self
                    .opts
                    .link
                    .as_ref()
                    .map(|l| (Some(l.hass_url.clone()), l.port))
                    .unwrap_or((None, 8124));
                self.frigate.borrow_mut().start_link(route, port);
                self.render_frigate(None);
            }
            "qr-close" => {
                self.frigate.borrow_mut().close();
                self.render_frigate(Some(Image::default()));
            }
            _ => {
                self.frigate.borrow_mut().action(action, index);
                self.render_frigate(None);
            }
        }
    }
    fn poll_frigate(&self) {
        if self.frigate.borrow().qr.is_some()
            && self
                .ha_keep
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.ha_keep.set(Some(Instant::now()));
            self.desk.borrow_mut().touched = Some(Instant::now());
            self.wake(WakeSource::Setup);
        }
        let submission = self.frigate.borrow().qr.as_ref().and_then(|q| q.poll());
        if let Some(submission) = submission {
            let saved = self.frigate.borrow_mut().submit(&submission.address);
            let _ = submission.reply.try_send(saved);
            if saved {
                self.frigate.borrow_mut().close();
            }
            self.wake(WakeSource::Setup);
            self.render_frigate(None);
        }
        let expired = self
            .frigate
            .borrow()
            .qr
            .as_ref()
            .is_some_and(|q| q.expired());
        if expired {
            let mut f = self.frigate.borrow_mut();
            f.close();
            f.view.status = if f.view.italian {
                "QR scaduto. Tocca Configura con QR per generarne uno nuovo."
            } else {
                "QR expired. Tap Set up using QR to generate a new one."
            }
            .into();
            drop(f);
            self.render_frigate(Some(Image::default()));
        }
        let started = self.frigate.borrow_mut().check_if_due();
        let finished = self.frigate.borrow_mut().poll();
        if started || finished {
            self.render_frigate(None);
        }
    }
    fn wire(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.screen.on_frigate_action(move |action, index| {
            if let Some(ui) = weak.upgrade() {
                ui.frigate_action(&action, index);
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_frigate_edit(move |key| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.frigate.borrow_mut().edit(&key);
                ui.render_frigate(None);
            }
        });

        let weak = Rc::downgrade(self);
        self.screen.on_calendar_action(move |action,index| {
            if let Some(ui)=weak.upgrade() {
                match action.as_str() {
                    "toggle"=>ui.calendars.borrow_mut().toggle(index),
                    "save"=>{
                        let request=ui.calendars.borrow_mut().save();
                        if let Some(request)=request {ui.brain_do(request);}
                    },
                    "refresh"=>{
                        ui.calendars.borrow_mut().view.busy=true;
                        ui.calendars.borrow_mut().status_key="calendar_loading";
                        ui.brain_do(json!({"cmd":"calendar.refresh"}));
                    },
                    _=>{}
                }
                ui.render_calendar_settings();
            }
        });
        let weak=Rc::downgrade(self);
        self.screen.on_wifi_action(move |action, index| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.wifi.borrow_mut().action(&action, index);
                ui.screen.set_wifi(&ui.wifi.borrow().view);
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_wifi_edit(move |key| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.wifi.borrow_mut().edit(&key);
                ui.screen.set_wifi(&ui.wifi.borrow().view);
            }
        });
        self.render_catalog();
        let weak=Rc::downgrade(self);
        self.screen.on_podcast_video_action(move|action|if let Some(ui)=weak.upgrade(){
            ui.desk.borrow_mut().touched=Some(Instant::now());
            match action.as_str() {
                "back" => {
                    ui.stop_podcast();
                    ui.screen.set_page("music");
                }
                "home" => ui.go_home(),
                "restore" => {
                    if ui.podcast_video.borrow_mut().restore() {
                        ui.sync_podcast_chip();
                        ui.screen.set_page("podcast-video");
                    }
                }
                "stop" => { ui.stop_podcast(); }
                "volume-up" | "volume-down" => {
                    let delta = if action == "volume-up" { 5 } else { -5 };
                    let value = (ui.volume.get() as i32 + delta).clamp(0, 100) as u8;
                    let _ = ui.core.send(CoreEvent::Volume(crate::volume::VolumeRequest::Set(value)));
                }
                _ => ui.podcast_video.borrow_mut().action(&action),
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_podcast_video_seek(move |seconds| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.podcast_video.borrow_mut().seek_to(seconds);
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_catalog_action(move |action, index| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                if action == "wake-apply" {
                    ui.apply_wake_choice(index);
                    return;
                }
                if action == "youtube-video-toggle" {
                    ui.music_catalog.borrow_mut().toggle_youtube_video();
                    ui.render_catalog();
                    return;
                }
                if action == "youtube-maintenance-guide" {
                    ui.music_catalog.borrow_mut().guide_youtube_maintenance(index == 1);
                    ui.render_catalog();
                    return;
                }
                if matches!(action.as_str(), "youtube-maintenance-toggle" | "youtube-maintenance-verify" | "youtube-source-install") {
                    let mut catalog = ui.music_catalog.borrow_mut();
                    match action.as_str() {
                        "youtube-maintenance-toggle" => catalog.toggle_youtube_maintenance(index == 1),
                        "youtube-maintenance-verify" => catalog.verify_youtube_maintenance(),
                        _ => catalog.install_youtube_source(),
                    }
                    drop(catalog);
                    ui.render_catalog();
                    return;
                }
                if action == "youtube-maintenance-select" {
                    ui.music_catalog.borrow_mut().select_youtube_maintenance(index);
                    ui.render_catalog();
                    return;
                }
                if matches!(action.as_str(), "podcast-catalog-toggle" | "podcast-catalog-remove" | "podcast-language" | "podcast-recent-limit") {
                    ui.music_catalog.borrow_mut().podcast_preference_action(&action, index);
                    ui.render_catalog();
                    return;
                }
                if action == "podcast-output" && matches!(index, 0 | 1) {
                    let remote = index == 1;
                    if let Some(settings) = &ui.settings {
                        match settings.save_podcast_music_assistant(remote) {
                            Ok(()) => ui.podcast_music_assistant.set(remote),
                            Err(e) => {
                                log::warn!("saving podcast output: {e}");
                                let mut c = ui.music_catalog.borrow_mut();
                                c.view.podcast_import_status = if c.view.italian {
                                    "Impossibile salvare l’uscita audio."
                                } else { "Could not save the audio output." }.into();
                            }
                        }
                    }
                    ui.render_catalog();
                    return;
                }
                if action == "podcast-local-audio" {
                    if ui.podcast_video.borrow().local_audio_available() {
                        ui.music_catalog.borrow_mut().request_local_podcast();
                        ui.render_catalog();
                    }
                    return;
                }
                if action=="video" || (action=="play"&&ui.music_catalog.borrow().view.rows.get(index as usize).is_some_and(|r|r.kind=="video")) {ui.open_podcast_video(index);return;}
                if action == "play" {
                    let available = ui.podcast_video.borrow().local_audio_available();
                    let direct = ui.music_catalog.borrow().direct_audio(index, ui.podcast_music_assistant.get(), available);
                    if let Some(item) = direct {
                        ui.podcast_video.borrow_mut().select_catalog_audio(item, ui.locale.borrow().code == "it");
                        ui.render_catalog();
                        return;
                    }
                    let replacing_audio = {
                        let catalog = ui.music_catalog.borrow();
                        !catalog.view.busy && catalog.view.loading != 1 && catalog.view.rows
                            .get(index as usize).is_some_and(|item| item.kind != "podcast")
                    };
                    if replacing_audio && ui.podcast_video.borrow_mut().stop_catalog_audio() {
                        ui.update_playback(crate::playback::Source::PodcastVideo, None);
                    }
                }
                if ui.music_catalog.borrow().view.category == crate::ha::podcast::CATEGORY as i32
                    && ui.podcast_video.borrow().catalog_audio().is_some()
                {
                    let handled = {
                        let mut local = ui.podcast_video.borrow_mut();
                        match action.as_str() {
                            "podcast-seek" => { local.seek_to(index); true }
                            "podcast-jump" if index == -15 => { local.action("backward"); true }
                            "podcast-jump" if index == 15 => { local.action("forward"); true }
                            "transport" if index == 1 => { local.action("toggle"); true }
                            _ => false,
                        }
                    };
                    if handled {
                        ui.render_catalog();
                        return;
                    }
                }

                if action == "radio-skin" || action == "radio-night" || action == "radio-apply" {
                    let (mut skin, mut night) = ui
                        .settings
                        .as_ref()
                        .map(|s| s.radio_appearance())
                        .unwrap_or_else(|| ("classic85".into(), false));
                    if action == "radio-skin"
                        && (0..super::retrodeck::SKIN_IDS.len() as i32).contains(&index)
                    {
                        skin = super::retrodeck::SKIN_IDS[index as usize].into();
                    }
                    if action == "radio-night" {
                        night = index != 0;
                    }
                    if action == "radio-apply" {
                        if !(0..70).contains(&index) {
                            return;
                        }
                        skin = super::retrodeck::SKIN_IDS[(index % 35) as usize].into();
                        night = index >= 35;
                    }
                    if let Some(settings) = &ui.settings {
                        if let Err(e) = settings.save_radio_appearance(&skin, night) {
                            log::warn!("saving radio appearance: {e}");
                        }
                    }
                } else if action == "volume" && (ui.music_catalog.borrow().unified_volume()
                    || ui.playback.borrow().active() == Some(crate::playback::Source::PodcastVideo)
                    || ui.podcast_video.borrow().catalog_audio().is_some()
                    && ui.music_catalog.borrow().view.category == crate::ha::podcast::CATEGORY as i32)
                {
                    let p = (ui.volume.get() as i32 + index).clamp(0, 100) as u8;
                    let _ = ui
                        .core
                        .send(CoreEvent::Volume(crate::volume::VolumeRequest::Set(p)));
                } else if action == "transport" && ui.playback.borrow().active().is_some() {
                    ui.music_catalog.borrow_mut().cancel_radio_autoplay();
                    ui.send(match index {
                        0 => UiEvent::MusicPrevious,
                        2 => UiEvent::MusicNext,
                        _ => UiEvent::MusicToggle,
                    });
                } else {
                    ui.music_catalog.borrow_mut().action(&action, index);
                }
                ui.render_catalog();
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_catalog_edit(move |key| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.music_catalog.borrow_mut().edit(&key);
                ui.render_catalog();
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_podcast_source_add(move |url, video_only| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.music_catalog.borrow_mut().add_podcast_source(&url, video_only);
                ui.render_catalog();
            }
        });
        let weak = Rc::downgrade(self);
        self.screen.on_podcast_catalog_add(move |url, gpodder| {
            if let Some(ui) = weak.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.music_catalog.borrow_mut().add_podcast_catalog(&url, gpodder);
                ui.render_catalog();
            }
        });
        self.screen.on_podcast_source_edit(|mut text, key| {
            if key == "backspace" {
                text.pop();
            } else if text.len() + key.len() <= 2048 {
                text.push_str(&key);
            }
            text
        });
        let ui = Rc::downgrade(self);
        self.screen.on_state_changed(move |app, s| {
            let Some(ui) = ui.upgrade() else { return };
            let (screen, pose) = view(ui.view.get());
            // The core's view, or a debug key (1-5 in the simulator).
            let state = if s == screen {
                pose
            } else {
                character_state(&s)
            };
            ui.set_pose(app, state);
        });
        let ui = Rc::downgrade(self);
        self.screen.on_page_changed(move |page| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().touched = Some(Instant::now());
                ui.on_page(&page);
            }
        });
        let tx = self.core.clone();
        self.screen.on_talk_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Talk));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_character_touched(move || {
            if let Some(ui) = ui.upgrade() {
                ui.wake(WakeSource::Touch);
            }
        });
        let tx = self.core.clone();
        self.screen.on_stop_clicked(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Stop));
        });
        let tx = self.core.clone();
        let ui = Rc::downgrade(self);
        self.screen.on_message_ok(move |i| {
            // The message card on the home is the first reminder while there is one.
            if let Some(ui) = ui.upgrade()
                && ui.ack_reminder()
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::MessageOk(i)));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memory_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(json!({"cmd": "memory.delete", "id": id}));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_memories_forget(move || {
            if let Some(ui) = ui.upgrade() {
                ui.brain_do(json!({"cmd": "memory.forget_all", "confirm": true}));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_shop_done(move |uid| {
            if let Some(ui) = ui.upgrade() {
                ui.shop_done(uid);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_job_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().reminders.retain(|r| r.0 != id);
                ui.brain_do(json!({"cmd": "jobs.cancel", "id": id}));
                ui.refresh_home();
            }
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_home_assistant_clicked(move || {
            if ui
                .upgrade()
                .is_some_and(|ui| ui.link_instead_of_home_assistant())
            {
                return;
            }
            let _ = tx.send(CoreEvent::Ui(UiEvent::HomeAssistant));
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_volume_key(move |dir| {
            if let Some(ui) = ui.upgrade() {
                ui.wake(WakeSource::Key(if dir > 0 {
                    super::sensors::KEY_VOLUMEUP
                } else {
                    super::sensors::KEY_VOLUMEDOWN
                }));
            }
            let r = crate::volume::VolumeRequest::Step { dir, repeat: false };
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let (ui, tx) = (Rc::downgrade(self), self.core.clone());
        self.screen.on_control_tile(move |key| {
            let Some(ui) = ui.upgrade() else { return };
            ui.wake(WakeSource::Touch);
            match key.as_str() {
                "wifi" => {
                    ui.screen.set_control_open(false);
                    ui.screen.set_page("wifi");
                }
                "squeezelite" => {
                    crate::squeezelite::toggle();
                }
                "airplay" | "mic" => {
                    let _ = tx.send(CoreEvent::Ui(UiEvent::ControlTile(key)));
                }
                "night" => {
                    ui.do_not_disturb.borrow().toggle_manual();
                    ui.refresh_dnd();
                }
                "dnd-auto" | "dnd-manual" => {
                    ui.do_not_disturb.borrow().set_follow(key == "dnd-auto");
                    ui.refresh_dnd();
                }
                "motion" => {
                    let enabled = {
                        let p = ui.presence.borrow();
                        !p.enabled || p.covered
                    };
                    ui.set_motion_screen(enabled);
                }
                _ => {}
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_opened(move || {
            if let Some(ui) = ui.upgrade() {
                ui.open_control();
            }
        });
        let tx = self.core.clone();
        self.screen.on_control_volume(move |v| {
            let r = crate::volume::VolumeRequest::Set(v.clamp(0, 100) as u8);
            let _ = tx.send(CoreEvent::Volume(r));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness(move |v| {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().brightness_manual = Some(v.clamp(5, 100) as u8);
                ui.refresh_control();
                ui.step();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_control_brightness_auto(move || {
            if let Some(ui) = ui.upgrade() {
                let now = ui.brightness_percent();
                {
                    let mut d = ui.desk.borrow_mut();
                    d.brightness_manual = if d.brightness_manual.is_some() {
                        None
                    } else {
                        Some(now)
                    };
                }
                ui.refresh_control();
                ui.step();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_mirror_poked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.poke_mirror();
            }
        });
        let tx = self.core.clone();
        self.screen.on_music_toggle(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicToggle));
        });
        let tx = self.core.clone();
        self.screen.on_music_next(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicNext));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ready_dismissed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.desk.borrow_mut().setup_ready = false;
                ui.refresh_home();
            }
        });
        let tx = self.core.clone();
        self.screen.on_mirror_stop(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MirrorStop));
        });
        let tx = self.core.clone();
        self.screen.on_music_previous(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::MusicPrevious));
        });
        let tx = self.core.clone();
        self.screen.on_suspend_confirmed(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Suspend));
        });
        let tx = self.core.clone();
        self.screen.on_tap(move || {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Tap));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_back_pressed(move || {
            if let Some(ui) = ui.upgrade() {
                ui.back_pending.set(Some(Instant::now()));
            }
        });
        let tx = self.core.clone();
        self.screen.on_screenshot_requested(move |_| {
            let _ = tx.send(CoreEvent::Ui(UiEvent::Screenshot));
        });
        let ui = Rc::downgrade(self);
        self.screen.on_language_chosen(move |app, code| {
            let Some(ui) = ui.upgrade() else { return };
            match set_language(app, &ui.character, &ui.opts.locales, &code) {
                Ok(l) => {
                    ui.music_catalog.borrow_mut().set_locale(&l.code);
                    *ui.locale.borrow_mut() = l;
                    ui.render_catalog();
                    ui.render_weather();
                    app.set_clock("");
                    ui.tick_clock();
                    ui.refresh_desk();
                    ui.show(ui.view.get());
                    ui.send(UiEvent::Language(code));
                    if app.get_page() == "welcome" {
                        ui.language_pending.set(false);
                        let next = ui.first_page().unwrap_or("home");
                        app.set_page(next);
                        ui.on_page(next);
                    }
                }
                Err(e) => log::warn!("language {code}: {e}"),
            }
        });
        // Timers and alarms by touch.
        let ui = Rc::downgrade(self);
        self.screen.on_timer_start(move |minutes| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerStart(minutes as u64 * 60));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_pause(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::TimerPause(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_timer_cancel(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Timer(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_delete(move |id| {
            if let Some(ui) = ui.upgrade() {
                ui.remove_later(Undo::Alarm(id));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_undo_clicked(move || {
            if let Some(ui) = ui.upgrade() {
                ui.undo_timer.stop();
                ui.desk.borrow_mut().undo = None;
                ui.refresh_desk();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_save(move |h, m, days| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmSave(h, m, days));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_alarm_toggled(move |id, on| {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::AlarmToggle(id, on));
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_snooze(move || {
            if let Some(ui) = ui.upgrade() {
                ui.send(UiEvent::Snooze);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_ok(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(false);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_notice_snooze(move || {
            if let Some(ui) = ui.upgrade() {
                ui.notice_done(true);
            }
        });
        // Conversations.
        let ui = Rc::downgrade(self);
        self.screen.on_chat_new(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().start_over();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_chat_clear(move || {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().clear();
                ui.desk.borrow_mut().last_answer = None;
                log::info!(event = "conversations_cleared"; "conversations cleared");
                ui.refresh_desk();
            }
        });
        // Settings → Home Assistant: the setup thread does the work, the page shows its rows.
        let ui = Rc::downgrade(self);
        self.screen.on_ha_check(move || {
            if let Some(ui) = ui.upgrade() {
                ui.ha_send(crate::ha::setup::SetupCmd::Repair, true);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_listening_apply(move |value| {
            if let Some(ui) = ui.upgrade() {
                if ui.ha_page.borrow().busy {
                    return;
                }
                if let Some(mode) = crate::ha::setup::listening::Mode::parse(&value) {
                    ui.ha_page.borrow_mut().pending_mode = Some(mode);
                    ui.ha_page.borrow_mut().status =
                        ui.locale.borrow().text("ha_listening_waiting").into();
                    ui.render_ha();
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_repair(move |id| {
            if let Some(ui) = ui.upgrade() {
                if id=="calendar" {ui.screen.set_page("calendars");}
                else {ui.ha_send(crate::ha::setup::SetupCmd::RepairRow(id), true);}
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_ok(move || {
            if let Some(ui) = ui.upgrade() {
                let after_link = {
                    let mut p = ui.ha_page.borrow_mut();
                    p.done = false;
                    p.status.clear();
                    std::mem::take(&mut p.after_link)
                };
                ui.render_ha();
                // Right after the QR link: back to the home, where a card says it is done and
                // opens Home Assistant's view.
                if after_link {
                    ui.desk.borrow_mut().setup_ready = true;
                    ui.screen.set_page("home");
                    ui.refresh_home();
                }
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_ha_unlink(move || {
            if let Some(ui) = ui.upgrade() {
                log::info!(event = "ha_setup"; "unlink asked on the screen");
                ui.ha_send(crate::ha::setup::SetupCmd::Unlink, true);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_save_chat_toggled(move |keep| {
            if let Some(ui) = ui.upgrade() {
                ui.history.borrow_mut().set_keep(keep);
                if let Some(s) = &ui.settings {
                    s.save_keep_conversations(keep);
                }
                ui.refresh_desk();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_motion_screen_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                ui.set_motion_screen(on);
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_motion_mode_changed(move |mode| {
            if let Some(ui) = ui.upgrade() {
                let mode = mode.clamp(0, 1) as u32;
                ui.presence.borrow_mut().mode = mode;
                if let Some(settings) = &ui.settings {
                    settings.save_motion_mode(mode);
                }
                ui.wake(WakeSource::Touch);
                ui.refresh_settings();
                ui.refresh_motion_debug();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_motion_sensitivity_changed(move |level| {
            if let Some(ui) = ui.upgrade() {
                let level = level.clamp(0, 100) as u32;
                if let Some(settings) = &ui.settings {
                    if settings.motion_sensitivity() != level {
                        settings.save_motion_sensitivity(level);
                    }
                }
                ui.wake(WakeSource::Touch);
                ui.refresh_settings();
                ui.refresh_motion_debug();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_motion_timeout_changed(move |minutes| {
            if let Some(ui) = ui.upgrade() {
                let minutes = minutes.clamp(1, 60) as u32;
                ui.presence.borrow_mut().timeout_minutes = minutes;
                if let Some(s) = &ui.settings {
                    s.save_motion_timeout_minutes(minutes);
                }
                ui.wake(WakeSource::Touch);
                ui.refresh_settings();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_dimming_changed(move |on| {
            if let Some(ui) = ui.upgrade() {
                ui.presence.borrow_mut().dimming = on;
                if let Some(s) = &ui.settings { s.save_dimming(on); }
                ui.wake(WakeSource::Touch); ui.refresh_settings(); ui.refresh_control();
                log::info!(event = "screen_dimming", on = on; "Idle dimming {}", if on { "enabled" } else { "disabled" });
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_dnd_duration_changed(move |minutes| {
            if let Some(ui) = ui.upgrade()
                && let Some(duration) = crate::dnd::ManualDuration::from_minutes(minutes.into())
            {
                ui.wake(WakeSource::Touch);
                ui.do_not_disturb.borrow().set_duration(duration);
                ui.refresh_dnd();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_setup_later(move || {
            if let Some(ui) = ui.upgrade()
                && let Some(s) = &ui.settings
            {
                s.save_setup_later();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_search(move || {
            if let Some(ui) = ui.upgrade() {
                ui.start_find();
            }
        });
        let ui = Rc::downgrade(self);
        self.screen.on_find_pick(move |url| {
            if let Some(ui) = ui.upgrade() {
                ui.pick_home_assistant(&url);
            }
        });
    }

    fn set_pose(&self, app: &S, state: State) {
        app.set_pose(self.pose(state));
    }

    fn pose(&self, _state: State) -> Image {
        Image::default()
    }

    /// Shows a phase: screen state, pose, idle phrase, animation, backlight.
    pub fn show(&self, p: Phase) {
        if p != Phase::Offline { if let Some(s)=self.ha_page.borrow_mut().startup.as_mut(){s.connected();} }

        crate::squeezelite::duck(p.in_conversation() || p == Phase::Ringing || p == Phase::Error);
        let prev = self.view.replace(p);
        let now = Instant::now();
        {
            let mut m = self.motion.borrow_mut();
            if m.loading_until.is_some() && p != Phase::Offline {
                // Home Assistant is there: the start-up is over.
                m.loading_until = None;
                Self::drop_loading_clip(&mut m);
                log::info!("start-up animation over: {}", p.name());
                if p == Phase::Home {
                    self.remote_screen_off.set(false);
                    m.awake.wake(now);
                }
            }
            if p == Phase::Home && prev != Phase::Home && prev != Phase::Offline {
                // The end of a conversation, an announcement or a ringing timer.
                m.awake.wake(now);
            }
            if !matches!(p, Phase::Home | Phase::Offline) {
                // A conversation or a ringing timer needs the screen.
                self.remote_screen_off.set(false);
                m.awake.end_sleep();
            }
        }
        if !p.in_conversation() {
            self.end_exchange();
        }
        {
            let mut d = self.desk.borrow_mut();
            if p == Phase::Ringing {
                d.ringing_since.get_or_insert(now);
            } else {
                d.ringing_since = None;
            }
        }
        let loading = self.motion.borrow().loading_until.is_some();
        self.screen.set_starting(loading);
        self.screen.set_offline(p == Phase::Offline && !loading);
        let (screen, pose) = view(p);
        let pose = if loading { State::Idle } else { pose };
        let lang = self.locale.borrow().code.clone();
        let phrases = self.character.phrases(&lang);
        self.screen.set_phrase_idle(&if p == Phase::Offline {
            phrases.offline.clone()
        } else {
            phrases.idle.replace("{wake_word}", &self.character.wake_word)
        });
        self.screen.set_state(screen);
        self.refresh_dnd();
        self.set_pose(&self.screen, pose);
        self.refresh_ringing();
        self.refresh_home();
        if (prev == Phase::Offline) != (p == Phase::Offline) {
            self.refresh_settings();
        }
        let mode = if self.opts.demo.is_some() {
            Mode::Still
        } else if loading {
            Mode::Loading
        } else {
            match p {
                Phase::Home => Mode::Home,
                Phase::Offline => Mode::Still,
                _ => self
                    .character
                    .state_animation(pose)
                    .and_then(|a| anim::static_name(&a.name))
                    .map_or(Mode::Still, Mode::Loop),
            }
        };
        self.motion.borrow_mut().seq.set_mode(mode, now);
        self.step();
    }

    /// Seconds since the epoch; fixed in demo mode (the golden screenshots).
    fn now(&self) -> f64 {
        if self.opts.demo.is_some() {
            DEMO_NOW
        } else {
            now_unix()
        }
    }

    /// The phase on screen.
    pub fn phase(&self) -> Phase {
        self.view.get()
    }

    pub fn character_name(&self) -> String {
        self.character.name.clone()
    }

    /// The answer being spoken does not fit the conversation bar over Home Assistant's view.
    pub fn long_answer(&self) -> bool {
        self.desk.borrow().answer.chars().count() > BAR_ANSWER
    }

    /// The character's face: a square around the mouth of the idle pose (the swipe chip, the
    /// conversation bar).
    pub fn face(&self) -> Image {
        Image::default()
    }

    /// Something woke the screen up (touch, key, movement, SIGUSR1).
    pub fn wake(&self, why: WakeSource) {
        if self.opts.demo.is_some() {
            return;
        }
        let now = Instant::now();
        self.presence.borrow_mut().activity(now);
        if why == WakeSource::Touch {
            self.desk.borrow_mut().touched = Some(now);
        }
        {
            let mut m = self.motion.borrow_mut();
            if !m.awake.accepts(why, now) {
                return;
            }
            if m.awake.is_asleep() {
                log::info!(event = "screen_wake", source = format!("{why:?}"); "screen: awake again ({why:?})");
            } else if !m.awake.is_awake(now) {
                log::debug!("wake: {why:?}");
            }
            self.remote_screen_off.set(false);
            m.awake.wake(now);
        }
        self.refresh_dnd();
        self.step();
    }

    /// Vol+ and Vol− together outside "Casa": the screen to sleep now (backlight 0), until
    /// the next wake. home-companion keeps listening.
    pub fn sleep(&self) {
        if self.opts.demo.is_some() || super::webview::visible() {
            return;
        }
        log::info!(event = "screen_sleep"; "screen: to sleep (Vol+ and Vol- together)");
        self.motion.borrow_mut().awake.sleep(Instant::now());
        self.step();
    }

    /// New animations, the start-up timeout; then [`Ui::step`]. Called every 20 ms.
    pub fn poll(&self) {
        self.poll_frigate();
        if let Some(remote) = &self.remote {
            for request in remote.try_iter().take(4) {
                self.remote_command(request.command);
                let _ = request.reply.send(self.remote_state());
            }
        }
        if super::retrodeck::wants_meter() {
            let on =
                self.playback.borrow().now().is_some_and(|n| n.playing) && self.volume.get() > 0;
            self.screen.set_radio_level(if on {
                super::retrodeck::level() as i32
            } else {
                0
            });
        }
        if self.wifi.borrow_mut().poll() {
            self.screen.set_wifi(&self.wifi.borrow().view);
            if self.screen.get_page() == "wifi" {
                self.desk.borrow_mut().touched = Some(Instant::now());
            }
            *self.wifi_name.borrow_mut() = None;
        }
        let changed = self.music_catalog.borrow_mut().poll();
        if changed {
            let (player, remote_volume, local_resume) = {
                let mut c = self.music_catalog.borrow_mut();
                (c.view.player.clone(), c.take_remote_volume(), c.take_local_podcast())
            };
            if let Some(p) = remote_volume {
                let _ = self
                    .core
                    .send(CoreEvent::Volume(crate::volume::VolumeRequest::Exact(p)));
            }
            let now = player.session.then(|| crate::airplay::NowPlaying {
                title: if player.title.is_empty() {
                    self.locale.borrow().text("music_untitled").into()
                } else {
                    player.title
                },
                artist: player.artist,
                album: player.album,
                playing: player.playing,
                source: "Squeezelite · Music Assistant".into(),
                ..Default::default()
            });
            self.update_playback(crate::playback::Source::MusicAssistant, now);
            self.render_catalog();
            if self.screen.get_page() == "music" && self.podcast_video.borrow().local_audio_available() {
                if let Some((item, position)) = local_resume {
                    self.podcast_video.borrow_mut().select(item, self.locale.borrow().code == "it", Some(position));
                    self.screen.set_page("podcast-video");
                    self.on_page("podcast-video");
                }
            }
        }
        self.poll_link();
        self.poll_find();
        self.poll_brain();
        self.poll_ha();
        let mut added = false;
        {
            let mut m = self.motion.borrow_mut();
            if let Some(rx) = &m.incoming {
                let mut got = Vec::new();
                loop {
                    match rx.try_recv() {
                        Ok(c) => got.push(c),
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            m.incoming = None;
                            break;
                        }
                    }
                }
                for c in got {
                    // The start-up already over (Home Assistant was quick): not needed.
                    if c.anim.name == "loading" && m.loading_until.is_none() {
                        continue;
                    }
                    if let Some(name) = anim::static_name(&c.anim.name) {
                        m.seq.add(name, Timing::of(&c.anim));
                        m.clips.insert(name, Arc::new(c));
                        added = true;
                    }
                }
            }
        }
        let over = self
            .motion
            .borrow()
            .loading_until
            .is_some_and(|t| Instant::now() >= t);
        if over {
            log::info!("start-up animation over: Home Assistant not connected yet");
            {
                let mut m = self.motion.borrow_mut();
                m.loading_until = None;
                Self::drop_loading_clip(&mut m);
            }
            self.wake(WakeSource::Start);
            self.show(self.view.get());
        } else if added {
            self.step();
        }
    }

    /// The frame and the backlight for now; keeps the frame timer running only while the
    /// character moves.
    pub fn step(&self) {
        let now = Instant::now();
        let (show, moving) = {
            let mut m = self.motion.borrow_mut();
            // "Casa" or a mirrored screen covers the home: the character stays still, the
            // backlight bright.
            let casa = super::webview::visible() || self.mirror_shown();
            let awake = m.awake.is_awake(now) && !casa;
            let show = m.seq.show(now, awake);
            let dim_home = !casa
                && m.loading_until.is_none()
                && matches!(self.view.get(), Phase::Home | Phase::Offline);
            // The light sensor or manual levels are independent of audible-alert policy.
            let mut levels = self
                .auto
                .borrow()
                .as_ref()
                .and_then(Auto::levels)
                .unwrap_or(self.opts.screen.levels);
            if let Some(p) = self.desk.borrow().brightness_manual {
                levels = manual_levels(self.opts.screen.levels, p);
            }
            let level = if m.awake.is_asleep() && !casa {
                0
            } else {
                levels.level(dim_home && self.presence.borrow().dimming, awake)
            };
            (show, (m.seq.moving(awake), level))
        };
        let (moving, mut level) = moving;
        if self.presence.borrow().sleeping || self.remote_screen_off.get() {
            level = 0;
        }
        self.screen.set_display_awake(level > 0);
        let catalog = self.music_catalog.borrow();
        super::retrodeck::visible(
            level > 0
                && self.screen.get_page() == "music"
                && catalog.view.category == 0
                && !catalog.view.radio_list,
        );
        drop(catalog);
        if self.opts.demo.is_none() {
            super::backlight::set_screen_off(level == 0);
            self.backlight_to(level);
        }
        self.present(show);
        if moving && !self.frame_timer.running() {
            let ui = self.this.borrow().clone();
            let fps = self
                .motion
                .borrow()
                .clips
                .values()
                .map(|c| c.anim.fps)
                .fold(1.0f32, f32::max);
            self.frame_timer.start(
                TimerMode::Repeated,
                Duration::from_secs_f32(1.0 / fps),
                move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.step();
                    }
                },
            );
        } else if !moving && self.frame_timer.running() {
            self.frame_timer.stop();
        }
    }

    /// The backlight towards `level`: a fade (backlight.rs, [`FADE`]), at once to and from 0.
    fn backlight_to(&self, level: u32) {
        let now = Instant::now();
        let current = self.motion.borrow().backlight.current();
        let target = self.fade.get().map_or(current, |f| Some(f.to));
        if target == Some(level) {
            return;
        }
        match current {
            Some(c) if c != 0 && level != 0 && self.backlight_known() => {
                let from = self.fade.get().map_or(c, |f| f.at(now).0);
                self.fade.set(Some(Fade {
                    from,
                    to: level,
                    start: now,
                }));
                if !self.fade_timer.running() {
                    let ui = self.this.borrow().clone();
                    self.fade_timer.start(
                        TimerMode::Repeated,
                        Duration::from_millis(40),
                        move || {
                            if let Some(ui) = ui.upgrade() {
                                ui.fade_step();
                            }
                        },
                    );
                }
            }
            _ => {
                self.fade.set(None);
                self.fade_timer.stop();
                self.motion.borrow_mut().backlight.set(level);
            }
        }
    }

    /// A real backlight (a fade on a missing one would only fill the log).
    fn backlight_known(&self) -> bool {
        !self.opts.screen.backlight.is_empty()
    }

    fn fade_step(&self) {
        let Some(f) = self.fade.get() else {
            self.fade_timer.stop();
            return;
        };
        let (level, done) = f.at(Instant::now());
        let mut m = self.motion.borrow_mut();
        m.backlight.set_quiet(level);
        drop(m);
        if done {
            // The end of the fade is the one logged.
            log::info!(event = "backlight", level = level as u64, from = f.from as u64; "backlight {level} (faded from {})", f.from);
        }
        if done {
            self.fade.set(None);
            self.fade_timer.stop();
        }
    }

    /// A new reading of the light sensor, if any (every 2 s): the levels follow it.
    fn feed_light(&self) {
        let Some((seq, lux)) = super::light::lux() else {
            return;
        };
        if seq == self.lux_seq.replace(seq) {
            return;
        }
        let changed = self.auto.borrow_mut().as_mut().and_then(|a| a.feed(lux));
        if let Some(l) = changed {
            log::info!(
                event = "auto_brightness", lux = lux as f64, idle = l.idle, active = l.active;
                "auto brightness: {lux:.1} lux → idle {}, active {}", l.idle, l.active
            );
            self.step();
        }
    }

    /// Puts `show` on the screen if it changed.
    fn present(&self, show: Show) {
        let t = Instant::now();
        let mut guard = self.motion.borrow_mut();
        let m = &mut *guard;
        if show == m.shown {
            return;
        }
        let Show::Frame { clip, index } = show else {
            m.shown = Show::Pose;
            self.screen.set_frame(Image::default());
            return;
        };
        let Some(c) = m.clips.get(clip).cloned() else {
            return;
        };
        let new_clip = !matches!(m.shown, Show::Frame { clip: was, .. } if was == clip)
            || m.playhead.is_none();
        if new_clip {
            m.playhead = Some(Playhead::new(c.clone()));
            let (x, y, w, h) = self.frame_rect(&c.anim);
            self.screen.set_frame_rect(x, y, w, h);
        }
        m.shown = show;
        let p = m.playhead.as_mut().expect("set above");
        let changed = p.seek(index) || new_clip;
        if !changed {
            return;
        }
        // A new image per frame: the software renderer redraws only the frame's box; femtovg
        // uploads it as a new texture (measured on the device: the UI thread at 13.8 % of a core
        // while animating, against 12.6 % with a GL texture updated in place, which needs a
        // rendering notifier: see renderer.rs).
        let buf =
            SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&p.pixels, c.width(), c.height());
        self.screen.set_frame(Image::from_rgba8(buf));
        m.presented += 1;
        m.present_time += t.elapsed();
    }

    /// Frames presented and their CPU time since the last call (for the stats line).
    pub fn take_frame_stats(&self) -> (u64, Duration) {
        let mut m = self.motion.borrow_mut();
        let r = (m.presented, m.present_time);
        m.presented = 0;
        m.present_time = Duration::ZERO;
        r
    }

    /// At exit: full brightness, so whatever uses the screen next is visible.
    pub fn on_exit(&self) {
        if self.opts.demo.is_none() {
            let level = self.opts.screen.levels.active;
            self.motion.borrow_mut().backlight.set(level);
        }
    }

    /// The backlight level written last (for the stats line and the tests).
    pub fn backlight_level(&self) -> Option<u32> {
        self.motion.borrow().backlight.current()
    }

    /// The animation's rect (pose pixels) on screen, scaled and placed like its pose.
    fn frame_rect(&self, a: &Animation) -> (f32, f32, f32, f32) {
        let state = match a.name.as_str() {
            // The night clips are aligned on idle too (they start or end there).
            "loading" | "wake" | "idle" | "fall_asleep" | "sleeping" | "wake_from_sleep" => {
                State::Idle
            }
            _ => view(self.view.get()).1,
        };
        let (_, crop) = self.character.pose(state);
        let scale = self.screen.get_character_height() / crop.height() as f32;
        let left = self.screen.get_character_cx() - crop.width() as f32 * scale / 2.0;
        let top = self.screen.get_character_top();
        let [x0, y0, x1, y1] = a.rect;
        (
            left + (x0 - crop.x0 as f32) * scale,
            top + (y0 - crop.y0 as f32) * scale,
            (x1 - x0) * scale,
            (y1 - y0) * scale,
        )
    }

    fn show_demo(&self, d: Demo) {
        let l = self.locale.borrow().clone();
        let w = |k: &str| l.text(k).to_string();
        self.screen
            .set_clock(if d.night { "23:48" } else { "14:25" });
        self.screen.set_date(&l.date(2, 3, 10));
        self.screen.set_home_date(&l.days[2],&format!("3 {}",l.months[10]));
        // Home Assistant unreachable: no weather either.
        self.screen.set_weather(
            (d.phase != Phase::Offline)
                .then(|| ("partlycloudy", l.text("weather_partlycloudy"), "14°")),
        );
        self.screen.set_heard(l.sample("heard"));
        self.screen.set_answer(l.sample("answer"));
        let demo_wave: Vec<f32> = (0..72)
            .map(|i| {
                let k = (i as f32 - 35.5).abs() / 36.0;
                let a = match d.phase {
                    Phase::Listening => 0.55,
                    Phase::Speaking => 0.8,
                    Phase::Thinking => 0.15,
                    _ => 0.0,
                };
                a * (1.0 - k).powf(1.5) * (0.6 + 0.4 * ((i as f32) * 0.9).sin().abs())
            })
            .collect();
        self.screen.set_wave(&demo_wave);
        let timer = |id: &str, name: &str, left: &str, fraction: f32, paused: bool| TimerView {
            id: id.into(),
            name: name.into(),
            left: left.into(),
            fraction,
            paused,
            due_unix: DEMO_NOW + 462.0,
        };
        let eggs = l.sample("timer_name").to_string();
        {
            let mut desk = self.desk.borrow_mut();
            desk.timers = vec![timer("a", &eggs, "07:42", 0.77, false)];
            if matches!(d.page, "timers" | "altro") {
                desk.timers.push(timer("b", "Pasta", "11:05", 0.55, true));
            }
            desk.alarms = vec![
                Alarm {
                    id: 1,
                    hour: 7,
                    minute: 0,
                    days: crate::alarms::WEEKDAYS,
                    on: true,
                    rung_minute: 0,
                },
                Alarm {
                    id: 2,
                    hour: 9,
                    minute: 30,
                    days: crate::alarms::WEEKEND,
                    on: false,
                    rung_minute: 0,
                },
            ];
            desk.ringing = vec![(eggs.clone(), "timer".into())];
            desk.ringing_since = Some(Instant::now() - Duration::from_secs(12));
            if d.cards {
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: "AirPlay".into(),
                });
            }
            if d.page == "music" {
                desk.music = Some(MusicView {
                    title: "Clair de lune".into(),
                    artist: "Claude Debussy".into(),
                    album: "Suite bergamasque".into(),
                    source: "AirPlay · iPhone".into(),
                });
            }
        }
        {
            // Yesterday evening, then today.
            let t = DEMO_NOW as i64 - SESSION_DEMO;
            let mut h = self.history.borrow_mut();
            h.push(t, BRAIN, l.sample("chat_q1"), l.sample("chat_a1"));
            h.push(
                t + SESSION_DEMO - 600,
                BRAIN,
                l.sample("heard"),
                l.sample("answer"),
            );
            h.push(
                t + SESSION_DEMO - 540,
                BRAIN,
                l.sample("chat_q2"),
                l.sample("chat_a2"),
            );
        }
        self.screen.set_music(self.desk.borrow().music.as_ref());
        if let Some((w, h)) = d.mirror {
            let info = MirrorInfo {
                source: l.sample("mirror_source").to_string(),
                width: w,
                height: h,
            };
            self.screen.set_mirror(true, &info.source, w, h);
            self.screen
                .set_mirror_frame(super::mirror::placeholder(w, h));
            self.screen.set_face(self.face());
            self.screen.set_mirror_freeze(d.mirror_at.unwrap_or(-1.0));
            // The bar over a landscape sender as it is in its first seconds; the tablet clean.
            self.screen.set_mirror_chrome(w == 1280);
            self.desk.borrow_mut().mirror = Some(info);
        }
        if d.control {
            let st = crate::ui::control::ControlState {
                wifi: Some("Casa".into()),
                squeezelite: crate::squeezelite::status(),
                airplay: Some(if d.cards {
                    "iPhone".into()
                } else {
                    String::new()
                }),
                mic_on: true,
                mic_hardware_blocked: false,
                dnd_active: d.night,
                dnd_status: w(if d.night { "dnd_manual_on" } else { "dnd_manual_off" }),
                motion: true,
                motion_status: "Pronto".into(),
            };
            let tiles = crate::ui::control::tiles(&st, &w);
            self.screen
                .set_control(true, &tiles, 62, true, &w("cc_auto"));
        }
        self.screen.set_setup(
            &w("wifi_named").replace("{ssid}", "Casa"),
            &w("setup_ha").replace("{host}", "ha.example.org"),
        );
        // A real code of the link, to a sample address (screenshots, docs).
        let sample = crate::ha::link::authorize_url(
            "http://ha.example.org:8123",
            "http://192.0.2.20:8124/",
            "0123456789abcdef0123456789abcdef",
        );
        self.screen.set_setup_link(qr_image(&sample), "", false);
        self.refresh_desk();
        if d.cards {
            let msgs = vec![(
                l.sample("message_title").to_string(),
                l.sample("message_text").to_string(),
            )];
            let timers = self.desk.borrow().timers.clone();
            let m = self.desk.borrow().music.clone().unwrap_or_default();
            let of = |i: usize, n: usize| {
                w("of")
                    .replace("{i}", &i.to_string())
                    .replace("{n}", &n.to_string())
            };
            let more = |n: usize| w("more_timers").replace("{n}", &n.to_string());
            let cw = CardWords {
                of: &of,
                more_timers: &more,
                paused: l.text("paused"),
            };
            let name = &self.character.name;
            let alive = Alive {
                setup: d.setup_card.then(|| {
                    (
                        word(&l, "setup_card_complete_title", name),
                        word(&l, "setup_card_complete_text", name),
                    )
                }),
                messages: &msgs,
                timers: &timers,
                music: Some((
                    m.title.clone(),
                    format!("{} · {}", m.artist, m.source),
                    true,
                )),
                ..Default::default()
            };
            self.screen.set_cards(&cards::pick(&alive, &cw));
        }
        if d.notice {
            {
                let mut desk = self.desk.borrow_mut();
                desk.reminders = vec![(
                    1,
                    l.text("reminder_title").to_string(),
                    l.sample("reminder_text").to_string(),
                )];
                desk.notice = Some(Notice {
                    id: 1,
                    since: Instant::now(),
                    when: "14:25".into(),
                    sounded: Instant::now(),
                });
            }
            self.refresh_notice();
        }
        if d.night {
            self.screen.set_night(false, "", false);
        }
        self.screen.set_still(true);
        if d.starting {
            // The start-up screen: as `show` draws it while the loading animation plays.
            self.motion.borrow_mut().loading_until =
                Some(Instant::now() + Duration::from_secs(3600));
        }
        self.show(d.phase);
        if d.night {
            self.screen.set_night(false, "", false);
        }
        if matches!(d.page, "memories" | "reminders" | "shopping" | "altro") {
            let n = 2.to_string();
            self.screen.set_memories(&MemoriesView {
                present: true,
                tile: l.text("tile_memories").replace("{n}", &n),
                reminders_tile: l.text("tile_reminders").replace("{n}", "1"),
                status: format!(
                    "{} · {}",
                    l.text("brain_status")
                        .replace("{facts}", &n)
                        .replace("{model}", "gemini"),
                    l.text("tidy_line")
                        .replace("{t}", "03:30")
                        .replace("{merged}", "2")
                        .replace("{updated}", "1")
                        .replace("{retired}", "1")
                ),
                profile: l.sample("memory_profile").replace('|', "\n"),
                notes: l.sample("memory_notes").into(),
                facts: vec![
                    (2, l.sample("memory_fact1").into(), "4 nov".into()),
                    (1, l.sample("memory_fact2").into(), "2 nov".into()),
                ],
                jobs: vec![(
                    3,
                    format!("{} 18:00", w("today")),
                    l.sample("reminder_text").into(),
                )],
                calendar_events:Vec::new(),
            });
            let items: Vec<(String, String)> = l
                .sample("shop_items")
                .split('|')
                .enumerate()
                .map(|(i, t)| (i.to_string(), t.to_string()))
                .collect();
            self.screen.set_shopping(
                true,
                &items,
                &l.text("tile_shopping")
                    .replace("{n}", &items.len().to_string()),
            );
        }
        if d.page == "ha" && d.ha <= 2 {
            use crate::ha::setup::{Level, Row};
            let row = |id: &str, level, what: &str, args: &[(&str, &str)], repair| Row {
                id: id.into(),
                level,
                key: format!("ha_{id}_{what}"),
                args: args
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
                repair,
            };
            let mut p = self.ha_page.borrow_mut();
            p.demo_configured = true;
            p.rows = vec![
                row("link", Level::Ok, "ok", &[], false),
                row(
                    "wyoming",
                    Level::Ok,
                    "ok",
                    &[("satellite", "assist_satellite.alfred")],
                    false,
                ),
                row("mcp", Level::Ok, "ok", &[("time", "14:02")], false),
                row("ai", Level::Ok, "ok", &[("ai", "Google Gemini")], false),
                row(
                    "agent",
                    Level::Ok,
                    "ok",
                    &[("agent", "conversation.alfred"), ("ai", "Google Gemini")],
                    false,
                ),
                row(
                    "pipeline",
                    Level::Ok,
                    "ok",
                    &[("stt", "Google AI STT"), ("tts", "Google AI TTS")],
                    false,
                ),
                row("satellite", Level::Warn, "changed_preferred", &[], true),
                row("vad", Level::Ok, "ok", &[], false),
                row("ai_task", Level::Skipped, "none", &[], false),
            ];
            if d.ha == 1 {
                p.busy = true;
            }
            if d.ha == 2 {
                p.done = true;
                p.rows[6] = row("satellite", Level::Ok, "ok", &[], false);
                p.status = word(&l, "ha_ready", &self.character.name);
            }
            p.rows.push(row("calendar", Level::Ok, "ok", &[("calendars", "1"), ("events", "3")], false));
            drop(p);
            self.render_ha();
            self.screen.set_ha_linked(true);
        }
        if d.page == "find-ha" {
            let rows = vec![
                ("Home".to_string(), "http://ha.example:8123".to_string()),
                (
                    l.sample("find_second").to_string(),
                    "http://192.0.2.20:8123".to_string(),
                ),
            ];
            match d.find {
                "found" => self.screen.set_find("found", &rows, ""),
                "none" => self.screen.set_find(
                    "none",
                    &[],
                    &word(&l, "find_none_text", &self.character.name),
                ),
                _ => self.screen.set_find("searching", &[], ""),
            }
        }
        self.screen.set_page(d.page);
        if !d.dialog.is_empty() {
            self.screen.set_dialog(d.dialog);
        }
        if let Some(v) = d.volume {
            self.screen.set_volume(v, true);
        }
    }

    /// The controls over the mirrored screen: shown now, hidden [`MIRROR_CHROME`] after the
    /// last touch (the demos keep them).
    fn poke_mirror(&self) {
        self.screen.set_mirror_chrome(true);
        if self.opts.demo.is_some() {
            return;
        }
        let ui = self.this.borrow().clone();
        self.mirror_timer
            .start(TimerMode::SingleShot, MIRROR_CHROME, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_mirror_chrome(false);
                }
            });
    }

    /// The volume HUD with `percent`, hidden [`VOLUME_BAR`] after the last call.
    pub fn show_volume(&self, percent: u8) {
        self.volume.set(percent);
        self.music_catalog.borrow_mut().local_volume(percent);
        self.render_catalog();
        self.screen.set_volume(percent, true);
        self.refresh_settings();
        let ui = self.this.borrow().clone();
        self.volume_timer
            .start(TimerMode::SingleShot, VOLUME_BAR, move || {
                if let Some(ui) = ui.upgrade() {
                    ui.screen.set_volume(ui.volume.get(), false);
                }
            });
    }

    /// Applies a command of the core (ignored in demo mode, except screenshots).
    /// Takes the mirrored screen's waiting frames (every UI tick while a sender mirrors): the
    /// newest is shown; a new size (the sender rotated) lays the page out again.
    pub fn poll_mirror(&self) {
        let stuck = self
            .mirror
            .borrow()
            .as_ref()
            .is_some_and(|m| m.stuck(MIRROR_NO_FRAME));
        if stuck {
            log::warn!(event = "mirror", state = "stuck"; "mirroring: no frame in {} s, the session is closed (the sender can start again)", MIRROR_NO_FRAME.as_secs());
            if let Some(mut m) = self.mirror.borrow_mut().take() {
                m.disconnect("no frame");
            }
            let _ = self.core.send(CoreEvent::Ui(UiEvent::MirrorStop));
            return;
        }
        let frame = self.mirror.borrow_mut().as_mut().and_then(|m| m.poll());
        let Some((img, w, h)) = frame else { return };
        let info = self.desk.borrow().mirror.clone();
        if let Some(i) = info.filter(|i| (i.width, i.height) != (w, h)) {
            self.set_mirror(Some(MirrorInfo {
                width: w,
                height: h,
                ..i
            }));
        }
        self.screen.set_mirror_frame(img);
    }

    pub fn apply(&self, cmd: UiCommand) {
        if self.opts.demo.is_some() && !matches!(cmd, UiCommand::Screenshot(_)) {
            return;
        }
        match cmd {
            UiCommand::View(p) => self.show(p),
            UiCommand::HaReconnected => {
                if self.ha_linked.get() && self.ha_setup.borrow().is_some() {
                    self.ha_send(crate::ha::setup::SetupCmd::Reconnected, false);
                    if !self.ha_starting() && let Some(brain) = &self.brain {
                        brain.ask("calendar.refresh");
                    }
                }
            }
            UiCommand::Heard(s) => {
                if !s.trim().is_empty() {
                    self.desk.borrow_mut().heard = s.clone();
                }
                self.screen.set_heard(&s);
            }
            UiCommand::Answer(s) => {
                self.screen.set_answer(&s);
                self.desk.borrow_mut().answer = s.clone();
                if !s.trim().is_empty() {
                    let heard = std::mem::take(&mut self.desk.borrow_mut().heard);
                    self.history
                        .borrow_mut()
                        .push(now_unix() as i64, BRAIN, &heard, &s);
                    if s.chars().count() > cards::LONG_ANSWER {
                        self.desk.borrow_mut().last_answer = Some((s, Instant::now()));
                    }
                    self.refresh_chat();
                }
            }
            UiCommand::Timers(rows) => {
                self.desk.borrow_mut().timers = rows;
                self.refresh_home();
                self.refresh_timers();
            }
            UiCommand::Alarms(list) => {
                self.desk.borrow_mut().alarms = list;
                self.refresh_timers();
            }
            UiCommand::Messages(rows) => {
                self.desk.borrow_mut().ringing = rows;
                self.refresh_ringing();
            }
            UiCommand::Wave(bars) => self.screen.set_wave(&bars),
            UiCommand::Volume(p) => self.show_volume(p),
            UiCommand::VolumeNow(p) => {
                self.volume.set(p);
                self.music_catalog.borrow_mut().local_volume(p);
                self.render_catalog();
                self.screen.set_volume(p, false);
            }
            UiCommand::Suspending => {
                self.screen.set_settings_open(false);
                self.motion.borrow_mut().awake.sleep(Instant::now());
                self.step();
            }
            UiCommand::Resumed => {
                self.wake(WakeSource::Resume);
                self.screen.window().request_redraw();
            }
            UiCommand::NoticeStop => {
                log::info!(event = "reminder_notice"; "reminder: stop word, as its OK");
                self.notice_done(false);
            }
            UiCommand::StopPodcast => { self.stop_podcast(); }
            UiCommand::MirrorAspect(a) => {
                self.mirror_aspect.set(Some(a));
                if let Some(m) = self.mirror.borrow_mut().as_mut() {
                    m.set_aspect(a);
                }
            }
            UiCommand::MirrorVideo(m) => match m {
                // The page opens on its "arriving" line; the first frame gives its size.
                Some((source, path)) => {
                    let mut m = super::mirror_video::Mirror::new(path);
                    if let Some(a) = self.mirror_aspect.get() {
                        m.set_aspect(a);
                    }
                    *self.mirror.borrow_mut() = Some(m);
                    self.set_mirror(Some(MirrorInfo {
                        source,
                        width: 0,
                        height: 0,
                    }));
                }
                None => {
                    if let Some(mut m) = self.mirror.borrow_mut().take() {
                        m.disconnect("mirroring over");
                    }
                    self.set_mirror(None);
                }
            },
            UiCommand::OpenMusic(category) => {
                self.wake(WakeSource::Touch);
                self.screen.set_dialog("");
                if let Some(category) = category { self.music_catalog.borrow_mut().action("category", category); }
                self.screen.set_page("music"); self.on_page("music"); self.render_catalog();
            }
            UiCommand::Music(n) => self.update_playback(crate::playback::Source::AirPlay, n),
            UiCommand::Mirror(m) => self.set_mirror(m),
            UiCommand::Control {
                airplay,
                mic_on,
                mic_hardware_blocked,
            } => {
                {
                    let mut d = self.desk.borrow_mut();
                    d.control_airplay = airplay;
                    d.mic_on = mic_on;
                    d.mic_hardware_blocked = mic_hardware_blocked;
                }
                if !mic_hardware_blocked && self.screen.get_dialog() == "mic-switch" {
                    self.screen.set_dialog("");
                }
                self.refresh_control();
            }
            UiCommand::MicHardwareBlocked => {
                self.screen.set_dialog("mic-switch");
                self.wake(WakeSource::Touch);
            }
            UiCommand::Screenshot(path) => {
                if let Err(e) = save_png(&self.screen, &path) {
                    log::warn!("screenshot: {e}");
                }
            }
        }
    }

    /// A screen-mirroring session started, changed size or ended (UiCommand::Mirror): the page
    /// opens over what was on screen (Home Assistant's view and the control center close), and
    /// closes back to it at the end; while the user is home a card brings it back.
    fn set_mirror(&self, m: Option<MirrorInfo>) {
        let page = self.screen.get_page();
        let was = self.desk.borrow().mirror.is_some();
        let back = self.desk.borrow().mirror_back.clone();
        let next = super::mirror::page_on_change(was, m.as_ref(), &page, &back);
        match &m {
            Some(i) => {
                log::info!(event = "mirror"; "mirroring {} {}x{}", i.source, i.width, i.height);
                if !was {
                    self.desk.borrow_mut().mirror_back = super::mirror::back_page(&page);
                    self.screen.set_face(self.face());
                    self.screen.set_control_open(false);
                    if super::webview::visible() {
                        super::webview::request_home();
                    }
                    // The user is looking at the phone's picture: bright at once.
                    self.wake(WakeSource::Setup);
                    self.poke_mirror();
                }
                self.screen.set_mirror(true, &i.source, i.width, i.height);
            }
            None => {
                if was {
                    log::info!(event = "mirror"; "mirroring over");
                }
                self.screen.set_mirror(false, "", 0, 0);
                // The last picture goes: the next session starts on its own "waiting" line.
                self.screen.set_mirror_frame(Image::default());
            }
        }
        self.desk.borrow_mut().mirror = m;
        self.show_music();
        if let Some(p) = next {
            self.screen.set_page(&p);
        }
        self.refresh_home();
        self.step();
    }

    fn update_playback(
        &self,
        source: crate::playback::Source,
        now: Option<crate::airplay::NowPlaying>,
    ) {
        let previous = self.playback.borrow_mut().update(source, now);
        if let Some(old) = previous
            && !(old == crate::playback::Source::MusicAssistant
                && source == crate::playback::Source::PodcastVideo
                && self.podcast_video.borrow().view.audio_only
                && self.podcast_video.borrow().catalog_audio().is_none())
        {
            self.send(UiEvent::MusicRemote(old, crate::airplay::Remote::Pause));
        }
        let (source, now) = {
            let s = self.playback.borrow();
            (s.active(), s.now().cloned())
        };
        let view = now.as_ref().map(|n| MusicView {
            title: if n.title.is_empty() {
                self.locale.borrow().text("music_untitled").into()
            } else {
                n.title.clone()
            },
            artist: n.artist.clone(),
            album: n.album.clone(),
            source: match source {
                Some(crate::playback::Source::AirPlay) => {
                    if n.source.is_empty() {
                        "AirPlay".into()
                    } else {
                        format!("AirPlay · {}", n.source)
                    }
                }
                Some(crate::playback::Source::PodcastVideo)=>n.source.clone(),
                _ => "Squeezelite · Music Assistant".into(),
            },
        });
        let paused = now.as_ref().is_some_and(|n| !n.playing);
        let changed = {
            let mut d = self.desk.borrow_mut();
            let changed = d.music != view || d.music_paused != paused;
            d.music = view;
            d.music_paused = paused;
            changed
        };
        if changed {
            self.send(UiEvent::MusicSource(source));
            self.show_music();
            self.screen.set_music_cover(
                now.as_ref()
                    .and_then(|n| n.cover.as_deref())
                    .and_then(load_cover),
                paused,
            );
            self.refresh_home();
            self.render_catalog();
        }
    }
    /// The shared music strip: the active receiver, excluding screen-mirroring audio.
    fn show_music(&self) {
        let d = self.desk.borrow();
        self.screen
            .set_music(d.music.as_ref().filter(|_| d.mirror.is_none()));
    }

    /// The mirrored screen is the page on screen (it keeps the backlight up, like "Casa").
    fn mirror_shown(&self) -> bool {
        self.desk.borrow().mirror.is_some() && self.screen.get_page() == super::mirror::PAGE
    }

    /// The weather from Home Assistant (`None`: no real data, it goes away). Ignored in demo
    /// mode (`--state`: the sample).
    pub fn set_weather(&self, w: Option<Weather>) {
        if self.opts.demo.is_some() {
            return;
        }
        *self.weather.borrow_mut() = w;
        self.render_weather();
    }

    fn render_weather(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let w = self.weather.borrow();
        let sample = Weather::sample();
        let shown = w.as_ref().or(self.opts.sample_weather.then_some(&sample));
        let l = self.locale.borrow();
        let text = shown.map(|w| (w.condition.clone(), super::weather::text(w, &l)));
        self.screen.set_weather(
            text.as_ref()
                .map(|(c, t)| (c.as_str(), t.condition.as_str(), t.rounded.as_str())),
        );
    }

    /// Clock and date (every second; only a change redraws); the backlight when nothing moves;
    /// the audible-alert policy; a page left alone; the ringing time; the undo chip.
    pub fn tick_clock(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        self.poll_presence();
        self.feed_light();
        if self.screen.get_control_open() {
            self.refresh_control();
        }
        let now = Instant::now();
        self.poll_startup_timeout(now);
        self.refresh_dnd();
        if !self.frame_timer.running() {
            self.step();
        }
        let (wday, day, month, hour, minute) = local_now();
        let clock = format!("{hour:02}:{minute:02}");
        if self.screen.get_clock() != clock {
            // Once a minute: the reminders still to come (set by voice through Home Assistant,
            // the brain does not tell), for the home's "next reminder" card.
            if let Some(b) = &self.brain {
                b.ask("jobs.list");
                b.ask("status");
            }
            self.screen.set_clock(&clock);
            if self.motion.borrow().loading_until.is_none() && !self.trimmed.replace(true) {
                give_back_memory();
            }
            {
                let l=self.locale.borrow();
                self.screen.set_date(&l.date(wday,day as u32,month));
                self.screen.set_home_date(&l.days[wday],&format!("{day} {}",l.months[month]));
            }
            self.refresh_home();
            self.refresh_tiles();
        }
        // Only idle desk pages go home. Setup, dialogs and full-screen players stay open.
        let page = self.screen.get_page();
        let touched = self.desk.borrow().touched;
        if page != "home"
            && page != "setup"
            && page != "welcome"
            && page != "find-ha"
            && !self.screen.full_screen_player()
            && self.screen.get_dialog().is_empty()
            && touched.is_none_or(|t| now.duration_since(t) >= PAGE_IDLE)
        {
            self.screen.set_page("home");
        }
        if self.view.get() == Phase::Ringing {
            self.refresh_ringing();
        }
        // Reminder presentation is independent of DND; the core gates its audible cue.
        let again = {
            let mut d = self.desk.borrow_mut();
            match d.notice.as_mut() {
                Some(n)
                    if now.duration_since(n.sounded)
                        >= if now.duration_since(n.since) < NOTICE_AGAIN_FOR {
                            NOTICE_AGAIN
                        } else {
                            NOTICE_AGAIN_LATER
                        } =>
                {
                    n.sounded = now;
                    Some(now.duration_since(n.since))
                }
                _ => None,
            }
        };
        if let Some(age) = again
            && !self.view.get().in_conversation()
        {
            log::info!(event = "reminder_notice"; "reminder: sounding again after {} s", age.as_secs());
            self.wake(WakeSource::Conversation);
            self.send(UiEvent::Reminder);
        }
        let bright = self
            .desk
            .borrow()
            .notice
            .as_ref()
            .is_some_and(|n| now.duration_since(n.sounded) < NOTICE_BRIGHT);
        if bright {
            self.motion.borrow_mut().awake.wake(now);
        }
        let expired = self
            .desk
            .borrow()
            .last_answer
            .as_ref()
            .is_some_and(|(_, t)| now.duration_since(*t) >= ANSWER_CARD);
        if expired {
            self.desk.borrow_mut().last_answer = None;
            self.refresh_home();
        }
    }

    // ---- the desk ---------------------------------------------------------------------------

    /// Night mode now (the schedule) and whether its layout shows (the home, nobody awake);
    /// true when what is drawn must change.
    /// Decodes the night's animations a little before the night, frees them a little after it
    /// (once a minute).

    /// The start-up animation is over for good: its sheet goes (once its frame is off the
    /// screen the memory goes back too: [`give_back_memory`] at the next minute's tick).
    fn drop_loading_clip(m: &mut Motion) {
        if m.clips.remove("loading").is_some() {
            m.seq.remove("loading");
            log::info!("start-up animation freed");
        }
    }

    /// The control center comes down (the pull from the top, here or over "Casa").
    pub fn open_control(&self) {
        *self.wifi_name.borrow_mut() = wifi_ssid("wlan0");
        self.wake(WakeSource::Touch);
        self.screen.set_control_open(true);
        self.refresh_control();
    }

    /// The control center's tiles from what is true now.
    fn remote_command(&self, command: super::remote::Command) {
        use super::remote::Command as C;
        match command {
            C::State => {}
            C::Music | C::Podcasts | C::Radio => {
                let category = match command { C::Podcasts => Some(1), C::Radio => Some(0), _=>None };
                self.screen.set_page("music"); self.on_page("music");
                if let Some(category)=category { self.music_catalog.borrow_mut().action("category",category); }
                self.render_catalog();
            }
            C::Volume(v) => {
                let _ = self
                    .core
                    .send(CoreEvent::Volume(crate::volume::VolumeRequest::Exact(v)));
            }
            C::Dnd(on) => {
                self.do_not_disturb.borrow().set_manual(on);
                self.refresh_dnd();
            }
            C::DndFollow(on) => {
                self.do_not_disturb.borrow().set_follow(on);
                self.refresh_dnd();
            }
            C::Microphone(on) => {
                let _ = self
                    .core
                    .send(CoreEvent::Ui(UiEvent::ControlSet("mic".into(), on)));
            }
            C::Airplay(on) => {
                let _ = self
                    .core
                    .send(CoreEvent::Ui(UiEvent::ControlSet("airplay".into(), on)));
            }
            C::Squeezelite(on) => {
                if crate::squeezelite::status().is_some_and(|v| v != on) {
                    crate::squeezelite::toggle();
                }
            }
            C::Brightness(v) => {
                self.desk.borrow_mut().brightness_manual = Some(v);
                self.step();
                self.refresh_control();
            }
            C::BrightnessAuto(on) => {
                self.desk.borrow_mut().brightness_manual = if on {
                    None
                } else {
                    Some(self.brightness_percent())
                };
                self.step();
                self.refresh_control();
            }
            C::MotionScreen(on) => self.set_motion_screen(on),
            C::MotionTimeout(minutes) => {
                self.presence.borrow_mut().timeout_minutes = minutes;
                if let Some(s) = &self.settings {
                    s.save_motion_timeout_minutes(minutes);
                }
                self.refresh_settings();
            }
            C::Dimming(on) => {
                self.presence.borrow_mut().dimming = on;
                if let Some(s) = &self.settings {
                    s.save_dimming(on);
                }
                self.step();
                self.refresh_settings();
                self.refresh_control();
            }
            C::Screen(on) => {
                if on {
                    self.wake(WakeSource::Signal);
                } else {
                    self.remote_screen_off.set(true);
                    self.motion.borrow_mut().awake.sleep(Instant::now());
                    self.step();
                }
            }
            C::Home => {
                self.go_home();
                self.wake(WakeSource::Signal);
            }
            C::Stop => {
                let owns_podcast = self.screen.get_page() == "podcast-video"
                    || self.playback.borrow().active() == Some(crate::playback::Source::PodcastVideo)
                    || self.screen.get_minimized_podcast();
                if !matches!(self.phase(), Phase::Home | Phase::Offline)
                    || self.noticing() || !owns_podcast || !self.stop_podcast()
                {
                    let _ = self.core.send(CoreEvent::Ui(UiEvent::Stop));
                }
            }
        }
    }

    fn remote_state(&self) -> serde_json::Value {
        let d = self.desk.borrow();
        let p = self.presence.borrow();
        let policy = self.do_not_disturb.borrow().snapshot();
        let backlight = self.motion.borrow().backlight.current();
        let full = self.opts.screen.levels.active.max(1);
        let playback = self.playback.borrow();
        let media = playback.now();
        let badges = self.screen.diagnostic_badges();
        let catalog = self.music_catalog.borrow();
        let podcasts = &catalog.view;
        let native = self.podcast_video.borrow();
        let native_audio = native.catalog_audio();
        json!({"schema":1, "updated":super::presence::monotonic(),
            "podcast_video":{
                "available": self.podcast_video.borrow().view.available,
                "ready": self.podcast_video.borrow().view.ready,
                "loading": self.podcast_video.borrow().view.loading,
                "playing": self.podcast_video.borrow().view.playing,
                "timeline": self.podcast_video.borrow().view.timeline,
                "status": self.podcast_video.borrow().view.status,
                "rendered_frames": self.podcast_video.borrow().view.rendered_frames,
                "pcm_bytes": self.podcast_video.borrow().view.pcm_bytes,
                "seek": self.podcast_video.borrow().view.seek,
                "seekable": self.podcast_video.borrow().view.seekable,
                "position": self.podcast_video.borrow().view.position,
                "seek_target": self.podcast_video.borrow().view.seek_target,
                "audio_only": self.podcast_video.borrow().view.audio_only,
                "duration": self.podcast_video.borrow().view.duration,
                "decoder_busy": crate::podcast_video::decoder_busy(),
                "session_busy": crate::podcast_video::session_busy(),
            },
            "podcasts":{
                "category": podcasts.category, "genre": podcasts.podcast_genre,
                "favorites": podcasts.podcast_favourites, "recent": podcasts.podcast_recent,
                "videos": podcasts.podcast_videos, "refreshing": podcasts.podcast_refreshing,
                "page": podcasts.page, "favorite_count": podcasts.podcast_favorite_uris.len(),
                "title": podcasts.podcast_title, "busy": podcasts.busy,
                "rows": podcasts.rows.len(), "status": podcasts.status,
                "covers": podcasts.rows.iter().filter(|r| !r.metadata.cover.is_empty()).count(),
                "show_cover": !podcasts.podcast_metadata.cover.is_empty(),
                "show_publisher": !podcasts.podcast_metadata.publisher.is_empty(),
                "show_description": !podcasts.podcast_metadata.description.is_empty(),
                "durations": podcasts.rows.iter().filter(|r| r.metadata.duration > 0).count(),
                "video_episodes": podcasts.rows.iter().filter(|r| !r.metadata.video_uri.is_empty()).count(),
            },
            "podcast_audio":{"active":native_audio.is_some() || podcasts.podcast_audio_active,
                "route":if native_audio.is_some() {"local"} else {"music-assistant"},
                "seekable":native_audio.map_or_else(|| podcasts.player.seekable(), |p| p.seekable),
                "position":native_audio.map_or(podcasts.player.position, |p| Some(p.position)),
                "duration":native_audio.map_or(podcasts.player.duration, |p| p.duration),
                "status":native_audio.map_or(podcasts.podcast_audio_status.as_str(), |p| {
                    if p.seek_message.is_empty() { &p.status } else { &p.seek_message }
                }),
                "seek_target":native_audio.map_or_else(|| podcasts.podcast_audio_seek.as_ref().map(|pending| pending.target), |p| p.seek_target),
                "local_recovery": native_audio.is_none() && podcasts.podcast_audio_recovery && native.local_audio_available()},
            "music_player":{"available":podcasts.player.available,"powered":podcasts.player.powered,"volume_known":podcasts.player.volume_known,"receiver_connected":crate::squeezelite::connected(),"connection":podcasts.connection},
            "music_youtube_source":podcasts.youtube_music,
            "home_calendar":self.home_summary.borrow().clone(),
            "home_layout_version":2,
            "calendar_visible_events":d.memories.calendar_events.len(),
            "reminders_visible_jobs":d.memories.jobs.len(),
            "music_volume_sync":podcasts.checks.iter().find(|r| r.id == "volume").map(|r| json!({"detail":r.detail,"level":r.level})),
            "volume":self.volume.get(), "dnd":policy.active(), "dnd_follow":policy.follow,
            "dnd_available":policy.policy_available(), "microphone":d.mic_on && !d.mic_hardware_blocked,
            "microphone_blocked":d.mic_hardware_blocked,
            "airplay":d.control_airplay.is_some(), "squeezelite":crate::squeezelite::status(),
            "brightness":d.brightness_manual.unwrap_or_else(|| self.brightness_percent()),
            "brightness_actual":backlight.map(|v| (v as u64 * 100 / full as u64).min(100)),
            "brightness_auto":d.brightness_manual.is_none(), "motion_screen":p.enabled,
            "motion_timeout":p.timeout_minutes, "dimming":p.dimming,
            "screen":backlight.map(|v| v > 0), "phase":self.phase().name(),
            "page":self.screen.get_page().as_str(), "ha_linked":self.ha_linked.get(),
            "calendar":self.ha_page.borrow().rows.iter().find(|r| r.id=="calendar"),
            "ha_attention":!self.ha_starting() && self.ha_page.borrow().needs_attention(),
            "home_connection":if self.ha_starting() {"connecting"} else if self.ha_badge()>0 {"attention"} else {"ready"},
            "diagnostic_badges":{"home_assistant":badges[0],"music_assistant":badges[1],"frigate":badges[2]},
            "media_playing":media.is_some_and(|m| m.playing),
            "media_source":media.map(|m| m.source.as_str()).unwrap_or(""),
            "media_title":media.map(|m| m.title.as_str()).unwrap_or("")})
    }

    fn set_motion_screen(&self, enabled: bool) {
        let covered = super::presence::cover_closed().unwrap_or(self.presence.borrow().covered);
        if enabled && covered {
            self.presence.borrow_mut().covered = true;
            self.screen.set_dialog("camera-cover");
            self.wake(WakeSource::Touch);
            self.refresh_settings();
            self.refresh_control();
            log::info!(event = "motion_screen_blocked", reason = "camera_cover"; "Automatic display power-off cannot be enabled while the camera is physically covered");
            return;
        }
        {
            let mut p = self.presence.borrow_mut();
            p.enabled = enabled;
            p.activity(Instant::now());
        }
        if let Some(s) = &self.settings {
            s.save_motion_screen(enabled);
        }
        self.wake(WakeSource::Touch);
        self.refresh_settings();
        self.refresh_control();
        log::info!(event = "motion_screen", on = enabled; "Motion display control {}", if enabled { "enabled" } else { "disabled" });
    }

    fn refresh_motion_debug(&self) {
        let p = self.presence.borrow();
        let l = self.locale.borrow();
        let now = super::presence::monotonic();
        let sample = p.latest.as_ref();
        let fresh = sample.is_some_and(|s| s.fresh(now) && s.raw_available);
        let active = fresh && sample.is_some_and(|s| s.raw_motion);
        let kind = if !fresh {
            "motion_debug_error"
        } else if !active {
            "motion_debug_idle"
        } else {
            match sample.map(|s| s.object.as_str()).unwrap_or("") {
                "P" => "motion_debug_person",
                "C" => "motion_debug_cat",
                "E" => "motion_debug_error",
                _ => "motion_debug_generic",
            }
        };
        let status = l.text(kind).to_string();
        let allowed = active && (p.mode == 0 || sample.is_some_and(|s| s.object == "P"));
        let detail = sample
            .map(|s| {
                format!(
                    "{} {}%  ·  {}\n{}: {}  ·  {}: {:.0}%",
                    l.text("motion_debug_applied"),
                    s.sensitivity,
                    l.text(if allowed {
                        "motion_debug_accepted"
                    } else {
                        "motion_debug_ignored"
                    }),
                    l.text("motion_debug_cells"),
                    s.changed_cells,
                    l.text("motion_debug_confidence"),
                    s.confidence * 100.
                )
            })
            .unwrap_or_default();
        if *self.motion_debug_key.borrow() != kind {
            *self.motion_debug_key.borrow_mut() = kind.into();
            if active {
                let mut history = self.motion_debug_history.borrow_mut();
                history.insert(0, format!("{}  {}", motion_clock(), status));
                history.truncate(6);
            }
        }
        self.screen.set_motion_debug(
            &status,
            &detail,
            &self.motion_debug_history.borrow().join("\n"),
            active,
        );
    }

    fn poll_presence(&self) {
        self.apply_presence(super::presence::read());
    }

    fn apply_presence(&self, sample: Option<super::presence::Sample>) {
        let previous_cover = self.presence.borrow().covered;
        let now = Instant::now();
        let event = self
            .presence
            .borrow_mut()
            .feed(sample, super::presence::monotonic(), now);
        if event {
            self.wake(WakeSource::Motion);
        }
        self.refresh_motion_debug();
        if self.screen.get_dialog() == "camera-cover"
            && super::presence::cover_closed() == Some(false)
        {
            self.screen.set_dialog("");
        }
        let busy = !matches!(self.view.get(), Phase::Home | Phase::Offline) || self.mirror_shown();
        let mut p = self.presence.borrow_mut();
        if busy {
            p.activity(now);
        }
        let sleeping = !busy && p.expired(now);
        if sleeping != p.sleeping {
            log::info!(event = "motion_display", sleeping = sleeping, minutes = p.timeout_minutes; "Motion display {}", if sleeping { "off after inactivity" } else { "awake" });
        }
        p.sleeping = sleeping;
        let cover_changed = previous_cover != p.covered;
        drop(p);
        if cover_changed && self.screen.get_page() == "screen" {
            self.refresh_settings();
        }
    }

    fn refresh_control(&self) {
        if self.opts.demo.is_some() {
            return;
        }
        let policy = self.do_not_disturb.borrow().snapshot();
        let st = {
            let d = self.desk.borrow();
            super::control::ControlState {
                wifi: self.wifi_name.borrow().clone(),
                squeezelite: crate::squeezelite::status(),
                airplay: d.control_airplay.clone().map(|s| s.unwrap_or_default()),
                mic_on: d.mic_on,
                mic_hardware_blocked: d.mic_hardware_blocked,
                dnd_active: policy.active(),
                dnd_status: self
                    .locale
                    .borrow()
                    .text(policy.status_key())
                    .to_string(),
                motion: {
                    let p = self.presence.borrow();
                    p.enabled && !p.covered
                },
                motion_status: {
                    let p = self.presence.borrow();
                    let l = self.locale.borrow();
                    if p.covered {
                        l.text("motion_covered").to_string()
                    } else if !p.enabled {
                        l.text("auto_screen_off").to_string()
                    } else if !p.available {
                        l.text("motion_unavailable").to_string()
                    } else {
                        l.text("auto_screen_after")
                            .replace("{minutes}", &p.timeout_minutes.to_string())
                    }
                },
            }
        };
        let (auto, pct) = {
            let d = self.desk.borrow();
            (d.brightness_manual.is_none(), d.brightness_manual)
        };
        let pct = pct.unwrap_or_else(|| self.brightness_percent());
        let l = self.locale.borrow();
        let w = |k: &str| l.text(k).to_string();
        let tiles = super::control::tiles(&st, &w);
        self.screen.set_control(
            self.screen.get_control_open(),
            &tiles,
            pct,
            auto,
            &w("cc_auto"),
        );
    }

    /// The backlight now, as a percentage of the configured full level.
    fn brightness_percent(&self) -> u8 {
        let full = self.opts.screen.levels.active.max(1);
        let now = self.motion.borrow().backlight.current().unwrap_or(full);
        ((now as u64 * 100 / full as u64).clamp(5, 100)) as u8
    }

    /// The shared audible-alert policy, independent of display state.
    pub fn set_do_not_disturb(&self, handle: crate::dnd::Handle) {
        *self.do_not_disturb.borrow_mut() = handle;
        self.refresh_dnd();
    }

    fn refresh_dnd(&self) {
        let snapshot = self.do_not_disturb.borrow().snapshot();
        if self.dnd_snapshot.replace(Some(snapshot)) != Some(snapshot) {
            self.refresh_settings();
            self.refresh_control();
        }
    }

    /// A page was opened: its data, fresh.
    /// The setup page opened: listen for Home Assistant's answer and show the QR code.
    /// The Home Assistant button while Home Assistant is not linked (no token of either kind):
    /// the link page with its QR code instead of a view that cannot log in. True = handled.
    pub fn link_instead_of_home_assistant(&self) -> bool {
        if self.ha_linked.get() || self.opts.demo.is_some() {
            return false;
        }
        log::info!("Home Assistant button while not linked: the link page");
        self.screen.set_page("setup");
        true
    }

    fn start_link(&self) {
        if self.link.borrow().is_some() || self.opts.demo.is_some() {
            return;
        }
        *self.wifi_name.borrow_mut() = wifi_ssid("wlan0");
        self.refresh_desk();
        let name = self.character.name.clone();
        let (setup, no_url) = {
            let l = self.locale.borrow();
            let setup = self.opts.link.clone().map(|mut s| {
                s.name = name.clone();
                s.done_text = word(&l, "link_page_done", &name);
                s.failed_text = word(&l, "link_page_failed", &name);
                s
            });
            (setup, word(&l, "setup_no_url", &name))
        };
        let linked = self.ha_linked.get();
        let Some(setup) = setup else {
            self.screen.set_setup_link(None, &no_url, false);
            return;
        };
        match crate::ha::link::Link::start(setup) {
            Ok(link) => {
                let qr = qr_image(&link.authorize_url);
                let status = if linked {
                    word(&self.locale.borrow(), "setup_already", &name)
                } else {
                    String::new()
                };
                self.screen.set_setup_link(qr, &status, false);
                *self.link.borrow_mut() = Some(link);
            }
            Err(e) => {
                log::warn!(event = "ha_link"; "Home Assistant link: {e}");
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, "setup_cannot", &name), false);
            }
        }
    }

    /// The page the first start opens with, if any (the device only): the language never
    /// chosen, then Home Assistant never found (until "Più tardi"), then the QR link (until
    /// "Più tardi" or linked).
    fn first_page(&self) -> Option<&'static str> {
        if !self.opts.setup_at_start {
            return None;
        }
        if self.language_pending.get() {
            return Some("welcome");
        }
        let later = self.settings.as_ref().is_some_and(Settings::setup_later);
        if later || self.ha_linked.get() {
            return None;
        }
        Some(if self.opts.first_start.home_assistant {
            "find-ha"
        } else {
            "setup"
        })
    }

    /// The start-up animation stops at once (a first-start page needs the desk now).
    fn end_loading(&self) {
        {
            let mut m = self.motion.borrow_mut();
            if m.loading_until.take().is_none() {
                return;
            }
            Self::drop_loading_clip(&mut m);
        }
        self.wake(WakeSource::Start);
        self.show(self.view.get());
    }

    /// The welcome page's languages: every locale file, each named in itself, and "Welcome"
    /// in each of them.
    fn set_welcome(&self) {
        let rows: Vec<(String, String, String)> = locale::available(&self.opts.locales)
            .into_iter()
            .filter_map(|code| {
                let l = locale::load(&self.opts.locales, &code)
                    .map_err(|e| log::warn!("locale {code}: {}", e.join("; ")))
                    .ok()?;
                Some((code, l.name.clone(), l.text("first_welcome").to_string()))
            })
            .collect();
        let title = welcome_title(rows.iter().map(|r| r.2.as_str()));
        let rows: Vec<(String, String)> = rows.into_iter().map(|(c, n, _)| (c, n)).collect();
        self.screen.set_welcome(&title, &rows);
    }

    /// Looks for Home Assistant on the network (its own thread; [`Ui::poll_find`] shows it).
    fn start_find(&self) {
        if self.opts.demo.is_some() {
            log::info!("demo: Search again");
            return;
        }
        if self.find.borrow().is_some() {
            return;
        }
        self.screen.set_find("searching", &[], "");
        *self.find.borrow_mut() = Some(crate::ha::discover::spawn());
    }

    fn poll_find(&self) {
        let outcome = match self.find.borrow().as_ref().map(Receiver::try_recv) {
            Some(Ok(o)) => o,
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) | None => return,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                crate::ha::discover::Outcome::Failed("no answer".into())
            }
        };
        self.find.borrow_mut().take();
        let l = self.locale.borrow();
        let (state, rows, line) = find_view(&outcome, &|k| word(&l, k, &self.character.name));
        drop(l);
        self.screen.set_find(state, &rows, &line);
        self.wake(WakeSource::Setup);
    }

    /// One Home Assistant picked: saved in the settings, a moment of "saving", then the body
    /// starts again with it (main.rs) and the QR link page follows.
    fn pick_home_assistant(&self, url: &str) {
        log::info!(event = "ha_picked", url = url; "first start: Home Assistant {url} picked");
        let Some(s) = &self.settings else {
            log::info!("demo: nothing saved");
            return;
        };
        let l = self.locale.borrow().clone();
        if let Err(e) = s.save_ha_url(url) {
            log::warn!("{}: {e}", s.path.display());
            let line = l.text("find_failed").replace("{error}", &e.to_string());
            self.screen.set_find("none", &[], &line);
            return;
        }
        s.clear_setup_later();
        self.screen.set_find(
            "saving",
            &[],
            &word(&l, "find_saving", &self.character.name),
        );
        self.restart_timer
            .start(TimerMode::SingleShot, Duration::from_millis(1500), || {
                crate::signals::request_restart();
            });
    }

    /// The link's news (from [`Ui::poll`]).
    fn poll_link(&self) {
        // The QR code is being scanned with the phone: no touch for a while, but the user is
        // looking at it. Kept bright (every few seconds, not every poll).
        if self.link.borrow().is_some()
            && self
                .ha_keep
                .get()
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.ha_keep.set(Some(Instant::now()));
            self.wake(WakeSource::Setup);
        }
        // "Linked" stays on screen a moment, then "opening Home Assistant…" until its view is
        // ready and slides in over this page (webview.rs).
        if self
            .link_done
            .get()
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(1500))
        {
            self.link_done.set(None);
            if self.screen.get_page() == "setup"
                && self.ha_setup.borrow().is_some()
                && !self.ha_configured()
            {
                // First link: Home Assistant is set up for the body, with the user's yes.
                self.ha_page.borrow_mut().after_link = true;
                self.screen.set_page("ha");
            } else if self.screen.get_page() == "setup" && super::webview::present() {
                let l = self.locale.borrow();
                self.screen.set_setup_link(
                    None,
                    &word(&l, "setup_opening", &self.character.name),
                    true,
                );
                drop(l);
                super::webview::request_open();
            }
        }
        let ev = match self.link.borrow().as_ref() {
            Some(l) => l.poll(),
            None => return,
        };
        let name = self.character.name.clone();
        match ev {
            Some(crate::ha::link::LinkEvent::Linked) => {
                self.link.borrow_mut().take();
                self.wake(WakeSource::Setup);
                self.ha_linked.set(true);
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, "setup_linked", &name), true);
                drop(l);
                self.refresh_settings();
                super::webview::request_login();
                self.link_done.set(Some(Instant::now()));
                self.send(UiEvent::Success);
            }
            Some(crate::ha::link::LinkEvent::Failed(_)) => {
                let l = self.locale.borrow();
                self.screen
                    .set_setup_link(None, &word(&l, "setup_failed", &name), false);
            }
            None => {}
        }
    }

    fn render_calendar_settings(&self) {
        let l=self.locale.borrow();let settings=self.calendars.borrow();let mut view=settings.view.clone();
        view.title=l.text("calendar_title").into();view.intro=l.text("calendar_intro").into();
        view.refresh=l.text("calendar_refresh").into();view.save=l.text("calendar_save").into();
        view.status=l.text(settings.status_key).into();
        if !view.account.is_empty() {view.account=l.text("calendar_account").replace("{account}",&view.account);} else {view.account=l.text("calendar_account_default").into();}
        for row in &mut view.rows {
            row.detail=if row.missing {l.text("calendar_missing").into()} else if !row.available {l.text("calendar_unavailable").into()} else {row.id.clone()};
        }
        self.screen.set_calendar_settings(&view);
    }

    fn on_page(&self, page: &str) {
        if page=="calendars" {
            self.calendars.borrow_mut().open();
            if let Some(b)=&self.brain {b.ask("calendar.catalog");b.send(json!({"cmd":"calendar.refresh"}));}
            else {self.calendars.borrow_mut().fail("calendar_offline");}
            self.render_calendar_settings();
        }
        if page == "voice-help" {
            let language = self.locale.borrow().code.clone();
            let path = self.character.dir.join("grammar").join(format!("{language}.toml"));
            let rows = std::fs::read_to_string(path).ok().and_then(|s| super::voice_help::rows(&s, language == "it").ok()).unwrap_or_default();
            self.screen.set_voice_help(&self.character.wake_word, &rows);
        }
        if !matches!(page, "frigate" | "frigate-settings") {
            self.frigate.borrow_mut().close();
        } else {
            self.frigate.borrow_mut().view.italian = self.locale.borrow().code == "it";
        }
        self.render_frigate(None);

        if page == "wifi" {
            self.wifi.borrow_mut().view.italian = self.locale.borrow().code == "it";
            self.wifi.borrow_mut().action("scan", 0);
            self.screen.set_wifi(&self.wifi.borrow().view);
        } else {
            self.wifi.borrow_mut().clear_secret();
            self.screen.set_wifi(&self.wifi.borrow().view);
        }
        super::retrodeck::visible(false);
        self.music_catalog.borrow_mut().visible(page == "music");
        if page == "music-connection" {
            self.music_catalog.borrow_mut().check_on_open();
            self.render_catalog();
        }
        if matches!(page, "music-settings" | "music-connection" | "music-youtube-maintenance") {
            self.music_catalog.borrow_mut().check_youtube_music();
            self.render_catalog();
        }
        if page == "music" || page == "podcast-sources" {
            self.render_catalog();
        }
        if self
            .back_pending
            .take()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(1))
        {
            self.send(if page == "home" {
                UiEvent::Home
            } else {
                UiEvent::Tap
            });
        }
        if page == "setup" && self.opts.first_start.home_assistant && self.opts.demo.is_none() {
            // No address to link to yet: find Home Assistant first (Settings → Home Assistant,
            // the HA button, the control center all land here).
            self.screen.set_page("find-ha");
            return;
        }
        if page == "find-ha" && self.find.borrow().is_none() && self.opts.demo.is_none() {
            self.start_find();
        }
        if page == "setup" {
            self.start_link();
        } else if self.link.borrow().is_some() {
            // Leaving the page closes the port.
            self.link.borrow_mut().take();
        }
        match page {
            "chat" => self.refresh_chat(),
            "timers" => self.refresh_timers(),
            "settings" | "screen" | "motion" | "language" => {
                self.refresh_settings();
                self.refresh_motion_debug();
            }
            "dnd-settings" => self.refresh_settings(),
            "wake-settings" => {
                *self.wake_choices.borrow_mut() = self.settings.as_ref()
                    .map(crate::wake_choices::installed).unwrap_or_default();
                self.render_wake_choices("");
            }
            "altro" => self.refresh_tiles(),
            "memories" => self.refresh_memories(),
            "listening" => {
                // A deliberate visit starts with the real current choice, without stale drafts.
                self.ha_page.borrow_mut().status.clear();
                self.ha_page.borrow_mut().done = false;
                self.ha_send(crate::ha::setup::SetupCmd::Check, false);
            }
            "ha" => self.ha_send(crate::ha::setup::SetupCmd::Check, false),
            _ => {}
        }
        // The mirroring card is there only while its page is not.
        if self.desk.borrow().mirror.is_some() {
            self.refresh_home();
        }
        if page == "home" {
            self.refresh_dnd();
        }
    }

    fn render_wake_choices(&self, status: &str) {
        let choices = self.wake_choices.borrow();
        let selected = self.settings.as_ref().and_then(Settings::wake_choice)
            .and_then(|id| choices.iter().find(|item| item.id == id))
            .filter(|item| item.device_name == self.character.name && item.phrase == self.character.wake_word);
        let italian = self.locale.borrow().code == "it";
        let mut rows = vec![(String::new(),
            if italian { "Modello predefinito" } else { "Default model" }.to_owned(),
            selected.is_none())];
        rows.extend(choices.iter().map(|choice| (
            choice.device_name.clone(),
            choice.phrase.clone(),
            selected.is_some_and(|item| item.id == choice.id),
        )));
        self.screen.set_wake_choices(&rows, status);
    }

    fn apply_wake_choice(&self, index: i32) {
        let Some(settings) = &self.settings else { return };
        if self.restart_timer.running() { return; }
        let choices = self.wake_choices.borrow();
        let id = if index == 0 {
            ""
        } else if let Some(choice) = usize::try_from(index).ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| choices.get(i))
        {
            if let Err(error) = choice.load(wakeword::DetectorConfig::default()) {
                log::warn!("wake word {}: {error}", choice.id);
                drop(choices);
                self.render_wake_choices(self.locale.borrow().text("wake_invalid"));
                return;
            }
            &choice.id
        } else {
            return;
        };
        let result = settings.save_wake_choice(id);
        drop(choices);
        if let Err(error) = result {
            log::warn!("saving wake word: {error}");
            self.render_wake_choices(self.locale.borrow().text("wake_save_failed"));
            return;
        }
        self.render_wake_choices(self.locale.borrow().text("wake_restarting"));
        self.restart_timer.start(TimerMode::SingleShot, Duration::from_millis(650), || {
            crate::signals::request_restart();
        });
    }

    /// Everything on the desk (start, language, a setting).
    fn refresh_desk(&self) {
        self.refresh_home();
        self.refresh_timers();
        self.refresh_chat();
        self.refresh_settings();
        self.refresh_tiles();
        self.refresh_ringing();
        let l = self.locale.borrow();
        let wifi = std::fs::read_to_string("/sys/class/net/wlan0/operstate")
            .map(|s| s.trim() == "up")
            .unwrap_or(false);
        if self.opts.demo.is_none() {
            let ha = self
                .opts
                .ha_host
                .as_deref()
                .map_or(String::new(), |h| l.text("setup_ha").replace("{host}", h));
            let wifi = match (wifi, self.wifi_name.borrow().as_deref()) {
                (true, Some(name)) => l.text("wifi_named").replace("{ssid}", name),
                (true, None) => l.text("wifi_on").to_string(),
                (false, _) => l.text("wifi_off").to_string(),
            };
            self.screen.set_setup(&wifi, &ha);
        }
    }

    /// Timers without the one waiting for its undo chip.
    fn visible_timers(&self) -> Vec<TimerView> {
        let d = self.desk.borrow();
        d.timers
            .iter()
            .filter(|t| !matches!(&d.undo, Some(Undo::Timer(id)) if *id == t.id))
            .cloned()
            .collect()
    }

    fn ha_starting(&self) -> bool {
        self.ha_linked.get() && self.ha_page.borrow().startup.as_ref().is_some_and(|s|s.pending())
    }

    fn poll_startup_timeout(&self, now: Instant) {
        let expired=self.ha_page.borrow_mut().startup.as_mut().is_some_and(|s|s.expire(now));
        if expired {
            log::warn!(event = "ha_startup"; "Home Assistant startup checks did not finish before the deadline");
            self.render_ha();
            self.refresh_settings();
            self.refresh_home();
        }
    }

    fn refresh_home(&self) {
        if self.opts.demo.as_ref().is_some_and(|d| d.cards) {
            return;
        }
        let l = self.locale.borrow();
        let w = |k: &str| l.text(k).to_string();
        let timers = self.visible_timers();
        let d = self.desk.borrow();
        let connecting=self.ha_starting();
        let offline = !connecting &&
            self.view.get() == Phase::Offline && self.motion.borrow().loading_until.is_none();
        let of = |i: usize, n: usize| {
            w("of")
                .replace("{i}", &i.to_string())
                .replace("{n}", &n.to_string())
        };
        let more = |n: usize| w("more_timers").replace("{n}", &n.to_string());
        let cw = CardWords {
            of: &of,
            more_timers: &more,
            paused: l.text("paused"),
        };
        let reminders: Vec<(String, String)> = d
            .reminders
            .iter()
            .map(|(_, t, x)| (t.clone(), x.clone()))
            .collect();
        let shopping = d.shopping.as_ref().filter(|v| !v.is_empty()).map(|v| {
            let first: Vec<&str> = v.iter().take(3).map(|(_, t)| t.as_str()).collect();
            let more = if v.len() > 3 { " …" } else { "" };
            (
                w("shopping_card").replace("{n}", &v.len().to_string()),
                format!("{}{more}", first.join(" · ")),
            )
        });
        let now = now_unix() as i64;
        let home_calendar=d.home_calendar.summarize(now,l.code=="it",|at| {
            let (hm,day)=local_hm(at);let today=local_hm(now).1;
            match day-today {0=>w("when_today").replace("{t}",&hm),1=>w("when_tomorrow").replace("{t}",&hm),_=>w("when_day").replace("{d}",&short_date(&l,at)).replace("{t}",&hm)}
        },|day|super::reminders::calendar_day(day,&l.months));
        self.screen.set_home_calendar(&home_calendar);
        *self.home_summary.borrow_mut()=home_calendar;
        let alarm = crate::alarms::Alarms::from_list(d.alarms.clone())
            .next_within(crate::alarms::Now::at(now), 24 * 60)
            .map(|(a, minutes)| {
                let at = now + minutes as i64 * 60;
                let when = if local_hm(at).1 == local_hm(now).1 {
                    w("when_today").replace("{t}", &a.time())
                } else {
                    w("when_tomorrow").replace("{t}", &a.time())
                };
                // "Una volta" says nothing on a card: only repeating alarms show their days.
                let days = if a.days == 0 {
                    String::new()
                } else {
                    crate::alarms::days_text(a.days, &l.days, |k| l.text(k).to_string())
                };
                (w("next_alarm").replace("{when}", &when), days)
            });
        // The setup in Home Assistant needs the user (found by the check by itself): "Complete"
        // when an AI appeared since, otherwise something to fix. Not while offline.
        let setup = {
            let p = self.ha_page.borrow();
            (p.needs_attention() && self.ha_linked.get() && !offline && !connecting).then(|| {
                let complete = p.rows.iter().any(|r| r.key == "ha_agent_missing" || r.key == "ha_calendar_choose");
                let k = if complete {
                    "setup_card_complete"
                } else {
                    "setup_card_fix"
                };
                let name = &self.character.name;
                (
                    word(&l, &format!("{k}_title"), name),
                    word(&l, &format!("{k}_text"), name),
                )
            })
        };
        // The way back to a mirrored screen, while the user is elsewhere.
        let mirror = d
            .mirror
            .as_ref()
            .filter(|_| self.screen.get_page() != super::mirror::PAGE)
            .map(|i| super::mirror::card(l.text("mirror"), l.text("mirror_back"), i));
        let ready = d.setup_ready.then(|| (w("ready_title"), w("ready_text")));
        let alive = Alive {
            connecting:connecting.then(||(w("connection_starting_title"),w("connection_starting_text"))),
            status: offline.then(|| (w("offline_title"), w("offline_text"))),
            setup,
            ready,
            mirror,
            alarm,
            upcoming:None,
            shopping,
            messages: &reminders,
            timers: &timers,
            // The player has a dedicated slot; it never competes with context cards.
            music:None,
            answer: d
                .last_answer
                .as_ref()
                .map(|(a, _)| (w("last_answer"), a.clone())),
        };
        self.screen.set_cards(&cards::pick(&alive, &cw));
    }

    fn refresh_ringing(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        let (name, kind) = d
            .ringing
            .first()
            .cloned()
            .unwrap_or_else(|| ("Timer".into(), "timer".into()));
        let since = d.ringing_since.map_or(0, |t| t.elapsed().as_secs());
        let since = l
            .text("ready_since")
            .replace("{t}", &format!("{}:{:02}", since / 60, since % 60));
        self.screen.set_ringing(&name, &since, kind == "alarm");
    }

    fn refresh_timers(&self) {
        let l = self.locale.borrow();
        let timers = self.visible_timers();
        let rows: Vec<TimerLineView> = timers
            .iter()
            .map(|t| TimerLineView {
                id: t.id.clone(),
                name: t.name.clone(),
                detail: if t.paused {
                    l.text("paused").to_string()
                } else {
                    l.text("ends_at")
                        .replace("{t}", &local_hm(t.due_unix as i64).0)
                },
                left: t.left.clone(),
                remaining: t.fraction,
                paused: t.paused,
            })
            .collect();
        self.screen.set_timer_rows(&rows);
        let d = self.desk.borrow();
        let alarms: Vec<AlarmLineView> = d
            .alarms
            .iter()
            .filter(|a| !matches!(d.undo, Some(Undo::Alarm(id)) if id == a.id))
            .map(|a| AlarmLineView {
                id: a.id,
                time: a.time(),
                days: crate::alarms::days_text(a.days, &l.days, |k| l.text(k).to_string()),
                on: a.on,
            })
            .collect();
        self.screen.set_alarm_rows(&alarms);
        let undo = match &d.undo {
            Some(Undo::Timer(_)) => l.text("timer_cancelled"),
            Some(Undo::Alarm(_)) => l.text("alarm_deleted"),
            None => "",
        };
        self.screen.set_undo(undo);
        drop(d);
        drop(l);
        self.refresh_tiles();
    }

    fn refresh_chat(&self) {
        let l = self.locale.borrow();
        let today = local_hm(self.now() as i64).1;
        let lines = self.history.borrow().lines(|t| {
            let (hm, day) = local_hm(t);
            match today - day {
                0 => format!("{} · {hm}", l.text("today")),
                1 => format!("{} · {hm}", l.text("yesterday")),
                _ => {
                    // SAFETY: localtime_r only writes into the struct we pass.
                    let tm = unsafe {
                        let mut tm: libc::tm = std::mem::zeroed();
                        let tt = t as libc::time_t;
                        libc::localtime_r(&tt, &mut tm);
                        tm
                    };
                    format!(
                        "{} {} · {hm}",
                        tm.tm_mday,
                        l.months[tm.tm_mon.clamp(0, 11) as usize]
                    )
                }
            }
        });
        self.screen.set_chat(&lines);
    }

    fn refresh_tiles(&self) {
        let l = self.locale.borrow();
        let chat = self
            .history
            .borrow()
            .exchanges()
            .last()
            .map_or(String::new(), |e| {
                let (hm, day) = local_hm(e.at);
                if day == local_hm(self.now() as i64).1 {
                    l.text("tile_chat_today").replace("{t}", &hm)
                } else {
                    String::new()
                }
            });
        let d = self.desk.borrow();
        let mut parts = Vec::new();
        if !d.timers.is_empty() {
            parts.push(
                l.text("tile_timers")
                    .replace("{n}", &d.timers.len().to_string()),
            );
        }
        let alarms = crate::alarms::Alarms::from_list(d.alarms.clone());
        if let Some((a, _)) = alarms.next_within(crate::alarms::Now::at(self.now() as i64), 24 * 60)
        {
            parts.push(l.text("tile_alarm").replace("{t}", &a.time()));
        }
        let lang = self
            .character
            .languages()
            .find(|c| *c == l.code)
            .map_or(l.name.clone(), |_| l.name.clone());
        let settings = lang.to_string();
        self.screen.set_tiles(&chat, &parts.join(" · "), &settings);
    }

    fn ha_badge(&self) -> i32 {
        use crate::ha::setup::Level;
        if !self.ha_linked.get() { return 1; }
        if self.ha_starting() { return 0; }
        {
            let page = self.ha_page.borrow();
            if page.check_failed || page.startup_timed_out() { return 2; }
        }
        if self.view.get() == Phase::Offline { return 2; }
        let p = self.ha_page.borrow();
        if p.rows.is_empty() { return 1; }
        super::diagnostics::badge(p.rows.iter().map(|r| match r.level {
            Level::Bad => 2, Level::Warn => 1, Level::Unknown => 4, _ => 0,
        }))
    }
    fn refresh_settings(&self) {
        let l = self.locale.borrow();
        let policy = self.do_not_disturb.borrow().snapshot();
        let ha = if !self.ha_linked.get() {
            l.text("ha_not_linked")
        } else if self.view.get() == Phase::Offline {
            l.text("ha_not_answering")
        } else {
            l.text("ha_connected")
        };
        let screen = if self.presence.borrow().enabled {
            l.text("auto_screen_after").replace(
                "{minutes}",
                &self.presence.borrow().timeout_minutes.to_string(),
            )
        } else {
            l.text("auto_screen_off").to_string()
        };
        self.screen
            .set_ha_linked(self.ha_linked.get() && self.ha_setup.borrow().is_some());
        let ha = if self.ha_starting() {
            l.text("connection_starting_title")
        } else if self.ha_page.borrow().needs_attention() && self.ha_linked.get() {
            l.text("ha_attention")
        } else {
            ha
        };
        self.screen.set_settings_values(&SettingsView {
            language_name: l.name.clone(),
            brains: BRAIN.into(),
            ha_status: ha.into(),
            ha_badge: self.ha_badge(),
            version: format!("home-companion {}", env!("CARGO_PKG_VERSION")),
            screen_status: screen,
            save_chat: self.history.borrow().keeps(),
            dnd_configured: policy.configured,
            dnd_follow_ha: policy.follow,
            dnd_can_set_follow: policy.can_set_follow,
            dnd_status: l.text(policy.status_key()).to_string(),
            dnd_duration_minutes: policy.duration as i32,
            motion_screen: {
                let p = self.presence.borrow();
                p.enabled && !p.covered
            },
            motion_mode: self.presence.borrow().mode,
            motion_sensitivity: self
                .settings
                .as_ref()
                .map_or(50, Settings::motion_sensitivity),
            motion_timeout_minutes: self.presence.borrow().timeout_minutes,
            dimming: self.presence.borrow().dimming,
        });
    }

    // ---- Settings → Home Assistant ----------------------------------------------------------

    pub fn set_ha_setup(&self, s: crate::ha::setup::Setup) {
        if self.ha_linked.get() {
            let mut startup=super::diagnostics::Startup::new(Instant::now());
            if self.view.get()!=Phase::Offline {startup.connected();}
            self.ha_page.borrow_mut().startup=Some(startup);
        }
        *self.ha_setup.borrow_mut() = Some(s);
        if self.ha_linked.get() { self.ha_send(crate::ha::setup::SetupCmd::InitialCheck,false); }
        self.refresh_settings();self.refresh_home();
    }

    fn ha_configured(&self) -> bool {
        self.opts.state_dir.as_ref().is_some_and(|d| {
            crate::ha::setup::State::load(&d.join(crate::ha::setup::STATE_FILE)).configured
        })
    }

    /// A run of the setup thread; `asked` = by the user ("Set up", "Check and repair", "Repair").
    fn ha_send(&self, cmd: crate::ha::setup::SetupCmd, asked: bool) {
        // One run at a time: taps while one runs are ignored (the button is off too).
        if asked && self.ha_page.borrow().busy {
            return;
        }
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            if asked {
                // Busy at once, before the thread says so: a second tap finds it busy.
                self.ha_page.borrow_mut().busy = true;
                let mut p = self.ha_page.borrow_mut();
                p.asked = true;
                p.done = false;
                p.status.clear();
            }
            let _ = s.tx.send(cmd);
        }
        self.render_ha();
    }

    fn render_ha(&self) {
        use crate::ha::setup::Level;
        let l = self.locale.borrow();
        let name = &self.character.name;
        let p = self.ha_page.borrow();
        let rows = if p.rows.is_empty() {
            crate::ha::setup::ROWS
                .iter()
                .map(|id| crate::ha::setup::Row {
                    id: id.to_string(),
                    level: Level::Unknown,
                    key: format!("ha_{id}_unknown"),
                    args: Vec::new(),
                    repair: false,
                })
                .collect()
        } else {
            p.rows.clone()
        };
        let lines = rows
            .iter()
            .filter(|r| r.id != "link" || r.level != Level::Ok)
            .map(|r| super::HaLine {
                id: r.id.clone(),
                label: word(&l, &format!("ha_row_{}", r.id), name),
                detail: r.detail(|k| word(&l, k, name)),
                level: match r.level {
                    Level::Ok => 0,
                    Level::Warn => 1,
                    Level::Bad => 2,
                    Level::Skipped => 3,
                    Level::Unknown => 4,
                },
                repair: r.repair,
            })
            .collect();
        let status = if p.startup_timed_out() {
            l.text("connection_timeout").into()
        } else if p.busy {
            word(&l, "ha_working", name)
        } else {
            p.status.clone()
        };
        self.screen.set_ha_page(&super::HaPageView {
            rows: lines,
            listening_mode: rows
                .iter()
                .find(|r| r.id == "satellite")
                .and_then(|r| r.args.iter().find(|(k, _)| k == "mode"))
                .map(|(_, v)| v.clone())
                .unwrap_or_default(),
            direct_available: rows.iter().find(|r| r.id == "satellite").is_some_and(|r| {
                r.args
                    .iter()
                    .any(|(k, v)| k == "direct_available" && v == "true")
            }),
            transcript_available: rows.iter().find(|r| r.id == "satellite").is_some_and(|r| {
                r.args
                    .iter()
                    .any(|(k, v)| k == "transcript_available" && v == "true")
            }),
            status,
            busy: p.busy,
            configured: p.demo_configured || self.ha_configured(),
            done: p.done && !p.busy,
        });
    }

    fn poll_ha(&self) {
        use crate::ha::setup::{Level, SetupEvent};
        if !self.view.get().in_conversation() && !self.ha_page.borrow().busy {
            let pending = self.ha_page.borrow_mut().pending_mode.take();
            if let Some(mode) = pending {
                self.ha_send(crate::ha::setup::SetupCmd::ListeningMode(mode), true);
            }
        }
        let mut got = Vec::new();
        if let Some(s) = self.ha_setup.borrow().as_ref() {
            got.extend(s.rx.try_iter());
        }
        if got.is_empty() {
            return;
        }
        // Background recovery should not wake a sleeping display.
        if self.ha_page.borrow().asked || self.screen.get_page() == "ha" {
            self.wake(WakeSource::Setup);
        }
        let mut settings = false;
        for ev in got {
            let mut p = self.ha_page.borrow_mut();
            match ev {
                SetupEvent::Busy(b) => {
                    let was = p.busy;
                    p.busy = b;
                    if !b { let failed=p.check_failed;if let Some(s)=p.startup.as_mut(){s.ha_done(failed);} }
                    if was && !b && p.asked {
                        p.asked = false;
                        let fine = !p.rows.iter().any(|r| r.level == Level::Bad);
                        if p.status.is_empty() && fine {
                            p.status =
                                word(&self.locale.borrow(), "ha_ready", &self.character.name);
                            p.done = true;
                            drop(p);
                            self.send(UiEvent::Success);
                        }
                    }
                }
                SetupEvent::Rows(rows) => {
                    let failed=rows.iter().any(|r|r.id!="calendar" && r.level==Level::Bad);
                    // The calendar worker may have tried before DHCP and be asleep until its next poll.
                    if let Some(brain) = &self.brain
                        && (p.check_failed || p.startup.as_ref().is_some_and(|s| s.awaiting_ha()))
                        && rows.iter().any(|row| row.id == "link" && row.level == Level::Ok)
                        && rows.iter().any(|row| row.id == "calendar" && matches!(row.level, Level::Bad | Level::Unknown))
                    {
                        brain.ask("calendar.refresh");
                        log::info!(event = "ha_startup"; "Requested a new calendar check after the Home Assistant connection opened");
                    }
                    if let Some(s)=p.startup.as_mut(){s.ha_done(failed);}
                    p.rows=rows;
                    if p.check_failed {p.status.clear();}
                    p.check_failed=false;
                },
                SetupEvent::Failed(why) => {
                    p.check_failed=true;p.attention=true;settings=true;
                    if let Some(s)=p.startup.as_mut(){s.ha_done(true);}
                    let (key, err) = why.split_once('\u{1f}').unwrap_or((why.as_str(), ""));
                    p.status = word(&self.locale.borrow(), key, &self.character.name)
                        .replace("{error}", err);
                }
                SetupEvent::Attention(a) => {
                    p.attention = a;
                    settings = true;
                }
                SetupEvent::Unlinked => {
                    *p = HaPage::default();
                    {let mut d=self.desk.borrow_mut();d.home_calendar=super::home_calendar::Data::default();d.calendar_scope.clear();}
                    self.screen.set_home_calendar(&super::home_calendar::View::default());
                    *self.home_summary.borrow_mut()=super::home_calendar::View::default();
                    drop(p);
                    log::info!(event = "ha_setup"; "unlinked: what the body made is removed, the link too");
                    self.ha_linked.set(false);
                    settings = true;
                    // Back to Altro: the Home Assistant tile says "not linked" and opens the QR code.
                    if self.screen.get_page() == "ha" {
                        self.screen.set_page("altro");
                    }
                }
            }
        }
        self.render_ha();
        self.refresh_home();self.refresh_settings();
        if settings {
            self.refresh_settings();
            self.refresh_tiles();
        }
    }

    // ---- the shopping list --------------------------------------------------------------------

    pub fn set_shopping_sender(&self, tx: Sender<crate::ha::todo::ShopCmd>) {
        *self.shop_tx.borrow_mut() = Some(tx);
        self.desk.borrow_mut().shopping = Some(Vec::new());
        self.render_shopping();
    }

    /// The open items from Home Assistant (each time the list changes).
    pub fn set_shopping_items(&self, items: Vec<(String, String)>) {
        self.desk.borrow_mut().shopping = Some(items);
        self.render_shopping();
        self.refresh_home();
    }

    /// A tick on the page: gone from the screen at once, completed in Home Assistant.
    fn shop_done(&self, uid: String) {
        if let Some(v) = self.desk.borrow_mut().shopping.as_mut() {
            v.retain(|(u, _)| *u != uid);
        }
        if let Some(tx) = self.shop_tx.borrow().as_ref() {
            let _ = tx.send(crate::ha::todo::ShopCmd::Done(uid));
        }
        self.render_shopping();
        self.refresh_home();
    }

    fn render_shopping(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        match &d.shopping {
            Some(items) => self.screen.set_shopping(
                true,
                items,
                &l.text("tile_shopping")
                    .replace("{n}", &items.len().to_string()),
            ),
            None => self.screen.set_shopping(false, &[], ""),
        }
    }

    // ---- home-companion-brain: the "Ricordi" page and the reminder cards ------------------------------

    /// A change on the page, then the page again.
    fn brain_do(&self, req: serde_json::Value) {
        if let Some(b) = &self.brain {
            b.send(req);
            b.ask("status");
            b.ask("memory.list");
            b.ask("jobs.list");
        }
    }

    fn refresh_memories(&self) {
        if let Some(b) = &self.brain {
            b.ask("status");
            b.ask("memory.list");
            b.ask("jobs.list");
        }
    }

    /// The OK on the first reminder card: acknowledged (no voice after it). False: no reminder.
    fn ack_reminder(&self) -> bool {
        let first = self.desk.borrow_mut().reminders.first().cloned();
        let Some((id, _, _)) = first else {
            return false;
        };
        {
            let mut d = self.desk.borrow_mut();
            d.reminders.remove(0);
            if d.notice.as_ref().is_some_and(|n| n.id == id) {
                d.notice = None;
            }
        }
        if id > 0
            && let Some(b) = &self.brain
        {
            b.send(json!({"cmd": "job.ack", "id": id}));
        }
        self.refresh_notice();
        self.refresh_home();
        true
    }

    /// The full-screen reminder answered: OK (done) or "in 10 min" (the brain brings it back).
    fn notice_done(&self, snooze: bool) {
        let Some(n) = self.desk.borrow_mut().notice.take() else {
            return;
        };
        self.desk.borrow_mut().reminders.retain(|r| r.0 != n.id);
        if n.id > 0
            && let Some(b) = &self.brain
        {
            if snooze {
                b.send(json!({"cmd": "job.snooze", "id": n.id, "minutes": NOTICE_SNOOZE_MIN}));
            } else {
                b.send(json!({"cmd": "job.ack", "id": n.id}));
            }
        }
        log::info!(event = "reminder_notice", id = n.id, snooze = snooze, shown_s = n.since.elapsed().as_secs(); "reminder: {}", if snooze { "again in 10 minutes" } else { "OK" });
        self.wake(WakeSource::Touch);
        self.refresh_notice();
        self.refresh_home();
    }

    /// A reminder full screen now (Home Assistant's view gives way to it, webview/mod.rs).
    pub fn noticing(&self) -> bool {
        self.desk.borrow().notice.is_some()
    }

    fn refresh_notice(&self) {
        let d = self.desk.borrow();
        let l = self.locale.borrow();
        let shown = d
            .notice
            .as_ref()
            .and_then(|n| d.reminders.iter().find(|r| r.0 == n.id).map(|r| (n, r)));
        let on = shown.is_some();
        if self.notice_told.replace(on) != on {
            self.send(UiEvent::Notice(on));
        }
        match shown {
            Some((n, (_, title, text))) => {
                let when = if n.when.is_empty() {
                    String::new()
                } else {
                    l.text("notice_when").replace("{t}", &n.when)
                };
                self.screen
                    .set_notice(true, title, text, &when, l.text("notice_later"));
            }
            None => self
                .screen
                .set_notice(false, "", "", "", l.text("notice_later")),
        }
    }

    fn poll_brain(&self) {
        let Some(b) = &self.brain else { return };
        self.poll_brain_from(b);
    }

    fn poll_brain_from(&self, b: &BrainLink) {
        let mut changed = false;
        let mut home = false;
        let mut upcoming_seen: Option<Vec<(i64, String)>> = None;
        let mut home_updates=super::home_calendar::Updates::default();
        let mut timers: Vec<u64> = Vec::new();
        let mut cancels: Vec<String> = Vec::new();
        let mut alarms: Vec<(u8, u8, u8)> = Vec::new();
        let mut calendar_seen = None;
        let mut calendar_settings_changed=false;
        let mut withdrawn = Vec::new();
        while let Some(m) = b.try_recv() {
            let l = self.locale.borrow();
            let name = self.character.name.clone();
            let mut d = self.desk.borrow_mut();
            let mv = &mut d.memories;
            match m {
                BrainMsg::CalendarCatalog(v)=>{
                    if home_updates.catalog(&d.calendar_scope,&v) { b.ask("jobs.list"); }
                    self.calendars.borrow_mut().accept(&v);calendar_settings_changed=true;
                }
                BrainMsg::Calendar(v) => calendar_seen = Some(v),
                BrainMsg::Withdrawn(ids) => withdrawn.extend(ids),
                BrainMsg::Present(p) => {
                    mv.present = p;
                    if !p {
                        home_updates.disconnected();
                        calendar_seen = Some(serde_json::json!({"code":"connection"}));
                        self.calendars.borrow_mut().fail("calendar_offline");calendar_settings_changed=true;
                        mv.status = word(&l, "brain_off", &name);
                        mv.tile = mv.status.clone();
                    }
                    changed = true;
                    if p {
                        // Load independently of page visits and the next wall-clock minute.
                        b.ask("status");
                        b.ask("calendar.catalog");
                        b.ask("jobs.list");
                    }
                }
                BrainMsg::Reply { cmd, answer: None } => {
                    if cmd.starts_with("calendar.") {self.calendars.borrow_mut().fail("calendar_offline");calendar_settings_changed=true;}
                    mv.status = word(&l, "brain_off", &name);
                    changed = true;
                }
                BrainMsg::Reply {
                    cmd,
                    answer: Some(a),
                } => {
                    changed = true;
                    match cmd.as_str() {
                        "calendar.catalog"=>{
                            if home_updates.catalog(&d.calendar_scope,&a["catalog"]) { b.ask("jobs.list"); }
                            self.calendars.borrow_mut().accept(&a["catalog"]);calendar_settings_changed=true;
                        },
                        "calendar.select"=>{self.calendars.borrow_mut().saved(&a);calendar_settings_changed=true;},
                        "status" => {
                            calendar_seen = Some(a["calendar"].clone());
                            mv.present = true;
                            let facts = a["facts"].as_i64().unwrap_or(0);
                            mv.tile = l.text("tile_memories").replace("{n}", &facts.to_string());
                            let mut lines = Vec::new();
                            if a["key"] != true {
                                lines.push(word(&l, "brain_no_key", &name));
                            } else {
                                lines.push(
                                    l.text("brain_status")
                                        .replace("{facts}", &facts.to_string())
                                        .replace("{model}", a["model"].as_str().unwrap_or("")),
                                );
                            }
                            lines.push(tidy_line(&l, &a["tidy"]));
                            mv.status = lines.join(" · ");
                        }
                        "memory.list" => {
                            mv.profile = a["profile"].as_str().unwrap_or("").trim().to_string();
                            mv.notes = a["notes"].as_str().unwrap_or("").trim().to_string();
                            mv.facts = a["facts"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|f| {
                                    (
                                        f["id"].as_i64().unwrap_or(0),
                                        f["text"].as_str().unwrap_or("").to_string(),
                                        short_date(&l, f["updated"].as_i64().unwrap_or(0)),
                                    )
                                })
                                .collect();
                        }
                        "jobs.list" => {
                            home_updates.reply(&a);
                            let rows=super::reminders::rows(&a,now_unix() as i64,l.code=="it",|at|short_date(&l,at),|at|local_hm(at).0,|raw|super::reminders::calendar_day(raw,&l.months));
                            let count=rows.jobs.len()+rows.calendar.len();
                            upcoming_seen=Some(rows.upcoming);
                            mv.reminders_tile=if count==0 {l.text("tile_reminders_none").into()} else {l.text("tile_reminders").replace("{n}",&count.to_string())};
                            mv.jobs=rows.jobs;
                            mv.calendar_events=rows.calendar;
                        }
                        _ => {}
                    }
                }
                BrainMsg::Timer(secs) => {
                    log::info!(event = "brain_timer", seconds = secs; "timer from the brain: {secs} s");
                    timers.push(secs);
                }
                BrainMsg::TimerCancel(all) => {
                    // The one set last: local timers count up ("local-3" after "local-2").
                    let n = |id: &str| {
                        id.rsplit('-')
                            .next()
                            .and_then(|x| x.parse::<u64>().ok())
                            .unwrap_or(0)
                    };
                    let mut ids: Vec<String> = d.timers.iter().map(|t| t.id.clone()).collect();
                    ids.sort_by_key(|id| n(id));
                    if !all {
                        ids = ids.pop().into_iter().collect();
                    }
                    log::info!(event = "brain_timer_cancel", all = all; "timer cancel from the brain: {ids:?}");
                    cancels.extend(ids);
                }
                BrainMsg::Alarm(h, m, days) => {
                    log::info!(event = "brain_alarm"; "alarm from the brain: {h:02}:{m:02}");
                    alarms.push((h, m, days));
                }
                BrainMsg::Notify(v) => {
                    let id = v["id"].as_i64().unwrap_or(0);
                    let kind = v["kind"].as_str().unwrap_or("reminder");
                    let title = match kind {
                        "briefing" => l.text("briefing_title").to_string(),
                        "missed" => l.text("reminders_missed").to_string(),
                        _ if v["late"] == true => l.text("reminder_late").to_string(),
                        _ => l.text("reminder_title").to_string(),
                    };
                    let text = v["text"].as_str().unwrap_or("").to_string();
                    if id == 0 || !d.reminders.iter().any(|r| r.0 == id) {
                        log::info!(event = "reminder_card", id = id, kind = kind; "reminder card");
                        d.reminders.push((id, title, text));
                        home = true;
                        // A reminder due now (not the morning summary, not a replay of an old
                        // one): full screen, by day only.
                        let due = v["due_at"].as_i64().unwrap_or(0);
                        let fresh = (now_unix() as i64 - due).abs() < 15 * 60;
                        if kind == "reminder" && id > 0 && fresh && d.notice.is_none() {
                            d.notice = Some(Notice {
                                id,
                                since: Instant::now(),
                                when: local_hm(due).0,
                                sounded: Instant::now(),
                            });
                        }
                    }
                }
            }
        }
        let home_calendar_changed={
            let mut desk=self.desk.borrow_mut();
            let Desk {home_calendar,calendar_scope,..}=&mut *desk;
            home_updates.apply(home_calendar,calendar_scope)
        };
        if changed {
            let mv = self.desk.borrow().memories.clone();
            self.screen.set_memories(&mv);
        }
        if home_calendar_changed {self.refresh_home();}
        if calendar_settings_changed {self.render_calendar_settings();}
        if !withdrawn.is_empty() {
            let mut d = self.desk.borrow_mut();
            d.reminders.retain(|r| !withdrawn.contains(&r.0));
            if d.notice.as_ref().is_some_and(|n| withdrawn.contains(&n.id)) { d.notice = None; }
            drop(d);
            self.refresh_notice();
            self.refresh_home();
            b.ask("jobs.list");
        }
        if let Some(status) = calendar_seen {
            let row = crate::ha::setup::calendar_row(Some(&status));
            let mut p = self.ha_page.borrow_mut();
            if status["checked_at"].as_u64().is_some_and(|at| at > 0)
                && let Some(startup) = p.startup.as_mut()
            {
                match status["code"].as_str() {
                    Some("waiting") => {}
                    Some("connection") if startup.pending() => {}
                    _ => startup.calendar_done(row.level == crate::ha::setup::Level::Bad),
                }
            }
            if p.rows.is_empty() {
                p.rows = crate::ha::setup::ROWS.iter().map(|id| crate::ha::setup::Row {
                    id:id.to_string(), level:crate::ha::setup::Level::Unknown,
                    key:format!("ha_{id}_unknown"), args:Vec::new(), repair:false,
                }).collect();
            }
            if let Some(old) = p.rows.iter_mut().find(|r| r.id == "calendar") { *old = row; }
            else { p.rows.push(row); }
            p.attention = p.check_failed || crate::ha::setup::attention(&p.rows);
            drop(p);
            self.render_ha();
            self.refresh_settings();
            self.refresh_tiles();
            self.refresh_home();
            b.ask("jobs.list");
        }
        for secs in timers {
            self.send(UiEvent::TimerStart(secs));
        }
        for id in cancels {
            self.send(UiEvent::TimerCancel(id));
        }
        for (h, m, days) in alarms {
            self.send(UiEvent::AlarmSave(h, m, days));
        }
        if let Some(up) = upcoming_seen {
            let differs = self.desk.borrow().upcoming != up;
            if differs {
                self.desk.borrow_mut().upcoming = up;
                if !home {
                    self.refresh_home();
                }
            }
        }
        if home {
            // The card shows with a soft wake (never the bell); at night only the card.
            self.wake(WakeSource::Conversation);
            self.send(UiEvent::Reminder);
            self.refresh_notice();
            self.refresh_home();
        }
    }

    /// The end of a conversation: a sentence heard without an answer is kept too.
    fn end_exchange(&self) {
        let heard = std::mem::take(&mut self.desk.borrow_mut().heard);
        if !heard.trim().is_empty() {
            self.history
                .borrow_mut()
                .push(now_unix() as i64, BRAIN, &heard, "");
            self.refresh_chat();
        }
    }

    /// A timer cancelled or an alarm deleted by touch: hidden at once, really gone after
    /// [`UNDO`] unless "Annulla" is pressed.
    fn remove_later(&self, what: Undo) {
        self.commit_undo();
        self.desk.borrow_mut().undo = Some(what);
        self.refresh_home();
        self.refresh_timers();
        let ui = self.this.borrow().clone();
        self.undo_timer.start(TimerMode::SingleShot, UNDO, move || {
            if let Some(ui) = ui.upgrade() {
                ui.commit_undo();
            }
        });
    }

    fn commit_undo(&self) {
        let Some(what) = self.desk.borrow_mut().undo.take() else {
            return;
        };
        match what {
            Undo::Timer(id) => self.send(UiEvent::TimerCancel(id)),
            Undo::Alarm(id) => self.send(UiEvent::AlarmDelete(id)),
        }
        self.screen.set_undo("");
    }
}

/// An answer longer than this leaves the bar over Home Assistant's view for Alfred's layout.
const BAR_ANSWER: usize = 70;
/// Who answers (one brain for now: Home Assistant's Assist pipeline).
const BRAIN: &str = "Home Assistant";
/// "Now" in demo mode: 2026-11-03 14:25 UTC (tools/shoot-golden.sh runs with TZ=UTC).
const DEMO_NOW: f64 = 1_793_715_900.0;
/// The demo conversation's second session (seconds after the first).
const SESSION_DEMO: i64 = 24 * 3600;

/// The control center's brightness by hand: `percent` of the configured full level when
/// awake, the home's dim level in the same proportion.
fn manual_levels(full: Levels, percent: u8) -> Levels {
    let active = (full.active as u64 * percent.clamp(1, 100) as u64 / 100).max(20) as u32;
    let idle = (active as u64 * full.idle as u64 / full.active.max(1) as u64).max(10) as u32;
    Levels { idle, active }
}

/// The network a Wi-Fi interface is on (`iw dev <if> info`: nl80211 GET_INTERFACE, no privilege
/// needed); None without `iw` or a network.
fn wifi_ssid(interface: &str) -> Option<String> {
    let out = std::process::Command::new("/usr/sbin/iw")
        .args(["dev", interface, "info"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    parse_ssid(&String::from_utf8_lossy(&out.stdout))
}

/// The `ssid` line of `iw dev <if> info`.
/// "Welcome · Benvenuto": each language's word once, in the locales' order.
pub fn welcome_title<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut seen: Vec<&str> = Vec::new();
    for w in words.filter(|w| !w.is_empty()) {
        if !seen.contains(&w) {
            seen.push(w);
        }
    }
    seen.join(" · ")
}

/// The first start's Home Assistant page for a search's outcome: its state, the rows (name,
/// URL) and the line of explanation (`word` gives the locale's words with `{name}` filled in).
pub fn find_view(
    o: &crate::ha::discover::Outcome,
    word: &dyn Fn(&str) -> String,
) -> (&'static str, Vec<(String, String)>, String) {
    use crate::ha::discover::Outcome;
    match o {
        Outcome::Found(f) if !f.is_empty() => (
            "found",
            f.iter().map(|f| (f.name.clone(), f.url.clone())).collect(),
            String::new(),
        ),
        Outcome::Found(_) => ("none", Vec::new(), word("find_none_text")),
        Outcome::NotInstalled => ("none", Vec::new(), word("find_missing")),
        Outcome::Failed(e) => (
            "none",
            Vec::new(),
            word("find_failed").replace("{error}", e),
        ),
    }
}

fn parse_ssid(info: &str) -> Option<String> {
    info.lines()
        .find_map(|l| l.trim().strip_prefix("ssid "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// AirPlay's cover art, decoded here and not with `Image::load_from_path`: Slint caches images
/// by path, and every cover is written to the same file. At most 320 px (the page shows 304).
fn load_cover(path: &std::path::Path) -> Option<Image> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes)
        .map_err(|e| log::warn!("cover {}: {e}", path.display()))
        .ok()?;
    let rgba = img.thumbnail(320, 320).to_rgba8();
    let (w, h) = rgba.dimensions();
    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(rgba.as_raw(), w, h);
    Some(Image::from_rgba8(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ha::discover::{Found, Outcome};

    #[test]
    fn full_screen_players_survive_desk_inactivity() {
        let prepared = super::super::renderer::prepare_fb(
            super::super::renderer::Kind::Headless,
            Path::new(""),
            0,
        )
        .unwrap();
        let character =
            Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
        let (tx, _) = std::sync::mpsc::channel();
        let options = UiOptions {
            locales: locale::repo_locales(),
            language: "it".into(),
            sample_weather: false,
            demo: None,
            screen: ScreenOptions {
                animations: false,
                ..Default::default()
            },
            state_dir: None,
            ha_linked: false,
            ha_host: None,
            setup_at_start: false,
            first_start: crate::settings::FirstStart {
                language: false,
                home_assistant: false,
            },
            link: None,
        };
        let ui = Ui::new(prepared.screen, character, options, tx).unwrap();
        ui.show(Phase::Home);
        let w = &ui.screen;
        let tick_after_inactivity = || {
            ui.desk.borrow_mut().touched = Some(Instant::now() - PAGE_IDLE);
            ui.tick_clock();
        };

        w.set_page("podcast-video".into());
        for (italian, title) in [(true, "Cronache di Orione"), (false, "Harbor Notes")] {
            w.set_catalog_italian(italian);
            w.set_podcast_video_title(title.into());
            for (loading, ready, playing, status) in [
                (true, false, false, "Opening video…"),
                (false, true, true, ""),
                (false, true, false, ""),
                (false, false, false, "Playback ended"),
                (false, false, false, "Source unavailable"),
            ] {
                w.set_podcast_video_loading(loading);
                w.set_podcast_video_ready(ready);
                w.set_podcast_video_playing(playing);
                w.set_podcast_video_status(status.into());
                tick_after_inactivity();
                assert_eq!(w.get_page(), "podcast-video", "{title}: {status}");
            }
        }
        if let Some(out) = std::env::var_os("ALFRED_FULLSCREEN_SCREENSHOTS") {
            save_png(w, &PathBuf::from(out).join("podcast-player-after-idle.png")).unwrap();
        }
        w.invoke_podcast_video_action("back".into());
        assert_eq!(w.get_page(), "music");

        for page in ["now-playing", super::super::mirror::PAGE] {
            w.set_page(page.into());
            tick_after_inactivity();
            assert_eq!(w.get_page(), page);
        }

        w.set_page("music".into());
        w.set_catalog_category(0);
        w.set_radio_list(false);
        tick_after_inactivity();
        assert_eq!(w.get_page(), "music");
        w.set_radio_list(true);
        tick_after_inactivity();
        assert_eq!(w.get_page(), "home");

        w.set_page("music".into());
        w.set_catalog_category(1);
        tick_after_inactivity();
        assert_eq!(w.get_page(), "home");
    }

    #[test]
    fn podcast_home_hands_off_to_audio_and_waits_for_the_camera_on_restore() {
        use crate::ha::music::Item;
        use crate::podcast_video::{Command, Event, Link, Status};
        let prepared = super::super::renderer::prepare_fb(
            super::super::renderer::Kind::Headless, Path::new(""), 0,
        ).unwrap();
        let character =
            Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
        let (tx, _) = std::sync::mpsc::channel();
        let ui = Ui::new(prepared.screen, character, UiOptions {
            locales: locale::repo_locales(),
            language: "en".into(),
            sample_weather: false,
            demo: None,
            screen: ScreenOptions { animations: false, ..Default::default() },
            state_dir: None,
            ha_linked: false,
            ha_host: None,
            setup_at_start: false,
            first_start: crate::settings::FirstStart { language: false, home_assistant: false },
            link: None,
        }, tx).unwrap();
        ui.show(Phase::Home);
        let w = &ui.screen;

        for (name, url) in [
            ("Harbor recordings", "https://archive.example/north-714.mp4"),
            ("Fenfield field notes", "https://media.example/sessions/episode-53.mp4"),
        ] {
            let (commands, inbox) = std::sync::mpsc::sync_channel(8);
            let (events, rx) = std::sync::mpsc::sync_channel(8);
            ui.set_podcast_video(Some(Link { tx: commands, rx }), true);
            let mut item = Item { name: name.into(), ..Default::default() };
            item.metadata.video_uri = url.into();
            ui.podcast_video.borrow_mut().select(item.clone(), false, None);
            w.set_page("podcast-video".into());
            ui.poll_podcast_video(true, true);
            assert!(inbox.try_recv().is_err());
            ui.poll_podcast_video(true, false);
            let Command::Open(_, id, None, true, 0) = inbox.try_recv().unwrap() else {
                panic!("fullscreen must start on the video transport");
            };
            events.send(Event::Opened(id, item, PathBuf::from("/tmp/alfred-test-no-video.sock"))).unwrap();
            ui.poll_podcast_video(true, false);
            assert!(matches!(inbox.try_recv(), Ok(Command::Play)));
            let status = |audio_only| Status {
                audio_only: Some(audio_only), playing: true, position: 85,
                duration: 500, frames: 4, pcm_bytes: 12000, ..Default::default()
            };
            events.send(Event::Status(id, status(false))).unwrap();
            ui.poll_podcast_video(true, false);

            w.invoke_podcast_video_action("home".into());
            ui.poll_podcast_video(true, false);
            assert_eq!(w.get_page(), "home");
            assert!(w.get_minimized_podcast_visible());
            assert!(matches!(inbox.try_recv(), Ok(Command::Mode { generation, audio: true, position: None }) if generation == id));
            events.send(Event::Status(id, status(true))).unwrap();
            ui.poll_podcast_video(true, false);
            assert!(w.get_podcast_video_audio_only());
            assert_eq!(w.get_podcast_video_position(), 85);
            if let Some(out) = std::env::var_os("ALFRED_PODCAST_LIFECYCLE_SCREENSHOTS") {
                w.window().set_size(slint::PhysicalSize::new(801, 1280));
                w.window().set_size(slint::PhysicalSize::new(800, 1280));
                save_png(w, &PathBuf::from(out).join("podcast-home-audio.png")).unwrap();
            }

            w.invoke_podcast_video_action("restore".into());
            ui.poll_podcast_video(true, true);
            assert_eq!(w.get_page(), "podcast-video");
            assert!(inbox.try_recv().is_err(), "wait for Frigate to release the decoder");
            ui.poll_podcast_video(true, false);
            assert!(matches!(inbox.try_recv(), Ok(Command::Mode { generation, audio: false, .. }) if generation == id));
            events.send(Event::Status(id, status(false))).unwrap();
            ui.poll_podcast_video(true, false);
            assert!(!w.get_podcast_video_audio_only());
            assert_eq!(w.get_podcast_video_position(), 85);

            ui.show(Phase::Ringing);
            ui.poll_podcast_video(true, false);
            ui.show(Phase::Home);
            ui.poll_podcast_video(true, false);
            assert_eq!(w.get_page(), "podcast-video");
            assert!(inbox.try_recv().is_err(), "an overlay keeps the same session");
            w.invoke_podcast_video_action("stop".into());
            assert!(w.get_podcast_video_status().contains("stopped"));
            w.invoke_podcast_video_action("back".into());
            ui.poll_podcast_video(true, false);
            assert_eq!(w.get_page(), "music");
            assert!(!w.get_minimized_podcast_visible());
        }
    }

    /// The first-start pages' controls on a headless window: each one does what it says.
    #[test]
    fn first_start_controls_do_something() {
        use slint::Model;
        let dir = std::env::temp_dir().join(format!("home-companion-first-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let prepared = super::super::renderer::prepare_fb(
            super::super::renderer::Kind::Headless,
            Path::new(""),
            0,
        )
        .unwrap();
        let character =
            Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let opts = UiOptions {
            locales: locale::repo_locales(),
            language: locale::DEFAULT.into(),
            sample_weather: false,
            demo: None,
            screen: ScreenOptions {
                animations: false,
                ..Default::default()
            },
            state_dir: Some(dir.clone()),
            ha_linked: false,
            ha_host: None,
            setup_at_start: true,
            first_start: crate::settings::FirstStart {
                language: true,
                home_assistant: true,
            },
            link: None,
        };
        let ui = Ui::new(prepared.screen, character, opts, tx).unwrap();
        let w = &ui.screen;
        let tap = |x, y| {
            ui.screen
                .window()
                .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                    position: slint::LogicalPosition::new(x, y),
                });
            ui.screen
                .window()
                .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                    position: slint::LogicalPosition::new(x, y),
                    button: slint::platform::PointerEventButton::Left,
                });
            ui.screen
                .window()
                .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                    position: slint::LogicalPosition::new(x, y),
                    button: slint::platform::PointerEventButton::Left,
                });
        };
        // The welcome page first, with every locale.
        assert_eq!(w.get_page(), "welcome");
        assert!(w.get_welcome_rows().row_count() >= 2);
        assert!(w.get_welcome_title().contains("Benvenuto"));
        // A language: applied, told to the core (which saves it and switches the reflexes),
        // then Home Assistant's page, searching at once.
        w.invoke_language_chosen("it".into());
        assert_eq!(w.get_language_name(), "Italiano");
        assert!(
            rx.try_iter()
                .any(|e| matches!(e, CoreEvent::Ui(UiEvent::Language(ref c)) if c == "it"))
        );
        assert_eq!(w.get_page(), "find-ha");
        assert_eq!(w.get_find_state(), "searching");
        // A search's outcome shows rows; "Search again" searches again.
        ui.find.borrow_mut().take();
        let rows = vec![("Home".to_string(), "http://192.0.2.10:8123".to_string())];
        w.set_find("found", &rows, "");
        w.invoke_find_search();
        assert_eq!(w.get_find_state(), "searching");
        // A pick: saved for the next start, "saving" on screen.
        w.invoke_find_pick("http://192.0.2.10:8123".into());
        let s = Settings::in_dir(&dir);
        assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.10:8123"));
        assert_eq!(w.get_find_state(), "saving");
        assert!(ui.restart_timer.running());
        ui.restart_timer.stop();
        // "Later": not again at start; a pick afterwards brings the link page back.
        w.invoke_setup_later();
        assert!(s.setup_later());
        w.invoke_find_pick("http://192.0.2.11:8123".into());
        assert!(!s.setup_later());
        assert_eq!(s.ha_url().as_deref(), Some("http://192.0.2.11:8123"));
        ui.restart_timer.stop();
        // Wake filtering and live calibration preserve the semantic HA sensor.
        w.set_page("motion".into());
        ui.refresh_settings();
        assert_eq!(w.get_motion_mode(), 1);
        w.invoke_motion_mode_changed(0);
        assert_eq!(s.motion_mode(), 0);
        w.invoke_motion_mode_changed(1);
        assert_eq!(s.motion_mode(), 1);
        w.invoke_motion_sensitivity_changed(72);
        assert_eq!(s.motion_sensitivity(), 72);
        assert_eq!(
            std::fs::read_to_string(dir.join("motion-settings.json")).unwrap(),
            "{\"sensitivity\":72}\n"
        );
        let mono = super::super::presence::monotonic();
        ui.apply_presence(Some(super::super::presence::Sample {
            updated: mono,
            available: true,
            raw_available: true,
            raw_motion: true,
            human_motion: true,
            last_raw_motion: mono,
            last_person_motion: mono,
            object: "P".into(),
            confidence: 0.98,
            sensitivity: 72,
            score: 2.4,
            threshold: 1.1,
            ..Default::default()
        }));
        assert_eq!(
            w.get_motion_debug_status().as_str(),
            ui.locale.borrow().text("motion_debug_person")
        );
        assert!(w.get_motion_debug_detail().contains("72%"));
        assert!(
            w.get_motion_debug_history()
                .contains(ui.locale.borrow().text("motion_debug_person"))
        );
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            save_png(w, &PathBuf::from(out).join("motion-settings.png")).unwrap();
        }
        ui.apply_presence(Some(super::super::presence::Sample {
            updated: mono,
            available: true,
            raw_available: true,
            raw_motion: true,
            cat_motion: true,
            last_raw_motion: mono,
            last_cat_motion: mono,
            object: "C".into(),
            confidence: 0.86,
            sensitivity: 72,
            ..Default::default()
        }));
        assert_eq!(
            w.get_motion_debug_status().as_str(),
            ui.locale.borrow().text("motion_debug_cat")
        );
        assert!(
            w.get_motion_debug_detail()
                .contains(ui.locale.borrow().text("motion_debug_ignored"))
        );
        w.invoke_motion_sensitivity_changed(50);
        // Native ESPHome commands use the same persistent policy and core events as touch.
        use super::super::remote::Command as R;
        let before_backlight = ui.backlight_level();
        ui.remote_command(R::Dnd(true));
        assert!(ui.remote_state()["dnd"].as_bool().unwrap());
        assert_eq!(s.dnd_local().1.map(|manual| manual.on), Some(true));
        assert_eq!(
            ui.backlight_level(),
            before_backlight,
            "DND is audio policy only"
        );
        ui.remote_command(R::Dnd(false));
        assert_eq!(s.dnd_local().1, None);
        assert_eq!(ui.remote_state()["dnd_follow"], false);
        ui.remote_command(R::Volume(0));
        assert!(
            rx.try_iter()
                .any(|e| matches!(e, CoreEvent::Volume(crate::volume::VolumeRequest::Exact(0))))
        );
        ui.remote_command(R::Microphone(false));
        assert!(
            rx.try_iter().any(
                |e| matches!(e, CoreEvent::Ui(UiEvent::ControlSet(ref k, false)) if k == "mic")
            )
        );
        ui.remote_command(R::MotionTimeout(12));
        assert_eq!(s.motion_timeout_minutes(), 12);
        ui.remote_command(R::Brightness(37));
        assert_eq!(ui.remote_state()["brightness"], 37);
        assert_eq!(ui.remote_state()["brightness_auto"], false);
        ui.remote_command(R::BrightnessAuto(true));
        assert_eq!(ui.remote_state()["brightness_auto"], true);
        ui.remote_command(R::Screen(false));
        assert_eq!(ui.backlight_level(), Some(0));
        ui.remote_command(R::Screen(true));
        assert!(ui.backlight_level().unwrap() > 0);
        // Display controls save their choices and exercise actual backlight transitions.
        ui.show(Phase::Home);
        w.set_page("home".into());
        w.invoke_motion_timeout_changed(9);
        assert_eq!(s.motion_timeout_minutes(), 9);
        w.invoke_motion_screen_changed(false);
        assert!(!s.motion_screen());
        ui.refresh_dnd();
        w.invoke_dimming_changed(false);
        assert!(!s.dimming());
        ui.motion.borrow_mut().awake = Awake::new(0.0);
        ui.step();
        assert_eq!(
            ui.backlight_level(),
            Some(4095),
            "dimming off keeps active brightness"
        );
        w.invoke_dimming_changed(true);
        ui.motion.borrow_mut().awake = Awake::new(0.0);
        ui.step();
        assert_eq!(ui.backlight_level(), Some(600));
        w.invoke_motion_screen_changed(true);
        w.invoke_motion_timeout_changed(5);
        ui.presence
            .borrow_mut()
            .activity(Instant::now() - Duration::from_secs(301));
        ui.presence.borrow_mut().available = true;
        ui.apply_presence(Some(super::super::presence::Sample {
            updated: super::super::presence::monotonic(),
            available: true,
            ..Default::default()
        }));
        ui.step();
        assert_eq!(
            ui.backlight_level(),
            Some(0),
            "five minutes without motion switch display off"
        );
        ui.wake(WakeSource::Touch);
        ui.fade_step();
        assert!(
            ui.backlight_level().is_some_and(|v| v > 0),
            "touch wakes the display"
        );
        w.invoke_motion_screen_changed(false);
        ui.presence.borrow_mut().covered = true;
        w.invoke_motion_screen_changed(true);
        assert!(!s.motion_screen());
        assert_eq!(w.get_dialog(), "camera-cover");
        w.set_dialog("".into());
        ui.presence.borrow_mut().covered = false;
        w.invoke_motion_screen_changed(true);
        ui.apply(UiCommand::Control {
            airplay: None,
            mic_on: false,
            mic_hardware_blocked: true,
        });
        ui.apply(UiCommand::MicHardwareBlocked);
        assert_eq!(w.get_dialog(), "mic-switch");
        ui.apply(UiCommand::Control {
            airplay: None,
            mic_on: false,
            mic_hardware_blocked: false,
        });
        assert_eq!(w.get_dialog(), "");
        let policy = crate::dnd::Handle::load(true, Some(s.clone()));
        let policy_ha = "http://quiet.example:8123";
        let policy_token = dir.join("dnd-test-token");
        std::fs::write(&policy_token, "synthetic-vertical-ui-token").unwrap();
        policy.load_account(
            policy_ha,
            &crate::ha::auth::Auth::new(policy_ha, &policy_token, &dir),
            &crate::dnd::Config {
                source_entity: "binary_sensor.desk_area_policy".into(),
                report_entity: "binary_sensor.tower_quiet".into(),
            },
        );
        policy.observe(Some(false));
        ui.set_do_not_disturb(policy.clone());
        ui.show(Phase::Home);
        w.set_page("home".into());
        w.set_control_open(false);
        w.set_camera_enabled(true);
        super::super::webview::CasaScreen::casa_set_visible(&ui.screen, false);
        ui.presence.borrow_mut().enabled = false;
        ui.presence.borrow_mut().sleeping = false;
        ui.presence.borrow_mut().dimming = false;
        ui.motion.borrow_mut().awake = Awake::new(0.0);
        ui.step();
        let before = ui.backlight_level();
        assert!(w.get_camera_wanted());
        policy.observe(Some(true));
        ui.refresh_dnd();
        ui.step();
        assert_eq!(ui.backlight_level(), before, "DND cannot cap brightness");
        assert!(!w.get_night(), "DND cannot show a clock-only page");
        assert!(w.get_camera_wanted(), "DND cannot stop Birdseye");
        assert!(w.get_dnd_follow_ha());
        w.invoke_control_tile("night".into());
        ui.remote_command(R::Dnd(false));
        assert!(!policy.active(), "the temporary override can allow automatic alerts");
        assert!(w.get_dnd_follow_ha());
        assert_eq!(policy.snapshot().manual, Some(false));
        w.invoke_control_tile("night".into());
        assert!(policy.active(), "ending the override immediately restores HA");
        assert_eq!(policy.snapshot().manual, None);

        w.set_page("settings".into());
        tap(360., 575.);
        assert_eq!(w.get_page(), "dnd-settings");
        assert_eq!(w.get_dnd_duration_minutes(), 60);
        for (y, duration) in [
            (630., crate::dnd::ManualDuration::NoExpiry),
            (554., crate::dnd::ManualDuration::OneHour),
            (478., crate::dnd::ManualDuration::FifteenMinutes),
        ] {
            tap(390., y);
            assert_eq!(w.get_dnd_duration_minutes(), duration as i32);
            assert_eq!(s.dnd_local().0, duration);
        }
        tap(684., 236.);
        assert!(!w.get_dnd_follow_ha());
        assert!(!policy.active(), "disabling follow removes only the HA silence");
        tap(684., 236.);
        assert!(w.get_dnd_follow_ha());
        assert!(policy.active());

        let dnd_out = std::env::var_os("ALFRED_DND_SCREENSHOTS")
            .or_else(|| std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS"))
            .map(PathBuf::from);
        if let Some(out) = &dnd_out {
            save_png(w, &out.join("dnd-settings.png")).unwrap();
            policy.observe(None);
            ui.refresh_dnd();
            save_png(w, &out.join("dnd-offline.png")).unwrap();
            w.set_page("screen".into());
            save_png(w, &out.join("dnd-screen.png")).unwrap();
        }

        w.set_page("home".into());
        policy.observe(Some(false));
        ui.refresh_dnd();
        ui.open_control();
        std::thread::sleep(Duration::from_millis(300));
        slint::platform::update_timers_and_animations();
        let pressed_at = crate::ha::auth::now_secs();
        tap(390., 220.);
        assert!(w.get_dnd_follow_ha());
        assert_eq!(policy.snapshot().manual, Some(true));
        let end = s.dnd_local().1.and_then(|manual| manual.expires_at)
            .expect("quick control should start the selected duration");
        assert!((pressed_at + 900..=crate::ha::auth::now_secs() + 900).contains(&end));
        policy.observe(Some(true));
        ui.refresh_dnd();
        tap(390., 220.);
        assert!(policy.active(), "ending local silence preserves HA silence");
        assert!(w.get_dnd_follow_ha());
        assert_eq!(s.dnd_local().1, None);
        assert!(w.get_control_tiles().row_data(4).unwrap().tappable);
        if let Some(out) = &dnd_out {
            save_png(w, &out.join("dnd-control.png")).unwrap();
        }
        tap(390., 220.);
        assert!(!policy.active());
        assert!(w.get_dnd_follow_ha());
        assert_eq!(policy.snapshot().manual, Some(false));
        if let Some(out) = &dnd_out {
            save_png(w, &out.join("dnd-override.png")).unwrap();
        }
        tap(390., 220.);
        assert!(policy.active());
        assert_eq!(policy.snapshot().manual, None);
        tap(20., 700.);
        assert!(!w.get_control_open());
        std::thread::sleep(Duration::from_millis(300));
        slint::platform::update_timers_and_animations();
        policy.observe(Some(true));
        {
            let mut p = ui.presence.borrow_mut();
            p.enabled = true;
            p.available = true;
            p.covered = false;
            p.activity(Instant::now() - Duration::from_secs(301));
        }
        ui.apply_presence(Some(super::super::presence::Sample {
            updated: super::super::presence::monotonic(),
            available: true,
            ..Default::default()
        }));
        ui.step();
        assert_eq!(
            ui.backlight_level(),
            Some(0),
            "movement timeout works during DND"
        );
        policy.observe(Some(false));
        ui.refresh_dnd();
        ui.step();
        assert_eq!(
            ui.backlight_level(),
            Some(0),
            "DND transition must not wake screen"
        );
        let mono = super::super::presence::monotonic();
        policy.observe(Some(true));
        ui.refresh_dnd();
        ui.apply_presence(Some(super::super::presence::Sample {
            updated: mono,
            last_motion: mono,
            last_person_motion: mono,
            available: true,
            motion: true,
            ..Default::default()
        }));
        ui.step();
        ui.fade_step();
        assert!(
            ui.backlight_level().is_some_and(|level| level > 0),
            "motion wakes during DND"
        );
        super::super::webview::pending_frame_regression(ui.clone(), &dir);
        super::super::camera::lifecycle_regression(&ui.screen, &dir);
        // Frigate preferences and navigation exercise the same screen used on the device.
        ui.configure_frigate(Default::default(), &dir, None);
        w.set_page("frigate".into());
        ui.on_page("frigate");
        w.invoke_frigate_action("discover".into(), 0);
        assert!(!w.get_frigate_busy());
        assert!(w.get_frigate_status().contains("Home Assistant"));
        w.invoke_frigate_action("edit".into(), 0);
        w.invoke_frigate_edit("clear".into());
        for c in "frigate.example".chars() {
            w.invoke_frigate_edit(c.to_string().into());
        }
        assert_eq!(w.get_frigate_address(), "frigate.example");
        w.invoke_frigate_action("save".into(), 0);
        assert_eq!(
            w.get_frigate_address(),
            "rtsp://frigate.example:8554/birdseye"
        );
        w.invoke_frigate_action("fps".into(), 10);
        assert_eq!(ui.take_camera_config().unwrap().max_fps, 10);
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            let out = PathBuf::from(out);
            let shot = |name: &str| {
                w.window().set_size(slint::PhysicalSize::new(801, 1280));
                w.window().set_size(slint::PhysicalSize::new(800, 1280));
                slint::platform::update_timers_and_animations();
                save_png(w, &out.join(name)).unwrap();
            };
            shot("frigate-settings.png");
            w.invoke_frigate_action("edit".into(), 0);
            shot("frigate-address.png");
            w.invoke_frigate_action("cancel".into(), 0);
            let sample = "http://192.0.2.20:8124/frigate/0123456789abcdef0123456789abcdef";
            ui.frigate.borrow_mut().view.qr_url = sample.into();
            ui.render_frigate(qr_image(sample));
            shot("frigate-qr.png");
            ui.frigate.borrow_mut().close();
            ui.frigate.borrow_mut().view.candidates = vec![
                "rtsp://frigate.example:8554/birdseye".into(),
                "rtsp://ha.example:8554/birdseye · HA app".into(),
            ];
            ui.render_frigate(None);
            shot("frigate-discovery.png");
            w.set_page("altro".into());
            shot("frigate-more.png");
        }
        w.set_page("frigate".into());
        w.invoke_frigate_action("enabled".into(), 0);
        assert!(!ui.take_camera_config().unwrap().enabled);
        w.invoke_frigate_action("enabled".into(), 0);
        assert!(ui.take_camera_config().unwrap().enabled);
        w.invoke_frigate_action("edit".into(), 0);
        w.set_page("altro".into());
        ui.on_page("altro");
        assert!(ui.frigate.borrow().view.editing.is_empty());
        // Wi-Fi uses the same native touch path and never exposes plaintext to Slint.
        w.set_page("wifi".into());
        save_png(w, &dir.join("wifi-loading.png")).unwrap();
        {
            let mut wifi = ui.wifi.borrow_mut();
            wifi.view = super::super::wifi::View {
                rows: vec![
                    super::super::wifi::Row {
                        ssid: "Example network".into(),
                        detail: "Connessa · 84% · WPA2".into(),
                        active: true,
                    },
                    super::super::wifi::Row {
                        ssid: "Another network".into(),
                        detail: "65% · WPA2".into(),
                        active: false,
                    },
                ],
                status: "Scegli la rete a cui collegarti.".into(),
                italian: true,
                ..Default::default()
            };
        }
        ui.screen.set_wifi(&ui.wifi.borrow().view);
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            save_png(w, &PathBuf::from(out).join("wifi-networks.png")).unwrap();
        }
        save_png(w, &dir.join("wifi-repeat-a.png")).unwrap();
        save_png(w, &dir.join("wifi-repeat-b.png")).unwrap();
        assert_eq!(
            std::fs::read(dir.join("wifi-repeat-a.png")).unwrap(),
            std::fs::read(dir.join("wifi-repeat-b.png")).unwrap(),
            "unchanged screenshot must preserve static elements"
        );
        tap(300., 346.);
        assert_eq!(w.get_wifi_selected(), "Another network");
        save_png(w, &dir.join("wifi-selection.png")).unwrap();
        let header = |path: &Path| {
            let decoder =
                png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()));
            let mut reader = decoder.read_info().unwrap();
            let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut bytes).unwrap();
            bytes[..800 * 112 * 4].to_vec()
        };
        assert!(
            header(&dir.join("wifi-repeat-b.png")) == header(&dir.join("wifi-selection.png")),
            "changing a field must preserve the static header"
        );
        tap(88., 616.);
        assert_eq!(w.get_wifi_password(), "*");
        save_png(w, &dir.join("wifi-edited.png")).unwrap();
        assert!(
            header(&dir.join("wifi-repeat-b.png")) == header(&dir.join("wifi-edited.png")),
            "editing must preserve the static header"
        );
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            save_png(w, &PathBuf::from(out).join("wifi-password.png")).unwrap();
        }
        tap(129., 960.);
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            save_png(w, &PathBuf::from(out).join("wifi-symbols.png")).unwrap();
        }
        w.set_page("home".into());
        ui.on_page("home");
        assert!(w.get_wifi_password().is_empty(), "leaving clears password");
        // Native catalog: opening, server replies, touch actions and offline recovery.
        let (catalog_tx, catalog_commands) = std::sync::mpsc::sync_channel(4);
        let (catalog_events, catalog_rx) = std::sync::mpsc::sync_channel(4);
        ui.set_music_catalog(crate::ha::music::Link {
            tx: catalog_tx,
            rx: catalog_rx,
            unified_volume: false,
        });
        w.set_page("music".into());
        ui.on_page("music");
        let query = catalog_commands
            .try_iter()
            .filter_map(|c| match c {
                crate::ha::music::Command::Browse(q) => Some(q),
                _ => None,
            })
            .last()
            .unwrap();
        let sample = crate::ha::music::Item {
            uri: "library://radio/1".into(),
            name: "Evening radio".into(),
            detail: "Music for the evening".into(),
            kind: "radio".into(),
            ..Default::default()
        };
        catalog_events
            .send(crate::ha::music::Event::Page(
                query.generation,
                Ok((vec![sample.clone()], false)),
            ))
            .unwrap();
        ui.poll();
        assert_eq!(w.get_catalog_rows().row_count(), 1);
        assert_eq!(
            w.get_catalog_rows().row_data(0).unwrap().name,
            "Evening radio"
        );
        assert!(!w.get_catalog_busy());
        w.invoke_catalog_action("play".into(), 0);
        assert!(
            catalog_commands
                .try_iter()
                .any(|c| matches!(c,crate::ha::music::Command::Play(i) if i.uri==sample.uri))
        );
        w.invoke_catalog_edit("caffè".into());
        w.invoke_catalog_edit("backspace".into());
        assert_eq!(w.get_catalog_query(), "caff");
        w.invoke_catalog_edit("clear".into());
        assert!(w.get_catalog_query().is_empty());
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            let out = PathBuf::from(out);
            // Reset the headless surface between captures: snapshots must include unchanged items.
            let shot = |name: &str| {
                w.window().set_size(slint::PhysicalSize::new(801, 1280));
                w.window().set_size(slint::PhysicalSize::new(800, 1280));
                slint::platform::update_timers_and_animations();
                save_png(w, &out.join(name)).unwrap();
            };
            ui.music_catalog.borrow_mut().view = super::super::music::View {
                rows: (0..8)
                    .map(|i| crate::ha::music::Item {
                        name: format!("Radio station {} · a long station title", i + 1),
                        detail: if i % 2 == 0 {
                            "Pop, jazz and music from around the world".into()
                        } else {
                            String::new()
                        },
                        kind: "radio".into(),
                        ..Default::default()
                    })
                    .collect(),
                status: "La tua libreria · tocca per ascoltare".into(),
                page: "1".into(),
                next: true,
                italian: true,
                player: crate::ha::music::Player {
                    title: "A song with a long title".into(),
                    artist: "An artist".into(),
                    available: true,
                    playing: true,
                    volume: 45,
                    ..Default::default()
                },
                ..Default::default()
            };
            slint::platform::update_timers_and_animations();
            ui.render_catalog();
            shot("music-catalog.png");
            ui.music_catalog.borrow_mut().view.rows[0].name = "RDS relax".into();
            ui.music_catalog.borrow_mut().view.rows[0].detail = "Italia · Chill".into();
            w.invoke_catalog_action("radio-list".into(), 0);
            w.invoke_catalog_action("radio-skin".into(), 7);
            assert_eq!(
                ui.settings.as_ref().unwrap().radio_appearance(),
                ("classic85".into(), false)
            );
            shot("retrodeck-classic-day.png");
            w.invoke_catalog_action("radio-night".into(), 1);
            assert!(ui.settings.as_ref().unwrap().radio_appearance().1);
            shot("retrodeck-classic-night.png");
            w.invoke_catalog_action("radio-skin".into(), 11);
            shot("retrodeck-digital-night.png");
            w.invoke_catalog_action("radio-skin".into(), 0);
            w.invoke_catalog_action("radio-night".into(), 0);
            shot("retrodeck-chrome-day.png");
            w.set_page("radio-appearance".into());
            shot("retrodeck-settings.png");
            w.invoke_catalog_action("radio-apply".into(), 35 + 19);
            assert_eq!(
                ui.settings.as_ref().unwrap().radio_appearance(),
                ("a80factory94".into(), true)
            );
            w.invoke_catalog_action("radio-apply".into(), 70);
            assert_eq!(
                ui.settings.as_ref().unwrap().radio_appearance(),
                ("a80factory94".into(), true)
            );
            w.set_page("music".into());
            w.invoke_catalog_action("radio-skin".into(), 7);
            w.invoke_catalog_action("radio-list".into(), 1);

            ui.music_catalog.borrow_mut().view.loading = 1;
            ui.music_catalog.borrow_mut().view.loading_title = "Una canzone da ascoltare".into();
            ui.render_catalog();
            assert_eq!(w.get_catalog_loading(), 1);
            shot("music-loading.png");
            ui.music_catalog.borrow_mut().view.loading = 0;
            {
                let mut c = ui.music_catalog.borrow_mut();
                c.accept(crate::ha::music::Event::Checked(
                    crate::ha::music::Diagnostics {
                        login: Some(true),
                        integration: Some(true),
                        catalog: Some(true),
                        player: Some(true),
                    },
                ));
            }
            ui.render_catalog();
            w.set_page("music-connection".into());
            assert_eq!(w.get_music_checks().row_count(), 6);
            shot("music-connection.png");
            w.set_page("music".into());
            assert_eq!(w.get_catalog_rows().row_count(), 8);
            let tap = |x, y| {
                let position = slint::LogicalPosition::new(x, y);
                let button = slint::platform::PointerEventButton::Left;
                w.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerMoved { position });
                w.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerPressed {
                        position,
                        button,
                    });
                w.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerReleased {
                        position,
                        button,
                    });
            };
            tap(180.0, 210.0);
            slint::platform::update_timers_and_animations();
            shot("music-keyboard.png");
            tap(88.0, 665.0);
            assert_eq!(
                w.get_catalog_query(),
                "q",
                "touch keyboard must edit the search"
            );
            w.set_page("altro".into());
            w.set_music(None);
            shot("music-more-idle.png");
        }
        // All receiver metadata reuses the AirPlay card and routes transport by source.
        let (tx, _commands) = std::sync::mpsc::sync_channel(4);
        let (events, rx_music) = std::sync::mpsc::sync_channel(4);
        ui.set_music_catalog(crate::ha::music::Link {
            tx,
            rx: rx_music,
            unified_volume: true,
        });
        ui.apply(UiCommand::VolumeNow(35));
        w.set_page("music-connection".into());
        {
            use crate::playback::{VolumeFailure, VolumeStatus};
            let revision = crate::ha::music::volume_snapshot();
            for (status, file) in [
                (VolumeStatus::Waiting, "volume-waiting.png"),
                (VolumeStatus::Syncing, "volume-syncing.png"),
                (VolumeStatus::Synced(35), "volume-synced.png"),
                (
                    VolumeStatus::Failed(VolumeFailure::Confirmation),
                    "volume-failed.png",
                ),
            ] {
                ui.music_catalog
                    .borrow_mut()
                    .accept(crate::ha::music::Event::VolumeSync(revision, status, None));
                ui.render_catalog();
                if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
                    w.window().set_size(slint::PhysicalSize::new(801, 1280));
                    w.window().set_size(slint::PhysicalSize::new(800, 1280));
                    slint::platform::update_timers_and_animations();
                    save_png(w, &PathBuf::from(out).join(file)).unwrap();
                }
            }
        }

        w.set_page("music".into());

        assert_eq!(w.get_catalog_volume(), 35);
        w.invoke_catalog_action("volume".into(), 5);
        assert!(
            rx.try_iter()
                .any(|e| matches!(e, CoreEvent::Volume(crate::volume::VolumeRequest::Set(40))))
        );
        events
            .send(crate::ha::music::Event::Player(crate::ha::music::Player {
                title: "Shared music card".into(),
                artist: "An artist".into(),
                playing: true,
                session: true,
                available: true,
                volume_known: true,
                volume: 35,
                ..Default::default()
            }))
            .unwrap();
        ui.poll();
        assert_eq!(w.get_music_title(), "Shared music card");
        assert!(w.get_music_source().contains("Squeezelite"));
        ui.apply(UiCommand::Music(Some(crate::airplay::NowPlaying {
            title: "Phone track".into(),
            source: "Phone".into(),
            playing: true,
            ..Default::default()
        })));
        assert!(w.get_music_source().starts_with("AirPlay"));
        assert!(rx.try_iter().any(|e| matches!(
            e,
            CoreEvent::Ui(UiEvent::MusicRemote(
                crate::playback::Source::MusicAssistant,
                crate::airplay::Remote::Pause
            ))
        )));
        ui.apply(UiCommand::Music(None));
        assert!(w.get_music_source().contains("Squeezelite"));
        ui.show(Phase::Home);
        w.set_page("home".into());
        w.set_camera_enabled(true);
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            slint::platform::update_timers_and_animations();
            save_png(w, &PathBuf::from(out).join("unified-music-home.png")).unwrap();
        }
        // Initial Home load must not depend on opening Calendars/Reminders or a minute tick.
        let (brain, incoming, requests)=BrainLink::test_channel();
        ui.ha_linked.set(true);
        *ui.desk.borrow_mut()=Desk::default();
        ui.ha_page.borrow_mut().attention=false;
        w.set_page("home".into());ui.show(Phase::Home);
        incoming.send(BrainMsg::Present(true)).unwrap();
        let scope=json!({"ready":true,"scope":"ha.example/user-17","configured":true,"entries":[],"selected":[]});
        incoming.send(BrainMsg::CalendarCatalog(scope.clone())).unwrap();
        let at=now_unix() as i64;
        let reply=json!({"ok":true,"jobs":[],"calendar":[{"starts_at":at-3600,"ends_at":at+86400,"all_day":true,"text":"Synthetic ongoing event"}]});
        incoming.send(BrainMsg::Reply {cmd:"jobs.list".into(),answer:Some(reply.clone())}).unwrap();
        ui.poll_brain_from(&brain);
        assert_eq!(w.get_page(),"home");assert_eq!(w.get_home_calendar_count(),1,"Catalog plus agenda in one drain must populate Home immediately");
        let commands:Vec<_>=requests.try_iter().map(|r|r["cmd"].as_str().unwrap().to_string()).collect();
        assert!(commands.contains(&"jobs.list".into()) && commands.contains(&"calendar.catalog".into()));
        assert!(ui.home_summary.borrow().all_day.contains("Synthetic ongoing event"));
        let mut changed_reply=reply.clone();changed_reply["calendar"][0]["text"]=json!("Updated without a new notification");
        incoming.send(BrainMsg::Reply {cmd:"jobs.list".into(),answer:Some(changed_reply)}).unwrap();ui.poll_brain_from(&brain);
        assert!(ui.home_summary.borrow().all_day.contains("Updated without a new notification"));
        assert_eq!(ui.desk.borrow().memories.jobs.len(),0);
        if let Some(out)=std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            w.window().set_size(slint::PhysicalSize::new(801,1280));w.window().set_size(slint::PhysicalSize::new(800,1280));
            save_png(w,&PathBuf::from(out).join("home-agenda-without-navigation.png")).unwrap();
        }
        // Progress is neutral even if intermediate diagnostic rows would otherwise warn.
        let (setup_tx,setup_requests)=std::sync::mpsc::channel();
        let (setup_events,setup_rx)=std::sync::mpsc::channel();
        ui.set_ha_setup(crate::ha::setup::test_setup(setup_tx,setup_rx));
        assert_eq!(setup_requests.try_recv().unwrap(),crate::ha::setup::SetupCmd::InitialCheck);
        ui.ha_page.borrow_mut().attention=true;
        ui.refresh_home();ui.refresh_settings();
        assert_eq!(ui.ha_badge(),0);assert_eq!(w.get_cards().row_data(0).unwrap().kind,"connecting");
        incoming.send(BrainMsg::Calendar(json!({"code":"connection","checked_at":at}))).unwrap();
        ui.poll_brain_from(&brain);
        assert!(ui.ha_starting());
        assert_eq!(ui.ha_badge(), 0);
        assert_eq!(w.get_cards().row_data(0).unwrap().kind, "connecting");
        if let Some(out)=std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            w.window().set_size(slint::PhysicalSize::new(801,1280));w.window().set_size(slint::PhysicalSize::new(800,1280));
            save_png(w,&PathBuf::from(out).join("home-connecting.png")).unwrap();
        }
        {
            let mut p=ui.ha_page.borrow_mut();let s=p.startup.as_mut().unwrap();s.ha_done(false);s.calendar_done(false);p.attention=false;
        }
        ui.refresh_home();assert!(!ui.ha_starting());assert!(!w.get_cards().iter().any(|c|c.kind=="connecting"));
        let mut startup=super::super::diagnostics::Startup::new(Instant::now());startup.connected();
        ui.ha_page.borrow_mut().startup=Some(startup);
        ui.poll_startup_timeout(Instant::now()+Duration::from_secs(31));
        assert_eq!(ui.ha_badge(),2);assert!(!ui.ha_starting());
        assert_eq!(w.get_cards().row_data(0).unwrap().kind,"setup");
        if let Some(out)=std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            w.window().set_size(slint::PhysicalSize::new(801,1280));w.window().set_size(slint::PhysicalSize::new(800,1280));
            save_png(w,&PathBuf::from(out).join("home-connection-failed.png")).unwrap();
        }
        // Late calendar recovery alone clears the deadline warning after the HA check succeeded.
        ui.ha_page.borrow_mut().startup.as_mut().unwrap().ha_done(false);
        assert_eq!(ui.ha_badge(), 2);
        incoming.send(BrainMsg::Calendar(json!({"code":"disabled","checked_at":at}))).unwrap();
        ui.poll_brain_from(&brain);
        assert!(!ui.ha_page.borrow().startup_timed_out());
        assert!(!ui.ha_page.borrow().needs_attention());
        // A real failed first check ends progress immediately, without waiting for the timeout.
        ui.ha_page.borrow_mut().startup=Some(super::super::diagnostics::Startup::new(Instant::now()));
        setup_events.send(crate::ha::setup::SetupEvent::Failed("ha_failed\u{1f}Synthetic connection refusal".into())).unwrap();
        ui.poll_ha();assert!(!ui.ha_starting());assert_eq!(ui.ha_badge(),2);
        ui.show(Phase::Offline);
        assert_eq!(ui.ha_badge(), 2);
        ui.apply(UiCommand::HaReconnected);
        assert_eq!(setup_requests.try_recv().unwrap(), crate::ha::setup::SetupCmd::Reconnected);
        ui.show(Phase::Home);
        assert_eq!(ui.ha_badge(), 2, "a reconnect is not proof that the check passed");
        setup_events.send(crate::ha::setup::SetupEvent::Attention(false)).unwrap();
        setup_events.send(crate::ha::setup::SetupEvent::Rows(vec![
            crate::ha::setup::Row {
                id: "link".into(), key: "ha_link_ok".into(), args: Vec::new(),
                level: crate::ha::setup::Level::Ok, repair: false,
            },
            crate::ha::setup::calendar_row(Some(&json!({"code":"disabled"}))),
        ])).unwrap();
        ui.poll_ha();
        assert!(!ui.ha_page.borrow().check_failed);assert!(!ui.ha_page.borrow().attention);
        assert_eq!(ui.ha_badge(), 0);
        assert_eq!(w.get_page(), "home");
        assert!(!w.get_cards().iter().any(|card| matches!(card.kind.as_str(), "setup" | "offline" | "connecting")));
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            w.window().set_size(slint::PhysicalSize::new(801, 1280));
            w.window().set_size(slint::PhysicalSize::new(800, 1280));
            save_png(w, &PathBuf::from(out).join("home-connection-recovered.png")).unwrap();
        }
        drop(ui);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn welcome_title_joins_each_word_once() {
        assert_eq!(
            welcome_title(["Welcome", "Benvenuto"].into_iter()),
            "Welcome · Benvenuto"
        );
        assert_eq!(
            welcome_title(["Welcome", "", "Welcome"].into_iter()),
            "Welcome"
        );
    }

    #[test]
    fn find_view_per_outcome() {
        let w = |k: &str| k.to_string() + " {error}";
        let found = Outcome::Found(vec![Found {
            name: "Home".into(),
            url: "http://192.0.2.10:8123".into(),
        }]);
        let (st, rows, line) = find_view(&found, &w);
        assert_eq!((st, line.as_str()), ("found", ""));
        assert_eq!(
            rows,
            vec![("Home".to_string(), "http://192.0.2.10:8123".to_string())]
        );
        assert_eq!(
            find_view(&Outcome::Found(vec![]), &w).2,
            "find_none_text {error}"
        );
        assert_eq!(
            find_view(&Outcome::NotInstalled, &w).2,
            "find_missing {error}"
        );
        let (st, rows, line) = find_view(&Outcome::Failed("x".into()), &w);
        assert_eq!(
            (st, rows.len(), line.as_str()),
            ("none", 0, "find_failed x")
        );
    }
    #[test]
    fn wake_settings_lists_installed_models_and_saves_only_on_apply() {
        use slint::Model;
        let dir = std::env::temp_dir().join(format!("home-companion-wake-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let character = character::load(&character::repo_characters().join("alfred")).unwrap();
        let source = character.dir.join("wakeword");
        let folder = dir.join("wakewords/mountain_test");
        std::fs::create_dir_all(&folder).unwrap();
        let mut manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(source.join("okay_alfred.json")).unwrap(),
        ).unwrap();
        manifest["wake_word"] = "Ehi Cedro".into();
        manifest["device_name"] = "Cedro".into();
        std::fs::write(folder.join("mountain_test.json"), manifest.to_string()).unwrap();
        std::fs::copy(source.join("okay_alfred.tflite"), folder.join("okay_alfred.tflite")).unwrap();
        if let Some(pack) = std::env::var_os("THINKSMART_WAKE_TEST_PACK") {
            for entry in std::fs::read_dir(pack).unwrap().flatten().filter(|e| e.path().is_dir()) {
                let target = dir.join("wakewords").join(entry.file_name());
                std::fs::create_dir(&target).unwrap();
                for file in std::fs::read_dir(entry.path()).unwrap().flatten() {
                    std::fs::copy(file.path(), target.join(file.file_name())).unwrap();
                }
            }
        }
        let prepared = super::super::renderer::prepare_fb(
            super::super::renderer::Kind::Headless, Path::new(""), 0,
        ).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let opts = UiOptions {
            locales: locale::repo_locales(),
            language: "it".into(),
            sample_weather: false,
            demo: None,
            screen: ScreenOptions::default(),
            state_dir: Some(dir.clone()),
            ha_linked: false,
            ha_host: None,
            setup_at_start: false,
            first_start: crate::settings::FirstStart { language: false, home_assistant: false },
            link: None,
        };
        let ui = Ui::new(prepared.screen, Rc::new(character), opts, tx).unwrap();
        let w = &ui.screen;
        ui.show(Phase::Home);
        w.set_page("wake-settings".into());
        ui.on_page("wake-settings");
        assert_eq!(w.get_page(), "wake-settings");
        let rows = w.get_wake_choices();
        let index = rows.iter().position(|item| item.name == "Ehi Cedro").unwrap() as i32;
        assert_eq!(rows.row_data(0).unwrap().selected, true);
        let settings = Settings::in_dir(&dir);
        assert!(settings.wake_choice().is_none());
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            w.window().set_size(slint::PhysicalSize::new(800, 1280));
            slint::platform::update_timers_and_animations();
            save_png(w, &PathBuf::from(out).join("wake-settings.png")).unwrap();
        }
        w.invoke_catalog_action("wake-apply".into(), index);
        assert_eq!(settings.wake_choice().as_deref(), Some("mountain_test"));
        assert!(ui.restart_timer.running());
        ui.restart_timer.stop();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn listening_settings_show_both_modes_and_defer_changes_until_idle() {
        use crate::ha::setup::listening::Mode;
        use crate::ha::setup::{Level, Row};
        let prepared = super::super::renderer::prepare_fb(
            super::super::renderer::Kind::Headless,
            Path::new(""),
            0,
        )
        .unwrap();
        let character =
            Rc::new(character::load(&character::repo_characters().join("alfred")).unwrap());
        let (tx, _) = std::sync::mpsc::channel();
        let opts = UiOptions {
            locales: locale::repo_locales(),
            language: "it".into(),
            sample_weather: false,
            demo: None,
            screen: ScreenOptions {
                animations: false,
                ..Default::default()
            },
            state_dir: None,
            ha_linked: true,
            ha_host: None,
            setup_at_start: false,
            first_start: crate::settings::FirstStart {
                language: true,
                home_assistant: true,
            },
            link: None,
        };
        let ui = Ui::new(prepared.screen, character, opts, tx).unwrap();
        let w = &ui.screen;
        ui.show(Phase::Home);
        ui.ha_page.borrow_mut().rows = vec![Row {
            id: "satellite".into(),
            level: Level::Ok,
            key: "ha_satellite_direct".into(),
            args: vec![
                ("mode".into(), "direct".into()),
                ("direct_available".into(), "true".into()),
                ("transcript_available".into(), "true".into()),
            ],
            repair: false,
        }];
        ui.ha_page.borrow_mut().demo_configured = true;
        ui.render_ha();
        w.set_page("ha".into());
        assert!(
            !w.get_ha_listening_visible(),
            "A configured HA diagnostics page has no chooser"
        );
        w.set_page("settings".into());
        assert!(!w.get_ha_listening_visible());
        w.set_page("listening".into());
        assert!(
            w.get_ha_listening_visible(),
            "The chooser belongs in its own settings page"
        );
        ui.ha_page.borrow_mut().demo_configured = false;
        ui.render_ha();
        w.set_page("ha".into());
        assert!(
            !w.get_ha_listening_visible(),
            "Diagnostic lists never contain preference controls, including first setup"
        );
        ui.ha_page.borrow_mut().demo_configured = true;
        ui.render_ha();
        assert!(
            !w.get_ha_listening_visible(),
            "The choice disappears once setup is complete"
        );
        w.set_page("listening".into());
        assert_eq!(w.get_ha_listening_current(), "direct");
        assert_eq!(w.get_ha_listening_draft(), "direct");
        assert!(w.get_ha_direct_available() && w.get_ha_transcript_available());
        // Re-rendering the same actual selection must not discard an uncommitted choice.
        w.set_ha_listening_draft("transcript".into());
        ui.render_ha();
        assert_eq!(w.get_ha_listening_draft(), "transcript");
        ui.show(Phase::Thinking);
        w.invoke_ha_listening_apply("transcript".into());
        ui.poll_ha();
        assert_eq!(ui.ha_page.borrow().pending_mode, Some(Mode::Transcript));
        ui.show(Phase::Home);
        ui.poll_ha();
        assert!(ui.ha_page.borrow().pending_mode.is_none());
        w.invoke_ha_listening_apply("not-a-mode".into());
        assert!(ui.ha_page.borrow().pending_mode.is_none());
        if let Some(out) = std::env::var_os("ALFRED_VERTICAL_SCREENSHOTS") {
            ui.ha_page.borrow_mut().status.clear();
            ui.render_ha();
            w.set_ha_listening_draft("direct".into());
            let out = PathBuf::from(out);
            for (page, name) in [
                ("ha", "ha-diagnostics.png"),
                ("listening", "listening-settings.png"),
                ("settings", "listening-entry.png"),
            ] {
                w.set_page(page.into());
                w.window().set_size(slint::PhysicalSize::new(801, 1280));
                w.window().set_size(slint::PhysicalSize::new(800, 1280));
                slint::platform::update_timers_and_animations();
                save_png(w, &out.join(name)).unwrap();
            }
        }
    }
}
