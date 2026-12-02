// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! Short-lived local phone form, on the already allowed HA link port. The QR
//! contains a random capability, never a camera password. No listener on idle.
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender},
};
use std::time::{Duration, Instant};

const LIMIT: usize = 12 << 10;
const LIFETIME: Duration = Duration::from_secs(300);
pub struct Submission {
    pub address: String,
    pub reply: SyncSender<bool>,
}
pub struct Link {
    pub url: String,
    events: Receiver<Submission>,
    stop: Arc<AtomicBool>,
    expires: Instant,
}
impl Link {
    pub fn start(route: Option<&str>, port: u16, italian: bool) -> Result<Self, ()> {
        let ip = if let Some(ip) = route.and_then(|route| {
            let ep = crate::ha::endpoint(route).ok()?;
            crate::ha::link::local_address(&ep.host, ep.port).ok()
        }) {
            ip
        } else {
            // Route selection only: UDP connect sends no packet.
            let s = UdpSocket::bind("0.0.0.0:0").map_err(|_| ())?;
            s.connect("192.0.2.1:9").map_err(|_| ())?;
            s.local_addr().map_err(|_| ())?.ip()
        };
        let listener = TcpListener::bind(SocketAddr::new(ip, port)).map_err(|_| ())?;
        listener.set_nonblocking(true).map_err(|_| ())?;
        let mut random = [0u8; 16];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut f| f.read_exact(&mut random))
            .map_err(|_| ())?;
        let nonce: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let authority = match ip {
            IpAddr::V4(ip) => format!("{ip}:{port}"),
            IpAddr::V6(ip) => format!("[{ip}]:{port}"),
        };
        let path = format!("/frigate/{nonce}");
        let url = format!("http://{authority}{path}");
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let expires = Instant::now() + LIFETIME;
        std::thread::Builder::new()
            .name("frigate-link".into())
            .spawn(move || {
                while !stopping.load(Ordering::Acquire) && Instant::now() < expires {
                    match listener.accept() {
                        Ok((mut s, _)) => serve(&mut s, &path, &authority, italian, &tx, &stopping),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(50))
                        }
                        Err(_) => break,
                    }
                }
            })
            .map_err(|_| ())?;
        Ok(Self {
            url,
            events: rx,
            stop,
            expires,
        })
    }
    pub fn poll(&self) -> Option<Submission> {
        self.events.try_recv().ok()
    }
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
fn decode(value: &str) -> Result<String, ()> {
    let mut bytes = Vec::new();
    let mut input = value.as_bytes().iter().copied();
    while let Some(b) = input.next() {
        match b {
            b'+' => bytes.push(b' '),
            b'%' => {
                let a = (input.next().ok_or(())? as char).to_digit(16).ok_or(())?;
                let b = (input.next().ok_or(())? as char).to_digit(16).ok_or(())?;
                bytes.push((a * 16 + b) as u8);
            }
            b => bytes.push(b),
        }
    }
    String::from_utf8(bytes).map_err(|_| ())
}
fn form(body: &str) -> Result<String, ()> {
    let mut value = None;
    for pair in body.split('&') {
        let (key, v) = pair.split_once('=').ok_or(())?;
        if decode(key)? != "address" || value.is_some() {
            return Err(());
        }
        value = Some(decode(v)?);
    }
    let value = value.ok_or(())?;
    super::frigate::normalize(&value)?;
    Ok(value)
}
fn response(s: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
fn serve(
    s: &mut TcpStream,
    path: &str,
    authority: &str,
    it: bool,
    tx: &SyncSender<Submission>,
    stop: &AtomicBool,
) {
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = s.set_write_timeout(Some(Duration::from_secs(2)));
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut raw = Vec::new();
    let header_end = loop {
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
        if raw.len() >= LIMIT || Instant::now() >= deadline || stop.load(Ordering::Acquire) {
            return;
        }
        let mut buf = [0; 1024];
        let Ok(n) = s.read(&mut buf) else {
            return;
        };
        if n == 0 {
            return;
        };
        raw.extend_from_slice(&buf[..n]);
    };
    let Ok(header) = std::str::from_utf8(&raw[..header_end]) else {
        return;
    };
    let lines: Vec<&str> = header.split("\r\n").collect();
    let words: Vec<&str> = lines[0].split_whitespace().collect();
    if words.len() != 3 || words[1] != path {
        response(s, "404 Not Found", "Link non valido / Invalid link");
        return;
    }
    let field = |name: &str| {
        lines
            .iter()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.trim())
    };
    if field("Host") != Some(authority) || field("Transfer-Encoding").is_some() {
        response(s, "400 Bad Request", "Invalid request");
        return;
    }
    if words[0] == "GET" {
        let (title, hint, label, button) = if it {
            (
                "Collega Frigate",
                "Inserisci l'indirizzo Frigate oppure il flusso RTSP completo. Il telefono deve essere sulla stessa rete del Lenovo. Il link scade dopo 5 minuti.",
                "Indirizzo Frigate o RTSP",
                "Salva sul Lenovo",
            )
        } else {
            (
                "Connect Frigate",
                "Enter the Frigate address or complete RTSP stream. Your phone must be on the same network as the Lenovo. This link expires after 5 minutes.",
                "Frigate or RTSP address",
                "Save on Lenovo",
            )
        };
        let body = format!(
            r#"<!doctype html><html lang="{}"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Frigate</title><style>body{{background:#03050d;color:#efe9df;font:18px system-ui;max-width:560px;margin:48px auto;padding:24px}}h1{{font-size:32px}}p{{line-height:1.6;color:#a39b8f}}input,button{{box-sizing:border-box;width:100%;padding:18px;margin:12px 0 24px;border:1px solid #a39b8f;border-radius:10px;font:inherit}}input{{background:#111318;color:#efe9df}}button{{background:#d4ab63;color:#1f170c;border:0}}</style><h1>{title}</h1><p>{hint}</p><form method="post" action="{path}"><label for="address">{label}</label><input id="address" name="address" placeholder="rtsp://frigate.example:8554/birdseye" maxlength="2048" required autocapitalize="none" autocomplete="off" spellcheck="false"><button>{button}</button></form></html>"#,
            if it { "it" } else { "en" }
        );
        response(s, "200 OK", &body);
        return;
    }
    if words[0] != "POST" {
        response(s, "405 Method Not Allowed", "Invalid method");
        return;
    }
    let expected = format!("http://{authority}");
    if field("Origin").is_some_and(|v| v != expected)
        || field("Sec-Fetch-Site").is_some_and(|v| !matches!(v, "same-origin" | "none"))
    {
        response(s, "403 Forbidden", "Invalid origin");
        return;
    }
    if field("Content-Type") != Some("application/x-www-form-urlencoded") {
        response(s, "400 Bad Request", "Invalid form");
        return;
    }
    let Some(length) = field("Content-Length")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|n| *n <= 8192)
    else {
        response(s, "413 Content Too Large", "Invalid size");
        return;
    };
    let total = header_end + length;
    while raw.len() < total {
        if Instant::now() >= deadline || stop.load(Ordering::Acquire) {
            return;
        }
        let mut buf = [0; 1024];
        let Ok(n) = s.read(&mut buf) else {
            return;
        };
        if n == 0 {
            return;
        };
        raw.extend_from_slice(&buf[..n]);
    }
    let address = std::str::from_utf8(&raw[header_end..total])
        .ok()
        .and_then(|b| form(b).ok());
    let Some(address) = address else {
        response(
            s,
            "400 Bad Request",
            if it {
                "Indirizzo non valido. Torna indietro e riprova."
            } else {
                "Invalid address. Go back and retry."
            },
        );
        return;
    };
    let (reply, rx) = mpsc::sync_channel(1);
    if tx.try_send(Submission { address, reply }).is_err() {
        response(s, "503 Service Unavailable", "Busy; retry");
        return;
    }
    if rx.recv_timeout(Duration::from_secs(2)) == Ok(true) {
        response(
            s,
            "200 OK",
            if it {
                "<!doctype html><meta name=viewport content='width=device-width'><h1>Frigate salvato</h1><p>Puoi tornare al Lenovo e aprire Anteprima.</p>"
            } else {
                "<!doctype html><h1>Frigate saved</h1><p>Return to the Lenovo and open Preview.</p>"
            },
        );
    } else {
        response(
            s,
            "503 Service Unavailable",
            if it {
                "Salvataggio non riuscito. Riapri il QR sul Lenovo e riprova."
            } else {
                "Save failed. Reopen the QR on Lenovo and retry."
            },
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phone_form_decodes_credentials_and_rejects_invalid_or_duplicate_fields() {
        assert_eq!(
            form("address=rtsp%3A%2F%2Fuser%3Ap%40frigate.example%3A8554%2Fbirdseye").unwrap(),
            "rtsp://user:p@frigate.example:8554/birdseye"
        );
        for input in [
            "address=",
            "address=host&address=other",
            "other=host",
            "address=rtsp%3A%2F%2Fhost%2Fx%0D%0AInjected",
            "address=%xx",
        ] {
            assert!(form(input).is_err());
        }
    }
    #[test]
    fn phone_post_reports_success_only_after_the_preferences_are_saved() {
        for persist in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let authority = addr.to_string();
            let (tx, rx) = mpsc::sync_channel(1);
            let host = authority.clone();
            let server = std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                serve(
                    &mut s,
                    "/frigate/nonce",
                    &host,
                    true,
                    &tx,
                    &AtomicBool::new(false),
                );
            });
            let client = std::thread::spawn(move || {
                let mut s = TcpStream::connect(addr).unwrap();
                let body = "address=frigate.example";
                write!(s, "POST /frigate/nonce HTTP/1.1\r\nHost: {authority}\r\nOrigin: http://{authority}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
                let mut reply = String::new();
                s.read_to_string(&mut reply).unwrap();
                reply
            });
            let request = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            let dir = std::env::temp_dir().join(format!("frigate-phone-{}", std::process::id()));
            let mut f = super::super::frigate::Frigate::new(
                Default::default(),
                persist.then_some(dir.as_path()),
                None,
                true,
            );
            let saved = f.submit(&request.address);
            request.reply.send(saved).unwrap();
            let response = client.join().unwrap();
            server.join().unwrap();
            assert!(response.starts_with(if persist {
                "HTTP/1.1 200"
            } else {
                "HTTP/1.1 503"
            }));
            assert_eq!(response.contains("Frigate salvato"), persist);
            assert_eq!(dir.join("frigate.json").exists(), persist);
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    #[test]
    fn phone_page_requires_the_capability_and_expected_host() {
        for (path, host, want) in [
            ("/wrong", "127.0.0.1", "404"),
            ("/frigate/nonce", "evil.example", "400"),
            ("/frigate/nonce", "127.0.0.1", "200"),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let (tx, _) = mpsc::sync_channel(1);
            let t = std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                serve(
                    &mut s,
                    "/frigate/nonce",
                    "127.0.0.1",
                    false,
                    &tx,
                    &AtomicBool::new(false),
                );
            });
            let mut s = TcpStream::connect(addr).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut body = String::new();
            s.read_to_string(&mut body).unwrap();
            assert!(body.starts_with(&format!("HTTP/1.1 {want}")));
            assert!(!body.contains("password@"));
            t.join().unwrap();
        }
    }
}
