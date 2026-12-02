// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Local SSH profiles and an explicit, account-bound opt-in for provider repair.
use super::music::Account;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const SCRIPT: &str = "/opt/home-companion/maintenance/restore-youtube-music-free.sh";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Off,
    Ready,
    Unavailable,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub profiles: Vec<String>,
    pub selected: String,
    pub status: Status,
    pub can_select: bool,
    pub enabled: bool,
    pub guide: super::music_pairing::Guide,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Profile {
    pub(super) destination: String,
    #[serde(default = "default_port")]
    pub(super) port: u16,
    pub(super) key: String,
    pub(super) known_hosts: String,
    pub(super) container: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) account: Option<Account>,
}

#[derive(Deserialize, Serialize)]
struct Selection {
    account: Account,
    profile: String,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
}

fn enabled_by_default() -> bool { true }

#[derive(Deserialize)]
#[serde(untagged)]
enum SavedSelections {
    Current(Vec<Selection>),
    Legacy(Selection),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Probe {
    LocalTools,
    HostKey,
    Credentials,
    Network,
    Container,
}

pub(super) struct Maintenance {
    dir: PathBuf,
    attempted: Option<(Account, Instant)>,
    failed: Option<Account>,
}

fn default_port() -> u16 {
    22
}

pub(super) fn simple(value: &str) -> bool {
    matches!(value.as_bytes().first(), Some(b) if b.is_ascii_alphanumeric())
        && value.len() <= 100
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn compatible_container(saved: &str, expected: &str) -> bool {
    fn slug(name: &str) -> Option<&str> { name.strip_prefix("app_").or_else(|| name.strip_prefix("addon_")) }
    saved == expected || slug(saved).zip(slug(expected)).is_some_and(|(saved, expected)| saved == expected)
}

fn protected(path: &Path, max: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| {
        m.file_type().is_file()
            && m.len() <= max
            && m.mode() & 0o077 == 0
            && m.uid() == unsafe { libc::geteuid() }
    })
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    protected(path, 16384)
        .then(|| serde_json::from_slice(&fs::read(path).ok()?).ok())
        .flatten()
}

impl Maintenance {
    pub fn new(state: &Path) -> Self {
        Self {
            dir: state.join("music-maintenance"),
            attempted: None,
            failed: None,
        }
    }

    fn selections(&self) -> Vec<Selection> {
        match read::<SavedSelections>(&self.dir.join("selected.json")) {
            Some(SavedSelections::Current(rows)) => rows,
            Some(SavedSelections::Legacy(row)) => vec![row],
            None => Vec::new(),
        }
    }

    fn selection(&self, account: &Account) -> Option<Selection> {
        self.selections().into_iter().find(|row| row.account == *account)
    }

    pub fn opted_in(&self) -> bool {
        self.selections().iter().any(|row| row.enabled)
    }

    pub fn selected_name(&self, account: &Account) -> Option<String> {
        self.selection(account).map(|row| row.profile)
    }

    fn profile(&self, name: &str) -> Option<Profile> {
        if !simple(name) {
            return None;
        }
        let profile: Profile = read(&self.dir.join(format!("{name}.ssh.json")))?;
        let (user, host) = profile.destination.split_once('@')?;
        if !simple(user)
            || !simple(host)
            || !simple(&profile.container)
            || profile.port == 0
            || !simple(&profile.key)
            || !simple(&profile.known_hosts)
            || !protected(&self.dir.join(&profile.key), 65536)
            || !protected(&self.dir.join(&profile.known_hosts), 262144)
        {
            return None;
        }
        Some(profile)
    }

    fn profile_for(&self, name: &str, account: Option<&Account>) -> Option<Profile> {
        self.profile(name)
            .filter(|profile| profile.account.is_none() || profile.account.as_ref() == account)
    }

    pub fn view(&self, account: Option<&Account>) -> View {
        let profiles = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter_map(|name| name.strip_suffix(".ssh.json").map(str::to_owned))
            .filter(|name| self.profile_for(name, account).is_some())
            .take(32)
            .collect::<std::collections::BTreeSet<_>>();
        let selection = account.and_then(|account| self.selection(account));
        let enabled = selection.as_ref().is_some_and(|row| row.enabled);
        let selected = selection.map(|s| s.profile).unwrap_or_default();
        let script = Path::new(SCRIPT).is_file();
        let status = if !enabled {
            Status::Off
        } else if !script || self.profile_for(&selected, account).is_none() {
            Status::Unavailable
        } else if self.failed.as_ref() == account {
            Status::Failed
        } else {
            Status::Ready
        };
        View {
            profiles: profiles.into_iter().collect(),
            selected,
            status,
            can_select: account.is_some(),
            enabled,
            guide: Default::default(),
        }
    }

