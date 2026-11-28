//! Sign-in mail over a transactional email API (Resend). Credentials come from a file, never from git.

use crate::Mailer;
use std::time::Duration;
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
    fn body(&self, to: &str, token: &str) -> serde_json::Value {
        let link = format!("{}/signin#token={token}", self.site_url);
        serde_json::json!({
            "from": self.from,
            "to": [to],
            "subject": "Your Mandate of Earth sign-in link",
            "text": format!("Open this link to sign in. It works once and expires in 15 minutes:\n\n{link}\n\nIf you did not ask for it, ignore this email."),
        })
    }
}

impl Mailer for ResendMailer {
    fn send_login(&self, to: &str, token: &str) {
        let auth = Zeroizing::new(format!("Bearer {}", self.key.as_str()));
        let sent = self
            .agent
            .post("https://api.resend.com/emails")
            .set("Authorization", &auth)
            .send_json(self.body(to, token));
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
        let b = m.body("a@example.com", "TOK");
        assert!(b["text"]
            .as_str()
            .unwrap()
            .contains("https://mandateofearth.com/signin#token=TOK"));
        assert_eq!(b["to"][0], "a@example.com");
        assert!(ResendMailer::new("short", "x", "https://x.com").is_err());
        assert!(ResendMailer::new(&"k".repeat(20), "x", "http://x.com").is_err());
        assert!(ResendMailer::new(&"k".repeat(20), "x\r\nBcc: e@x.com", "https://x.com").is_err());
    }
}
