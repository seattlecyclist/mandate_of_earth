//! MCP App views (spec §17, built by workstream K in `web/mcp-apps`).
//!
//! Each view is one self-contained HTML file: every script and the WASM
//! engine are bundled in, so the views name no remote origins. The gateway
//! serves `ui://charter/<view>` as `text/html;profile=mcp-app` with an empty
//! CSP allowlist, and links each tool to its view through
//! `_meta.ui.resourceUri`. A view is only linked once its file exists, so a
//! host never gets a link to a view that isn't there.
//!
//! Links and listings carry `?v=<hash>`, the first 8 hex digits of the
//! view's SHA-256, so every new build is a new resource and a host that
//! cached an old build fetches the new one. Reads accept any version, or
//! none, and always serve the current build.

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
    ("lobby", "Lobby", &["list_countries", "create_private_room"]),
    ("editor", "Charter editor", &["save_charter"]),
    (
        "match-live",
        "Live match",
        // Only the calls that should open a board: Claude mounts a new view
        // for every linked call. command and spectate are the board's own.
        &["join_room", "get_moment", "command", "spectate"],
    ),
    ("replay", "Replay", &["get_replay"]),
    ("rules", "Rules", &["get_rules"]),
    ("world", "World map", &["get_world", "open_war_room"]),
];

/// The unversioned URI of a view.
pub fn uri(view: &str) -> String {
    format!("ui://charter/{view}")
}

/// The URI of a view's current build: `ui://charter/<view>?v=<hash8>`.
pub fn versioned_uri(view: &str, html: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(html.as_bytes());
    let hex: String = h[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}?v={hex}", uri(view))
}

/// The views that were found, by name.
#[derive(Debug, Clone, Default)]
pub struct Views(
    BTreeMap<&'static str, String>,
    /// Map data the boards fetch with `get_board_data`.
    pub crate::board_data::BoardData,
);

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
        Ok(Self(found, crate::board_data::BoardData::load(dir)?))
    }

    /// Views from memory, for tests.
    pub fn from_html(views: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        Self(views.into_iter().collect(), Default::default())
    }

    /// These views with this board data, for tests.
    pub fn with_board_data(mut self, data: crate::board_data::BoardData) -> Self {
        self.1 = data;
        self
    }

    /// One country's board data.
    pub fn board_data(&self, country: &str) -> Option<std::sync::Arc<serde_json::Value>> {
        self.1.get(country)
    }

    /// Countries with board data.
    pub fn board_countries(&self) -> Vec<&str> {
        self.1.countries()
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
            .flat_map(|(v, _, tools)| {
                let u = versioned_uri(v, &self.0[v]);
                tools.iter().map(move |t| (*t, u.clone()))
            })
            .collect()
    }

    /// `resources/list` entries.
    pub fn resources(&self) -> Vec<Resource> {
        VIEWS
            .iter()
            .filter(|(v, _, _)| self.0.contains_key(v))
            .map(|(v, title, _)| {
                Resource::new(versioned_uri(v, &self.0[v]), *v)
                    .with_title(format!("Mandate of Earth: {title}"))
                    .with_mime_type(MIME)
            })
            .collect()
    }

    /// `resources/read` for a `ui://` URI, if it names a present view.
    pub fn read(&self, u: &str) -> Option<ReadResourceResult> {
        let rest = u.strip_prefix("ui://charter/")?;
        let name = match rest.split_once('?') {
            Some((name, q)) if q.starts_with("v=") => name,
            Some(_) => return None,
            None => rest,
        };
        let html = self.0.get(name)?;
        Some(ReadResourceResult::new(vec![ResourceContents::text(
            html.clone(),
            u,
        )
        .with_mime_type(MIME)
        .with_meta(ui_meta(name))]))
    }
}

