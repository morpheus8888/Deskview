// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Guided SSH enrollment using the authenticated Home Assistant Supervisor.
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use super::{
    auth,
    music::Account,
    music_maintenance::{Maintenance, Probe, Profile, simple},
    setup::{Api, HaApi},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    SignIn,
    NoApp,
    NoPort,
    NoDocker,
    MultipleApps,
    NoPlayer,
    LocalTools,
    Options,
    StartApp,
    HostKey,
    Network,
    KeyRejected,
    Container,
    Storage,
    Installed,
    InstallUnavailable,
    InstallFailed,
    Busy,
    Cleanup,
    Unsupported,
    Confirm,
    Paired,
}

impl From<Probe> for Step {
    fn from(value: Probe) -> Self {
        match value {
            Probe::LocalTools => Self::LocalTools,
            Probe::HostKey => Self::HostKey,
            Probe::Credentials => Self::KeyRejected,
            Probe::Network => Self::Network,
            Probe::Container => Self::Container,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Guide {
    pub step: Step,
    pub link: String,
    pub(super) owner: Option<Account>,
    pub(super) target: Option<Addon>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Addon {
    slug: String,
    host: String,
    port: u16,
    username: String,
    container: String,
    running: bool,
}

fn supervisor(api: &mut impl Api, path: &str, method: &str, data: Value) -> Option<Value> {
    api.ws(json!({"type":"supervisor/api","endpoint":path,"method":method,"data":data,"timeout":24}))
        .ok()
}

fn app_options(api: &mut impl Api, slug: &str) -> Option<Value> {
    let info = supervisor(api, &format!("/addons/{slug}/info"), "get", json!({}))?;
    let options = info.get("options")?.clone();
    (options["ssh"]["authorized_keys"].is_array() && options["init_commands"].is_array())
        .then_some(options)
}

fn store_options(api: &mut impl Api, slug: &str, options: Value) -> Option<()> {
    supervisor(
        api,
        &format!("/addons/{slug}/options"),
        "post",
        json!({"options":options}),
    )
    .map(|_| ())
}

fn discover(
    api: &mut impl Api,
    host: String,
    container: Option<String>,
) -> Result<Addon, (Step, Option<String>)> {
    let has_admin = api
        .ws(json!({"type":"auth/current_user"}))
        .ok()
        .is_some_and(|reply| reply["is_admin"] == true);
    if !has_admin {
        return Err((Step::SignIn, None));
    }
    let Some(container) = container.filter(|value| simple(value)) else {
        return Err((Step::Unsupported, None));
    };
    let result = supervisor(api, "/addons", "get", json!({})).ok_or((Step::Unsupported, None))?;
    let apps = result["addons"]
        .as_array()
        .ok_or((Step::Unsupported, None))?;
    let candidates = apps
        .iter()
        .filter_map(|row| row["slug"].as_str())
        .filter(|slug| simple(slug) && slug.ends_with("_ssh"))
        .filter_map(|slug| supervisor(api, &format!("/addons/{slug}/info"), "get", json!({})))
        .filter(|info| {
            matches!(
                info["url"].as_str(),
                Some(
                    "https://github.com/hassio-addons/app-ssh"
                        | "https://github.com/hassio-addons/addon-ssh"
                )
            )
        })
        .collect::<Vec<_>>();
    let [info] = candidates.as_slice() else {
        return Err((if candidates.is_empty() { Step::NoApp } else { Step::MultipleApps }, None));
    };
    let slug = info["slug"]
        .as_str()
        .filter(|v| simple(v))
        .ok_or((Step::Unsupported, None))?;
    let app = Some(slug.to_owned());
    if info["docker_api"] != true || info["protected"] != false {
        return Err((Step::NoDocker, app));
    }
    let port = info["network"]["22/tcp"]
        .as_u64()
        .and_then(|n| u16::try_from(n).ok())
        .filter(|p| *p > 0)
        .ok_or((Step::NoPort, app.clone()))?;
    let username = info["options"]["ssh"]["username"]
        .as_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    if !simple(&username) { return Err((Step::Options, app)); }
    if !simple(&host) {
        return Err((Step::Unsupported, None));
    }
    Ok(Addon {
        slug: slug.into(),
        host,
        port,
        username,
        container,
        running: info["state"] == "started",
    })
}

fn key_fields(line: &str) -> Option<&str> {
    let mut fields = line.split_ascii_whitespace();
    if fields.next()? != "ssh-ed25519" {
        return None;
    }
    fields.next().filter(|key| {
        key.starts_with("AAAAC3NzaC1lZDI1NTE5AAAA")
            && key.len() == 68
            && key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
    })
}

fn host_key(log: &str, marker: &str) -> Option<String> {
    let mut keys = log
        .lines()
        .filter_map(|line| line.split_once(marker).map(|(_, rest)| rest))
        .filter_map(key_fields);
    let first = keys.next()?;
    keys.all(|key| key == first)
        .then(|| format!("ssh-ed25519 {first}"))
}

fn remove_own(options: &mut Value, key: &str, command: &str, remove_key: bool) -> Option<()> {
    options["init_commands"]
        .as_array_mut()?
        .retain(|item| item != command);
    if remove_key {
        options["ssh"]["authorized_keys"]
            .as_array_mut()?
            .retain(|item| item != key);
    }
    Some(())
}

fn write_secret(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

fn enroll(
    api: &mut impl Api,
    token: &str,
    account: &Account,
    addon: &Addon,
    maintenance: &mut Maintenance,
    still_current: impl Fn() -> bool,
) -> Result<(), Step> {
    let mut entropy = [0u8; 12];
    fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut entropy)).map_err(|_| Step::Storage)?;
    let name = format!(
        "alfred-{}",
        entropy.map(|byte| format!("{byte:02x}")).join("")
    );
    let dir = maintenance.directory().to_path_buf();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|_| Step::Storage)?;
    let key_name = format!("{name}.key");
    let host_name = format!("{name}.hosts");
    let profile_path = dir.join(format!("{name}.ssh.json"));
    let key_path = dir.join(&key_name);
    let public_path = key_path.with_extension("key.pub");
    let host_path = dir.join(&host_name);
    let mut registered = None;
    let result = (|| {
        let generated = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", &name, "-f"])
            .arg(&key_path).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
            .status().map_err(|_| Step::LocalTools)?;
        if !generated.success() { return Err(Step::Storage); }
        let public = fs::read_to_string(&public_path).map_err(|_| Step::Storage)?;
        let key = public.trim();
        key_fields(key).ok_or(Step::Storage)?;
        let marker = format!("ALFRED-HOST-{name} ");
        let command = format!("printf '%s' '{marker}'; cat /data/ssh_host_ed25519_key.pub");
        let mut options = app_options(api, &addon.slug).ok_or(Step::Options)?;
        options["ssh"]["authorized_keys"].as_array_mut().ok_or(Step::Options)?.push(json!(key));
        options["init_commands"].as_array_mut().ok_or(Step::Options)?.push(json!(command));
        if !still_current() { return Err(Step::SignIn); }
        registered = Some((key.to_owned(), command.clone()));
        store_options(api, &addon.slug, options).ok_or(Step::Options)?;
        let action = if addon.running { "restart" } else { "start" };
        supervisor(api, &format!("/addons/{}/{}", addon.slug, action), "post", json!({}))
            .ok_or(Step::StartApp)?;
        let path = format!("/api/hassio/addons/{}/logs?lines=160", addon.slug);
        let until = Instant::now() + Duration::from_secs(18);
        let verified = loop {
            if !still_current() { return Err(Step::SignIn); }
            if let Ok(reply) = auth::http(
                &account.home_assistant, "GET", &path, Some(token), None,
                256 << 10, Duration::from_secs(4),
            ) && reply.status == 200 && let Some(key) = host_key(&reply.body, &marker) {
                break key;
            }
            if Instant::now() >= until { return Err(Step::HostKey); }
            std::thread::sleep(Duration::from_millis(450));
        };
        let host = if addon.port == 22 { addon.host.clone() } else { format!("[{}]:{}", addon.host, addon.port) };
        write_secret(&host_path, format!("{host} {verified}\n").as_bytes()).map_err(|_| Step::Storage)?;
        let profile = Profile {
            destination: format!("{}@{}", addon.username, addon.host),
            port: addon.port, container: addon.container.clone(),
            key: key_name, known_hosts: host_name, account: Some(account.clone()),
        };
        write_secret(&profile_path, &serde_json::to_vec(&profile).map_err(|_| Step::Storage)?)
            .map_err(|_| Step::Storage)?;
        if !still_current() { return Err(Step::SignIn); }
        maintenance.check_profile(&name, account, &addon.container).map_err(Step::from)?;
        let mut options = app_options(api, &addon.slug).ok_or(Step::Options)?;
        remove_own(&mut options, key, &command, false).ok_or(Step::Options)?;
        store_options(api, &addon.slug, options).ok_or(Step::Options)?;
        if !still_current() { return Err(Step::SignIn); }
        maintenance.remember(account, &name).map_err(|_| Step::Storage)
    })();
    let _ = fs::remove_file(public_path);
    if result.is_err() {
        let mut cleaned = true;
        if let Some((key, command)) = registered {
            cleaned = (|| {
                let mut options = app_options(api, &addon.slug)?;
                let changed = options["ssh"]["authorized_keys"].as_array()?.iter().any(|row| row == &key)
                    || options["init_commands"].as_array()?.iter().any(|row| row == &command);
                if !changed { return Some(()); }
                remove_own(&mut options, &key, &command, true)?;
                store_options(api, &addon.slug, options)?;
                supervisor(api, &format!("/addons/{}/{}", addon.slug,
                    if addon.running { "restart" } else { "stop" }), "post", json!({}))?;
                Some(())
            })().is_some();
        }
        for path in [profile_path, key_path, host_path] { let _ = fs::remove_file(path); }
        if !cleaned { return Err(Step::Cleanup); }
    }
    result
}

pub(super) fn guide(
    account: &Account,
    token: &str,
    container: Option<String>,
    maintenance: &mut Maintenance,
    confirmed: Option<&Guide>,
    still_current: impl Fn() -> bool,
) -> Guide {
    let base = account.home_assistant.trim_end_matches('/');
    let link = |suffix: &str| format!("{base}{suffix}");
    let Ok(endpoint) = super::endpoint(base) else {
        return Guide {
            step: Step::Unsupported,
            ..Default::default()
        };
    };
    let Ok(mut api) = HaApi::connect(base, token) else {
        return Guide {
            step: Step::SignIn,
            link: link("/config"),
            ..Default::default()
        };
    };
    let addon = match discover(&mut api, endpoint.host, container) {
        Ok(addon) => addon,
        Err((step, app)) => {
            let link = match (step, app) {
                (Step::NoApp, _) => link("/hassio/store"),
                (Step::SignIn, _) => link("/profile"),
                (Step::NoDocker, Some(slug)) => link(&format!("/hassio/addon/{slug}/info")),
                (_, Some(slug)) => link(&format!("/hassio/addon/{slug}/config")),
                _ => String::new(),
            };
            return Guide {
                step,
                link,
                ..Default::default()
            };
        }
    };
    if !Maintenance::local_tools() {
        return Guide {step: Step::LocalTools, ..Default::default()};
    }
    if !confirmed.is_some_and(|previous| previous.owner.as_ref() == Some(account)
        && previous.target.as_ref() == Some(&addon)) {
        return Guide {step: Step::Confirm, owner: Some(account.clone()), target: Some(addon),
            ..Default::default()};
    }
    let step = enroll(&mut api, token, account, &addon, maintenance, still_current)
        .map_or_else(|error| error, |()| Step::Paired);
    Guide {step, owner: Some(account.clone()),
        link: if matches!(step, Step::StartApp | Step::Options | Step::HostKey | Step::Cleanup | Step::Container | Step::Network | Step::KeyRejected) {
            link(&format!("/hassio/addon/{}/info", addon.slug))
        } else { String::new() },
        ..Default::default()}

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_discovery_checks_permissions_and_uses_each_installation_network() {
        struct Ha {
            admin: bool,
            slug: String,
            port: u16,
            protected: bool,
        }
        impl Api for Ha {
            fn ws(&mut self, msg: Value) -> Result<Value, String> {
                if msg["type"] == "auth/current_user" {
                    return Ok(json!({"is_admin":self.admin}));
                }
                assert_eq!(msg["method"], "get", "discovery only reads the server");
                if msg["endpoint"] == "/addons" {
                    return Ok(json!({"addons":[{"slug":self.slug}]}));
                }
                assert_eq!(msg["endpoint"], format!("/addons/{}/info", self.slug));
                Ok(
                    json!({"slug":self.slug,"url":"https://github.com/hassio-addons/app-ssh",
                    "docker_api":true,"protected":self.protected,"state":"started","network":{"22/tcp":self.port},
                    "options":{"ssh":{"username":"Admin"}}}),
                )
            }
            fn rest(&mut self, _: &str, _: &str, _: Option<Value>) -> Result<(u16, Value), String> {
                panic!("discovery uses the authenticated WebSocket")
            }
        }
        for (host, slug, container, port) in [
            (
                "ridge.example",
                "sample_ridge_ssh",
                "addon_ridge_player",
                3288,
            ),
            ("bay.example", "sample_bay_ssh", "addon_bay_player", 4127),
        ] {
            let mut api = Ha {
                admin: true,
                slug: slug.into(),
                port,
                protected: false,
            };
            let check = |api: &mut Ha| discover(api, host.into(), Some(container.into()));
            let result = check(&mut api).unwrap();
            assert_eq!(
                (
                    result.host.as_str(),
                    result.slug.as_str(),
                    result.container.as_str(),
                    result.port
                ),
                (host, slug, container, port)
            );
            api.port = 0;
            assert!(matches!(check(&mut api), Err((Step::NoPort, _))));
            api.protected = true;
            assert!(matches!(check(&mut api), Err((Step::NoDocker, _))));
            api.admin = false;
            assert!(matches!(check(&mut api), Err((Step::SignIn, _))));
        }
    }

    #[test]
    fn pairing_extracts_only_the_marked_host_key_and_keeps_existing_settings() {
        let key = format!(
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA{} host",
            "A".repeat(44)
        );
        let marker = "ALFRED-HOST-example ";
        assert!(host_key(&format!("unrelated {key}"), marker).is_none());
        assert!(host_key(&format!("notice {marker}{key}"), marker).is_some());
        for owner in ["orchard", "coast"] {
            let mut options = json!({"ssh":{"authorized_keys":[owner,&key],"port":4356},
                "init_commands":["echo hello","paired"],"zsh":false});
            remove_own(&mut options, &key, "paired", true).unwrap();
            assert_eq!(
                options,
                json!({"ssh":{"authorized_keys":[owner],"port":4356},
                "init_commands":["echo hello"],"zsh":false})
            );
        }
    }
}
