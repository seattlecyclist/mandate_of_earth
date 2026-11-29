//! Sign-in mail: Postmark (or Resend) in production, a local file for development.

use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use mandate_api_gateway::mailer::{PostmarkMailer, ResendMailer};
use mandate_api_gateway::Mailer;

use crate::Settings;

/// Dev only: appends `email token` lines to a file (mode 0600). The settings
/// allow it only when the server listens on loopback.
pub struct DevMailFile(Mutex<PathBuf>);

impl Mailer for DevMailFile {
    fn send_login(&self, to: &str, token: &str) {
        let path = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        if let Ok(mut f) = opts.open(&*path) {
            let _ = writeln!(f, "{to} {token}");
        }
    }
}

/// The mailer the settings ask for.
pub fn mailer(s: &Settings) -> Result<Arc<dyn Mailer>, String> {
    match (&s.mail, &s.dev_mail_file) {
        (Some((key, from)), _) => match s.mail_provider.as_str() {
            "postmark" => Ok(Arc::new(PostmarkMailer::new(
                key,
                from,
                &s.mail_stream,
                &s.site,
            )?)),
            "resend" => Ok(Arc::new(ResendMailer::new(key, from, &s.site)?)),
            _ => Err("MAIL_PROVIDER must be postmark or resend".into()),
        },
        (None, Some(path)) => Ok(Arc::new(DevMailFile(Mutex::new(path.clone())))),
        (None, None) => Err("no mailer configured".into()),
    }
}
