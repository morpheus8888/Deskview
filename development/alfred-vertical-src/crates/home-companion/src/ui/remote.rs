// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Bounded local bridge for the existing ESPHome proxy. No TCP listener or credentials.
use serde::Deserialize;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::{fs::PermissionsExt, net::UnixListener};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

pub const SOCKET: &str = "/run/home-companion/control.sock";
#[derive(Debug, Deserialize, PartialEq)]
#[serde(
    tag = "command",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Command {
    State,
    Music,
    Podcasts,
    Radio,
    Volume(u8),
    Dnd(bool),
    DndFollow(bool),
    Microphone(bool),
    Airplay(bool),
    Squeezelite(bool),
    Brightness(u8),
    BrightnessAuto(bool),
    MotionScreen(bool),
    MotionTimeout(u32),
    Dimming(bool),
    Screen(bool),
    Home,
    Stop,
}
pub struct Request {
    pub command: Command,
    pub reply: Sender<Value>,
}
pub fn parse(data: &str) -> Result<Command, ()> {
    let cmd: Command = serde_json::from_str(data).map_err(|_| ())?;
    match cmd {
        Command::Volume(p) if p > 100 => Err(()),
        Command::Brightness(p) if !(5..=100).contains(&p) => Err(()),
        Command::MotionTimeout(p) if !(1..=60).contains(&p) => Err(()),
        _ => Ok(cmd),
    }
}
pub fn start() -> std::io::Result<Receiver<Request>> {
    // RuntimeDirectory is owned by the body; never replace somebody else's socket.
    if std::path::Path::new(SOCKET).exists() {
        if std::os::unix::net::UnixStream::connect(SOCKET).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "control socket in use",
            ));
        }
        std::fs::remove_file(SOCKET)?;
    }
    let listener = UnixListener::bind(SOCKET)?;
    std::fs::set_permissions(SOCKET, std::fs::Permissions::from_mode(0o600))?;
    let (tx, rx) = mpsc::sync_channel(4);
    std::thread::Builder::new()
        .name("local-control".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                let mut line = String::new();
                let result = BufReader::new((&stream).take(4097)).read_line(&mut line);
                let response = if result.is_ok() && line.len() <= 4096 && line.ends_with('\n') {
                    if let Ok(command) = parse(&line) {
                        let (reply, response) = mpsc::channel();
                        if tx.try_send(Request { command, reply }).is_ok() {
                            response
                                .recv_timeout(Duration::from_secs(2))
                                .unwrap_or_else(|_| serde_json::json!({"error":"body_unavailable"}))
                        } else {
                            serde_json::json!({"error":"busy"})
                        }
                    } else {
                        serde_json::json!({"error":"invalid_command"})
                    }
                } else {
                    serde_json::json!({"error":"invalid_request"})
                };
                let _ = writeln!(stream, "{response}");
            }
        })?;
    Ok(rx)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_are_typed_bounded_and_explicit() {
        assert_eq!(
            parse(r#"{"command":"volume","value":0}"#),
            Ok(Command::Volume(0))
        );
        assert_eq!(
            parse(r#"{"command":"microphone","value":false}"#),
            Ok(Command::Microphone(false))
        );
        for bad in [
            r#"{"command":"volume","value":101}"#,
            r#"{"command":"volume","value":-1}"#,
            r#"{"command":"brightness","value":0}"#,
            r#"{"command":"motion_timeout","value":61}"#,
            r#"{"command":"dnd","value":"off"}"#,
            r#"{"command":"shell","value":"id"}"#,
            r#"{"command":"state","extra":true}"#,
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
