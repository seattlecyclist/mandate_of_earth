//! Settings from environment variables and secret files. Secrets are read from
//! files named by `*_FILE` variables, or else from the variable without the
//! suffix (Kamal passes role secrets as variables). `MOE_ANTHROPIC_API_KEY`
//! is read by the house proxy itself.

use std::path::PathBuf;

use mandate_api_gateway::Config as GatewayConfig;
use mandate_match_server::actor::Pace;
use mandate_pii_vault::HttpVault;

/// Everything `moe-server` is configured with.
#[derive(Clone)]
pub struct Settings {
    /// Listen address for every route.
    pub listen: String,
    /// Public site origin: OAuth issuer and the base of every link.
    pub site: String,
    /// The MCP resource (token audience), `<site>/mcp`.
    pub mcp_resource: String,
    /// Host headers `/mcp` accepts (DNS-rebinding guard).
    pub mcp_hosts: Vec<String>,
    /// API gateway settings.
    pub gateway: GatewayConfig,
    /// Postgres URL for sessions, OAuth grants, match logs and feedback.
    pub database_url: Option<String>,
    /// pii-vault service address and this caller's token.
    pub vault_url: String,
    vault_token: String,
    /// Ed25519 seed (base64url) of the OAuth signing key.
    pub oauth_seed: String,
    /// Ed25519 seed (64 hex digits) that signs match logs.
    pub log_key: String,
    /// Key (32+ bytes) that seals MCP consent state; the same on every instance.
    pub mcp_state_key: Vec<u8>,
    /// Invite signing key; turns the share routes and `share_invite` on.
    pub invite_key: Option<String>,
    /// Mail provider key and sender; unset means the dev mail file (loopback only).
    pub mail: Option<(String, String)>,
    /// `postmark` (default) or `resend`.
    pub mail_provider: String,
    /// Postmark message stream (default `outbound`).
    pub mail_stream: String,
    /// Dev only: append sign-in tokens to this file instead of emailing them.
    pub dev_mail_file: Option<PathBuf>,
    /// Folder holding `<country>.json` maps.
    pub maps_dir: String,
    /// Countries with rooms.
    pub countries: Vec<String>,
    /// Seconds between a country's rooms when nobody joins.
    pub room_interval_secs: u64,
    /// Seconds from a room's first join to its start.
    pub join_wait_secs: u64,
    /// Seconds a private room waits for its host to start it before closing.
    pub private_wait_secs: u64,
    /// Most play-now matches running at once.
    pub max_instant: usize,
    /// Match timings.
    pub pace: Pace,
    /// Most matches running at once.
    pub max_live: usize,
    /// Run rooms nobody joined (spends house fund with nobody playing).
    pub run_empty: bool,
    /// House fund ledger file; set only when a house model key is present.
    pub house_ledger: Option<PathBuf>,
    /// Folder of built MCP App views (`lobby.html`, ...); unset serves none.
    pub mcp_views: Option<PathBuf>,
    /// Async worker threads.
    pub workers: usize,
    /// Emails whose players may open the admin console (`MOE_ADMIN_EMAILS`, a
    /// secret: personal data, never in git). Empty turns the console off.
    pub admin_emails: Vec<String>,
}

