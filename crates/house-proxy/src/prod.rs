//! Production wiring: key from the environment, HTTPS to the Messages API, spend saved to disk.

use std::path::Path;
use std::sync::Arc;

use crate::anthropic::AnthropicBackend;
use crate::backend::{ApiKey, BackendError};
use crate::config::Config;
use crate::https::HttpsTransport;
use crate::ledger::Snapshot;
use crate::HouseProxy;

/// Environment variable holding the production model API key (set from the secret store).
pub const KEY_VAR: &str = "MOE_ANTHROPIC_API_KEY";

/// Write a snapshot atomically (temp file then rename).
pub fn save_snapshot(snap: &Snapshot, path: &Path) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec(snap).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(tmp, path)
}

/// Read a snapshot; `None` when the file does not exist yet.
pub fn load_snapshot(path: &Path) -> Result<Option<Snapshot>, BackendError> {
    match std::fs::read(path) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|_| BackendError("ledger file is corrupt".into())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(BackendError("cannot read ledger file".into())),
    }
}

impl HouseProxy {
    /// Production proxy: key from [`KEY_VAR`], ledger continued from and saved to `ledger_path`.
    /// Fails if the key is missing or the ledger file is unreadable; the caller should then run
    /// with the kill switch on rather than guess at spend.
    pub fn from_env(cfg: Config, ledger_path: &Path) -> Result<Self, BackendError> {
        let key = ApiKey::from_env(KEY_VAR)?;
        let backend = Arc::new(AnthropicBackend::new(HttpsTransport::new(key)));
        let mut p = HouseProxy::new(cfg, backend);
        if let Some(snap) = load_snapshot(ledger_path)? {
            p = p.restore(snap);
        }
        Ok(p.persist_to(ledger_path.to_path_buf()))
    }
}
