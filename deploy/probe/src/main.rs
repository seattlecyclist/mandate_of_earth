//! `moe-probe [host:port/path]` exits 0 when the URL answers HTTP 200, else 1.
//! With no argument it probes `127.0.0.1:$PORT/healthz` (PORT defaults to 8080).
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

fn probe(target: &str) -> Result<(), String> {
    let (addr, path) = match target.split_once('/') {
        Some((a, p)) => (a.to_string(), format!("/{p}")),
        None => (target.to_string(), "/healthz".to_string()),
    };
    let sock = addr
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    let timeout = Duration::from_secs(2);
    let mut s = TcpStream::connect_timeout(&sock, timeout).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(timeout)).ok();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).map_err(|e| e.to_string())?;
    let head = String::from_utf8_lossy(&buf[..n]);
    if head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200") {
        Ok(())
    } else {
        Err(format!("unhealthy: {}", head.lines().next().unwrap_or("")))
    }
}

fn main() {
    let target = std::env::args().nth(1).unwrap_or_else(|| {
        format!(
            "127.0.0.1:{}/healthz",
            std::env::var("PORT").unwrap_or_else(|_| "8080".into())
        )
    });
    if let Err(e) = probe(&target) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
