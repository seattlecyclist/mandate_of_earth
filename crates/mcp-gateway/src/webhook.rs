//! Signed webhooks (spec §17, `events/subscribe`): the rung for unattended
//! bots on servers. Every other rung keeps the connection outbound from the
//! player; this one is the only place the gateway connects out, so it is
//! locked down against server-side request forgery:
//!
//! - `https` on port 443 only, no user info, at most 512 bytes;
//! - every resolved address must be public (no loopback, private, link-local,
//!   CGNAT, multicast, documentation or reserved ranges, IPv4 inside IPv6
//!   checked too), and the connection goes to exactly those checked
//!   addresses, so DNS rebinding can't swap them after the check;
//! - no redirects, 5 second timeout, the response body is never read.
//!
//! Deliveries follow Standard Webhooks: `webhook-id`, `webhook-timestamp` and
//! `webhook-signature: v1,<base64 HMAC-SHA256 of "id.timestamp.body">`, keyed
//! with the `whsec_` secret returned once by `events/subscribe`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

/// Webhooks one player may have at once.
pub const PER_PLAYER: usize = 2;
/// Longest a webhook subscription lives; matches last about 5 minutes.
pub const MAX_LIFE: Duration = Duration::from_secs(2 * 60 * 60);
/// Attempts per delivery, with 1 s and 4 s pauses between them.
pub const ATTEMPTS: u32 = 3;
const MAX_URL: usize = 512;

/// Why a webhook URL was refused.
pub fn check_url(url: &str) -> Result<http::Uri, &'static str> {
    if url.len() > MAX_URL {
        return Err("webhook url is too long");
    }
    let uri: http::Uri = url.parse().map_err(|_| "webhook url does not parse")?;
    if uri.scheme_str() != Some("https") {
        return Err("webhook url must use https");
    }
    let auth = uri.authority().ok_or("webhook url needs a host")?;
    if auth.as_str().contains('@') {
        return Err("webhook url must not carry user info");
    }
    if auth.port_u16().is_some_and(|p| p != 443) {
        return Err("webhook url must use port 443");
    }
    let host = auth.host().trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = host.parse::<IpAddr>() {
        if !is_public(ip) {
            return Err("webhook url points at a private address");
        }
    } else if host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || !host.contains('.')
    {
        return Err("webhook url needs a public host name");
    }
    Ok(uri)
}

/// Whether an address is on the public internet.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => public_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public_v4(v4);
            }
            let s = v6.segments();
            // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
            if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
                return public_v4(Ipv4Addr::from(((s[6] as u32) << 16) | s[7] as u32));
            }
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00 // unique local
                || (s[0] & 0xffc0) == 0xfe80 // link local
                || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
                || (s[0] == 0x2001 && s[1] < 0x0200) // IETF protocol assignments
                || s[0] == 0x2002 // 6to4
                || v6 == Ipv6Addr::from(1u128))
        }
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || o[0] == 0
        || (o[0] == 100 && (o[1] & 0xc0) == 64) // CGNAT 100.64/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // IETF 192.0.0/24
        || (o[0] == 198 && (o[1] & 0xfe) == 18) // benchmarking 198.18/15
        || o[0] >= 240)
}

/// A fresh signing secret, shown to the subscriber once.
pub fn new_secret() -> String {
    let mut k = [0u8; 32];
    getrandom::fill(&mut k).expect("system randomness");
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode(k)
    )
}

/// The `webhook-signature` value for one delivery.
pub fn sign(secret: &str, id: &str, timestamp: u64, body: &str) -> Option<String> {
    let key = base64::engine::general_purpose::STANDARD
        .decode(secret.strip_prefix("whsec_")?)
        .ok()?;
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).ok()?;
    mac.update(format!("{id}.{timestamp}.{body}").as_bytes());
    Some(format!(
        "v1,{}",
        base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
    ))
}

/// One signed POST. Implemented over HTTPS by [`HttpsSender`]; tests swap it.
pub trait Sender: Send + Sync {
    /// POST `body` with `headers`; `Ok` with the status, `Err` on a refused
    /// address or a network failure.
    fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<u16, String>;
}

/// Resolves with the system resolver, then drops every non-public address.
#[derive(Debug)]
struct PublicOnly(ureq::unversioned::resolver::DefaultResolver);

