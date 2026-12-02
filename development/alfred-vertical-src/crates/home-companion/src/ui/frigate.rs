// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Local Frigate preferences, read-only HA discovery and bounded RTSP diagnostics.
//! Credentials stay out of the view, logs and command lines. No extra dependencies.
use super::camera::CameraCfg;
use crate::ha::{
    auth::Auth,
    setup::{Api, HaApi},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver},
};
use std::time::Duration;

pub type HaConnection = (String, Arc<Auth>);
#[derive(Clone, Default)]
pub struct View {
    pub status: String,
    pub diagnostic: String,
    pub badge: i32,
    pub address: String,
    pub editing: String,
    pub candidates: Vec<String>,
    pub busy: bool,
    pub enabled: bool,
    pub configured: bool,
    pub fps: i32,
    pub latency: i32,
    pub italian: bool,
    pub qr_url: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    url: String,
    #[serde(default)]
    url_file: String,
    enabled: bool,
    max_fps: u32,
    latency_ms: u32,
}
#[derive(Clone)]
struct Candidate {
    label: String,
    url: String,
}
enum Reply {
    Found(Result<Vec<Candidate>, &'static str>),
    Checked(&'static str),
}
pub struct Frigate {
    pub view: View,
    cfg: CameraCfg,
    path: Option<PathBuf>,
    ha: Option<HaConnection>,
    candidates: Vec<Candidate>,
    incoming: Option<Receiver<Reply>>,
    draft: String,
    changed: bool,
    checked: Option<&'static str>,
    last_check: Option<std::time::Instant>,
    pub qr: Option<super::frigate_link::Link>,
    qr_incoming: Option<Receiver<Result<super::frigate_link::Link, ()>>>,
}
impl Frigate {
    pub fn new(
        mut cfg: CameraCfg,
        state_dir: Option<&Path>,
        ha: Option<HaConnection>,
        italian: bool,
    ) -> Self {
        let path = state_dir.map(|p| p.join("frigate.json"));
        if let Some(saved) = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|v| serde_json::from_slice::<Saved>(&v).ok())
        {
            let mut restored = cfg.clone();
            restored.url = saved.url;
            restored.url_file = saved.url_file;
            restored.enabled = saved.enabled;
            restored.max_fps = saved.max_fps;
            restored.latency_ms = saved.latency_ms;
            if restored.validate().is_ok() {
                cfg = restored;
            }
        }
        let mut this = Self {
            view: View {
                italian,
                ..Default::default()
            },
            cfg,
            path,
            ha,
            candidates: Vec::new(),
            incoming: None,
            draft: String::new(),
            changed: false,
            checked: None,
            last_check: None,
            qr: None,
            qr_incoming: None,
        };
        this.refresh();
        this.status(
            "Configura il flusso Birdseye o una singola telecamera.",
            "Set up Birdseye or an individual camera stream.",
        );
        this
    }
    fn status(&mut self, it: &str, en: &str) {
        self.view.status = if self.view.italian { it } else { en }.into();
    }
    pub fn config(&self) -> CameraCfg {
        self.cfg.clone()
    }
    pub fn take_config(&mut self) -> Option<CameraCfg> {
        if std::mem::take(&mut self.changed) {
            Some(self.config())
        } else {
            None
        }
    }
    fn refresh_health(&mut self) {
        let (level, it, en) = if !self.cfg.enabled {
            (0, "Video disattivato", "Video disabled")
        } else if self.cfg.stream_url().is_err() {
            (1, "Configura un indirizzo video nelle Impostazioni.", "Configure a video address in Settings.")
        } else { match self.checked {
            Some("ok") => (0, "Flusso RTSP raggiungibile. Anteprima verifica anche le immagini.", "RTSP stream reachable. Preview also checks video decoding."),
            Some("auth") => (1, "Autenticazione RTSP richiesta: verifica le credenziali nelle Impostazioni o prova Anteprima.", "RTSP authentication required: check credentials in Settings or try Preview."),
            Some("tls") => (1, "Usa Anteprima per verificare il flusso RTSPS cifrato.", "Use Preview to verify the encrypted RTSPS stream."),
            Some("missing") => (2, "Flusso non trovato: controlla il nome nelle Impostazioni.", "Stream not found: check its name in Settings."),
            Some(_) => (2, "Flusso non raggiungibile: controlla rete, host e porta RTSP.", "Stream unreachable: check the network, host and RTSP port."),
            None => (1, "Collegamento video da verificare", "Video connection not checked"),
        }};
        self.view.badge = level;
        self.view.diagnostic = if self.view.italian { it } else { en }.into();
    }
    pub fn check_if_due(&mut self) -> bool {
        if self.cfg.enabled && self.cfg.stream_url().is_ok() && !self.view.busy
            && self.view.editing.is_empty() && self.qr.is_none()
            && self.last_check.is_none_or(|at| at.elapsed() >= Duration::from_secs(60)) {
            self.action("check", 0);
            return true;
        }
        false
    }
    fn refresh(&mut self) {
        self.refresh_health();
        self.view.address = self
            .cfg
            .stream_url()
            .map(|s| redact(&s))
            .unwrap_or_else(|_| {
                if self.view.italian {
                    "Nessun indirizzo configurato"
                } else {
                    "No address configured"
                }
                .into()
            });
        self.view.configured = self.cfg.stream_url().is_ok();
        self.view.enabled = self.cfg.enabled;
        self.view.fps = self.cfg.max_fps as i32;
        self.view.latency = self.cfg.latency_ms as i32;
    }
    fn save(&mut self, cfg: CameraCfg) -> bool {
        if cfg.validate().is_err() {
            self.status(
                "Indirizzo non valido: usa rtsp:// o rtsps:// con host e flusso.",
                "Invalid address: use rtsp:// or rtsps:// with a host and stream.",
            );
            return false;
        }
        let result = (|| -> std::io::Result<()> {
            let path = self
                .path
                .as_ref()
                .ok_or_else(|| std::io::Error::other("no state directory"))?;
            let saved = Saved {
                url: cfg.url.clone(),
                url_file: cfg.url_file.clone(),
                enabled: cfg.enabled,
                max_fps: cfg.max_fps,
                latency_ms: cfg.latency_ms,
            };
            std::fs::create_dir_all(path.parent().unwrap())?;
            let tmp = path.with_extension("json.new");
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            serde_json::to_writer(&mut file, &saved)?;
            file.sync_all()?;
            std::fs::rename(tmp, path)
        })();
        if result.is_err() {
            self.status(
                "Impossibile salvare. Le impostazioni precedenti restano attive.",
                "Could not save. Previous settings remain active.",
            );
            return false;
        }
        self.checked = None;
        self.last_check = None;
        self.cfg = cfg;
        self.changed = true;
        self.refresh();
        self.status(
            "Impostazioni salvate. Apri Anteprima per vedere il video.",
            "Settings saved. Open Preview to view the video.",
        );
        true
    }
    pub fn submit(&mut self, address: &str) -> bool {
        let Ok(url) = normalize(address) else {
            self.status(
                "Inserisci un host, un indirizzo Frigate o un URL RTSP completo.",
                "Enter a host, a Frigate address or a complete RTSP URL.",
            );
            return false;
        };
        let mut cfg = self.cfg.clone();
        cfg.url = url;
        cfg.url_file.clear();
        if !self.save(cfg) {
            return false;
        }
        self.draft.clear();
        self.view.editing.clear();
        true
    }
    pub fn edit(&mut self, key: &str) {
        if self.view.busy || self.view.editing.is_empty() {
            return;
        }
        match key {
            "clear" => self.draft.clear(),
            "backspace" => {
                self.draft.pop();
            }
            s if s.chars().count() == 1
                && s.is_ascii()
                && !s.chars().any(char::is_control)
                && self.draft.len() < 2048 =>
            {
                self.draft.push_str(s)
            }
            _ => {}
        }
        self.view.address = redact(&self.draft);
    }
    pub fn action(&mut self, action: &str, index: i32) {
        if action == "cancel" {
            self.draft.clear();
            self.view.editing.clear();
            self.refresh();
            return;
        }
        if self.view.busy {
            return;
        }
        match action {
            "edit" => {
                self.draft = self.cfg.stream_url().unwrap_or_default();
                self.view.editing = "address".into();
                self.view.address = redact(&self.draft);
            }
            "save" => {
                let draft = self.draft.clone();
                self.submit(&draft);
            }
            "enabled" | "fps" | "latency" => {
                let mut cfg = self.cfg.clone();
                match action {
                    "enabled" => cfg.enabled = !cfg.enabled,
                    "fps" => cfg.max_fps = index.clamp(1, 30) as u32,
                    _ => cfg.latency_ms = index.clamp(50, 2000) as u32,
                }
                self.save(cfg);
            }
            "select" => {
                if let Some(c) = usize::try_from(index)
                    .ok()
                    .and_then(|i| self.candidates.get(i))
                {
                    let url = c.url.clone();
                    self.submit(&url);
                }
            }
            "discover" => {
                let Some((url, auth)) = self.ha.clone() else {
                    self.status(
                        "Collega prima Home Assistant con il suo QR, poi riprova.",
                        "Link Home Assistant using its QR first, then retry.",
                    );
                    return;
                };
                self.candidates.clear();
                self.view.candidates.clear();
                let (tx, rx) = mpsc::sync_channel(1);
                self.incoming = Some(rx);
                self.view.busy = true;
                self.status(
                    "Cerco Frigate in Home Assistant…",
                    "Looking for Frigate in Home Assistant…",
                );
                std::thread::spawn(move || {
                    let _ = tx.send(Reply::Found(discover(&url, &auth)));
                });
            }
            "check" => {
                self.last_check = Some(std::time::Instant::now());
                let Ok(url) = self.cfg.stream_url() else {
                    self.status(
                        "Configura prima un indirizzo video.",
                        "Configure a video address first.",
                    );
                    return;
                };
                let (tx, rx) = mpsc::sync_channel(1);
                self.incoming = Some(rx);
                self.view.busy = true;
                self.status("Verifico il flusso RTSP…", "Checking the RTSP stream…");
                std::thread::spawn(move || {
                    let _ = tx.send(Reply::Checked(probe(&url)));
                });
            }
            _ => {}
        }
    }
    pub fn start_link(&mut self, route: Option<String>, port: u16) {
        if self.view.busy || self.qr.is_some() {
            return;
        }
        self.view.busy = true;
        self.status(
            "Preparo il collegamento dal telefono…",
            "Preparing phone setup…",
        );
        let (tx, rx) = mpsc::sync_channel(1);
        self.qr_incoming = Some(rx);
        let italian = self.view.italian;
        std::thread::spawn(move || {
            let _ = tx.send(super::frigate_link::Link::start(
                route.as_deref(),
                port,
                italian,
            ));
        });
    }
    pub fn close(&mut self) {
        self.qr_incoming = None;
        self.view.busy = self.incoming.is_some();
        self.qr = None;
        self.view.qr_url.clear();
        self.draft.clear();
        self.view.editing.clear();
        self.refresh();
    }
    pub fn poll(&mut self) -> bool {
        if let Some(rx) = self.qr_incoming.as_ref() {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(mpsc::TryRecvError::Disconnected) => Err(()),
            };
            self.qr_incoming = None;
            self.view.busy = false;
            match result {
                Ok(link) => {
                    self.view.qr_url = link.url.clone(); self.qr = Some(link);
                    self.status("Scansiona il QR per configurare Frigate dal telefono.", "Scan the QR to set up Frigate from your phone.");
                }
                Err(()) => self.status("QR non disponibile. Controlla la rete o riprova tra qualche secondo; puoi inserire l'indirizzo qui.", "QR unavailable. Check the network or retry in a few seconds; you can enter the address here."),
            }
            return true;
        }
        let result = match self.incoming.as_ref().map(Receiver::try_recv) {
            Some(Ok(r)) => r,
            Some(Err(mpsc::TryRecvError::Disconnected)) => Reply::Checked("connection"),
            _ => return false,
        };
        self.incoming = None;
        self.view.busy = false;
        if let Reply::Checked(code) = &result { self.checked = Some(*code); }
        self.refresh_health();
        match result {
            Reply::Found(Ok(rows)) if !rows.is_empty()=> {
                self.view.candidates=rows.iter().map(|c|c.label.clone()).collect();self.candidates=rows;
                self.status("Frigate trovato. Scegli un indirizzo proposto, poi usa Verifica. La porta RTSP deve essere esposta sulla rete.", "Frigate found. Choose a proposed address, then Check. The RTSP port must be exposed on the network.");
            }
            Reply::Found(Ok(_))=>self.status("Nessun dispositivo Frigate trovato. Collega l'integrazione Frigate in Home Assistant oppure inserisci l'indirizzo manualmente.", "No Frigate devices found. The app alone may not be enough: add the Frigate integration in Home Assistant or enter an address."),
            Reply::Found(Err("login"))=>self.status("Accesso a Home Assistant assente o scaduto. Collegalo nuovamente.", "Home Assistant login is missing or expired. Link it again."),
            Reply::Found(Err(_))=>self.status("Ricerca non riuscita. Controlla Home Assistant e i permessi dell'utente; puoi inserire l'indirizzo manualmente.", "Discovery failed. Check Home Assistant and user permissions; you can enter the address manually."),
            Reply::Checked("ok")=>self.status("Il server RTSP riconosce il flusso. Apri Anteprima per verificare le immagini.", "The RTSP server recognizes the stream. Open Preview to check the images."),
            Reply::Checked("auth")=>self.status("Il server richiede autenticazione RTSP. Verifica le credenziali nell'indirizzo e usa Anteprima per provarle.", "The server requires RTSP authentication. Check the credentials in the address and use Preview to test them."),
            Reply::Checked("missing")=>self.status("Flusso non trovato. Controlla il nome o abilita Birdseye restream su Frigate.", "Stream not found. Check the name or enable Birdseye restream in Frigate."),
            Reply::Checked("tls")=>self.status("La verifica RTSPS richiede l'anteprima video. Apri Anteprima per provare il collegamento cifrato.", "RTSPS checking requires video preview. Open Preview to try the encrypted connection."),
            _=>self.status("Flusso non raggiungibile. Controlla host, porta RTSP e rete. Nell'app Frigate di Home Assistant la porta 8554 va esposta.", "Stream unreachable. Check the host, RTSP port and network. The Home Assistant Frigate app must expose port 8554."),
        }
        true
    }
}

