// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! The companion screen: crates/spike-ui/ui/companion.slint compiled once by build.rs, with
//! fonts and icons embedded as files, for both renderers (`gpu` is the same module as `sw`).
//! [`Screen`] is what the body uses of the generated `CompanionWindow`; every other piece of UI
//! code is generic over it.

pub mod anim;
pub mod backlight;
pub mod camera;
pub mod calendars;
pub mod diagnostics;
pub mod reminders;
pub mod home_calendar;
pub mod frigate;
pub mod frigate_link;
pub mod cards;
pub mod control;
pub mod keycombo;
pub mod light;
pub mod mirror;
pub mod mirror_video;
pub mod music;
pub mod podcast_library;
pub mod podcast_video;
pub mod platform_fb;
pub mod presence;
pub mod remote;
pub mod renderer;
pub mod retrodeck;
pub mod screen;
pub mod sensors;
pub mod touch;
pub mod weather;
pub mod webview;
pub mod wifi;
pub mod voice_help;

use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};

pub mod sw {
    #![allow(clippy::all)]
    include!(concat!(env!("OUT_DIR"), "/companion.rs"));
}

/// The GPU path uses the same generated code (femtovg reads the embedded fonts and icons).
#[cfg(feature = "gpu")]
pub mod gpu {
    pub use super::sw::*;
}

/// A card of the home's middle band (cards.rs picks them).
#[derive(Debug, Clone, PartialEq)]
pub struct CardView {
    /// "status", "reminder" (due, with OK), "timer", "more", "alarm", "upcoming" (the next
    /// reminder), "shopping", "music", "answer".
    pub kind: &'static str,
    pub title: String,
    pub text: String,
    pub left: String,
    pub remaining: f32,
    pub paused: bool,
}

/// A timer of the timers page.
#[derive(Debug, Clone, PartialEq)]
pub struct TimerLineView {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub left: String,
    pub remaining: f32,
    pub paused: bool,
}

/// An alarm of the timers page.
#[derive(Debug, Clone, PartialEq)]
pub struct AlarmLineView {
    pub id: u32,
    pub time: String,
    pub days: String,
    pub on: bool,
}

/// The values of the settings page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SettingsView {
    pub language_name: String,
    pub brains: String,
    pub ha_status: String,
    pub ha_badge: i32,
    pub version: String,
    pub screen_status: String,
    pub save_chat: bool,
    pub dnd_status: String,
    pub dnd_configured: bool,
    pub dnd_follow_ha: bool,
    pub dnd_can_set_follow: bool,
    pub dnd_duration_minutes: i32,
    pub motion_screen: bool,
    pub motion_mode: u32,
    pub motion_sensitivity: u32,
    pub motion_timeout_minutes: u32,
    pub dimming: bool,
}

/// A check of Settings → Home Assistant, in the screen's words.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HaLine {
    pub id: String,
    pub label: String,
    pub detail: String,
    /// 0 ok, 1 warn, 2 bad, 3 skipped, 4 not checked.
    pub level: i32,
    pub repair: bool,
}

/// What Settings → Home Assistant shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HaPageView {
    pub rows: Vec<HaLine>,
    pub listening_mode: String,
    pub direct_available: bool,
    pub transcript_available: bool,
    /// The line over the rows ("" = the introduction).
    pub status: String,
    pub busy: bool,
    pub configured: bool,
    /// Ended well after the user asked: "All set" and an OK.
    pub done: bool,
}

/// What plays (AirPlay later; nothing yet).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MusicView {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub source: String,
}

