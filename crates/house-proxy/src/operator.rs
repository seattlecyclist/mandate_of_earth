//! Operator control surface: status and kill switch over a tiny HTTP listener that only binds to
//! loopback or private addresses and needs a bearer token read from a file the operator owns.
//! `GET /operator/status` and `POST /operator/kill` with `{"on": true|false}`. Disabled unless
//! `MOE_OPERATOR_TOKEN_FILE` is set. The token is never logged or echoed.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use crate::config::Bucket;
use crate::HouseProxy;

/// Env var naming the operator token file (mode 0600).
pub const TOKEN_FILE_VAR: &str = "MOE_OPERATOR_TOKEN_FILE";
/// Env var holding the token itself, for deployments that cannot mount a file (Kamal secrets).
pub const TOKEN_VAR: &str = "MOE_OPERATOR_TOKEN";
/// Env var for the listen address.
pub const ADDR_VAR: &str = "MOE_OPERATOR_ADDR";
/// Default listen address: loopback only.
pub const DEFAULT_ADDR: &str = "127.0.0.1:7390";
const MIN_TOKEN: usize = 32;
const MAX_HEAD: usize = 8 * 1024;
const MAX_BODY: usize = 1024;

/// Listener settings.
pub struct OperatorConfig {
    /// Where to listen; must be loopback or private.
    pub addr: SocketAddr,
    token: Vec<u8>,
}

/// True for loopback and private-network addresses, the only ones the listener accepts.
pub fn is_internal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private(),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
    }
}

impl OperatorConfig {
    /// Build from a token file and an address. Refuses public addresses, short tokens and (on
    /// Unix) token files readable by group or others.
    pub fn new(addr: SocketAddr, token_file: &Path) -> Result<Self, String> {
        if !is_internal(addr.ip()) {
            return Err("operator address must be loopback or private".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(token_file)
                .map_err(|_| "cannot read token file")?
                .permissions()
                .mode();
            if mode & 0o077 != 0 {
                return Err(
                    "token file must not be readable by group or others (use mode 0600)".into(),
                );
            }
        }
        let raw = std::fs::read_to_string(token_file).map_err(|_| "cannot read token file")?;
        Self::with_token(addr, &raw)
    }

    /// Build from a token value. Same address and length rules as [`OperatorConfig::new`].
    pub fn with_token(addr: SocketAddr, token: &str) -> Result<Self, String> {
        if !is_internal(addr.ip()) {
            return Err("operator address must be loopback or private".into());
        }
        let token = token.trim().as_bytes().to_vec();
        if token.len() < MIN_TOKEN {
            return Err(format!("token must be at least {MIN_TOKEN} characters"));
        }
        Ok(Self { addr, token })
    }

    /// Read settings from the environment. `Ok(None)` when the operator surface is not enabled.
    pub fn from_env() -> Result<Option<Self>, String> {
        let (file, value) = (std::env::var(TOKEN_FILE_VAR), std::env::var(TOKEN_VAR));
        if file.is_err() && value.is_err() {
            return Ok(None);
        }
        let addr = std::env::var(ADDR_VAR).unwrap_or_else(|_| DEFAULT_ADDR.into());
        let addr = addr
            .parse()
            .map_err(|_| format!("{ADDR_VAR} is not a socket address"))?;
        match file {
            Ok(f) => Self::new(addr, Path::new(&f)).map(Some),
            Err(_) => Self::with_token(addr, &value.unwrap_or_default()).map(Some),
        }
    }
}

/// Compare without stopping at the first difference.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= usize::from(a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0));
    }
    diff == 0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kill {
    on: bool,
}

fn status(p: &HouseProxy) -> String {
    let r = p.ledger().report();
    let buckets: Vec<_> = Bucket::ALL
        .iter()
        .map(|b| json!({"name": format!("{b:?}"), "spent_micros": p.ledger().bucket_spend(*b)}))
        .collect();
    json!({
        "kill_switch": p.ledger().kill_switch(),
        "fund_remaining_micros": r.fund_remaining,
        "buckets": buckets,
        "day_spend_micros": r.day_spent,
    })
    .to_string()
}

/// Route one request. Returns the status code and JSON body. Pure, so it is tested without sockets.
pub fn handle(
    p: &HouseProxy,
    cfg: &OperatorConfig,
    method: &str,
    path: &str,
    bearer: Option<&str>,
    body: &[u8],
) -> (u16, String) {
    let err = |c: u16, m: &str| (c, json!({ "error": m }).to_string());
    if !bearer.is_some_and(|t| ct_eq(t.as_bytes(), &cfg.token)) {
        return err(401, "unauthorized");
    }
    match (method, path) {
        ("GET", "/operator/status") => (200, status(p)),
        ("POST", "/operator/kill") => match serde_json::from_slice::<Kill>(body) {
            Ok(k) => {
                p.ledger().set_kill_switch(k.on);
                (200, status(p))
            }
            Err(_) => err(400, "body must be {\"on\": true|false}"),
        },
        _ => err(404, "not found"),
    }
}

/// A running listener. Dropping it stops the thread.
pub struct OperatorServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl OperatorServer {
    /// Address actually bound (useful with port 0).
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for OperatorServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr); // wake the accept loop
    }
}

/// Start the listener on its own thread.
pub fn serve(proxy: HouseProxy, cfg: OperatorConfig) -> std::io::Result<OperatorServer> {
    let listener = TcpListener::bind(cfg.addr)?;
    let addr = listener.local_addr()?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            if flag.load(Ordering::SeqCst) {
                return;
            }
            if let Ok(s) = conn {
                let _ = serve_one(s, &proxy, &cfg);
            }
        }
    });
    Ok(OperatorServer { addr, stop })
}

fn serve_one(mut s: TcpStream, p: &HouseProxy, cfg: &OperatorConfig) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > MAX_HEAD {
            return reply(&mut s, 431, r#"{"error":"headers too large"}"#);
        }
        let n = s.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let (mut bearer, mut len) = (None, 0usize);
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "authorization" => bearer = v.trim().strip_prefix("Bearer ").map(str::to_owned),
                "content-length" => len = v.trim().parse().unwrap_or(usize::MAX),
                _ => {}
            }
        }
    }
    if len > MAX_BODY {
        return reply(&mut s, 413, r#"{"error":"body too large"}"#);
    }
    while buf.len() < head_end + len {
        let n = s.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = &buf[head_end..buf.len().min(head_end + len)];
    let (code, out) = handle(p, cfg, method, path, bearer.as_deref(), body);
    reply(&mut s, code, &out)
}

fn reply(s: &mut TcpStream, code: u16, body: &str) -> std::io::Result<()> {
    let text = if code == 200 { "OK" } else { "Error" };
    write!(
        s,
        "HTTP/1.1 {code} {text}\r\ncontent-type: application/json\r\ncache-control: no-store\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}
