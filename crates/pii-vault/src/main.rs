//! pii-vault service: OpenBao key service + Postgres `moe_pii` store, served
//! over HTTP on the internal `pii` network. Config only from env and secret files:
//! `OPENBAO_ADDR`, `OPENBAO_TOKEN_FILE`, `DATABASE_URL_FILE`,
//! `PII_VAULT_CALLERS_FILE` (`role:token` lines), `MOE_LISTEN` or `PORT`.

use mandate_pii_vault::{server, OpenBaoConfig, OpenBaoKeyService, PgStore, Vault};
use std::time::Duration;

fn fail(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("pii-vault: {what}: {e}");
    std::process::exit(1)
}

fn main() {
    let keys = OpenBaoConfig::from_env()
        .and_then(OpenBaoKeyService::new)
        .unwrap_or_else(|e| fail("key service", e));
    keys.renew_token()
        .unwrap_or_else(|e| fail("token renewal (is OpenBao unsealed?)", e));
    let store = PgStore::from_env().unwrap_or_else(|e| fail("database", e));
    let vault = Vault::new(keys, store);
    if std::env::args().nth(1).as_deref() == Some("rewrap") {
        // After `bao write -f transit/keys/pii-kek/rotate`: move every stored key to the new version.
        let n = vault.rewrap_all(500).unwrap_or_else(|e| fail("rewrap", e));
        eprintln!("pii-vault: rewrapped {n} data keys");
        return;
    }
    let callers_path = std::env::var("PII_VAULT_CALLERS_FILE")
        .unwrap_or_else(|e| fail("PII_VAULT_CALLERS_FILE", e));
    let callers = std::fs::read_to_string(callers_path)
        .map_err(|e| e.to_string())
        .and_then(|t| server::Callers::parse(&t))
        .unwrap_or_else(|e| fail("callers file", e));
    let addr = std::env::var("MOE_LISTEN").unwrap_or_else(|_| {
        format!(
            "0.0.0.0:{}",
            std::env::var("PORT").unwrap_or_else(|_| "8080".into())
        )
    });

    std::thread::scope(|s| {
        s.spawn(|| loop {
            std::thread::sleep(Duration::from_secs(24 * 3600));
            if let Err(e) = vault.keys().renew_token() {
                eprintln!("pii-vault: token renewal failed: {e}");
            }
        });
        eprintln!("pii-vault: listening on {addr}");
        server::serve(&addr, &vault, &callers).unwrap_or_else(|e| fail("listen", e));
    });
}
