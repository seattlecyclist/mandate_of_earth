//! Map data for the in-Claude boards, one file per country, served by the
//! app-only `get_board_data` tool. The views build writes
//! `board-data/<country>.json` next to the views (each is the tool's
//! structuredContent: `{country, world_gz, cities_gz, regions, nation}`), so
//! a board can draw any country without embedding every map.

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Largest board data file loaded.
pub const MAX_FILE: u64 = 4 * 1024 * 1024;
/// Most countries loaded.
pub const MAX_COUNTRIES: usize = 64;

/// Board data by country id.
#[derive(Debug, Clone, Default)]
pub struct BoardData(BTreeMap<String, Arc<Value>>);

/// A country id the server takes: 2 to 24 of `a-z` and `_`.
pub fn valid_id(id: &str) -> bool {
    (2..=24).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

impl BoardData {
    /// Load `<views>/board-data/*.json`. A missing folder gives no data; a
    /// file that is too big, not JSON or for another country stops startup.
    pub fn load(views: &Path) -> std::io::Result<Self> {
        let dir = views.join("board-data");
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let mut found = BTreeMap::new();
        for e in entries {
            let path = e?.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".json"))
            else {
                continue;
            };
            let bad = |why: &str| std::io::Error::other(format!("{}: {why}", path.display()));
            if !valid_id(id) {
                return Err(bad("country id must be 2 to 24 of a-z and _"));
            }
            if std::fs::metadata(&path)?.len() > MAX_FILE || found.len() >= MAX_COUNTRIES {
                return Err(bad("too big, or too many countries"));
            }
            let v: Value = serde_json::from_slice(&std::fs::read(&path)?)
                .map_err(|e| bad(&format!("not JSON: {e}")))?;
            if v["country"] != id {
                return Err(bad("its country field does not match the file name"));
            }
            found.insert(id.to_owned(), Arc::new(v));
        }
        Ok(Self(found))
    }

    /// Board data from memory, for tests.
    pub fn from_values(v: impl IntoIterator<Item = (String, Value)>) -> Self {
        Self(v.into_iter().map(|(k, v)| (k, Arc::new(v))).collect())
    }

    /// One country's data.
    pub fn get(&self, country: &str) -> Option<Arc<Value>> {
        self.0.get(country).cloned()
    }

    /// Country ids with data.
    pub fn countries(&self) -> Vec<&str> {
        self.0.keys().map(String::as_str).collect()
    }
}