/// Views load nothing remote, and want the host's frame border.
/// The live board asks Claude to open it full screen.
fn ui_meta(view: &str) -> MetaObject {
    let mut ui =
        json!({"csp": {"connectDomains": [], "resourceDomains": []}, "prefersBorder": true});
    if view == "match-live" {
        ui["preferredDisplayMode"] = json!("fullscreen");
    }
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

/// Tools Claude lists as global entry points (its Artifacts page and sidebar
/// pin), each opening its view with `{}` arguments.
pub const ENTRY_POINTS: [&str; 1] = [crate::war_room::TOOL];

/// `_meta` for an entry-point tool: its view link plus
/// `"openai/ui": {"entrypoints": [{"type": "global"}]}`, the mark Claude reads.
pub fn entry_point_meta(view_uri: &str) -> MetaObject {
    let mut m = tool_meta(view_uri);
    m.0.insert(
        "openai/ui".to_owned(),
        json!({"entrypoints": [{"type": "global"}]}),
    );
    m
}

/// Tools only views call (the host hides them from the model).
pub const APP_ONLY: [&str; 4] = ["command", "spectate", "view_log", "get_board_data"];

/// `_meta` for an app-only tool, linked to its view when there is one.
pub fn app_only_meta(view_uri: Option<&str>) -> MetaObject {
    let mut m = view_uri.map(tool_meta).unwrap_or_default();
    let ui = m.0.entry("ui".to_owned()).or_insert_with(|| json!({}));
    ui["visibility"] = json!(["app"]);
    m
}

/// Whether the request's protocol carries cache hints (2026-07-28 and later).
pub fn cache_hints(ctx: &rmcp::service::RequestContext<rmcp::RoleServer>) -> bool {
    ctx.protocol_version()
        .is_some_and(|v| v >= rmcp::model::ProtocolVersion::V_2026_07_28)
}

/// The MCP Apps extension a host advertises when it can show views.
pub const UI_EXTENSION: &str = "io.modelcontextprotocol/ui";

/// Log once per client name and version whether it advertises views.
pub fn log_client(ctx: &rmcp::service::RequestContext<rmcp::RoleServer>) {
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static SEEN: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    let info = ctx.client_info();
    let name = info
        .as_ref()
        .map_or("-".to_owned(), |i| format!("{}/{}", i.name, i.version));
    let ui = ctx
        .client_capabilities()
        .and_then(|c| c.extensions)
        .is_some_and(|e| e.contains_key(UI_EXTENSION));
    let proto = ctx
        .protocol_version()
        .map_or("-".to_owned(), |v| v.to_string());
    let key = format!("{name} {proto} {ui}");
    let mut seen = SEEN
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if seen.len() >= 256 || !seen.insert(key) {
        return;
    }
    drop(seen);
    log_line(
        "mcp_client",
        &[("client", &name), ("protocol", &proto), ("ui", &ui)],
    );
}

/// One `info tools_list` line per tools/list call: who fetched the tool schemas,
/// on which protocol, and a hash of what they got, to see stale clients.
pub fn log_tools_list(
    ctx: &rmcp::service::RequestContext<rmcp::RoleServer>,
    tools: &[rmcp::model::Tool],
) {
    use sha2::Digest;
    let name = ctx
        .client_info()
        .as_ref()
        .map_or("-".to_owned(), |i| format!("{}/{}", i.name, i.version));
    let proto = ctx
        .protocol_version()
        .map_or("-".to_owned(), |v| v.to_string());
    let json = serde_json::to_string(tools).unwrap_or_default();
    let hash: String = sha2::Sha256::digest(json.as_bytes())[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    log_line(
        "tools_list",
        &[
            ("client", &name),
            ("protocol", &proto),
            ("tools", &tools.len()),
            ("schema", &hash),
        ],
    );
}

/// One `info <kind> key=value` line on stderr, the same shape as the game
/// server's operations log, unless `MOE_LOG=off`. Values are cleaned.
pub fn log_line(kind: &str, fields: &[(&str, &dyn std::fmt::Display)]) {
    use std::fmt::Write as _;
    if std::env::var("MOE_LOG").is_ok_and(|v| v.eq_ignore_ascii_case("off")) {
        return;
    }
    let ok = |c: char| c.is_ascii_alphanumeric() || "/._-:,{}?=".contains(c);
    let mut s = format!("info {kind}");
    for (k, v) in fields {
        let v: String = v
            .to_string()
            .chars()
            .take(160)
            .map(|c| if ok(c) { c } else { '_' })
            .collect();
        let _ = write!(s, " {k}={}", if v.is_empty() { "-".into() } else { v });
    }
    eprintln!("{s}");
}