impl ureq::unversioned::resolver::Resolver for PublicOnly {
    fn resolve(
        &self,
        uri: &http::Uri,
        config: &ureq::config::Config,
        timeout: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let all = self.0.resolve(uri, config, timeout)?;
        let mut out = self.0.empty();
        out.truncate(0);
        for a in all.iter().filter(|a| is_public(a.ip())) {
            out.push(*a);
        }
        if out.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(out)
    }
}

/// The real sender: HTTPS, public addresses only, no redirects.
pub struct HttpsSender(ureq::Agent);

impl Default for HttpsSender {
    fn default() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .max_redirects(0)
            .https_only(true)
            .http_status_as_error(false)
            .user_agent("MandateOfEarth-Webhooks/1")
            .build();
        Self(ureq::Agent::with_parts(
            config,
            ureq::unversioned::transport::DefaultConnector::new(),
            PublicOnly(Default::default()),
        ))
    }
}

impl Sender for HttpsSender {
    fn post(&self, url: &str, headers: &[(&str, String)], body: &str) -> Result<u16, String> {
        check_url(url)?;
        let mut req = self.0.post(url).header("content-type", "application/json");
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req.send(body)
            .map(|r| r.status().as_u16())
            .map_err(|e| e.to_string())
    }
}

/// Send one event, retrying on failure; `true` once a 2xx came back.
pub fn deliver(
    sender: &dyn Sender,
    url: &str,
    secret: &str,
    id: &str,
    now: u64,
    body: &str,
) -> bool {
    let Some(sig) = sign(secret, id, now, body) else {
        return false;
    };
    let headers = [
        ("webhook-id", id.to_owned()),
        ("webhook-timestamp", now.to_string()),
        ("webhook-signature", sig),
    ];
    for attempt in 0..ATTEMPTS {
        if let Ok(s) = sender.post(url, &headers, body) {
            if (200..300).contains(&s) {
                return true;
            }
        }
        if attempt + 1 < ATTEMPTS {
            std::thread::sleep(Duration::from_secs(4u64.pow(attempt)));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_https_urls() {
        assert!(check_url("https://bot.example.com/hook").is_ok());
        for bad in [
            "http://bot.example.com/hook",
            "https://127.0.0.1/hook",
            "https://[::1]/hook",
            "https://[::ffff:10.0.0.1]/hook",
            "https://169.254.169.254/latest/meta-data",
            "https://100.64.0.1/x",
            "https://localhost/x",
            "https://metadata/x",
            "https://user:pw@bot.example.com/x",
            "https://bot.example.com:8443/x",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn private_ranges_are_not_public() {
        for ip in [
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "0.0.0.0",
            "fd00::1",
            "fe80::1",
            "64:ff9b::a00:1",
            "::ffff:127.0.0.1",
            "2001:db8::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "2606:4700:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn standard_webhooks_signature() {
        // Test vector from the Standard Webhooks specification.
        let sig = sign(
            "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw",
            "msg_p5jXN8AQM9LWM0D4loKWxJek",
            1614265330,
            r#"{"test": 2432232314}"#,
        );
        assert_eq!(
            sig.as_deref(),
            Some("v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=")
        );
    }

    #[test]
    fn the_real_sender_refuses_loopback() {
        assert!(HttpsSender::default()
            .post("https://127.0.0.1/x", &[], "{}")
            .is_err());
        // Past the URL check, the resolver itself drops private addresses.
        let e = HttpsSender::default()
            .0
            .post("https://127.0.0.1/x")
            .send("{}")
            .unwrap_err();
        assert!(matches!(e, ureq::Error::HostNotFound), "{e}");
    }
}

/// Live webhook subscriptions, shared by every session of one server.
pub struct Webhooks {
    pub(crate) sender: std::sync::Arc<dyn Sender>,
    subs: std::sync::Mutex<
        std::collections::HashMap<String, (mandate_types::PlayerId, tokio::task::AbortHandle)>,
    >,
}

impl Default for Webhooks {
    fn default() -> Self {
        Self::new(std::sync::Arc::new(HttpsSender::default()))
    }
}

impl Webhooks {
    /// Deliver through `sender`.
    pub fn new(sender: std::sync::Arc<dyn Sender>) -> Self {
        Self {
            sender,
            subs: Default::default(),
        }
    }

    fn lock(
        &self,
    ) -> std::sync::MutexGuard<
        '_,
        std::collections::HashMap<String, (mandate_types::PlayerId, tokio::task::AbortHandle)>,
    > {
        self.subs.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn count(&self, p: &mandate_types::PlayerId) -> usize {
        self.lock().values().filter(|(o, _)| o == p).count()
    }

    fn remove(&self, id: &str, p: &mandate_types::PlayerId) -> bool {
        let mut m = self.lock();
        if m.get(id).is_some_and(|(o, _)| o == p) {
            if let Some((_, h)) = m.remove(id) {
                h.abort();
            }
            return true;
        }
        false
    }
}

mod handler {
    use mandate_types::{Event, MatchId};
    use rmcp::model::CustomResult;
    use rmcp::service::RequestContext;
    use rmcp::{ErrorData as McpError, RoleServer};
    use serde_json::{json, Value};

    use super::*;
    use crate::events::{occurrence, parse_uri, seat_uri, translate, POLL_MAX, STREAM_EVERY};
    use crate::MoeServer;

    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    impl MoeServer {
        /// `events/subscribe {match_id, url}` and `events/unsubscribe {id}`.
        pub(crate) async fn webhook_request(
            &self,
            method: &str,
            p: Value,
            ctx: RequestContext<RoleServer>,
        ) -> Result<CustomResult, McpError> {
            let player = self.caller(&ctx)?;
            if method == "events/unsubscribe" {
                let id = p["id"].as_str().unwrap_or_default();
                return Ok(CustomResult::new(
                    json!({"removed": self.webhooks.remove(id, &player)}),
                ));
            }
            let url = p["url"].as_str().unwrap_or_default().to_owned();
            check_url(&url).map_err(|e| McpError::invalid_params(e, None))?;
            let id = p["match_id"]
                .as_str()
                .and_then(|m| parse_uri(&seat_uri(&MatchId::new(m))))
                .ok_or_else(|| McpError::invalid_params("events/subscribe needs a match_id", None))?
                .0;
            let seat = self.seat_in(&ctx, &id).await?;
            if self.webhooks.count(&player) >= PER_PLAYER {
                return Err(McpError::invalid_request(
                    format!("at most {PER_PLAYER} webhooks; remove one with events/unsubscribe"),
                    None,
                ));
            }
            let secret = new_secret();
            let mut r = [0u8; 8];
            getrandom::fill(&mut r).map_err(|e| McpError::internal_error(e.to_string(), None))?;
            let sub_id = format!(
                "wh_{}",
                r.iter().map(|b| format!("{b:02x}")).collect::<String>()
            );
            let mut cursor = p["cursor"].as_u64().unwrap_or(0);
            let (me, hooks, sid) = (self.clone(), self.webhooks.clone(), sub_id.clone());
            let key = secret.clone();
            let task = tokio::spawn(async move {
                let until = tokio::time::Instant::now() + MAX_LIFE;
                while tokio::time::Instant::now() < until {
                    let (m, from) = (id.clone(), cursor);
                    let Ok(evs) = me.on_matches(move |s| s.events_since(&m, from)).await else {
                        break;
                    };
                    let mut ended = false;
                    for (i, e) in evs.iter().take(POLL_MAX).enumerate() {
                        ended |= matches!(e, Event::MatchEnded(_));
                        let Some((kind, data)) = translate(&seat, e) else {
                            continue;
                        };
                        let mut ev = occurrence(&id, cursor + i as u64, kind, data);
                        ev["cursor"] = json!(cursor + i as u64 + 1);
                        let eid = ev["eventId"].as_str().unwrap_or_default().to_owned();
                        let (sender, url, key, body) = (
                            hooks.sender.clone(),
                            url.clone(),
                            key.clone(),
                            ev.to_string(),
                        );
                        let _ = tokio::task::spawn_blocking(move || {
                            deliver(sender.as_ref(), &url, &key, &eid, now(), &body)
                        })
                        .await;
                    }
                    cursor += evs.len().min(POLL_MAX) as u64;
                    if ended {
                        break;
                    }
                    tokio::time::sleep(STREAM_EVERY).await;
                }
                hooks.lock().remove(&sid);
            });
            self.webhooks
                .lock()
                .insert(sub_id.clone(), (player, task.abort_handle()));
            Ok(CustomResult::new(json!({
                "id": sub_id,
                "secret": secret,
                "signature": "Standard Webhooks: webhook-id, webhook-timestamp, webhook-signature v1 = base64 HMAC-SHA256 of id.timestamp.body",
            })))
        }
    }
}