    pub fn remember(&mut self, account: &Account, name: &str) -> io::Result<()> {
        let enabled = self.selection(account).is_some_and(|row| row.enabled);
        self.save_selection(account, name, Path::new(SCRIPT).is_file(), enabled)
    }

    pub fn toggle(&mut self, account: &Account, enabled: bool) -> io::Result<()> {
        let name = if enabled { self.selected_name(account).ok_or(io::ErrorKind::NotFound)? }
            else { String::new() };
        self.save_selection(account, &name, Path::new(SCRIPT).is_file(), enabled)
    }

    pub fn install(&self, account: &Account, container: &str) -> Result<(), Probe> {
        let name = self.selected_name(account).ok_or(Probe::Credentials)?;
        let profile = self.profile_for(&name, Some(account)).ok_or(Probe::Credentials)?;
        if !compatible_container(&profile.container, container) { return Err(Probe::Container); }
        self.run(&profile, false)
    }

    fn save_selection(
        &mut self,
        account: &Account,
        name: &str,
        script_present: bool,
        enabled: bool,
    ) -> io::Result<()> {
        let mut rows = self.selections();
        let saved = rows.iter_mut().find(|row| row.account == *account);
        if name.is_empty() {
            let Some(row) = saved else { return Ok(()); };
            row.enabled = false;
        } else {
            if !script_present || self.profile_for(name, Some(account)).is_none() {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let row = Selection {account: account.clone(), profile: name.into(), enabled};
            if let Some(saved) = saved { *saved = row; }
            else {
                // Keep the private state bounded even when many accounts have been used.
                if rows.len() >= 16 { return Err(io::ErrorKind::StorageFull.into()); }
                rows.push(row);
            }
        }
        let temporary = self.dir.join(format!(".selected-{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&temporary)?;
        let result = (|| {
            serde_json::to_writer(&mut file, &rows)?;
            file.flush()?;
            file.sync_all()?;
            fs::rename(&temporary, self.dir.join("selected.json"))
        })();
        if result.is_err() { let _ = fs::remove_file(&temporary); }
        result?;
        if self.failed.as_ref() == Some(account) { self.failed = None; }
        Ok(())
    }

    pub(super) fn local_tools() -> bool {
        Command::new(SCRIPT).arg("--check-local").stdin(Stdio::null()).stdout(Stdio::null())
            .stderr(Stdio::null()).status().is_ok_and(|status| status.success())
    }

    pub(super) fn directory(&self) -> &Path {
        &self.dir
    }

    pub(super) fn check_profile(&self, name: &str, account: &Account, container: &str) -> Result<(), Probe> {
        let profile = self.profile_for(name, Some(account)).ok_or(Probe::Credentials)?;
        if !compatible_container(&profile.container, container) { return Err(Probe::Container); }
        self.run(&profile, true)
    }

    pub fn repair(
        &mut self,
        account: &Account,
        expected_container: &str,
        still_current: impl FnOnce() -> bool,
    ) -> bool {
        let Some(selection) = self.selection(account).filter(|row| row.enabled) else {
            return false;
        };
        let Some(profile) = self.profile_for(&selection.profile, Some(account)) else {
            return false;
        };
        if self
            .attempted.as_ref()
            .is_some_and(|(owner, at)| owner == account && at.elapsed() < Duration::from_secs(300))
        {
            return false;
        }
        if !compatible_container(&profile.container, expected_container) || !Path::new(SCRIPT).is_file() {
            self.failed = Some(account.clone());
            return false;
        }
        if !still_current() {
            return false;
        }
        self.attempted = Some((account.clone(), Instant::now()));
        let repaired = self.run(&profile, false).is_ok();
        self.failed = (!repaired).then(|| account.clone());
        repaired
    }

    fn run(&self, profile: &Profile, check_only: bool) -> Result<(), Probe> {
        let mut process = match Command::new(SCRIPT)
            .args([&profile.destination, &profile.container])
            .env("ALFRED_MA_SSH_KEY", self.dir.join(&profile.key))
            .env("ALFRED_MA_KNOWN_HOSTS", self.dir.join(&profile.known_hosts))
            .env("ALFRED_MA_SSH_PORT", profile.port.to_string())
            .env("ALFRED_MA_CHECK_ONLY", if check_only { "1" } else { "0" })
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(process) => process,
            Err(_) => return Err(Probe::LocalTools),
        };
        let deadline = Instant::now() + Duration::from_secs(if check_only { 12 } else { 60 });
        while Instant::now() < deadline {
            match process.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(status)) => {
                    let mut details = String::new();
                    if let Some(stderr) = process.stderr.take() { let _ = stderr.take(4096).read_to_string(&mut details); }
                    return Err(probe_failure(status.code(), &details));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(200)),
                Err(_) => break,
            }
        }
        let _ = process.kill();
        let _ = process.wait();
        Err(Probe::Network)
    }

