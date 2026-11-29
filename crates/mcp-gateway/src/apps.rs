//! MCP App views (spec §17, built by workstream K in `web/mcp-apps`).
//!
//! Each view is one self-contained HTML file: every script and the WASM
//! engine are bundled in, so the views name no remote origins. The gateway
//! serves `ui://charter/<view>` as `text/html;profile=mcp-app` with an empty
//! CSP allowlist, and links each tool to its view through
//! `_meta.ui.resourceUri`. A view is only linked once its file exists, so a
//! host never gets a link to a view that isn't there.

use std::collections::BTreeMap;
use std::path::Path;

use rmcp::model::{MetaObject, ReadResourceResult, Resource, ResourceContents};
use serde_json::json;

/// MIME type of an MCP App view.
pub const MIME: &str = "text/html;profile=mcp-app";
/// Largest view file served.
pub const MAX_VIEW: u64 = 2 * 1024 * 1024;

/// Each view, its title and the tools that open it.
pub const VIEWS: [(&str, &str, &[&str]); 6] = [
    ("lobby", "Lobby", &["list_countries"]),
    ("editor", "Charter editor", &["save_charter"]),
    (
        "match-live",
        "Live match",
        &[
            "join_room",
            "get_moment",
            "submit_moment",
            "answer_offers",
            "command",
        ],
    ),
    ("replay", "Replay", &["get_replay"]),
    ("rules", "Rules", &["get_rules"]),
    ("world", "World map", &["get_world"]),
];

/// The URI of a view.
pub fn uri(view: &str) -> String {
    format!("ui://charter/{view}")
}

/// The views that were found, by name.
#[derive(Debug, Clone, Default)]
pub struct Views(BTreeMap<&'static str, String>);

impl Views {
    /// Load `<dir>/<view>.html` for every known view that exists.
    pub fn load(dir: &Path) -> std::io::Result<Self> {
        // A mistyped or unreadable directory stops startup instead of
        // quietly serving no views.
        std::fs::read_dir(dir).map_err(|e| {
            std::io::Error::new(e.kind(), format!("MOE_MCP_VIEWS {}: {e}", dir.display()))
        })?;
        let mut found = BTreeMap::new();
        for (name, _, _) in VIEWS {
            let path = dir.join(format!("{name}.html"));
            match std::fs::metadata(&path) {
                Ok(m) if m.is_file() && m.len() <= MAX_VIEW => {
                    found.insert(name, std::fs::read_to_string(&path)?);
                }
                Ok(_) => {
                    return Err(std::io::Error::other(format!(
                        "{} is not a file under {MAX_VIEW} bytes",
                        path.display()
                    )))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(Self(found))
    }

    /// Views from memory, for tests.
    pub fn from_html(views: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        Self(views.into_iter().collect())
    }

    /// Whether no views were found.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `tool -> view uri` for the views present.
    pub fn links(&self) -> Vec<(&'static str, String)> {
        VIEWS
            .iter()
            .filter(|(v, _, _)| self.0.contains_key(v))
            .flat_map(|(v, _, tools)| tools.iter().map(move |t| (*t, uri(v))))
            .collect()
    }

    /// `resources/list` entries.
    pub fn resources(&self) -> Vec<Resource> {
        VIEWS
            .iter()
            .filter(|(v, _, _)| self.0.contains_key(v))
            .map(|(v, title, _)| {
                Resource::new(uri(v), *v)
                    .with_title(format!("Mandate of Earth: {title}"))
                    .with_mime_type(MIME)
            })
            .collect()
    }

    /// `resources/read` for a `ui://` URI, if it names a present view.
    pub fn read(&self, u: &str) -> Option<ReadResourceResult> {
        let name = u.strip_prefix("ui://charter/")?;
        let html = self.0.get(name)?;
        Some(ReadResourceResult::new(vec![ResourceContents::text(
            html.clone(),
            u,
        )
        .with_mime_type(MIME)
        .with_meta(ui_meta())]))
    }
}

/// Views load nothing remote, and want the host's frame border.
fn ui_meta() -> MetaObject {
    let ui = json!({"csp": {"connectDomains": [], "resourceDomains": []}, "prefersBorder": true});
    MetaObject(serde_json::Map::from_iter([("ui".to_owned(), ui)]))
}

/// The `_meta` that links a tool to its view.
/// Sets both the nested `ui.resourceUri` and the legacy flat `ui/resourceUri`,
/// as the ext-apps SDK does, because some hosts read only the flat key.
pub fn tool_meta(view_uri: &str) -> MetaObject {
    MetaObject(serde_json::Map::from_iter([
        ("ui".to_owned(), json!({"resourceUri": view_uri})),
        ("ui/resourceUri".to_owned(), json!(view_uri)),
    ]))
}

/// Tools only views call (the host hides them from the model).
pub const APP_ONLY: [&str; 1] = ["command"];

/// `_meta` for an app-only tool, linked to its view when there is one.
pub fn app_only_meta(view_uri: Option<&str>) -> MetaObject {
    let mut m = view_uri.map(tool_meta).unwrap_or_default();
    let ui = m.0.entry("ui".to_owned()).or_insert_with(|| json!({}));
    ui["visibility"] = json!(["app"]);
    m
}
