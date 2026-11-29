//! Sign-in mail over a transactional email API (Postmark or Resend). Credentials come from a file, never from git.

use crate::Mailer;
use std::time::Duration;

/// The sign-in email text. With a code, it can be typed where the person asked for the link.
fn text(link: &str, code: Option<&str>) -> String {
    let typed = code.map_or(String::new(), |c| {
        format!("\n\nOr type this code where you asked for the link: {c}")
    });
    format!("Open this link to sign in. It works once and expires in 15 minutes:\n\n{link}{typed}\n\nIf you did not ask for it, ignore this email.")
}
use zeroize::Zeroizing;

/// Sends sign-in links through Resend's HTTPS API.
pub struct ResendMailer {
    key: Zeroizing<String>,
    from: String,
    site_url: String,
    agent: ureq::Agent,
}

impl ResendMailer {
    /// `from` like `Mandate of Earth <hello@mandateofearth.com>`; `site_url` like `https://mandateofearth.com`.
    pub fn new(api_key: &str, from: &str, site_url: &str) -> Result<Self, String> {
        let site_url = site_url.trim_end_matches('/').to_string();
        if !site_url.starts_with("https://") || api_key.len() < 16 || from.contains(['\r', '\n']) {
            return Err("bad mailer settings".into());
        }
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(8))
            .redirects(0)
            .build();
        Ok(Self {
            key: Zeroizing::new(api_key.into()),
            from: from.into(),
            site_url,
            agent,
        })
    }

    /// The token rides in the URL fragment, so it is never sent to a server, logged or put in a Referer.
    fn body(&self, to: &str, token: &str, code: Option<&str>) -> serde_json::Value {
        let link = format!("{}/signin#token={token}", self.site_url);
        serde_json::json!({
            "from": self.from,
            "to": [to],
            "subject": "Your Mandate of Earth sign-in link",
            "text": text(&link, code),
        })
    }
}

impl Mailer for ResendMailer {
    fn send_login(&self, to: &str, token: &str) {
        self.send(to, token, None);
    }
    fn send_login_code(&self, to: &str, token: &str, code: &str) {
        self.send(to, token, Some(code));
    }
}

impl ResendMailer {
    fn send(&self, to: &str, token: &str, code: Option<&str>) {
        let auth = Zeroizing::new(format!("Bearer {}", self.key.as_str()));
        let sent = self
            .agent
            .post("https://api.resend.com/emails")
            .set("Authorization", &auth)
            .send_json(self.body(to, token, code));
        if let Err(e) = sent {
            // Status or transport kind only: never the address, token or response body.
            let kind = match e {
                ureq::Error::Status(c, _) => format!("status {c}"),
                ureq::Error::Transport(t) => format!("{:?}", t.kind()),
            };
            eprintln!("mailer: send failed ({kind})");
        }
    }
}

/// Sends sign-in links through Postmark's HTTPS API.
pub struct PostmarkMailer {
    token: Zeroizing<String>,
    from: String,
    stream: String,
    site_url: String,
    agent: ureq::Agent,
}

impl PostmarkMailer {
    /// `token` is the Postmark server token; `stream` is the message stream (`outbound` is the transactional default).
    pub fn new(token: &str, from: &str, stream: &str, site_url: &str) -> Result<Self, String> {
        let site_url = site_url.trim_end_matches('/').to_string();
        let bad = |s: &str| s.is_empty() || s.contains(['\r', '\n']);
        if !site_url.starts_with("https://") || token.len() < 16 || bad(from) || bad(stream) {
            return Err("bad mailer settings".into());
        }
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(8))
            .redirects(0)
            .build();
        Ok(Self {
            token: Zeroizing::new(token.into()),
            from: from.into(),
            stream: stream.into(),
            site_url,
            agent,
        })
    }

    fn body(&self, to: &str, token: &str, code: Option<&str>) -> serde_json::Value {
        let link = format!("{}/signin#token={token}", self.site_url);
        serde_json::json!({
            "From": self.from,
            "To": to,
            "Subject": "Your Mandate of Earth sign-in link",
            "TextBody": text(&link, code),
            "MessageStream": self.stream,
            // The link carries a secret: keep Postmark from rewriting it or storing it in click tracking.
            "TrackLinks": "None",
            "TrackOpens": false,
        })
    }
}

impl Mailer for PostmarkMailer {
    fn send_login(&self, to: &str, token: &str) {
        self.send(to, token, None);
    }
    fn send_login_code(&self, to: &str, token: &str, code: &str) {
        self.send(to, token, Some(code));
    }
}

impl PostmarkMailer {
    fn send(&self, to: &str, token: &str, code: Option<&str>) {
        let sent = self
            .agent
            .post("https://api.postmarkapp.com/email")
            .set("X-Postmark-Server-Token", &self.token)
            .set("Accept", "application/json")
            .send_json(self.body(to, token, code));
        if let Err(e) = sent {
            let kind = match e {
                ureq::Error::Status(c, _) => format!("status {c}"),
                ureq::Error::Transport(t) => format!("{:?}", t.kind()),
            };
            eprintln!("mailer: send failed ({kind})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_uses_fragment_and_settings_are_checked() {
        let m = ResendMailer::new(
            &"k".repeat(20),
            "MoE <hello@mandateofearth.com>",
            "https://mandateofearth.com/",
        )
        .unwrap();
        let b = m.body("a@example.com", "TOK", None);
        assert!(b["text"]
            .as_str()
            .unwrap()
            .contains("https://mandateofearth.com/signin#token=TOK"));
        assert_eq!(b["to"][0], "a@example.com");
        assert!(!b["text"].as_str().unwrap().contains("code"));
        let with = m.body("a@example.com", "TOK", Some("123456"));
        assert!(with["text"]
            .as_str()
            .unwrap()
            .contains("this code where you asked for the link: 123456"));
        assert!(ResendMailer::new("short", "x", "https://x.com").is_err());
        assert!(ResendMailer::new(&"k".repeat(20), "x", "http://x.com").is_err());
        assert!(ResendMailer::new(&"k".repeat(20), "x\r\nBcc: e@x.com", "https://x.com").is_err());
    }

    #[test]
    fn postmark_body_has_stream_and_no_tracking_and_settings_are_checked() {
        let m = PostmarkMailer::new(
            &"k".repeat(20),
            "MoE <hello@mandateofearth.com>",
            "outbound",
            "https://mandateofearth.com/",
        )
        .unwrap();
        let b = m.body("a@example.com", "TOK", None);
        assert!(b["TextBody"]
            .as_str()
            .unwrap()
            .contains("https://mandateofearth.com/signin#token=TOK"));
        assert_eq!(
            (
                b["To"].as_str(),
                b["MessageStream"].as_str(),
                b["TrackLinks"].as_str()
            ),
            (Some("a@example.com"), Some("outbound"), Some("None"))
        );
        let ok = |from: &str, stream: &str, site: &str| {
            PostmarkMailer::new(&"k".repeat(20), from, stream, site).is_ok()
        };
        assert!(!ok("x", "", "https://x.com"));
        assert!(!ok("x", "outbound", "http://x.com"));
        assert!(!ok("x\r\nBcc: e@x.com", "outbound", "https://x.com"));
        assert!(PostmarkMailer::new("short", "x", "outbound", "https://x.com").is_err());
    }
}
