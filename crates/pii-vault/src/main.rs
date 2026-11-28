//! pii-vault service: OpenBao key service + Postgres `moe_pii` store, served
//! over HTTP on the internal `pii` network. Config from env: `OPENBAO_ADDR`,
//! `OPENBAO_TOKEN`, `DATABASE_URL`, `PII_VAULT_CALLERS` (`role:token` lines), each
//! secret also as a `<NAME>_FILE` secret file, which wins; `MOE_LISTEN` or `PORT`.

use mandate_pii_vault::tls::TlsFiles;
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
    // MOE_TLS_* set: listen over mTLS (clients need a cert from the private CA).
    let tls = TlsFiles::from_env()
        .and_then(|t| t.map(|t| t.server_config()).transpose())
        .unwrap_or_else(|e| fail("tls", e));
    if std::env::args().nth(1).as_deref() == Some("rewrap") {
        // After `bao write -f transit/keys/pii-kek/rotate`: move every stored key to the new version.
        let n = vault.rewrap_all(500).unwrap_or_else(|e| fail("rewrap", e));
        eprintln!("pii-vault: rewrapped {n} data keys");
        return;
    }
    let callers = mandate_pii_vault::secret::from_env("PII_VAULT_CALLERS")
        .and_then(|t| t.ok_or_else(|| "PII_VAULT_CALLERS_FILE and PII_VAULT_CALLERS unset".into()))
        .and_then(|t| server::Callers::parse(&t))
        .unwrap_or_else(|e| fail("callers", e));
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
        server::serve(&addr, &vault, &callers, tls).unwrap_or_else(|e| fail("listen", e));
    });
}