/// The setters, getters and callbacks of `CompanionWindow` the body uses, with plain Rust
/// types.
pub trait Screen: Sized + 'static + webview::CasaScreen {
    fn create() -> Result<Self, slint::PlatformError>;
    fn window(&self) -> &slint::Window;
    fn run(&self) -> Result<(), slint::PlatformError>;

    fn set_state(&self, s: &str);
    fn get_state(&self) -> String;
    fn set_page(&self, s: &str);
    fn get_page(&self) -> String;
    fn full_screen_player(&self) -> bool;
    fn get_dialog(&self) -> String;
    fn set_dialog(&self, s: &str);
    fn set_pose(&self, i: Image);
    fn set_error_pose(&self, i: Image);
    /// An animation frame drawn instead of the pose (`Image::default()` = the pose).
    fn set_frame(&self, i: Image);
    fn set_frame_rect(&self, x: f32, y: f32, w: f32, h: f32);
    fn set_character_name(&self, s: &str);
    fn set_character_background(&self, c: Color);
    fn set_color_listening(&self, c: Color);
    fn set_color_thinking(&self, c: Color);
    fn set_color_speaking(&self, c: Color);
    fn set_color_error(&self, c: Color);
    fn set_phrase_listening(&self, s: &str);
    fn set_phrase_thinking(&self, s: &str);
    fn set_phrase_error(&self, s: &str);
    fn set_phrase_idle(&self, s: &str);
    fn set_phrase_starting(&self, s: &str);
    /// The body's words: `word(key)` for each field of `Words` (locales' `[text]` keys).
    fn set_words(&self, word: &dyn Fn(&str) -> String);
    /// Monday first.
    fn set_day_letters(&self, letters: &[String]);
    /// (code, name, selected)
    fn set_wake_choices(&self, rows: &[(String, String, bool)], status: &str);
    fn set_languages(&self, rows: &[(String, String, bool)]);
    fn set_mouth(&self, x: f32, y: f32, w: f32, h: f32);
    fn set_clock(&self, s: &str);
    fn get_clock(&self) -> String;
    fn set_date(&self, s: &str);
    fn set_home_date(&self, weekday:&str, date:&str);
    fn set_home_calendar(&self, view:&home_calendar::View);
    /// The weather on the date line: (Home Assistant's condition, its words, "14°"); `None`
    /// removes it.
    fn set_weather(&self, w: Option<(&str, &str, &str)>);
    fn set_cards(&self, cards: &[CardView]);
    fn set_offline(&self, offline: bool);
    fn set_starting(&self, starting: bool);
    /// Nothing moves by itself (demo screenshots): the start-up line, the ringing ring.
    fn set_still(&self, still: bool);
    /// Night mode: on, its one line ("" none), whether that line is an alarm.
    fn set_night(&self, on: bool, line: &str, alarm: bool);
    fn set_heard(&self, s: &str);
    fn set_answer(&self, s: &str);
    fn set_wave(&self, bars: &[f32]);
    fn set_ringing(&self, name: &str, since: &str, alarm: bool);
    /// The due reminder full screen (shown, title, its words, when it was for, "in 10 min").
    fn set_notice(&self, shown: bool, title: &str, text: &str, when: &str, later: &str);
    /// (kind, text): "sep", "user", "character".
    fn set_chat(&self, rows: &[(String, String)]);
    fn set_timer_rows(&self, rows: &[TimerLineView]);
    fn set_alarm_rows(&self, rows: &[AlarmLineView]);
    fn set_undo(&self, text: &str);
    fn set_tiles(&self, chat: &str, timers: &str, settings: &str);
    fn set_settings_values(&self, v: &SettingsView);
    fn set_setup(&self, wifi: &str, ha: &str);
    /// The link page: its QR code (None = leave it), a status line, linked.
    fn set_setup_link(&self, qr: Option<Image>, status: &str, linked: bool);
    fn set_music(&self, m: Option<&MusicView>);
    fn set_frigate(&self, v: &frigate::View, qr: Option<Image>);
    fn on_frigate_action(&self, f: impl Fn(String, i32) + 'static);
    fn on_frigate_edit(&self, f: impl Fn(String) + 'static);
    fn set_wifi(&self, v: &wifi::View);
    fn set_calendar_settings(&self,v:&calendars::View);
    fn on_calendar_action(&self,f:impl Fn(String,i32)+'static);
    fn on_wifi_action(&self, f: impl Fn(String, i32) + 'static);
    fn on_wifi_edit(&self, f: impl Fn(String) + 'static);
    fn set_catalog(&self, v: &music::View);
    fn set_podcast_video(&self,v:&podcast_video::View);
    fn set_minimized_podcast(&self, visible: bool);
    fn get_minimized_podcast(&self) -> bool;
    fn set_podcast_video_frame(&self,image:Image);
    fn on_podcast_video_action(&self,f:impl Fn(String)+'static);
    fn on_podcast_video_seek(&self, f: impl Fn(i32) + 'static);
    fn set_voice_help(&self, wake: &str, rows: &[(String, String)]);
    fn set_radio_level(&self, level: i32);
    fn on_catalog_action(&self, f: impl Fn(String, i32) + 'static);
    fn on_catalog_edit(&self, f: impl Fn(String) + 'static);
    fn on_podcast_source_add(&self, f: impl Fn(String, bool) + 'static);
    fn on_podcast_catalog_add(&self, f: impl Fn(String, bool) + 'static);
    fn on_podcast_source_edit(&self, f: impl Fn(String, String) -> String + 'static);
    /// The control center: open or not, its tiles, the brightness (percent) and "Auto".
    fn set_control(
        &self,
        open: bool,
        tiles: &[control::ControlTileView],
        brightness: u8,
        auto: bool,
        auto_label: &str,
    );
    fn set_display_awake(&self, awake: bool);
    fn on_motion_mode_changed(&self, f: impl Fn(i32) + 'static);
    fn on_motion_sensitivity_changed(&self, f: impl Fn(i32) + 'static);
    fn set_motion_debug(&self, status: &str, detail: &str, history: &str, active: bool);
    fn on_motion_screen_changed(&self, f: impl Fn(bool) + 'static);
    fn on_motion_timeout_changed(&self, f: impl Fn(i32) + 'static);
    fn on_dimming_changed(&self, f: impl Fn(bool) + 'static);
    fn set_control_open(&self, open: bool);
    fn get_control_open(&self) -> bool;
    /// AirPlay's cover art (None: an empty square) and paused (the play glyph).
    fn set_music_cover(&self, cover: Option<Image>, paused: bool);
    fn on_control_tile(&self, f: impl Fn(String) + 'static);
    fn on_control_opened(&self, f: impl Fn() + 'static);
    fn on_control_volume(&self, f: impl Fn(i32) + 'static);
    fn on_control_brightness(&self, f: impl Fn(i32) + 'static);
    fn on_control_brightness_auto(&self, f: impl Fn() + 'static);
    /// Screen mirroring: a session is on, the sender's name, the video frame's size (pixels).
    fn set_mirror(&self, active: bool, source: &str, width: u32, height: u32);
    /// The mirrored video (the transport) or the demos' picture.
    fn set_mirror_frame(&self, frame: Image);
    fn set_camera_enabled(&self, enabled: bool);
    fn get_camera_wanted(&self) -> bool;
    fn set_camera_frame(&self, image: Image);
    fn set_camera_status(&self, status: &str);
    fn set_camera_health(&self, level: i32);
    fn diagnostic_badges(&self) -> [i32; 3];
    /// The demos: the page's opening frozen at this point (0..1; below 0 = animated).
    fn set_mirror_freeze(&self, t: f32);
    /// The controls over a mirrored screen that fills the panel are shown.
    fn set_mirror_chrome(&self, shown: bool);
    /// A touch on the mirroring page (its controls stay a while longer).
    fn on_mirror_poked(&self, f: impl Fn() + 'static);
    /// The character's face (the conversation bar over the mirrored video).
    fn set_face(&self, face: Image);
    fn on_music_toggle(&self, f: impl Fn() + 'static);
    fn on_music_next(&self, f: impl Fn() + 'static);
    /// "Interrompi" on the mirroring page: the sender's session is closed.
    fn on_mirror_stop(&self, f: impl Fn() + 'static);
    /// The X of the home's "setup complete" card.
    fn on_ready_dismissed(&self, f: impl Fn() + 'static);
    fn on_music_previous(&self, f: impl Fn() + 'static);
    fn set_settings_open(&self, open: bool);
    fn set_notifications_hidden(&self, hidden: bool);
    /// The volume HUD: percentage and whether it is shown.
    fn set_volume(&self, percent: u8, shown: bool);
    fn get_character_cx(&self) -> f32;
    fn get_character_top(&self) -> f32;
    fn get_character_height(&self) -> f32;

    fn on_state_changed(&self, f: impl Fn(&Self, String) + 'static);
    fn on_page_changed(&self, f: impl Fn(String) + 'static);
    fn on_talk_clicked(&self, f: impl Fn() + 'static);
    fn on_character_touched(&self, f: impl Fn() + 'static);
    fn on_stop_clicked(&self, f: impl Fn() + 'static);
    fn on_message_ok(&self, f: impl Fn(usize) + 'static);
    fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static);
    fn on_home_assistant_clicked(&self, f: impl Fn() + 'static);
    /// Settings → Suspend, confirmed.
    fn on_suspend_confirmed(&self, f: impl Fn() + 'static);
    fn on_screenshot_requested(&self, f: impl Fn(&Self) + 'static);
    /// A control of the screen was pressed (the tap sound).
    fn on_tap(&self, f: impl Fn() + 'static);
    /// The back of a page was pressed (before the page changes).
    fn on_back_pressed(&self, f: impl Fn() + 'static);
    /// Keys + and - of the simulator (+1, -1).
    fn on_volume_key(&self, f: impl Fn(i32) + 'static);
    /// Minutes.
    fn on_timer_start(&self, f: impl Fn(u32) + 'static);
    fn on_timer_pause(&self, f: impl Fn(String) + 'static);
    fn on_timer_cancel(&self, f: impl Fn(String) + 'static);
    fn on_undo_clicked(&self, f: impl Fn() + 'static);
    /// Hour, minute, days (bit 0 = Monday).
    fn on_alarm_save(&self, f: impl Fn(u8, u8, u8) + 'static);
    fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static);
    fn on_alarm_delete(&self, f: impl Fn(u32) + 'static);
    fn on_snooze(&self, f: impl Fn() + 'static);
    fn on_notice_ok(&self, f: impl Fn() + 'static);
    fn on_notice_snooze(&self, f: impl Fn() + 'static);
    fn on_chat_new(&self, f: impl Fn() + 'static);
    fn on_chat_clear(&self, f: impl Fn() + 'static);
    fn on_save_chat_toggled(&self, f: impl Fn(bool) + 'static);
    /// On, start hour, end hour.
    fn on_dnd_duration_changed(&self, f: impl Fn(i32) + 'static);
    fn on_setup_later(&self, f: impl Fn() + 'static);
    /// The first start's welcome page: "Welcome" in each language, (code, name in itself).
    fn set_welcome(&self, title: &str, rows: &[(String, String)]);
    /// The first start's Home Assistant page: "searching", "found", "none" or "saving"; the
    /// instances (name, URL); a line of explanation ("" none).
    fn set_find(&self, state: &str, rows: &[(String, String)], line: &str);
    fn on_find_search(&self, f: impl Fn() + 'static);
    fn on_find_pick(&self, f: impl Fn(String) + 'static);
    /// The "Ricordi" page (home-companion-brain): present, the tile/row status, the page's first line,
    /// profile, notes, facts (id, text, date), reminders (id, when, text).
    fn set_memories(&self, m: &MemoriesView);
    /// The shopping list: configured, open items (uid, text), the tile's line.
    fn set_shopping(&self, on: bool, items: &[(String, String)], tile: &str);
    fn on_memory_delete(&self, f: impl Fn(i64) + 'static);
    fn on_memories_forget(&self, f: impl Fn() + 'static);
    fn on_job_cancel(&self, f: impl Fn(i64) + 'static);
    fn on_shop_done(&self, f: impl Fn(String) + 'static);
    /// Settings → Home Assistant.
    fn set_ha_page(&self, v: &HaPageView);
    /// Linked: the Home Assistant row of Settings opens its page, else the QR code.
    fn set_ha_linked(&self, linked: bool);
    fn on_ha_check(&self, f: impl Fn() + 'static);
    fn on_ha_listening_apply(&self, f: impl Fn(String) + 'static);
    fn on_ha_repair(&self, f: impl Fn(String) + 'static);
    fn on_ha_unlink(&self, f: impl Fn() + 'static);
    /// The OK after "All set".
    fn on_ha_ok(&self, f: impl Fn() + 'static);
}

/// What the "Ricordi" page shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MemoriesView {
    pub present: bool,
    pub tile: String,
    /// The "Promemoria" tile in Altro: how many are coming, or none.
    pub reminders_tile: String,
    pub status: String,
    pub profile: String,
    pub notes: String,
    pub facts: Vec<(i64, String, String)>,
    pub jobs: Vec<(i64, String, String)>,
    pub calendar_events: Vec<(i64, String, String)>,
}

/// Words of `Words` (companion.slint) and their keys in locales/*.toml (`[text]`).
macro_rules! words {
    ($w:ident, $f:ident, $($k:ident),* $(,)?) => {
        $w { $($k: $f(stringify!($k)).into(),)* }
    };
}

macro_rules! model {
    ($v:expr) => {
        ModelRc::new(VecModel::from($v))
    };
}

macro_rules! impl_screen {
    ($m:ident) => {
        impl Screen for $m::CompanionWindow {
            fn create() -> Result<Self, slint::PlatformError> {
                $m::CompanionWindow::new()
            }
            fn window(&self) -> &slint::Window {
                ComponentHandle::window(self)
            }
            fn run(&self) -> Result<(), slint::PlatformError> {
                ComponentHandle::run(self)
            }
            fn set_state(&self, s: &str) {
                $m::CompanionWindow::set_state(self, s.into())
            }
            fn get_state(&self) -> String {
                $m::CompanionWindow::get_state(self).into()
            }
            fn set_page(&self, s: &str) {
                $m::CompanionWindow::set_page(self, s.into())
            }
            fn get_page(&self) -> String {
                $m::CompanionWindow::get_page(self).into()
            }
            fn full_screen_player(&self) -> bool {
                self.get_full_screen_player()
            }
            fn get_dialog(&self) -> String {
                $m::CompanionWindow::get_dialog(self).into()
            }
            fn set_dialog(&self, s: &str) {
                $m::CompanionWindow::set_dialog(self, s.into())
            }
            fn set_pose(&self, i: Image) {
                $m::CompanionWindow::set_pose(self, i)
            }
            fn set_error_pose(&self, i: Image) {
                $m::CompanionWindow::set_error_pose(self, i)
            }
            fn set_frame(&self, i: Image) {
                $m::CompanionWindow::set_frame(self, i)
            }
            fn set_frame_rect(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_frame_x(self, x);
                $m::CompanionWindow::set_frame_y(self, y);
                $m::CompanionWindow::set_frame_width(self, w);
                $m::CompanionWindow::set_frame_height(self, h);
            }
            fn set_character_name(&self, s: &str) {
                $m::CompanionWindow::set_character_name(self, s.into())
            }
            fn set_character_background(&self, c: Color) {
                $m::CompanionWindow::set_character_background(self, c)
            }
            fn set_color_listening(&self, c: Color) {
                $m::CompanionWindow::set_color_listening(self, c)
            }
            fn set_color_thinking(&self, c: Color) {
                $m::CompanionWindow::set_color_thinking(self, c)
            }
            fn set_color_speaking(&self, c: Color) {
                $m::CompanionWindow::set_color_speaking(self, c)
            }
            fn set_color_error(&self, c: Color) {
                $m::CompanionWindow::set_color_error(self, c)
            }
            fn set_phrase_listening(&self, s: &str) {
                $m::CompanionWindow::set_phrase_listening(self, s.into())
            }
            fn set_phrase_thinking(&self, s: &str) {
                $m::CompanionWindow::set_phrase_thinking(self, s.into())
            }
            fn set_phrase_error(&self, s: &str) {
                $m::CompanionWindow::set_phrase_error(self, s.into())
            }
            fn set_phrase_idle(&self, s: &str) {
                $m::CompanionWindow::set_phrase_idle(self, s.into())
            }
            fn set_phrase_starting(&self, s: &str) {
                $m::CompanionWindow::set_phrase_starting(self, s.into())
            }
            fn set_words(&self, f: &dyn Fn(&str) -> String) {
                use $m::Words;
                let w = words!(
                    Words,
                    f,
                    ha_short,
                    talk,
                    stop,
                    ok,
                    more,
                    conversations,
                    music,
                    timers_alarms,
                    settings,
                    language,
                    new_timer,
                    new_alarm,
                    start,
                    save,
                    cancel,
                    close,
                    retry,
                    later,
                    start_over,
                    clear,
                    clear_question,
                    clear_text,
                    chat_empty,
                    timers_section,
                    alarms_section,
                    timers_empty,
                    alarms_empty,
                    minutes,
                    undo,
                    plus_minute,
                    timer_finished,
                    touch_to_stop,
                    section_device,
                    brains,
                    save_conversations,
                    volume,
                    screen,
                    info,
                    suspend,
                    suspend_row,
                    suspend_hint,
                    suspend_question,
                    suspend_text,
                    night_mode,
                    dnd_hint,
                    dnd_setup_hint,
                    dnd_link_hint,
                    dnd_duration,
                    dnd_fifteen,
                    dnd_hour,
                    dnd_always,
                    dnd_follow_label,
                    motion_label,
                    motion_settings,
                    motion_mode_generic,
                    motion_mode_human,
                    motion_mode_hint,
                    motion_sensitivity,
                    motion_sensitivity_hint,
                    motion_debug,
                    motion_debug_person,
                    motion_debug_cat,
                    motion_debug_generic,
                    motion_debug_idle,
                    motion_debug_error,
                    motion_debug_accepted,
                    motion_debug_ignored,
                    motion_debug_applied,
                    motion_timeout,
                    motion_hint,
                    dimming_label,
                    camera_closed_title,
                    camera_closed_hint,
                    hardware_switch_label,
                    hardware_switch_hint,
                    hardware_switch_ack,
                    mic_blocked_title,
                    mic_blocked_hint,
                    setup_title,
                    setup_subtitle,
                    setup_step1,
                    setup_step2,
                    setup_step3,
                    ha_unavailable,
                    ha_unavailable_text,
                    error_hint,
                    alarm,
                    memories,
                    memories_row,
                    memories_about,
                    memories_notes,
                    memories_facts,
                    memories_empty,
                    reminders_section,
                    reminders,
                    reminders_empty,
                    delete_question,
                    forget_all,
                    forget_question,
                    forget_text,
                    shopping,
                    shopping_empty,
                    ha_intro,
                    ha_configure,
                    ha_check,
                    ha_repair,
                    calendar_choose,
                    calendar_manage,
                    ha_unlink,
                    ha_unlink_question,
                    ha_working_short,
                    ha_listening_title,
                    ha_listening_direct,
                    ha_listening_transcript,
                    ha_listening_direct_text,
                    ha_listening_transcript_text,
                    ha_listening_note,
                    ha_listening_apply,
                    ha_listening_unavailable,
                    mirror,
                    mirror_back,
                    mirror_waiting,
                    mirror_stop,
                    first_welcome,
                    find_title,
                    find_searching,
                    find_found,
                    find_none,
                    find_again,
                );
                $m::CompanionWindow::set_t(self, w)
            }
            fn set_day_letters(&self, letters: &[String]) {
                let v: Vec<slint::SharedString> = letters.iter().map(|s| s.into()).collect();
                $m::CompanionWindow::set_day_letters(self, model!(v))
            }
            fn set_wake_choices(&self, rows: &[(String, String, bool)], status: &str) {
                let items: Vec<$m::LanguageRow> = rows.iter().map(|(code, name, selected)|
                    $m::LanguageRow { code: code.as_str().into(), name: name.as_str().into(), selected: *selected }
                ).collect();
                $m::CompanionWindow::set_wake_choices(self, model!(items));
                $m::CompanionWindow::set_wake_status(self, status.into());
            }
            fn set_languages(&self, rows: &[(String, String, bool)]) {
                let v: Vec<$m::LanguageRow> = rows
                    .iter()
                    .map(|(c, n, s)| $m::LanguageRow {
                        code: c.into(),
                        name: n.into(),
                        selected: *s,
                    })
                    .collect();
                $m::CompanionWindow::set_languages(self, model!(v))
            }
            fn set_mouth(&self, x: f32, y: f32, w: f32, h: f32) {
                $m::CompanionWindow::set_mouth_x(self, x);
                $m::CompanionWindow::set_mouth_y(self, y);
                $m::CompanionWindow::set_mouth_width(self, w);
                $m::CompanionWindow::set_mouth_height(self, h);
            }
            fn set_clock(&self, s: &str) {
                $m::CompanionWindow::set_clock(self, s.into())
            }
            fn get_clock(&self) -> String {
                $m::CompanionWindow::get_clock(self).into()
            }
            fn set_home_date(&self, weekday:&str, date:&str) {
                $m::CompanionWindow::set_home_weekday(self,weekday.into());
                $m::CompanionWindow::set_home_date(self,date.into());
            }
            fn set_home_calendar(&self, v:&home_calendar::View) {
                $m::CompanionWindow::set_home_all_day(self,v.all_day.as_str().into());
                $m::CompanionWindow::set_home_timed(self,v.timed.as_str().into());
                $m::CompanionWindow::set_home_more(self,v.more.as_str().into());
                $m::CompanionWindow::set_home_calendar_count(self,v.count as i32);
            }
            fn set_date(&self, s: &str) {
                $m::CompanionWindow::set_date(self, s.into())
            }
            fn set_weather(&self, w: Option<(&str, &str, &str)>) {
                $m::CompanionWindow::set_weather_shown(self, w.is_some());
                if let Some((kind, condition, temperature)) = w {
                    $m::CompanionWindow::set_weather_kind(self, kind.into());
                    $m::CompanionWindow::set_weather_condition(self, condition.into());
                    $m::CompanionWindow::set_temperature(self, temperature.into());
                }
            }
            fn set_cards(&self, cards: &[CardView]) {
                let v: Vec<$m::CardRow> = cards
                    .iter()
                    .map(|c| $m::CardRow {
                        kind: c.kind.into(),
                        title: c.title.as_str().into(),
                        text: c.text.as_str().into(),
                        left: c.left.as_str().into(),
                        remaining: c.remaining,
                        paused: c.paused,
                    })
                    .collect();
                $m::CompanionWindow::set_cards(self, model!(v))
            }
            fn set_offline(&self, offline: bool) {
                $m::CompanionWindow::set_offline(self, offline)
            }
            fn set_starting(&self, starting: bool) {
                $m::CompanionWindow::set_starting(self, starting)
            }
            fn set_still(&self, still: bool) {
                $m::CompanionWindow::set_still(self, still)
            }
            fn set_night(&self, on: bool, line: &str, alarm: bool) {
                $m::CompanionWindow::set_night(self, on);
                $m::CompanionWindow::set_night_line(self, line.into());
                $m::CompanionWindow::set_night_alarm(self, alarm);
            }
            fn set_heard(&self, s: &str) {
                $m::CompanionWindow::set_heard(self, s.into())
            }
            fn set_answer(&self, s: &str) {
                $m::CompanionWindow::set_answer(self, s.into())
            }
            fn set_wave(&self, bars: &[f32]) {
                // Update the existing model row by row (only the bars redraw); replace it when
                // its length differs.
                let current = $m::CompanionWindow::get_wave(self);
                if let Some(vm) = current.as_any().downcast_ref::<VecModel<f32>>() {
                    if vm.row_count() == bars.len() {
                        for (i, v) in bars.iter().enumerate() {
                            if vm.row_data(i) != Some(*v) {
                                vm.set_row_data(i, *v);
                            }
                        }
                        return;
                    }
                }
                $m::CompanionWindow::set_wave(self, model!(bars.to_vec()))
            }
            fn set_notice(&self, shown: bool, title: &str, text: &str, when: &str, later: &str) {
                $m::CompanionWindow::set_notice_title(self, title.into());
                $m::CompanionWindow::set_notice_text(self, text.into());
                $m::CompanionWindow::set_notice_when(self, when.into());
                $m::CompanionWindow::set_notice_later(self, later.into());
                $m::CompanionWindow::set_notice_shown(self, shown);
            }
            fn set_ringing(&self, name: &str, since: &str, alarm: bool) {
                $m::CompanionWindow::set_ringing_name(self, name.into());
                $m::CompanionWindow::set_ringing_since(self, since.into());
                $m::CompanionWindow::set_ringing_alarm(self, alarm);
            }
            fn set_chat(&self, rows: &[(String, String)]) {
                let v: Vec<$m::ChatRow> = rows
                    .iter()
                    .map(|(k, t)| $m::ChatRow {
                        kind: k.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_chat(self, model!(v))
            }
            fn set_timer_rows(&self, rows: &[TimerLineView]) {
                let v: Vec<$m::TimerRow> = rows
                    .iter()
                    .map(|r| $m::TimerRow {
                        id: r.id.as_str().into(),
                        name: r.name.as_str().into(),
                        detail:r.detail.as_str().into(),
                        left: r.left.as_str().into(),
                        remaining: r.remaining,
                        paused: r.paused,
                    })
                    .collect();
                $m::CompanionWindow::set_timer_rows(self, model!(v))
            }
            fn set_alarm_rows(&self, rows: &[AlarmLineView]) {
                let v: Vec<$m::AlarmRow> = rows
                    .iter()
                    .map(|r| $m::AlarmRow {
                        id: r.id as i32,
                        time: r.time.as_str().into(),
                        days: r.days.as_str().into(),
                        on: r.on,
                    })
                    .collect();
                $m::CompanionWindow::set_alarm_rows(self, model!(v))
            }
            fn set_undo(&self, text: &str) {
                $m::CompanionWindow::set_undo_text(self, text.into())
            }
            fn set_tiles(&self, chat: &str, timers: &str, settings: &str) {
                $m::CompanionWindow::set_tile_chat(self, chat.into());
                $m::CompanionWindow::set_tile_timers(self, timers.into());
                $m::CompanionWindow::set_tile_settings(self, settings.into());
            }
            fn set_settings_values(&self, v: &SettingsView) {
                $m::CompanionWindow::set_language_name(self, v.language_name.as_str().into());
                $m::CompanionWindow::set_brains(self, v.brains.as_str().into());
                $m::CompanionWindow::set_ha_status(self, v.ha_status.as_str().into());
                $m::CompanionWindow::set_ha_badge(self, v.ha_badge);
                $m::CompanionWindow::set_version(self, v.version.as_str().into());
                $m::CompanionWindow::set_screen_status(self, v.screen_status.as_str().into());
                $m::CompanionWindow::set_save_chat(self, v.save_chat);
                $m::CompanionWindow::set_dnd_configured(self, v.dnd_configured);
                $m::CompanionWindow::set_dnd_follow_ha(self, v.dnd_follow_ha);
                $m::CompanionWindow::set_dnd_status(self, v.dnd_status.as_str().into());
                $m::CompanionWindow::set_dnd_can_set_follow(self, v.dnd_can_set_follow);
                $m::CompanionWindow::set_dnd_duration_minutes(self, v.dnd_duration_minutes);
                $m::CompanionWindow::set_motion_screen(self, v.motion_screen);
                $m::CompanionWindow::set_motion_mode(self, v.motion_mode as i32);
                $m::CompanionWindow::set_motion_sensitivity(self, v.motion_sensitivity as i32);
                $m::CompanionWindow::set_motion_timeout_minutes(
                    self,
                    v.motion_timeout_minutes as i32,
                );
                $m::CompanionWindow::set_dimming(self, v.dimming);
            }
            fn set_setup(&self, wifi: &str, ha: &str) {
                $m::CompanionWindow::set_setup_wifi(self, wifi.into());
                $m::CompanionWindow::set_setup_ha(self, ha.into());
            }
            fn set_setup_link(&self, qr: Option<Image>, status: &str, linked: bool) {
                if let Some(q) = qr {
                    $m::CompanionWindow::set_setup_qr(self, q);
                }
                $m::CompanionWindow::set_setup_status(self, status.into());
                $m::CompanionWindow::set_setup_linked(self, linked);
            }
            fn on_catalog_action(&self, f: impl Fn(String, i32) + 'static) {
                $m::CompanionWindow::on_catalog_action(self, move |a, i| f(a.to_string(), i));
            }
            fn on_catalog_edit(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_catalog_edit(self, move |k| f(k.to_string()));
            }
            fn on_podcast_source_add(&self, f: impl Fn(String, bool) + 'static) {
                $m::CompanionWindow::on_podcast_source_add(self, move |url, video_only| f(url.to_string(), video_only));
            }
            fn on_podcast_catalog_add(&self, f: impl Fn(String, bool) + 'static) {
                $m::CompanionWindow::on_podcast_catalog_add(self, move |url, gpodder| f(url.to_string(), gpodder));
            }
            fn on_podcast_source_edit(&self, f: impl Fn(String, String) -> String + 'static) {
                $m::CompanionWindow::on_podcast_source_edit(self, move |text, key| f(text.to_string(), key.to_string()).into());
            }
            fn set_frigate(&self, v: &frigate::View, qr: Option<Image>) {
                $m::CompanionWindow::set_frigate_status(self, v.status.as_str().into());
                $m::CompanionWindow::set_frigate_diagnostic(self, v.diagnostic.as_str().into());
                $m::CompanionWindow::set_frigate_badge(self, v.badge);
                $m::CompanionWindow::set_frigate_address(self, v.address.as_str().into());
                $m::CompanionWindow::set_frigate_editing(self, v.editing.as_str().into());
                $m::CompanionWindow::set_frigate_candidates(
                    self,
                    ModelRc::new(VecModel::from(
                        v.candidates
                            .iter()
                            .map(|s| s.as_str().into())
                            .collect::<Vec<slint::SharedString>>(),
                    )),
                );
                $m::CompanionWindow::set_frigate_busy(self, v.busy);
                $m::CompanionWindow::set_frigate_enabled(self, v.enabled);
                $m::CompanionWindow::set_frigate_configured(self, v.configured);
                $m::CompanionWindow::set_frigate_fps(self, v.fps);
                $m::CompanionWindow::set_frigate_latency(self, v.latency);
                $m::CompanionWindow::set_frigate_italian(self, v.italian);
                $m::CompanionWindow::set_frigate_qr_url(self, v.qr_url.as_str().into());
                if let Some(qr) = qr {
                    $m::CompanionWindow::set_frigate_qr(self, qr);
                }
            }
            fn on_frigate_action(&self, f: impl Fn(String, i32) + 'static) {
                $m::CompanionWindow::on_frigate_action(self, move |a, i| f(a.into(), i));
            }
            fn on_frigate_edit(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_frigate_edit(self, move |k| f(k.into()));
            }
            fn set_calendar_settings(&self,v:&calendars::View) {
                let rows:Vec<$m::CalendarRow>=v.rows.iter().map(|r|$m::CalendarRow {id:r.id.as_str().into(),name:r.name.as_str().into(),detail:r.detail.as_str().into(),selected:r.selected}).collect();
                $m::CompanionWindow::set_calendar_rows(self,ModelRc::new(VecModel::from(rows)));
                $m::CompanionWindow::set_calendar_account(self,v.account.as_str().into());
                $m::CompanionWindow::set_calendar_status(self,v.status.as_str().into());
                $m::CompanionWindow::set_calendar_title(self,v.title.as_str().into());
                $m::CompanionWindow::set_calendar_intro(self,v.intro.as_str().into());
                $m::CompanionWindow::set_calendar_refresh(self,v.refresh.as_str().into());
                $m::CompanionWindow::set_calendar_save(self,v.save.as_str().into());
                $m::CompanionWindow::set_calendar_ready(self,v.ready);
                $m::CompanionWindow::set_calendar_busy(self,v.busy);
            }
            fn on_calendar_action(&self,f:impl Fn(String,i32)+'static) {
                $m::CompanionWindow::on_calendar_action(self,move |a,i|f(a.into(),i));
            }
            fn set_wifi(&self, v: &wifi::View) {
                let rows: Vec<$m::WifiRow> = v
                    .rows
                    .iter()
                    .map(|r| $m::WifiRow {
                        ssid: r.ssid.as_str().into(),
                        detail: r.detail.as_str().into(),
                        active: r.active,
                    })
                    .collect();
                $m::CompanionWindow::set_wifi_rows(self, ModelRc::new(VecModel::from(rows)));
                $m::CompanionWindow::set_wifi_selected(self, v.selected.as_str().into());
                $m::CompanionWindow::set_wifi_password(self, v.password.as_str().into());
                $m::CompanionWindow::set_wifi_status(self, v.status.as_str().into());
                $m::CompanionWindow::set_wifi_busy(self, v.busy);
                $m::CompanionWindow::set_wifi_italian(self, v.italian);
            }
            fn on_wifi_action(&self, f: impl Fn(String, i32) + 'static) {
                $m::CompanionWindow::on_wifi_action(self, move |a, i| f(a.into(), i));
            }
            fn on_wifi_edit(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_wifi_edit(self, move |k| f(k.into()));
            }
            fn set_radio_level(&self, level: i32) {
                $m::CompanionWindow::set_radio_level(self, level);
            }
            fn set_voice_help(&self, wake: &str, rows: &[(String, String)]) {
                let rows: Vec<$m::VoiceHelpRow> = rows.iter().map(|(title, phrases)| $m::VoiceHelpRow { title: title.as_str().into(), phrases: phrases.as_str().into() }).collect();
                $m::CompanionWindow::set_voice_help_rows(self, model!(rows));
                $m::CompanionWindow::set_voice_help_wake(self, wake.into());
            }
            fn set_podcast_video(&self,v:&podcast_video::View) {
                $m::CompanionWindow::set_podcast_video_title(self,v.title.as_str().into());
                $m::CompanionWindow::set_podcast_video_status(self,v.status.as_str().into());
                $m::CompanionWindow::set_podcast_video_playing(self,v.playing);
                $m::CompanionWindow::set_podcast_video_ready(self,v.ready);
                $m::CompanionWindow::set_podcast_video_loading(self,v.loading);
                $m::CompanionWindow::set_podcast_video_available(self,v.available);
                $m::CompanionWindow::set_podcast_video_timeline(self,v.timeline.as_str().into());
                $m::CompanionWindow::set_podcast_video_position(self, v.seek_target.unwrap_or(v.position).min(604800) as i32);
                $m::CompanionWindow::set_podcast_video_duration(self, v.duration.min(604800) as i32);
                $m::CompanionWindow::set_podcast_video_seekable(self, v.seekable && v.seek_target.is_none());
                $m::CompanionWindow::set_podcast_video_seek_message(self, v.seek_message.as_str().into());
                $m::CompanionWindow::set_podcast_video_audio_only(self, v.audio_only);
            }
            fn set_podcast_video_frame(&self,image:Image){$m::CompanionWindow::set_podcast_video_frame(self,image);}
            fn set_minimized_podcast(&self, visible: bool) {
                self.set_minimized_podcast_visible(visible);
            }
            fn get_minimized_podcast(&self) -> bool {
                self.get_minimized_podcast_visible()
            }
            fn on_podcast_video_action(&self,f:impl Fn(String)+'static){$m::CompanionWindow::on_podcast_video_action(self,move|a|f(a.to_string()));}
            fn on_podcast_video_seek(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_podcast_video_seek(self, f);
            }
            fn set_catalog(&self, v: &music::View) {
                let pending_seek = v.podcast_audio_seek.as_ref();
                let local = v.podcast_local_player.as_ref();
                $m::CompanionWindow::set_podcast_audio_active(self, v.podcast_audio_active);
                $m::CompanionWindow::set_podcast_audio_recovery(self, v.podcast_audio_recovery);
                $m::CompanionWindow::set_podcast_audio_seekable(self, local.map_or_else(
                    || v.podcast_audio_active && pending_seek.is_none() && !v.podcast_handoff_pending && v.player.seekable(),
                    |player| player.seekable && player.seek_target.is_none()));
                let position = local.map_or_else(
                    || pending_seek.map_or(v.player.position.unwrap_or(0), |pending| pending.target),
                    |player| player.seek_target.unwrap_or(player.position));
                let duration = local.map_or_else(
                    || pending_seek.map_or_else(|| v.player.position.map_or(0, |_| v.player.duration), |pending| pending.duration),
                    |player| player.duration);
                $m::CompanionWindow::set_podcast_audio_position(self, position as i32);
                $m::CompanionWindow::set_podcast_audio_duration(self, duration as i32);
                let audio_status = if let Some(player) = local {
                    if !player.seek_message.is_empty() {
                        player.seek_message.clone()
                    } else if !player.status.is_empty() {
                        player.status.clone()
                    } else if player.ready && !player.seekable {
                        if v.italian { "Spostamento non disponibile per questo audio" } else { "Seeking unavailable for this audio" }.into()
                    } else {
                        String::new()
                    }
                } else if v.podcast_audio_recovery && !v.podcast_handoff_failed {
                    if v.italian { "Salto fallito · riprendi sul Lenovo" } else { "Seek failed · resume on this device" }.into()
                } else if v.podcast_audio_status.is_empty() && v.player.duration == 0 {
                    v.player.position.map(|position| format!("{} / —", podcast_video::time(position))).unwrap_or_default()
                } else {
                    v.podcast_audio_status.clone()
                };
                $m::CompanionWindow::set_podcast_audio_status(self, audio_status.as_str().into());
                $m::CompanionWindow::set_podcast_music_assistant(self, v.podcast_music_assistant);
                $m::CompanionWindow::set_podcast_local_available(self, v.podcast_local_available);
                $m::CompanionWindow::set_podcast_genre(self, v.podcast_genre);
                $m::CompanionWindow::set_podcast_title(self, v.podcast_title.as_str().into());
                $m::CompanionWindow::set_podcast_favourites(self,v.podcast_favourites);
                $m::CompanionWindow::set_podcast_import_busy(self, v.podcast_import_busy);
                $m::CompanionWindow::set_podcast_import_status(self, v.podcast_import_status.as_str().into());
                let names = v.podcast_sources.iter().map(|source| SharedString::from(source.name.as_str())).collect::<Vec<_>>();
                let urls = v.podcast_sources.iter().filter_map(|source| source.uri.strip_prefix("podcast://rss:")).map(SharedString::from).collect::<Vec<_>>();
                $m::CompanionWindow::set_podcast_source_names(self, model!(names));
                $m::CompanionWindow::set_podcast_source_urls(self, model!(urls));
                let prefs = &v.podcast_preferences;
                let mut names = ["Apple Podcasts", "Podcast Index", "gPodder", "PeerTube · Sepia Search"]
                    .map(SharedString::from).to_vec();
                let mut enabled = vec![prefs.apple, prefs.podcast_index, prefs.gpodder, prefs.peertube];
                let mut details = if v.italian {
                    ["Classifiche, argomenti e ricerca · RSS video", "Ricerca per titolo · RSS video",
                     "Classifica e ricerca · RSS video", "Ricerca di video e canali"]
                } else {
                    ["Charts, topics and search · RSS video", "Title search · RSS video",
                     "Top list and search · RSS video", "Video and channel search"]
                }.map(SharedString::from).to_vec();
                for catalogue in &prefs.custom {
                    names.push(catalogue.name.as_str().into());
                    enabled.push(catalogue.enabled);
                    let format = match catalogue.format {
                        crate::ha::podcast::CatalogFormat::Opml => "OPML",
                        crate::ha::podcast::CatalogFormat::Gpodder => "API gPodder",
                    };
                    details.push(format!("{format} · {}", catalogue.url).into());
                }
                $m::CompanionWindow::set_podcast_catalog_names(self, model!(names));
                $m::CompanionWindow::set_podcast_catalog_details(self, model!(details));
                $m::CompanionWindow::set_podcast_catalog_enabled(self, model!(enabled));
                $m::CompanionWindow::set_podcast_catalog_language(self, match prefs.language.as_str() { "en" => 1, "all" => 2, _ => 0 });
                $m::CompanionWindow::set_podcast_recent_limit(self, prefs.recent_limit as i32);
                $m::CompanionWindow::set_podcast_catalog_status(self, v.podcast_catalog_status.as_str().into());
                $m::CompanionWindow::set_podcast_catalog_busy(self, v.podcast_catalog_busy);
                $m::CompanionWindow::set_podcast_recent(self, v.podcast_recent);
                $m::CompanionWindow::set_podcast_videos(self, v.podcast_videos);
                $m::CompanionWindow::set_podcast_refreshing(self, v.podcast_refreshing);
                $m::CompanionWindow::set_podcast_favourite_count(self,v.podcast_favorite_uris.len() as i32);
                $m::CompanionWindow::set_podcast_favourite(self,v.podcast_favourite);
                $m::CompanionWindow::set_podcast_external(self, v.podcast_external);
                $m::CompanionWindow::set_podcast_error(self,v.podcast_error);
                $m::CompanionWindow::set_podcast_publisher(self,v.podcast_metadata.publisher.as_str().into());
                $m::CompanionWindow::set_podcast_description(self,v.podcast_metadata.description.as_str().into());
                $m::CompanionWindow::set_podcast_cover(self,crate::ui::podcast_library::cover(&v.podcast_metadata.cover));
                let rows: Vec<$m::MusicRow> = v
                    .rows
                    .iter()
                    .map(|r| $m::MusicRow {
                        key:r.uri.as_str().into(),
                        name: r.name.as_str().into(),
                        detail: if crate::ha::music::youtube_show(&r.uri) {
                            if r.kind == "podcast_latest" { "".into() } else { r.detail.as_str().into() }
                        } else if r.kind=="podcast" {
                            let date=crate::ha::podcast::date_label(&r.metadata.published,v.italian);
                            if date.is_empty() {if v.italian {"Data non disponibile".into()} else {"Date unavailable".into()}} else {date.into()}
                        } else if v.category==1 {
                            let date=crate::ha::podcast::date_label(&r.metadata.published,v.italian);
                            let duration=crate::ha::podcast::duration_label(if r.metadata.duration_estimated {((r.metadata.duration+30)/60)*60} else {r.metadata.duration});
                            let duration=if r.metadata.duration_estimated && !duration.is_empty() {format!("{} {}",if v.italian {"circa"} else {"about"},duration)} else {duration};
                            let duration=if !duration.is_empty() { duration }
                            else if r.metadata.duration_pending { if v.italian { "Calcolo durata…".into() } else { "Checking duration…".into() } }
                            else if v.italian { "Durata non disponibile".into() } else { "Duration unavailable".into() };
                            [date,duration].into_iter().filter(|v|!v.is_empty()).collect::<Vec<_>>().join(" · ").into()
                        } else {r.detail.as_str().into()},
                        source: r.detail.as_str().into(),
                        cover: crate::ui::podcast_library::cover(&r.metadata.cover),
                        cover_key:r.metadata.cover.as_str().into(),
                        initial:(if v.category == 1 && v.podcast_recent { &r.detail } else { &r.name }).chars().next().unwrap_or('?').to_uppercase().to_string().into(),
                        favourite:v.podcast_favorite_uris.contains(&r.uri),
                        external: crate::ha::music::youtube_show(&r.uri),
                        video:!r.metadata.video_uri.is_empty() || (v.youtube_video && v.youtube_video_available
                            && crate::ha::music::youtube_video_id(&r.uri).is_some()),
                    })
                    .collect();
                // A metadata refresh must retain pressed delegates for the same episode IDs.
                let current = $m::CompanionWindow::get_catalog_rows(self);
                let stable = current.row_count() == rows.len() && rows.iter().enumerate().all(|(i,row)| current.row_data(i).is_some_and(|old| old.key == row.key));
                if stable {
                    if let Some(model)=current.as_any().downcast_ref::<VecModel<$m::MusicRow>>() {
                        for (i,row) in rows.into_iter().enumerate() {
                            if current.row_data(i).is_some_and(|old| old.name!=row.name || old.detail!=row.detail || old.source!=row.source || old.cover_key!=row.cover_key || old.favourite!=row.favourite || old.video!=row.video) {model.set_row_data(i,row);}
                        }
                    } else { $m::CompanionWindow::set_catalog_rows(self, model!(rows)); }
                } else { $m::CompanionWindow::set_catalog_rows(self, model!(rows)); }
                $m::CompanionWindow::set_catalog_category(self, v.category);
                $m::CompanionWindow::set_catalog_status(self, v.status.as_str().into());
                $m::CompanionWindow::set_catalog_busy(self, v.busy);
                $m::CompanionWindow::set_radio_skin(self, v.radio_skin);
                $m::CompanionWindow::set_radio_night(self, v.radio_night);
                $m::CompanionWindow::set_radio_list(self, v.radio_list);
                $m::CompanionWindow::set_radio_genres(self, v.radio_genres);
                $m::CompanionWindow::set_radio_mode(self, v.radio_mode);
                $m::CompanionWindow::set_radio_cursor(self, v.radio_dial_cursor);
                $m::CompanionWindow::set_radio_station(self, v.radio_station.as_str().into());
                $m::CompanionWindow::set_radio_detail(self, v.radio_detail.as_str().into());
                $m::CompanionWindow::set_radio_position(self, v.radio_position.as_str().into());
                $m::CompanionWindow::set_catalog_loading(self, v.loading);
                $m::CompanionWindow::set_catalog_loading_title(
                    self,
                    v.loading_title.as_str().into(),
                );
                $m::CompanionWindow::set_music_connection(self, v.connection.as_str().into());
                $m::CompanionWindow::set_music_badge(self, v.badge);
                $m::CompanionWindow::set_music_receiver_enabled(self, v.receiver_enabled);
                $m::CompanionWindow::set_music_receiver_available(self, v.receiver_available);
                $m::CompanionWindow::set_music_check_busy(self, v.check_busy);
                let checks: Vec<$m::HaRow> = v
                    .checks
                    .iter()
                    .map(|r| $m::HaRow {
                        id: r.id.as_str().into(),
                        label: r.label.as_str().into(),
                        detail: r.detail.as_str().into(),
                        level: r.level,
                        repair: r.repair,
                    })
                    .collect();
                $m::CompanionWindow::set_music_checks(self, model!(checks));
                use crate::ha::music::YoutubeMusic;
                let (it, en) = match v.youtube_music {
                    YoutubeMusic::Unchecked if v.youtube_music_busy => ("Verifica della sorgente…", "Checking the source…"),
                    YoutubeMusic::Unchecked => ("Sorgente da verificare.", "Source not checked yet."),
                    YoutubeMusic::Unconfigured => ("Collega un lettore a Music Assistant per verificare la sorgente.",
                                                     "Link a Music Assistant player to check the source."),
                    YoutubeMusic::Unverified => ("Inventario non accessibile. Controlla le sorgenti sul server Music Assistant.",
                                                   "Provider list unavailable. Check the sources on the Music Assistant server."),
                    YoutubeMusic::Missing => ("Pacchetto assente. Apri Chiave SSH per installarlo.",
                                                "Package missing. Open SSH key to install it."),
                    YoutubeMusic::SetupRequired => ("Sorgente installata. Aggiungila in Music Assistant → Sorgenti musicali.",
                                                      "Provider installed. Add it in Music Assistant → Music sources."),
                    YoutubeMusic::Disabled => ("Sorgente disattivata in Music Assistant.", "Source disabled in Music Assistant."),
                    YoutubeMusic::Offline => ("Sorgente configurata ma non disponibile. Controlla Music Assistant.",
                                                "Source configured but unavailable. Check Music Assistant."),
                    YoutubeMusic::Available => ("Disponibile in Music Assistant.", "Available in Music Assistant."),
                };
                $m::CompanionWindow::set_music_youtube_status(self, if v.italian { it } else { en }.into());
                $m::CompanionWindow::set_music_youtube_busy(self, v.youtube_music_busy);
                $m::CompanionWindow::set_music_youtube_attention(self, matches!(v.youtube_music,
                    YoutubeMusic::Missing | YoutubeMusic::SetupRequired | YoutubeMusic::Offline));
                $m::CompanionWindow::set_music_maintenance_can_select(self, v.youtube_maintenance.can_select);
                let profile_label = |name: &str| -> slint::SharedString {
                    if name.len() == 31 && name.starts_with("alfred-") {
                        (if v.italian { "Chiave di questo Lenovo" } else { "This Lenovo’s key" }).into()
                    } else { name.into() }
                };
                $m::CompanionWindow::set_music_maintenance_selected(self, profile_label(&v.youtube_maintenance.selected));
                let profiles : Vec<slint::SharedString> = v.youtube_maintenance.profiles.iter().map(|p| profile_label(p)).collect();
                $m::CompanionWindow::set_music_maintenance_profiles(self, model!(profiles));
                use crate::ha::music::PairingStep;
                let guide = &v.youtube_maintenance.guide;
                let (it, en) = match guide.step {
                    PairingStep::Idle => ("", ""),
                    PairingStep::SignIn => ("Serve un account amministratore di Home Assistant. Collegalo nelle impostazioni di Alfred, poi riprova.",
                                            "Link a Home Assistant administrator account in device settings, then try again."),
                    PairingStep::NoPlayer => ("Prima collega Music Assistant e configura un lettore per Alfred.",
                                              "Connect Music Assistant and configure a player for Alfred first."),
                    PairingStep::NoApp => ("Scansiona il QR. Nello store di Home Assistant installa Advanced SSH & Web Terminal, poi torna qui.",
                                           "Scan the QR code, install Advanced SSH & Web Terminal from the Home Assistant app store, then return."),
                    PairingStep::MultipleApps => ("Home Assistant ha restituito più app SSH compatibili. Usa un profilo SSH già configurato per scegliere quella giusta.",
                                                  "Home Assistant returned multiple compatible SSH apps. Use a preconfigured SSH profile to choose the right one."),
                    PairingStep::NoPort => ("Nell’app SSH, apri Configurazione → Rete e assegna una porta a 22/tcp. Salva e ricontrolla.",
                                            "In the SSH app, open Configuration → Network and assign a port to 22/tcp. Save and check again."),
                    PairingStep::NoDocker => ("L’app SSH deve poter accedere a Docker per installare la sorgente. Un amministratore può controllare la Modalità protetta nella scheda dell’app.",
                                              "The SSH app needs Docker access to install the source. An administrator can review Protection mode on the app’s info page."),
                    PairingStep::Unsupported => ("La configurazione guidata richiede Music Assistant come app di Home Assistant OS e un indirizzo locale compatibile.",
                                                 "Guided setup requires the Music Assistant app on Home Assistant OS and a compatible local address."),
                    PairingStep::Confirm => ("Alfred aggiungerà la chiave pubblica e avvierà o riavvierà l’app SSH. La chiave consente operazioni amministrative tramite Docker. Autorizza solo su un server che amministri.",
                                             "The device will add the public key and start or restart the SSH app. This key permits administrative operations through Docker. Authorize on a server you administer."),
                    PairingStep::LocalTools => ("Sul Lenovo mancano gli strumenti SSH o i file di installazione di YouTube Music Free. Aggiorna il pacchetto di Alfred.",
                                                "This device is missing the SSH tools or YouTube Music Free installation files. Update the Alfred package."),
                    PairingStep::Options => ("Controlla che la configurazione di Advanced SSH & Web Terminal sia completa, incluso il nome utente SSH. Salva e riprova.",
                                              "Check that Advanced SSH & Web Terminal is configured, including the SSH username. Save and try again."),
                    PairingStep::StartApp => ("Home Assistant non ha confermato l’avvio dell’app SSH. Apri la scheda dell’app e controlla il registro.",
                                               "Home Assistant did not confirm that the SSH app started. Open the app’s info page and check its log."),
                    PairingStep::HostKey => ("Impossibile verificare l’identità del server SSH. Controlla il registro dell’app e ripeti la configurazione.",
                                               "Could not verify the SSH server identity. Check the app log and repeat setup."),
                    PairingStep::Network => ("La porta SSH non risponde dal Lenovo. Verifica che l’app sia avviata, che la porta sia esposta e che i dispositivi siano sulla stessa rete.",
                                               "The SSH port did not respond. Check that the app is running, the port is exposed, and both devices are on the same network."),
                    PairingStep::KeyRejected => ("La chiave SSH manca o è stata rifiutata. Seleziona un profilo valido o configura una nuova chiave.",
                                                  "The SSH key is missing or was rejected. Choose a valid profile or set up a new key."),
                    PairingStep::Container => ("SSH risponde, ma l’app SSH non riesce ad accedere al Music Assistant selezionato. Controlla Docker e che Music Assistant sia in esecuzione.",
                                                 "SSH responded, but the SSH app cannot access the selected Music Assistant. Check Docker access and that Music Assistant is running."),
                    PairingStep::Storage => ("Impossibile salvare le impostazioni SSH sul Lenovo.", "Could not save SSH settings on this device."),
                    PairingStep::Busy => ("Verifica in corso o in attesa. Riprova tra poco.", "Another check is in progress. Try again shortly."),
                    PairingStep::Cleanup => ("Configurazione interrotta. Controlla nell’app SSH le voci Alfred aggiunte a Chiavi autorizzate e Comandi di avvio.",
                                               "Setup was interrupted. Check the SSH app for Alfred entries in Authorized keys and Startup commands."),
                    PairingStep::Paired => ("Chiave verificata. Puoi installare la sorgente o attivare la reinstallazione automatica.",
                                            "Key verified. You can install the source or enable automatic reinstallation."),
                    PairingStep::Installed => ("Pacchetto installato. Dopo il riavvio apri Music Assistant → Impostazioni → Sorgenti musicali e aggiungi YouTube Music Free.",
                                               "Package installed. After Music Assistant restarts, open Settings → Music sources there and add YouTube Music Free."),
                    PairingStep::InstallUnavailable => ("L’installazione è disponibile quando Alfred verifica che il pacchetto manca.",
                                                        "Installation is available when Alfred confirms the package is missing."),
                    PairingStep::InstallFailed => ("Installazione non completata. Verifica la chiave e controlla il registro di Music Assistant.",
                                                   "Installation did not complete. Verify the key and check the Music Assistant log."),
                };
                $m::CompanionWindow::set_music_maintenance_enabled(self, v.youtube_maintenance.enabled);
                $m::CompanionWindow::set_music_youtube_missing(self, v.youtube_music == crate::ha::music::YoutubeMusic::Missing);
                $m::CompanionWindow::set_music_guide_message(self, if v.italian { it } else { en }.into());
                $m::CompanionWindow::set_music_guide_confirm(self, guide.step == PairingStep::Confirm);
                $m::CompanionWindow::set_music_guide_has_link(self, !guide.link.is_empty());
                if let Some(image) = (!guide.link.is_empty()).then(|| screen::qr_image(&guide.link)).flatten() {
                    $m::CompanionWindow::set_music_guide_qr(self, image);
                }
                $m::CompanionWindow::set_music_youtube_video(self, v.youtube_video);
                $m::CompanionWindow::set_music_youtube_video_available(self, v.youtube_video_available);
                $m::CompanionWindow::set_catalog_previous(self, v.previous);
                $m::CompanionWindow::set_catalog_next(self, v.next);
                $m::CompanionWindow::set_catalog_page(self, v.page.as_str().into());
                $m::CompanionWindow::set_catalog_query(self, v.query.as_str().into());
                $m::CompanionWindow::set_catalog_italian(self, v.italian);
                $m::CompanionWindow::set_catalog_now(self, v.player.title.as_str().into());
                $m::CompanionWindow::set_catalog_artist(self, v.player.artist.as_str().into());
                $m::CompanionWindow::set_catalog_playing(self, v.player.playing);
                $m::CompanionWindow::set_catalog_available(self, v.player.available);
                $m::CompanionWindow::set_catalog_volume(self, v.player.volume);
            }
            fn set_music(&self, m: Option<&MusicView>) {
                $m::CompanionWindow::set_music_playing(self, m.is_some());
                if let Some(m) = m {
                    $m::CompanionWindow::set_music_title(self, m.title.as_str().into());
                    $m::CompanionWindow::set_music_artist(self, m.artist.as_str().into());
                    $m::CompanionWindow::set_music_album(self, m.album.as_str().into());
                    $m::CompanionWindow::set_music_source(self, m.source.as_str().into());
                }
            }
            fn set_settings_open(&self, open: bool) {
                $m::CompanionWindow::set_settings_open(self, open);
                if !open {
                    $m::CompanionWindow::set_dialog(self, "".into());
                }
            }
            fn set_notifications_hidden(&self, hidden: bool) {
                $m::CompanionWindow::set_notifications_hidden(self, hidden)
            }
            fn set_control(
                &self,
                open: bool,
                tiles: &[control::ControlTileView],
                brightness: u8,
                auto: bool,
                auto_label: &str,
            ) {
                use $m::ControlRow;
                let rows: Vec<ControlRow> = tiles
                    .iter()
                    .map(|t| ControlRow {
                        key: t.key.into(),
                        label: t.label.as_str().into(),
                        status: t.status.as_str().into(),
                        on: t.on,
                        enabled: t.enabled,
                        tappable: t.tappable,
                    })
                    .collect();
                $m::CompanionWindow::set_control_tiles(self, model!(rows));
                $m::CompanionWindow::set_brightness(self, brightness as i32);
                $m::CompanionWindow::set_brightness_auto(self, auto);
                $m::CompanionWindow::set_brightness_label(self, auto_label.into());
                $m::CompanionWindow::set_control_open(self, open);
            }
            fn set_display_awake(&self, awake: bool) {
                $m::CompanionWindow::set_display_awake(self, awake);
            }
            fn on_motion_mode_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_motion_mode_changed(self, f);
            }
            fn on_motion_sensitivity_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_motion_sensitivity_changed(self, f);
            }
            fn set_motion_debug(&self, status: &str, detail: &str, history: &str, active: bool) {
                $m::CompanionWindow::set_motion_debug_status(self, status.into());
                $m::CompanionWindow::set_motion_debug_detail(self, detail.into());
                $m::CompanionWindow::set_motion_debug_history(self, history.into());
                $m::CompanionWindow::set_motion_debug_active(self, active);
            }
            fn on_motion_screen_changed(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_motion_screen_changed(self, f);
            }
            fn on_motion_timeout_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_motion_timeout_changed(self, f);
            }
            fn on_dimming_changed(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_dimming_changed(self, f);
            }
            fn set_control_open(&self, open: bool) {
                $m::CompanionWindow::set_control_open(self, open)
            }
            fn get_control_open(&self) -> bool {
                $m::CompanionWindow::get_control_open(self)
            }
            fn set_music_cover(&self, cover: Option<Image>, paused: bool) {
                $m::CompanionWindow::set_music_cover(self, cover.unwrap_or_default());
                $m::CompanionWindow::set_music_paused(self, paused);
            }
            fn on_control_tile(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_control_tile(self, move |k| f(k.into()))
            }
            fn on_control_opened(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_control_opened(self, f)
            }
            fn on_control_volume(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_control_volume(self, f)
            }
            fn on_control_brightness(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_control_brightness(self, f)
            }
            fn on_control_brightness_auto(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_control_brightness_auto(self, f)
            }
            fn set_mirror(&self, active: bool, source: &str, width: u32, height: u32) {
                $m::CompanionWindow::set_mirror_active(self, active);
                $m::CompanionWindow::set_mirror_source(self, source.into());
                if width > 0 && height > 0 {
                    $m::CompanionWindow::set_mirror_frame_width(self, width as f32);
                    $m::CompanionWindow::set_mirror_frame_height(self, height as f32);
                }
            }
            fn set_camera_enabled(&self, enabled: bool) {
                $m::CompanionWindow::set_camera_enabled(self, enabled);
            }
            fn get_camera_wanted(&self) -> bool {
                $m::CompanionWindow::get_camera_wanted(self)
            }
            fn set_camera_frame(&self, image: Image) {
                $m::CompanionWindow::set_camera_frame(self, image);
            }
            fn diagnostic_badges(&self) -> [i32; 3] {
                [$m::CompanionWindow::get_ha_badge(self), $m::CompanionWindow::get_music_badge(self), $m::CompanionWindow::get_frigate_attention(self)]
            }
            fn set_camera_health(&self, level: i32) {
                $m::CompanionWindow::set_camera_badge(self, level);
            }
            fn set_camera_status(&self, status: &str) {
                $m::CompanionWindow::set_camera_status(self, status.into());
            }
            fn set_mirror_frame(&self, frame: Image) {
                $m::CompanionWindow::set_mirror_frame(self, frame)
            }
            fn set_mirror_freeze(&self, t: f32) {
                $m::CompanionWindow::set_mirror_freeze(self, t)
            }
            fn set_mirror_chrome(&self, shown: bool) {
                $m::CompanionWindow::set_mirror_chrome(self, shown)
            }
            fn on_mirror_poked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_mirror_poked(self, f)
            }
            fn set_face(&self, face: Image) {
                $m::CompanionWindow::set_face(self, face)
            }
            fn on_music_toggle(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_toggle(self, f)
            }
            fn on_music_next(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_next(self, f)
            }
            fn on_ready_dismissed(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ready_dismissed(self, f)
            }
            fn on_mirror_stop(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_mirror_stop(self, f)
            }
            fn on_music_previous(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_music_previous(self, f)
            }
            fn set_volume(&self, percent: u8, shown: bool) {
                $m::CompanionWindow::set_volume(self, percent as i32);
                $m::CompanionWindow::set_volume_shown(self, shown);
            }
            fn get_character_cx(&self) -> f32 {
                $m::CompanionWindow::get_character_cx(self)
            }
            fn get_character_top(&self) -> f32 {
                $m::CompanionWindow::get_character_top(self)
            }
            fn get_character_height(&self) -> f32 {
                $m::CompanionWindow::get_character_height(self)
            }
            fn on_state_changed(&self, f: impl Fn(&Self, String) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_state_changed(self, move |s| {
                    if let Some(app) = weak.upgrade() {
                        f(&app, s.into());
                    }
                })
            }
            fn on_page_changed(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_page_changed(self, move |s| f(s.into()))
            }
            fn on_talk_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_talk_clicked(self, f)
            }
            fn on_character_touched(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_character_touched(self, f)
            }
            fn on_stop_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_stop_clicked(self, f)
            }
            fn on_message_ok(&self, f: impl Fn(usize) + 'static) {
                $m::CompanionWindow::on_message_ok(self, move |i| f(i.max(0) as usize))
            }
            fn on_language_chosen(&self, f: impl Fn(&Self, String) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_language_chosen(self, move |s| {
                    if let Some(app) = weak.upgrade() {
                        f(&app, s.into());
                    }
                })
            }
            fn on_home_assistant_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_home_assistant_clicked(self, f)
            }
            fn on_suspend_confirmed(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_suspend_confirmed(self, f)
            }
            fn on_volume_key(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_volume_key(self, f)
            }
            fn on_tap(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_tap(f)
            }
            fn on_back_pressed(&self, f: impl Fn() + 'static) {
                self.global::<$m::Feedback>().on_back(f)
            }
            fn on_screenshot_requested(&self, f: impl Fn(&Self) + 'static) {
                let weak = self.as_weak();
                $m::CompanionWindow::on_screenshot_requested(self, move || {
                    if let Some(app) = weak.upgrade() {
                        f(&app);
                    }
                })
            }
            fn on_timer_start(&self, f: impl Fn(u32) + 'static) {
                $m::CompanionWindow::on_timer_start(self, move |m| f(m.max(1) as u32))
            }
            fn on_timer_pause(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_timer_pause(self, move |id| f(id.into()))
            }
            fn on_timer_cancel(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_timer_cancel(self, move |id| f(id.into()))
            }
            fn on_undo_clicked(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_undo_clicked(self, f)
            }
            fn on_alarm_save(&self, f: impl Fn(u8, u8, u8) + 'static) {
                $m::CompanionWindow::on_alarm_save(self, move |h, m, d| {
                    f(
                        h.clamp(0, 23) as u8,
                        m.clamp(0, 59) as u8,
                        d.clamp(0, 127) as u8,
                    )
                })
            }
            fn on_alarm_toggled(&self, f: impl Fn(u32, bool) + 'static) {
                $m::CompanionWindow::on_alarm_toggled(self, move |id, on| f(id.max(0) as u32, on))
            }
            fn on_alarm_delete(&self, f: impl Fn(u32) + 'static) {
                $m::CompanionWindow::on_alarm_delete(self, move |id| f(id.max(0) as u32))
            }
            fn on_snooze(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_snooze(self, f)
            }
            fn on_notice_ok(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_notice_ok(self, f)
            }
            fn on_notice_snooze(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_notice_snooze(self, f)
            }
            fn on_chat_new(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_chat_new(self, f)
            }
            fn on_chat_clear(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_chat_clear(self, f)
            }
            fn on_save_chat_toggled(&self, f: impl Fn(bool) + 'static) {
                $m::CompanionWindow::on_save_chat_toggled(self, f)
            }
            fn on_dnd_duration_changed(&self, f: impl Fn(i32) + 'static) {
                $m::CompanionWindow::on_dnd_duration_changed(self, f)
            }
            fn set_memories(&self, m: &MemoriesView) {
                $m::CompanionWindow::set_brain_present(self, m.present);
                $m::CompanionWindow::set_tile_memories(self, m.tile.as_str().into());
                $m::CompanionWindow::set_tile_reminders(self, m.reminders_tile.as_str().into());
                $m::CompanionWindow::set_memories_status(self, m.status.as_str().into());
                $m::CompanionWindow::set_memories_profile(self, m.profile.as_str().into());
                $m::CompanionWindow::set_memories_notes(self, m.notes.as_str().into());
                let f: Vec<$m::MemoryRow> = m
                    .facts
                    .iter()
                    .map(|(id, t, d)| $m::MemoryRow {
                        id: *id as i32,
                        text: t.into(),
                        date: d.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_memory_rows(self, model!(f));
                let j: Vec<$m::JobRow> = m
                    .jobs
                    .iter()
                    .map(|(id, w, t)| $m::JobRow {
                        id: *id as i32,
                        when: w.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_job_rows(self, model!(j));
                let calendar:Vec<$m::JobRow>=m.calendar_events.iter().map(|(id,when,text)|$m::JobRow {id:*id as i32,when:when.into(),text:text.into()}).collect();
                $m::CompanionWindow::set_calendar_events(self,model!(calendar));
            }
            fn set_shopping(&self, on: bool, items: &[(String, String)], tile: &str) {
                $m::CompanionWindow::set_shopping_on(self, on);
                $m::CompanionWindow::set_tile_shopping(self, tile.into());
                let v: Vec<$m::ShopRow> = items
                    .iter()
                    .map(|(u, t)| $m::ShopRow {
                        uid: u.into(),
                        text: t.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_shop_rows(self, model!(v));
            }
            fn on_memory_delete(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_memory_delete(self, move |id| f(id as i64))
            }
            fn on_memories_forget(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_memories_forget(self, f)
            }
            fn on_job_cancel(&self, f: impl Fn(i64) + 'static) {
                $m::CompanionWindow::on_job_cancel(self, move |id| f(id as i64))
            }
            fn on_shop_done(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_shop_done(self, move |u| f(u.into()))
            }
            fn on_setup_later(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_setup_later(self, f)
            }
            fn set_welcome(&self, title: &str, rows: &[(String, String)]) {
                let v: Vec<$m::WelcomeRow> = rows
                    .iter()
                    .map(|(c, n)| $m::WelcomeRow {
                        code: c.into(),
                        name: n.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_welcome_title(self, title.into());
                $m::CompanionWindow::set_welcome_rows(self, model!(v));
            }
            fn set_find(&self, state: &str, rows: &[(String, String)], line: &str) {
                let v: Vec<$m::FindRow> = rows
                    .iter()
                    .map(|(n, u)| $m::FindRow {
                        name: n.into(),
                        url: u.into(),
                    })
                    .collect();
                $m::CompanionWindow::set_find_state(self, state.into());
                $m::CompanionWindow::set_find_rows(self, model!(v));
                $m::CompanionWindow::set_find_line(self, line.into());
            }
            fn on_find_search(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_find_search(self, f)
            }
            fn on_find_pick(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_find_pick(self, move |u| f(u.into()))
            }
            fn set_ha_page(&self, v: &HaPageView) {
                let rows: Vec<$m::HaRow> = v
                    .rows
                    .iter()
                    .map(|r| $m::HaRow {
                        id: r.id.as_str().into(),
                        label: r.label.as_str().into(),
                        detail: r.detail.as_str().into(),
                        level: r.level,
                        repair: r.repair,
                    })
                    .collect();
                $m::CompanionWindow::set_calendar_repair_visible(self, v.rows.iter().any(|r| r.id == "calendar" && r.repair));
                $m::CompanionWindow::set_ha_rows(self, model!(rows));
                let old = $m::CompanionWindow::get_ha_listening_current(self);
                if old.as_str() != v.listening_mode {
                    $m::CompanionWindow::set_ha_listening_draft(self, v.listening_mode.as_str().into());
                }
                $m::CompanionWindow::set_ha_listening_current(self, v.listening_mode.as_str().into());
                $m::CompanionWindow::set_ha_direct_available(self, v.direct_available);
                $m::CompanionWindow::set_ha_transcript_available(self, v.transcript_available);
                $m::CompanionWindow::set_ha_line(self, v.status.as_str().into());
                $m::CompanionWindow::set_ha_busy(self, v.busy);
                $m::CompanionWindow::set_ha_configured(self, v.configured);
                $m::CompanionWindow::set_ha_done(self, v.done);
            }
            fn set_ha_linked(&self, linked: bool) {
                $m::CompanionWindow::set_ha_linked(self, linked)
            }
            fn on_ha_check(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_check(self, f)
            }
            fn on_ha_listening_apply(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_ha_listening_apply(self, move |mode| f(mode.into()))
            }
            fn on_ha_repair(&self, f: impl Fn(String) + 'static) {
                $m::CompanionWindow::on_ha_repair(self, move |id| f(id.into()))
            }
            fn on_ha_unlink(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_unlink(self, f)
            }
            fn on_ha_ok(&self, f: impl Fn() + 'static) {
                $m::CompanionWindow::on_ha_ok(self, f)
            }
        }
    };
}

impl_screen!(sw);
