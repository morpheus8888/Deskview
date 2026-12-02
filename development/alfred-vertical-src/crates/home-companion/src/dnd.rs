// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Home Assistant owns the automatic audible-alert policy. This module has no
//! display, brightness, camera, music-volume or wake/sleep controls.
use crate::ha::auth;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Existing HA rule for automatic voice alerts. Empty means not configured.
    pub source_entity: String,
    /// The device's effective state, consumed by the announcement dispatcher.
    pub report_entity: String,
}
impl Config {
    pub fn validate(&self) -> bool {
        let entity = |s: &str| {
            s.starts_with("binary_sensor.")
                && s.len() > 14
                && s.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_' || c == b'.')
        };
        (self.source_entity.is_empty() && self.report_entity.is_empty())
            || (entity(&self.source_entity)
                && entity(&self.report_entity)
                && self.source_entity != self.report_entity)
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum ManualDuration {
    FifteenMinutes = 15,
    #[default]
    OneHour = 60,
    NoExpiry = 0,
}

impl ManualDuration {
    pub fn from_minutes(minutes: i64) -> Option<Self> {
        match minutes {
            15 => Some(Self::FifteenMinutes),
            60 => Some(Self::OneHour),
            0 => Some(Self::NoExpiry),
            _ => None,
        }
    }

    fn start(self, on: bool, now: u64) -> ManualOverride {
        let expires_at = (self != Self::NoExpiry).then(|| now + self as u64 * 60);
        ManualOverride { on, expires_at }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualOverride {
    pub on: bool,
    pub expires_at: Option<u64>,
}

impl ManualOverride {
    pub fn state_at(self, now: u64) -> Option<bool> {
        self.expires_at
            .is_none_or(|end| now < end)
            .then_some(self.on)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub configured: bool,
    pub source: Option<bool>,
    pub checked: bool,
    pub follow: bool,
    pub can_set_follow: bool,
    pub manual: Option<bool>,
    pub duration: ManualDuration,
}

impl Snapshot {
    fn automatic_active(self) -> bool {
        self.follow && self.source.unwrap_or(true)
    }

    pub fn active(self) -> bool {
        self.manual.unwrap_or_else(|| self.automatic_active())
    }

    pub fn policy_available(self) -> bool {
        !self.follow || self.source.is_some() || self.manual.is_some()
    }

    pub fn status_key(self) -> &'static str {
        match (self.manual, self.follow, self.source) {
            (Some(true), _, _) => "dnd_manual_on",
            (Some(false), _, _) => "dnd_manual_off",
            (None, false, _) => "cc_off",
            (None, true, Some(true)) => "dnd_auto_on",
            (None, true, Some(false)) => "dnd_auto_off",
            (None, true, None) if !self.checked => "dnd_connecting",
            (None, true, None) => "dnd_unavailable",
        }
    }
}

#[derive(Debug)]
struct State {
    configured: bool,
    source: Option<bool>,
    checked: bool,
    follow: bool,
    scope: Option<String>,
    duration: ManualDuration,
    manual: Option<ManualOverride>,
}

#[derive(Debug, Clone)]
pub struct Handle {
    state: Arc<Mutex<State>>,
    settings: Option<Settings>,
}

impl Default for Handle {
    fn default() -> Self {
        Self::new(false)
    }
}

impl Handle {
    pub fn new(configured: bool) -> Self {
        Self::load(configured, None)
    }

    pub fn load(configured: bool, settings: Option<Settings>) -> Self {
        let (duration, manual) = settings
            .as_ref()
            .map_or_else(Default::default, Settings::dnd_local);
        Self {
            state: Arc::new(Mutex::new(State {
                configured,
                source: None,
                checked: false,
                follow: configured,
                scope: None,
                duration,
                manual,
            })),
            settings,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn view(&self, s: &State, now: u64) -> Snapshot {
        Snapshot {
            configured: s.configured,
            source: s.source,
            checked: s.checked,
            follow: s.follow,
            can_set_follow: s.configured && (s.scope.is_some() || self.settings.is_none()),
            manual: s.manual.and_then(|manual| manual.state_at(now)),
            duration: s.duration,
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.view(&self.lock(), auth::now_secs())
    }

    pub fn active(&self) -> bool {
        self.snapshot().active()
    }

    pub fn observe(&self, source: Option<bool>) {
        let mut s = self.lock();
        s.source = source;
        s.checked = true;
    }

    fn use_scope(&self, scope: Option<String>) {
        let mut s = self.lock();
        if s.scope == scope {
            return;
        }
        s.follow = scope
            .as_deref()
            .zip(self.settings.as_ref())
            .map_or(s.configured, |(scope, settings)| settings.dnd_follow(scope));
        s.scope = scope;
        s.source = None;
        s.checked = false;
    }

    pub fn set_follow(&self, follow: bool) {
        let mut s = self.lock();
        if !self.view(&s, auth::now_secs()).can_set_follow || s.follow == follow {
            return;
        }
        if let Some((scope, settings)) = s.scope.as_deref().zip(self.settings.as_ref()) {
            settings.save_dnd_follow(scope, follow);
        }
        s.follow = follow;
    }

    pub fn set_duration(&self, duration: ManualDuration) {
        let mut s = self.lock();
        if s.duration == duration {
            return;
        }
        if let Some(settings) = &self.settings {
            settings.save_dnd_duration(duration);
        }
        s.duration = duration;
    }

    fn save_override(&self, s: &mut State, manual: Option<ManualOverride>) {
        if s.manual != manual {
            if let Some(settings) = &self.settings {
                settings.save_dnd_override(manual);
            }
            s.manual = manual;
        }
    }

    fn set_manual_at(&self, s: &mut State, on: bool, now: u64) {
        let view = self.view(s, now);
        if view.manual == Some(on) {
            return;
        }
        let manual = (on != view.automatic_active()).then(|| s.duration.start(on, now));
        self.save_override(s, manual);
    }

    pub fn set_manual(&self, on: bool) {
        self.set_manual_at(&mut self.lock(), on, auth::now_secs());
    }

    pub fn toggle_manual(&self) {
        let mut s = self.lock();
        let now = auth::now_secs();
        let view = self.view(&s, now);
        let manual = view
            .manual
            .is_none()
            .then(|| s.duration.start(!view.active(), now));
        self.save_override(&mut s, manual);
    }

    pub fn load_account(&self, url: &str, auth: &auth::Auth, cfg: &Config) {
        self.use_scope(
            auth.credential_scope()
                .map(|credential| account_scope(url, cfg, &credential)),
        );
    }
}

// The settings file only holds a fingerprint. An OAuth access-token refresh
// keeps the same scope; replacing a login or changing the endpoint or IDs resets it.
fn account_scope(url: &str, cfg: &Config, credential: &auth::CredentialScope) -> String {
    let mut fingerprint = DefaultHasher::new();
    (url, &cfg.source_entity, &cfg.report_entity, credential).hash(&mut fingerprint);
    format!("{:016x}", fingerprint.finish())
}

pub fn source_state(v: &Value) -> Option<bool> {
    match v.get("state")?.as_str()? {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}
pub fn report(s: Snapshot, source: &str, now: u64) -> Value {
    json!({"state":if s.active(){"on"}else{"off"},"attributes":{
        "friendly_name":"Do not disturb", "icon":"mdi:bell-sleep",
        "source_entity":source, "source_available":s.source.is_some(),
        "policy_available":s.policy_available(), "follow_home_assistant":s.follow,
        "mode":if s.follow && s.manual.is_none(){"automatic"}else{"manual"},
        "manual_active":s.manual.is_some(),
        "scope":"automatic_audio_alerts", "updated_at":now, "display_affected":false}})
}
/// One bounded request; errors contain no token, origin, response body or announcement text.
fn request(
    url: &str,
    auth: &auth::Auth,
    method: &str,
    entity: &str,
    body: Option<&Value>,
) -> Result<Value, ()> {
    let token = auth.access_token().map_err(|_| ())?;
    request_as(url, &token, method, entity, body)
}

fn request_as(
    url: &str,
    token: &str,
    method: &str,
    entity: &str,
    body: Option<&Value>,
) -> Result<Value, ()> {
    let data = body.map(Value::to_string);
    let response = auth::http(
        url,
        method,
        &format!("/api/states/{entity}"),
        Some(token),
        data.as_ref().map(|s| ("application/json", s.as_bytes())),
        16 << 10,
        Duration::from_secs(5),
    )
    .map_err(|_| ())?;
    if !matches!(response.status, 200 | 201) {
        return Err(());
    }
    serde_json::from_str(&response.body).map_err(|_| ())
}
/// GET-only probe used by local verification, with no changes to Home Assistant.
pub fn probe(url: &str, auth: &auth::Auth, cfg: &Config) -> Result<Option<bool>, ()> {
    if !cfg.validate() || cfg.source_entity.is_empty() {
        return Err(());
    }
    request(url, auth, "GET", &cfg.source_entity, None).map(|v| source_state(&v))
}
pub fn spawn(
    url: String,
    auth: Arc<auth::Auth>,
    cfg: Config,
    handle: Handle,
    stop: fn() -> bool,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    if !cfg.validate() || cfg.source_entity.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid DND entities",
        ));
    }
    std::thread::Builder::new()
        .name("ha-dnd".into())
        .spawn(move || {
            let mut published = None;
            let mut last_publish = Instant::now() - Duration::from_secs(60);
            while !stop() {
                let start = Instant::now();
                handle.load_account(&url, &auth, &cfg);
                match auth.scoped_access_token() {
                    Ok((token, credential)) => {
                        let scope = account_scope(&url, &cfg, &credential);
                        handle.use_scope(Some(scope.clone()));
                        let source = request_as(&url, &token, "GET", &cfg.source_entity, None)
                            .ok()
                            .and_then(|value| source_state(&value));
                        if auth.credential_scope().as_ref() == Some(&credential) {
                            handle.observe(source);
                            let state = handle.snapshot();
                            if published
                                .as_ref()
                                .is_none_or(|(key, last)| key != &scope || *last != state)
                                || last_publish.elapsed() >= Duration::from_secs(15)
                            {
                                let value = report(state, &cfg.source_entity, auth::now_secs());
                                if request_as(
                                    &url,
                                    &token,
                                    "POST",
                                    &cfg.report_entity,
                                    Some(&value),
                                )
                                .is_ok()
                                {
                                    published = Some((scope, state));
                                    last_publish = Instant::now();
                                }
                            }
                        } else {
                            handle.load_account(&url, &auth, &cfg);
                            handle.observe(None);
                            published = None;
                        }
                    }
                    Err(_) => {
                        handle.load_account(&url, &auth, &cfg);
                        handle.observe(None);
                        published = None;
                    }
                }
                while start.elapsed() < Duration::from_secs(5) && !stop() {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            // Retained HA state must not look live when the device is stopped.
            handle.observe(None);
            if let Some((scope, _)) = published
                && let Ok((token, credential)) = auth.scoped_access_token()
                && scope == account_scope(&url, &cfg, &credential)
            {
                let value = report(handle.snapshot(), &cfg.source_entity, auth::now_secs());
                let _ = request_as(&url, &token, "POST", &cfg.report_entity, Some(&value));
            }
        })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manual_override_expires_to_current_ha_state_in_both_directions() {
        let h = Handle::new(true);
        assert_eq!(h.snapshot().status_key(), "dnd_connecting");
        assert!(h.active());
        h.observe(Some(false));
        assert!(!h.active());
        h.set_duration(ManualDuration::FifteenMinutes);
        h.set_manual_at(&mut h.lock(), true, 100);
        h.set_manual_at(&mut h.lock(), true, 200);
        assert_eq!(
            h.lock().manual,
            Some(ManualOverride {
                on: true,
                expires_at: Some(1000)
            })
        );
        h.set_duration(ManualDuration::OneHour);
        assert!(h.view(&h.lock(), 999).active());
        assert!(!h.view(&h.lock(), 1000).active());
        h.observe(Some(true));
        assert!(h.view(&h.lock(), 1000).active());

        h.set_manual_at(&mut h.lock(), false, 1100);
        assert_eq!(
            h.lock().manual,
            Some(ManualOverride {
                on: false,
                expires_at: Some(4700)
            })
        );
        h.observe(Some(false));
        h.observe(Some(true));
        assert!(h.snapshot().follow);
        assert!(!h.view(&h.lock(), 4699).active());
        assert!(
            h.view(&h.lock(), 4700).active(),
            "expiry uses the latest HA value"
        );
        h.observe(Some(false));
        assert!(
            !h.view(&h.lock(), 4700).active(),
            "expiry follows HA even if its value changed"
        );
        h.observe(None);
        assert_eq!(h.snapshot().status_key(), "dnd_unavailable");
        assert!(h.active());
        h.set_follow(false);
        assert!(!h.active());
        assert!(h.snapshot().policy_available());

        h.set_duration(ManualDuration::NoExpiry);
        h.toggle_manual();
        assert_eq!(h.snapshot().manual, Some(true));
        h.set_follow(true);
        assert!(h.active());
        assert_eq!(h.snapshot().manual, Some(true));
        h.toggle_manual();
        assert_eq!(h.snapshot().manual, None);
        assert!(!Handle::default().active());
    }

    #[test]
    fn follow_survives_restart_and_is_isolated_by_server_credential_and_entities() {
        let dir = std::env::temp_dir().join(format!("dnd-account-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = Settings::in_dir(&dir);
        let first = "http://policy.example:8123";
        let second = "http://another.example:8381";
        let cfg = Config {
            source_entity: "binary_sensor.quiet_sparrow".into(),
            report_entity: "binary_sensor.desklamp_2_quiet".into(),
        };
        let other_cfg = Config {
            source_entity: "binary_sensor.audio_gate_710".into(),
            report_entity: "binary_sensor.kiosk_49_policy".into(),
        };
        let token_file = dir.join("token");
        let auth = auth::Auth::new(first, &token_file, &dir);
        let mut linked = auth::Tokens {
            hass_url: first.into(),
            client_id: "http://client.example/".into(),
            access_token: "synthetic-access-A".into(),
            refresh_token: "synthetic-refresh-A".into(),
            expires_at: 0,
        };
        auth::save(auth.auth_file(), &linked).unwrap();
        let h = Handle::load(true, Some(settings.clone()));
        h.load_account(first, &auth, &cfg);
        h.set_follow(false);
        assert!(!h.snapshot().follow);

        linked.access_token = "synthetic-access-B".into();
        auth::save(auth.auth_file(), &linked).unwrap();
        let h = Handle::load(true, Some(settings));
        h.load_account(first, &auth, &cfg);
        assert!(
            !h.snapshot().follow,
            "restart and access-token refresh preserve preference"
        );
        h.observe(Some(false));

        linked.refresh_token = "synthetic-refresh-C".into();
        auth::save(auth.auth_file(), &linked).unwrap();
        h.load_account(first, &auth, &cfg);
        assert!(h.snapshot().follow);
        assert_eq!(
            h.snapshot().source,
            None,
            "a new account has no previous observation"
        );

        std::fs::remove_file(auth.auth_file()).unwrap();
        h.load_account(first, &auth, &cfg);
        assert!(
            !h.snapshot().can_set_follow,
            "unlinked has no account to save"
        );
        std::fs::write(&token_file, "synthetic-token-D").unwrap();
        h.load_account(first, &auth, &cfg);
        h.set_follow(false);
        h.load_account(first, &auth, &other_cfg);
        assert!(h.snapshot().follow);
        let other_auth = auth::Auth::new(second, &token_file, &dir);
        h.load_account(second, &other_auth, &other_cfg);
        assert!(h.snapshot().follow);
        h.load_account(first, &auth, &cfg);
        assert!(!h.snapshot().follow);
        h.load_account(second, &other_auth, &cfg);
        assert!(
            h.snapshot().follow,
            "same IDs and token cannot carry a choice to another server"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ha_http_probe_is_read_only_and_report_is_consumable() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let dir = std::env::temp_dir().join(format!("dnd-http-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let token_file = dir.join("token");
        std::fs::write(&token_file, "test-token").unwrap();
        let auth = auth::Auth::new(&url, &token_file, &dir);
        let server = std::thread::spawn(move || {
            for step in 0..2 {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut data = Vec::new();
                let mut byte = [0; 1];
                while !data.ends_with(b"\r\n\r\n") {
                    socket.read_exact(&mut byte).unwrap();
                    data.push(byte[0]);
                }
                let header = String::from_utf8(data).unwrap();
                let length = header
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                let mut body = vec![0; length];
                socket.read_exact(&mut body).unwrap();
                assert!(header.contains("Bearer test-token"));
                if step == 0 {
                    assert!(header.starts_with("GET /api/states/binary_sensor.voice_policy "));
                } else {
                    assert!(header.starts_with("POST /api/states/binary_sensor.device_dnd "));
                    let v: Value = serde_json::from_slice(&body).unwrap();
                    assert_eq!(v["state"], "on");
                    assert_eq!(v["attributes"]["display_affected"], false);
                }
                let response = r#"{"state":"on"}"#;
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
            }
        });
        let cfg = Config {
            source_entity: "binary_sensor.voice_policy".into(),
            report_entity: "binary_sensor.device_dnd".into(),
        };
        assert_eq!(probe(&url, &auth, &cfg), Ok(Some(true)));
        let h = Handle::new(true);
        h.observe(Some(true));
        assert!(
            request(
                &url,
                &auth,
                "POST",
                &cfg.report_entity,
                Some(&report(h.snapshot(), &cfg.source_entity, 100))
            )
            .is_ok()
        );
        server.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn report_is_fresh_scoped_and_unambiguous() {
        let h = Handle::new(true);
        h.observe(Some(true));
        let v = report(h.snapshot(), "binary_sensor.voice_policy", 123);
        assert_eq!(v["state"], "on");
        assert_eq!(v["attributes"]["updated_at"], 123);
        assert_eq!(v["attributes"]["display_affected"], false);
        h.set_manual(false);
        let combined = report(h.snapshot(), "binary_sensor.voice_policy", 124);
        assert_eq!(combined["attributes"]["follow_home_assistant"], true);
        assert_eq!(combined["attributes"]["manual_active"], true);
        assert_eq!(combined["state"], "off");
        assert_eq!(source_state(&json!({"state":"off"})), Some(false));
        assert_eq!(source_state(&json!({"state":"unknown"})), None);
        assert_eq!(source_state(&json!({"state":false})), None);
        assert!(
            !Config {
                source_entity: "binary_sensor.bad/path".into(),
                report_entity: "binary_sensor.report".into()
            }
            .validate()
        );
    }
}