    pub fn source_available(&mut self, account: &Account) {
        if self.failed.as_ref() == Some(account) { self.failed = None; }
    }
}

fn probe_failure(code: Option<i32>, details: &str) -> Probe {
    match code {
        Some(65) => Probe::Container,
        Some(69) => Probe::LocalTools,
        Some(255) if details.contains("Host key verification failed") => Probe::HostKey,
        Some(255) if details.contains("Permission denied") => Probe::Credentials,
        _ => Probe::Network,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_supervisor_rename_keeps_profiles_bound_to_the_same_app_slug() {
        for slug in ["river_music_assistant", "orchard_music_assistant_beta"] {
            let current = format!("app_{slug}");
            let legacy = format!("addon_{slug}");
            assert!(compatible_container(&legacy, &current));
            assert!(compatible_container(&current, &legacy));
            assert!(!compatible_container(&legacy, &format!("{current}_other")));
            assert!(!compatible_container(slug, &current));
        }
        assert_eq!(probe_failure(Some(65), ""), Probe::Container);
        assert_eq!(probe_failure(Some(255), "Host key verification failed."), Probe::HostKey);
        assert_eq!(probe_failure(Some(255), "Permission denied (publickey)."), Probe::Credentials);
        assert_eq!(probe_failure(Some(255), "Connection refused"), Probe::Network);
    }

    #[test]
    fn local_ssh_profiles_are_opt_in_scoped_and_require_private_files() {
        let state = std::env::temp_dir().join(format!("ma-ssh-profile-{}", std::process::id()));
        let mut maintenance = Maintenance::new(&state);
        fs::create_dir_all(&maintenance.dir).unwrap();
        let owner = Account {
            home_assistant: "https://house.example".into(),
            entry: "entry-27".into(),
            user: "user-62".into(),
        };
        let other = Account {
            user: "user-73".into(),
            ..owner.clone()
        };
        let elsewhere = Account {
            home_assistant: "https://other.example".into(),
            ..owner.clone()
        };
        assert!(!maintenance.opted_in());
        for (name, content) in [
            (
                "house.ssh.json",
                r#"{"destination":"owner@docker.example","port":2722,"container":"addon_sample_music_assistant","key":"key_a","known_hosts":"host_a"}"#,
            ),
            ("key_a", "test data"),
            ("host_a", "test data"),
        ] {
            fs::write(maintenance.dir.join(name), content).unwrap();
            fs::set_permissions(
                maintenance.dir.join(name),
                fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let profile = maintenance.profile("house").unwrap();
        assert_eq!(profile.port, 2722);
        assert!(maintenance.profile("../house").is_none());
        assert!(maintenance.save_selection(&owner, "house", false, true).is_err());
        maintenance.save_selection(&owner, "house", true, true).unwrap();
        // Read the old single-account format as well as the current scoped list.
        fs::write(maintenance.dir.join("selected.json"), serde_json::to_vec(&serde_json::json!({
            "account": owner, "profile": "house"
        })).unwrap()).unwrap();
        let mut restarted = Maintenance::new(&state);
        assert_eq!(restarted.view(Some(&owner)).selected, "house");
        assert!(restarted.selection(&other).is_none());
        assert!(restarted.selection(&elsewhere).is_none());
        assert!(!restarted.repair(&other, &profile.container, || panic!("different account")));
        fs::set_permissions(
            restarted.dir.join("key_a"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert_eq!(restarted.view(Some(&owner)).status, Status::Unavailable);
        restarted.save_selection(&owner, "", true, false).unwrap();
        assert!(!restarted.opted_in());
        assert_eq!(restarted.view(Some(&owner)).selected, "house");
        assert!(!restarted.view(Some(&owner)).enabled);
        fs::set_permissions(restarted.dir.join("key_a"), fs::Permissions::from_mode(0o600)).unwrap();
        restarted.save_selection(&elsewhere, "house", true, true).unwrap();
        let restarted = Maintenance::new(&state);
        assert!(restarted.view(Some(&elsewhere)).enabled);
        assert!(!restarted.view(Some(&owner)).enabled);
        assert!(restarted.view(Some(&other)).selected.is_empty());
        fs::remove_dir_all(state).unwrap();
    }
}
