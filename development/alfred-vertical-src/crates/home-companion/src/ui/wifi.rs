// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Native Wi-Fi settings. Only the bounded worker talks to the privileged socket helper.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

#[derive(Clone, Default)]
pub struct Row {
    pub ssid: String,
    pub detail: String,
    pub active: bool,
}
#[derive(Clone, Default)]
pub struct View {
    pub rows: Vec<Row>,
    pub selected: String,
    pub password: String,
    pub status: String,
    pub busy: bool,
    pub italian: bool,
}
pub struct Wifi {
    pub view: View,
    password: String,
    incoming: Option<Receiver<Value>>,
}
impl Wifi {
    pub fn new(italian: bool) -> Self {
        Self {
            view: View {
                italian,
                ..View::default()
            },
            password: String::new(),
            incoming: None,
        }
    }
    fn text(&self, it: &str, en: &str) -> String {
        if self.view.italian { it } else { en }.into()
    }
    pub fn clear_secret(&mut self) {
        self.password.clear();
        self.view.password.clear();
    }
    pub fn edit(&mut self, key: &str) {
        if self.view.busy {
            return;
        }
        match key {
            "backspace" => {
                self.password.pop();
            }
            "clear" => self.password.clear(),
            s if s.chars().count() == 1
                && s.is_ascii()
                && !s.chars().any(char::is_control)
                && self.password.len() < 64 =>
            {
                self.password.push_str(s)
            }
            _ => {}
        }
        self.view.password = "*".repeat(self.password.len());
    }
    pub fn action(&mut self, action: &str, index: i32) {
        if self.view.busy {
            return;
        }
        match action {
            "select" => {
                if let Some(r) = usize::try_from(index)
                    .ok()
                    .and_then(|i| self.view.rows.get(i))
                {
                    self.view.selected = r.ssid.clone();
                    self.clear_secret();
                    self.view.status = self.text(
                        "Inserisci la password, oppure lascia vuoto per una rete salvata o aperta.",
                        "Enter a password, or leave empty for a saved or open network.",
                    );
                }
            }
            "cancel" => {
                self.clear_secret();
                self.view.selected.clear();
            }
            "connect" if !self.view.selected.is_empty() => {
                let request =
                    json!({"action":"connect","ssid":self.view.selected,"password":self.password});
                self.clear_secret();
                self.start(request, "Connessione in corso...", "Connecting...");
            }
            "scan" => {
                self.clear_secret();
                self.view.selected.clear();
                self.start(
                    json!({"action":"scan"}),
                    "Cerco le reti Wi-Fi...",
                    "Scanning Wi-Fi networks...",
                );
            }
            _ => {}
        }
    }
    fn start(&mut self, request: Value, it: &str, en: &str) {
        self.view.busy = true;
        self.view.status = self.text(it, en);
        let (tx, rx) = mpsc::channel();
        self.incoming = Some(rx);
        std::thread::spawn(move || {
            let result = exchange(request).unwrap_or_else(|| json!({"ok":false,"error":"service"}));
            let _ = tx.send(result);
        });
    }
    pub fn poll(&mut self) -> bool {
        let result = match self.incoming.as_ref().map(Receiver::try_recv) {
            Some(Ok(r)) => r,
            Some(Err(mpsc::TryRecvError::Disconnected)) => json!({"ok":false,"error":"service"}),
            _ => return false,
        };
        self.incoming = None;
        self.view.busy = false;
        self.apply(result);
        true
    }
    fn apply(&mut self, result: Value) {
        if let Some(rows) = result["networks"].as_array() {
            self.view.rows = rows
                .iter()
                .filter_map(|r| {
                    let ssid = r["ssid"].as_str()?.to_owned();
                    let active = r["active"].as_bool().unwrap_or(false);
                    let security = r["security"]
                        .as_str()
                        .filter(|s| *s != "--" && !s.is_empty())
                        .unwrap_or(if self.view.italian { "Aperta" } else { "Open" });
                    let prefix = if active {
                        if self.view.italian {
                            "Connessa · "
                        } else {
                            "Connected · "
                        }
                    } else {
                        ""
                    };
                    Some(Row {
                        ssid,
                        active,
                        detail: format!(
                            "{prefix}{}% · {security}",
                            r["signal"].as_u64().unwrap_or(0)
                        ),
                    })
                })
                .collect();
            self.view.status = if self.view.rows.is_empty() {
                self.text(
                    "Nessuna rete trovata. Riprova con Aggiorna.",
                    "No networks found. Tap Refresh to retry.",
                )
            } else {
                self.text(
                    "Scegli la rete a cui collegarti.",
                    "Choose a network to join.",
                )
            };
        } else if result["ok"] == true {
            for r in &mut self.view.rows {
                r.active = r.ssid == self.view.selected;
            }
            self.view.status = self.text(
                "Connesso alla rete selezionata.",
                "Connected to the selected network.",
            );
            self.view.selected.clear();
        } else {
            self.view.status = match result["error"].as_str() {
                Some("scan") => self.text(
                    "Scansione non riuscita. Tocca Aggiorna per riprovare.",
                    "Scan failed. Tap Refresh to retry.",
                ),
                Some("connect") if result["restored"] == true => self.text(
                    "Connessione non riuscita. Rete precedente ripristinata; verifica la password.",
                    "Connection failed. Previous network restored; check the password.",
                ),
                Some("connect") => self.text(
                    "Connessione non riuscita. Verifica la password o scegli un'altra rete.",
                    "Connection failed. Check the password or choose another network.",
                ),
                _ => self.text(
                    "Servizio Wi-Fi non disponibile. Tocca Aggiorna per riprovare.",
                    "Wi-Fi service unavailable. Tap Refresh to retry.",
                ),
            };
        }
    }
}
fn exchange(request: Value) -> Option<Value> {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixStream;
        let mut socket = UnixStream::connect("/run/home-companion-wifi.sock").ok()?;
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .ok()?;
        socket
            .set_read_timeout(Some(Duration::from_secs(75)))
            .ok()?;
        serde_json::to_writer(&mut socket, &request).ok()?;
        socket.write_all(b"\n").ok()?;
        let mut response = String::new();
        BufReader::new(socket)
            .take(65536)
            .read_line(&mut response)
            .ok()?;
        serde_json::from_str(&response).ok()
    }
    #[cfg(not(unix))]
    {
        let _ = request;
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_never_enters_the_view_and_is_cleared_on_leave() {
        let mut w = Wifi::new(true);
        for k in ["A", "b", "1", "!", "\n", "two"] {
            w.edit(k);
        }
        assert_eq!(w.password, "Ab1!");
        assert_eq!(w.view.password, "****");
        w.edit("backspace");
        assert_eq!(w.view.password, "***");
        w.clear_secret();
        assert!(w.password.is_empty() && w.view.password.is_empty());
    }
    #[test]
    fn failures_preserve_the_selection_for_retry() {
        let mut w = Wifi::new(true);
        w.view.selected = "Example network".into();
        w.apply(json!({"ok":false,"error":"connect","restored":true}));
        assert!(w.view.status.contains("precedente ripristinata"));
        assert_eq!(w.view.selected, "Example network");
        w.apply(json!({"ok":true,"connected":true}));
        assert!(w.view.selected.is_empty());
    }
    #[test]
    fn scan_rows_and_selection_keep_escaped_ssid_intact() {
        let mut w = Wifi::new(false);
        w.apply(json!({"ok":true,"networks":[{"ssid":"Example: Wi-Fi","active":true,"signal":70,"security":"WPA2"}]}));
        w.action("select", 0);
        assert_eq!(w.view.selected, "Example: Wi-Fi");
        assert!(w.view.rows[0].detail.starts_with("Connected"));
        w.action("select", -1);
        assert_eq!(w.view.selected, "Example: Wi-Fi");
        w.action("cancel", 0);
        assert!(w.view.selected.is_empty());
    }
}