/// The one URL parser used by both native and phone setup. HTTP addresses identify
/// the Frigate host; they are never mistaken for a playable stream.
pub fn normalize(input: &str) -> Result<String, ()> {
    let input = input.trim();
    if input.is_empty()
        || input.len() > 2048
        || input.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(());
    }
    if input.starts_with("rtsp://") || input.starts_with("rtsps://") {
        let (_, rest) = input.split_once("://").ok_or(())?;
        let authority = rest.split('/').next().ok_or(())?;
        parse_authority(authority.rsplit('@').next().ok_or(())?, 554)?;
        if !rest.contains('/') || rest.ends_with('/') {
            return Err(());
        }
        return Ok(input.into());
    }
    let http = input.starts_with("http://") || input.starts_with("https://");
    let rest = if http {
        input.split_once("://").ok_or(())?.1
    } else {
        input
    };
    if rest.contains("://") || rest.contains('@') || rest.contains(['?', '#']) {
        return Err(());
    }
    let authority = rest.split('/').next().ok_or(())?;
    let (host, port) = parse_authority(authority, 8554)?;
    let path = rest
        .split_once('/')
        .map(|(_, p)| p.trim_matches('/'))
        .unwrap_or("");
    let stream = if http || path.is_empty() {
        "birdseye"
    } else {
        path
    };
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host
    };
    Ok(format!(
        "rtsp://{host}:{}/{stream}",
        if http { 8554 } else { port }
    ))
}
fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), ()> {
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, suffix) = rest.split_once(']').ok_or(())?;
        host.parse::<std::net::Ipv6Addr>().map_err(|_| ())?;
        (
            host,
            if suffix.is_empty() {
                default_port
            } else {
                suffix
                    .strip_prefix(':')
                    .ok_or(())?
                    .parse()
                    .map_err(|_| ())?
            },
        )
    } else {
        let (host, port) = if let Some((h, p)) = authority.split_once(':') {
            (h, p.parse().map_err(|_| ())?)
        } else {
            (authority, default_port)
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-_".contains(&c))
        {
            return Err(());
        }
        (host, port)
    };
    if port == 0 {
        return Err(());
    }
    Ok((host.into(), port))
}
pub fn redact(url: &str) -> String {
    let clean = url.split(['?', '#']).next().unwrap_or(url);
    let suffix = if clean.len() != url.len() {
        "?••••"
    } else {
        ""
    };
    let Some((scheme, rest)) = clean.split_once("://") else {
        return format!("{clean}{suffix}");
    };
    let end = rest.find('/').unwrap_or(rest.len());
    if let Some(at) = rest[..end].rfind('@') {
        format!("{scheme}://••••@{}{suffix}", &rest[at + 1..])
    } else {
        format!("{clean}{suffix}")
    }
}
fn candidates(devices: &Value, ha_url: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    for d in devices.as_array().into_iter().flatten() {
        let frigate = d["manufacturer"]
            .as_str()
            .is_some_and(|m| m.eq_ignore_ascii_case("Frigate"))
            || d["identifiers"]
                .as_array()
                .is_some_and(|ids| ids.iter().any(|id| id[0] == "frigate"));
        if !frigate {
            continue;
        }
        let Some(url) = d["configuration_url"].as_str() else {
            continue;
        };
        let url = url.split(['#', '?']).next().unwrap_or(url);
        let Ok(candidate) = normalize(url) else {
            continue;
        };
        let Ok((host, _)) = parse_authority(
            candidate
                .trim_start_matches("rtsp://")
                .split('/')
                .next()
                .unwrap_or(""),
            8554,
        ) else {
            continue;
        };
        let internal = host.starts_with("ccab4aaf-") || host.ends_with(".hassio");
        let candidate = if internal {
            normalize(ha_url).unwrap_or(candidate)
        } else {
            candidate
        };
        if out.iter().any(|c: &Candidate| c.url == candidate) {
            continue;
        }
        let label = format!(
            "{}{}",
            redact(&candidate),
            if internal { " · HA app" } else { "" }
        );
        out.push(Candidate {
            url: candidate,
            label,
        });
        if out.len() == 8 {
            break;
        }
    }
    out
}
fn discover(url: &str, auth: &Auth) -> Result<Vec<Candidate>, &'static str> {
    let token = auth.access_token().map_err(|_| "login")?;
    let mut api = HaApi::connect(url, &token).map_err(|_| "connection")?;
    let devices = api
        .ws(json!({"type":"config/device_registry/list"}))
        .map_err(|_| "connection")?;
    Ok(candidates(&devices, url))
}
fn probe(url: &str) -> &'static str {
    if url.starts_with("rtsps://") {
        return "tls";
    }
    let Some(rest) = url.strip_prefix("rtsp://") else {
        return "connection";
    };
    let authority = rest
        .split('/')
        .next()
        .unwrap_or("")
        .rsplit('@')
        .next()
        .unwrap_or("");
    let Ok((host, port)) = parse_authority(authority, 554) else {
        return "connection";
    };
    let Ok(mut addrs) = (host.as_str(), port).to_socket_addrs() else {
        return "connection";
    };
    let Some(addr) = addrs.next() else {
        return "connection";
    };
    let timeout = Duration::from_secs(3);
    let Ok(mut s) = TcpStream::connect_timeout(&addr, timeout) else {
        return "connection";
    };
    let _ = s.set_read_timeout(Some(timeout));
    let _ = s.set_write_timeout(Some(timeout));
    // Let the native player negotiate credentials. A 401 is explicitly not success.
    let clean = format!(
        "rtsp://{authority}/{}",
        rest.split_once('/').map(|(_, p)| p).unwrap_or("")
    );
    if write!(
        s,
        "DESCRIBE {clean} RTSP/1.0\r\nCSeq: 1\r\nAccept: application/sdp\r\n\r\n"
    )
    .is_err()
    {
        return "connection";
    }
    let mut buf = [0; 4096];
    let mut used = 0;
    while used < buf.len() {
        match s.read(&mut buf[used..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                used += n;
                if buf[..used].windows(2).any(|w| w == b"\r\n") {
                    break;
                }
            }
        }
    }
    let line = String::from_utf8_lossy(&buf[..used]);
    match line
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["RTSP/1.0", "200"] => "ok",
        ["RTSP/1.0", "401" | "403"] => "auth",
        ["RTSP/1.0", "404"] => "missing",
        _ => "connection",
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostic_badge_recovers_and_explicit_disable_is_neutral() {
        let cfg = CameraCfg { url:"rtsp://stream.example:8554/shared_42".into(), ..Default::default() };
        let mut f = Frigate::new(cfg, None, None, false);
        assert_eq!(f.view.badge, 1);
        assert!(f.view.configured);
        for (code, expected) in [("connection",2),("missing",2),("auth",1),("tls",1),("ok",0)] {
            let (tx,rx) = mpsc::sync_channel(1);
            f.incoming = Some(rx);
            tx.send(Reply::Checked(code)).unwrap();
            assert!(f.poll());
            assert_eq!(f.view.badge, expected, "{code}");
        }
        f.cfg.enabled = false;
        f.checked = Some("connection");
        f.refresh();
        assert_eq!(f.view.badge, 0);
        assert!(!f.check_if_due(), "Disabled features do not launch probes");
        f.cfg.enabled = true;
        f.cfg.url.clear();
        f.refresh();
        assert_eq!(f.view.badge, 1);
        assert!(!f.check_if_due(), "Missing configuration has a setup action, no probe");
        assert!(!f.view.configured);
    }
    #[test]
    fn addresses_preserve_rtsp_and_convert_only_the_frigate_host() {
        assert_eq!(
            normalize("https://frigate.example:8971/cameras").unwrap(),
            "rtsp://frigate.example:8554/birdseye"
        );
        assert_eq!(
            normalize("frigate.example:9554/front").unwrap(),
            "rtsp://frigate.example:9554/front"
        );
        assert_eq!(
            normalize("[2001:db8::1]").unwrap(),
            "rtsp://[2001:db8::1]:8554/birdseye"
        );
        assert_eq!(
            normalize("rtsp://user:secret@frigate.example:8554/front").unwrap(),
            "rtsp://user:secret@frigate.example:8554/front"
        );
        for bad in [
            "",
            "rtsp://",
            "rtsp://:8554/x",
            "rtsp://host:0/x",
            "rtsp://host",
            "rtsp://host/\r\nInjected",
            "ftp://host/x",
            "host:bad",
            "a b",
            "http://user:secret@host",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
        assert!(!redact("rtsp://user:secret@frigate.example:8554/front").contains("secret"));
    }
    #[test]
    fn discovery_filters_and_deduplicates_and_maps_internal_addon_hosts() {
        let rows = json!([
            {"manufacturer":"Other","configuration_url":"http://other.example"},
            {"manufacturer":"Frigate","configuration_url":"http://frigate.example:5000/#front"},
            {"identifiers":[["frigate","id"]],"configuration_url":"http://frigate.example:5000/cameras/birdseye"},
            {"manufacturer":"Frigate","configuration_url":"http://ccab4aaf-frigate:5000/#front"}
        ]);
        let found = candidates(&rows, "http://ha.example:8123");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].url, "rtsp://frigate.example:8554/birdseye");
        assert_eq!(found[1].url, "rtsp://ha.example:8554/birdseye");
    }
    #[test]
    fn saved_preferences_restore_and_keep_the_existing_helper() {
        let dir = std::env::temp_dir().join(format!("frigate-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cfg = CameraCfg {
            helper: "/example/helper".into(),
            ..Default::default()
        };
        let mut f = Frigate::new(cfg.clone(), Some(&dir), None, true);
        assert!(f.submit("rtsp://user:secret@frigate.example:8554/front"));
        assert!(!f.view.address.contains("secret"));
        f.action("fps", 10);
        f.action("enabled", 0);
        let restored = Frigate::new(cfg, Some(&dir), None, true);
        assert_eq!(restored.cfg.max_fps, 10);
        assert!(!restored.cfg.enabled);
        assert_eq!(restored.cfg.helper, "/example/helper");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(dir.join("frigate.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn failed_save_keeps_the_running_configuration() {
        let mut f = Frigate::new(CameraCfg::default(), None, None, true);
        assert!(!f.submit("frigate.example"));
        assert!(f.take_config().is_none());
        f.action("discover", 0);
        assert!(!f.view.busy);
    }
    #[test]
    fn rtsp_check_requires_a_real_rtsp_reply() {
        for (code, want) in [
            ("200 OK", "ok"),
            ("401 Unauthorized", "auth"),
            ("404 Not Found", "missing"),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let t = std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0; 4096];
                let mut used = 0;
                while !buf[..used].windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = s.read(&mut buf[used..]).unwrap();
                    assert!(n > 0);
                    used += n;
                }
                write!(s, "RTSP/1.0 {code}\r\nCSeq: 1\r\n\r\n").unwrap();
            });
            assert_eq!(probe(&format!("rtsp://127.0.0.1:{port}/birdseye")), want);
            t.join().unwrap();
        }
    }
}