fn var(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn need(k: &str) -> Result<String, String> {
    var(k).ok_or_else(|| format!("{k} is not set"))
}

/// A secret from the file named by `k` (`X_FILE`), or else from the variable
/// `X` itself (how Kamal passes secrets to app roles).
fn secret(k: &str) -> Result<Option<String>, String> {
    match var(k) {
        None => Ok(k
            .strip_suffix("_FILE")
            .and_then(var)
            .map(|v| v.trim().to_owned())),
        Some(path) => std::fs::read_to_string(path)
            .map(|s| Some(s.trim().to_owned()))
            .map_err(|_| format!("{k} is unreadable")),
    }
}

fn need_secret(k: &str) -> Result<String, String> {
    secret(k)?.ok_or_else(|| format!("{k} is not set"))
}

fn list(v: &str) -> Vec<String> {
    v.split(',')
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

fn num<T: std::str::FromStr>(k: &str, default: T) -> Result<T, String> {
    var(k).map_or(Ok(default), |v| {
        v.parse().map_err(|_| format!("{k} is not a number"))
    })
}

/// Match timings by name: `live` (about five minutes a match) or `fast`
/// (seconds, for local end-to-end tests).
pub fn pace(name: &str) -> Result<Pace, String> {
    match name {
        "live" => Ok(Pace::LIVE),
        "fast" => Ok(Pace::FAST),
        _ => Err(format!("MOE_PACE must be live or fast, not {name:?}")),
    }
}

/// True for a loopback listen address, the only place dev shortcuts work.
pub fn is_loopback(addr: &str) -> bool {
    addr.starts_with("127.0.0.1:") || addr.starts_with("[::1]:") || addr.starts_with("localhost:")
}

/// Admin emails, comma separated, normalised like sign-in does. A malformed
/// entry is an error (without echoing it), so a typo can't silently lock out.
pub fn admin_emails(v: &str) -> Result<Vec<String>, String> {
    list(v)
        .iter()
        .map(|e| {
            mandate_api_gateway::validate::email(e)
                .ok_or_else(|| "MOE_ADMIN_EMAILS has a malformed address".to_owned())
        })
        .collect()
}

impl Settings {
    /// Read the environment. Fails closed: a missing secret is an error, and
    /// the dev mail file is refused unless the server listens on loopback.
    pub fn from_env() -> Result<Settings, String> {
        let listen = var("MOE_LISTEN").unwrap_or_else(|| "0.0.0.0:8080".into());
        let site = var("MOE_SITE_URL").unwrap_or_else(|| "https://mandateofearth.com".into());
        let defaults = GatewayConfig::default();
        let gateway = GatewayConfig {
            allowed_origins: var("GATEWAY_ALLOWED_ORIGINS")
                .map_or(vec![site.clone()], |v| list(&v)),
            rp_id: var("GATEWAY_RP_ID").unwrap_or(defaults.rp_id.clone()),
            client_ip_header: var("GATEWAY_CLIENT_IP_HEADER"),
            behind_cloudflare: var("GATEWAY_BEHIND_CLOUDFLARE").is_some_and(|v| v == "1"),
            site_url: site.clone(),
            ..defaults
        };
        let mail = match secret("MAIL_API_KEY_FILE")? {
            Some(key) => Some((key, need("MAIL_FROM")?)),
            None => None,
        };
        let dev_mail_file = var("MOE_DEV_MAIL_FILE").map(PathBuf::from);
        if mail.is_none() && (dev_mail_file.is_none() || !is_loopback(&listen)) {
            return Err(
                "MAIL_API_KEY_FILE is not set (MOE_DEV_MAIL_FILE works only on loopback)".into(),
            );
        }
        let state_key = need_secret("MOE_MCP_STATE_KEY_FILE")?.into_bytes();
        let house_ledger = var(mandate_house_proxy::prod::KEY_VAR).map(|_| {
            PathBuf::from(
                var("MOE_HOUSE_LEDGER").unwrap_or_else(|| "/data/house-ledger.json".into()),
            )
        });
        Ok(Settings {
            mcp_resource: var("MOE_MCP_RESOURCE").unwrap_or_else(|| format!("{site}/mcp")),
            mcp_hosts: list(&var("MOE_MCP_HOSTS").unwrap_or_else(|| "mandateofearth.com".into())),
            gateway,
            database_url: secret("DATABASE_URL_FILE")?,
            vault_url: need("PII_VAULT_URL")?,
            vault_token: need_secret("PII_VAULT_TOKEN_FILE")?,
            oauth_seed: need_secret("OAUTH_SIGNING_KEY_FILE")?,
            log_key: need_secret("MATCH_LOG_KEY_FILE")?,
            mcp_state_key: state_key,
            invite_key: secret("SOCIAL_INVITE_KEY_FILE")?,
            mail,
            mail_provider: var("MAIL_PROVIDER").unwrap_or_else(|| "postmark".into()),
            mail_stream: var("MAIL_MESSAGE_STREAM").unwrap_or_else(|| "outbound".into()),
            dev_mail_file,
            maps_dir: var("MOE_MAPS_DIR").unwrap_or_else(|| "/app/maps".into()),
            countries: list(&var("MOE_COUNTRIES").unwrap_or_else(|| "us".into())),
            room_interval_secs: num("MOE_ROOM_INTERVAL_SECS", 1_800)?,
            join_wait_secs: num("MOE_JOIN_WAIT_SECS", 60)?,
            private_wait_secs: num("MOE_PRIVATE_WAIT_SECS", 1_800)?,
            max_instant: num("MOE_MAX_INSTANT", 5)?,
            pace: pace(&var("MOE_PACE").unwrap_or_else(|| "live".into()))?,
            max_live: num("MOE_MAX_LIVE", 20)?,
            run_empty: var("MOE_RUN_EMPTY").is_some_and(|v| v == "1"),
            house_ledger,
            mcp_views: var("MOE_MCP_VIEWS").map(PathBuf::from),
            workers: num("MOE_WORKERS", 2)?,
            admin_emails: admin_emails(&secret("MOE_ADMIN_EMAILS_FILE")?.unwrap_or_default())?,
            listen,
            site,
        })
    }

    /// The pii-vault client for this process's caller token.
    pub fn vault(&self) -> Result<HttpVault, String> {
        HttpVault::new(&self.vault_url, &self.vault_token).map_err(|e| e.to_string())
    }
}
