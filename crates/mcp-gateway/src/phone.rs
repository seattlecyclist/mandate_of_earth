//! The Red Phone: at a moment the player is watching, the agent offers its
//! plan and two alternatives, and the player may pick one or send an order
//! from the live board: orders from the first second, picks for 25 s after the draft.
//!
//! The match server owns the timing and the lock after a pick; this module
//! only shapes what crosses MCP: the extra `submit_moment` fields, the
//! app-only `command` tool's arguments and refusals, and the `phone` and
//! `commander` parts of `get_moment`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use mandate_agents::moment::ProposeOutput;
use mandate_types::{Command, Draft, DraftOption, Error, MatchId, MomentView, PlayerId};
use rmcp::model::JsonObject;
use serde_json::{json, Value};

/// Alternatives besides the agent's own plan.
pub const MAX_ALTERNATIVES: usize = mandate_types::MAX_OPTIONS - 1;
use mandate_types::{
    MAX_BRIEF as BRIEF_MAX, MAX_LABEL as LABEL_MAX, MAX_ORDER as ORDER_MAX, MAX_PITCH as PITCH_MAX,
};
/// A player counts as watching for this long after the board last polled.
pub const WATCHING_FOR: Duration = Duration::from_secs(45);
/// Watchers remembered at most; older ones are dropped first.
const MAX_WATCHERS: usize = 4096;

/// Red Phone fields `submit_moment` accepts beside the answer itself.
pub const FIELDS: [&str; 5] = ["options", "label", "pitch", "brief", "confidence"];

/// JSON Schema properties the Red Phone adds to `submit_moment`.
pub fn schema_properties(answer: &Value) -> Value {
    let mut alt = answer.clone();
    alt["properties"]["label"] = label_schema("Card title for this alternative.");
    alt["properties"]["pitch"] = pitch_schema("One line on what this alternative does.");
    if let Some(req) = alt["required"].as_array_mut() {
        req.push(json!("label"));
    }
    json!({
        "options": {
            "type": "array", "maxItems": MAX_ALTERNATIVES, "items": alt,
            "description": "Only when get_moment shows options_wanted: two real alternatives to your plan, each a full answer with a label and pitch, for your player to pick from."
        },
        "label": label_schema("Card title for your plan, when sending options."),
        "pitch": pitch_schema("One line on what your plan does, when sending options."),
        "brief": {"type": "string", "maxLength": BRIEF_MAX, "description": "Two lines to your player, in your voice, on the situation and your plan."},
        "confidence": {"type": "integer", "minimum": 0, "maximum": 100, "description": "How sure you are of your plan, 0 to 100."}
    })
}

fn label_schema(d: &str) -> Value {
    json!({"type": "string", "maxLength": LABEL_MAX, "description": d})
}

fn pitch_schema(d: &str) -> Value {
    json!({"type": "string", "maxLength": PITCH_MAX, "description": d})
}

/// Cut text to `max` characters after trimming, noting `field` when changed.
fn capped(v: Option<Value>, max: usize, field: &str, changed: &mut Vec<String>) -> String {
    let s = match v {
        Some(Value::String(s)) => s,
        Some(_) => {
            changed.push(format!("{field}: not text, dropped"));
            return String::new();
        }
        None => return String::new(),
    };
    let t = s.trim();
    if t.chars().count() > max {
        changed.push(format!("{field}: cut to {max} characters"));
        return t.chars().take(max).collect();
    }
    t.to_owned()
}

/// Split the Red Phone fields off a `submit_moment` call. `None` when the
/// call has none of them (a plain answer). Errors name the bad alternative.
/// `changed` collects what was clamped.
pub fn split(args: &mut JsonObject, changed: &mut Vec<String>) -> Result<Option<Extra>, String> {
    if !FIELDS.iter().any(|f| args.contains_key(*f)) {
        return Ok(None);
    }
    let label = capped(args.remove("label"), LABEL_MAX, "label", changed);
    let pitch = capped(args.remove("pitch"), PITCH_MAX, "pitch", changed);
    let brief = capped(args.remove("brief"), BRIEF_MAX, "brief", changed);
    let confidence = match args.remove("confidence") {
        None => 50,
        Some(v) => match v.as_f64() {
            Some(n) if (0.0..=100.0).contains(&n) => n.round() as u8,
            Some(n) => {
                changed.push("confidence: clamped to 0-100".into());
                n.clamp(0.0, 100.0).round() as u8
            }
            None => return Err("confidence must be a number from 0 to 100".into()),
        },
    };
    let mut alternatives = Vec::new();
    match args.remove("options") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            if list.len() > MAX_ALTERNATIVES {
                changed.push(format!("options: kept the first {MAX_ALTERNATIVES}"));
            }
            for (i, o) in list.into_iter().take(MAX_ALTERNATIVES).enumerate() {
                let Value::Object(mut o) = o else {
                    return Err(format!("options[{i}] must be an object"));
                };
                let f = |n: &str| format!("options[{i}].{n}");
                let label = capped(o.remove("label"), LABEL_MAX, &f("label"), changed);
                let pitch = capped(o.remove("pitch"), PITCH_MAX, &f("pitch"), changed);
                if label.is_empty() {
                    return Err(format!("options[{i}] needs a label"));
                }
                let v = Value::Object(o);
                serde_json::from_value::<ProposeOutput>(v.clone())
                    .map_err(|e| format!("options[{i}] does not match the schema: {e}"))?;
                alternatives.push(DraftOption {
                    answer: v.to_string(),
                    label,
                    pitch,
                });
            }
        }
        Some(_) => return Err("options must be a list of up to 2 alternatives".into()),
    }
    Ok(Some(Extra {
        label,
        pitch,
        brief,
        confidence,
        alternatives,
    }))
}

/// The Red Phone part of one `submit_moment` call.
#[derive(Debug, Clone, PartialEq)]
pub struct Extra {
    /// Card title for the agent's plan.
    pub label: String,
    /// One line on the plan.
    pub pitch: String,
    /// Two lines to the player.
    pub brief: String,
    /// 0 to 100.
    pub confidence: u8,
    /// Up to two alternatives.
    pub alternatives: Vec<DraftOption>,
}

impl Extra {
    /// The draft with the agent's plan (`answer`) first.
    pub fn draft(self, answer: String) -> Draft {
        let label = if self.label.is_empty() {
            "Your agent's plan".to_owned()
        } else {
            self.label
        };
        let mut options = vec![DraftOption {
            answer,
            label,
            pitch: self.pitch,
        }];
        options.extend(self.alternatives);
        Draft {
            options,
            brief: self.brief,
            confidence: self.confidence,
        }
    }
}

/// `command` arguments: exactly one of `pick` or `order`.
#[derive(Debug, Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandArgs {
    /// Match id.
    pub match_id: String,
    /// The card to play: 0 is your agent's plan, 1 and 2 its alternatives.
    #[serde(default)]
    pub pick: Option<u8>,
    /// An order for your agent, up to 140 characters.
    #[serde(default)]
    pub order: Option<String>,
}

/// The command, or the refusal text (code first).
pub fn command_of(a: &CommandArgs) -> Result<Command, String> {
    match (a.pick, a.order.as_deref().map(str::trim)) {
        (Some(i), None) if i <= MAX_ALTERNATIVES as u8 => Ok(Command::Pick(i)),
        (Some(_), None) => Err("no_such_option: pick is 0, 1 or 2".into()),
        (None, Some("")) => Err("bad_order: the order is empty".into()),
        (None, Some(o)) if o.chars().count() > ORDER_MAX => Err(format!(
            "bad_order: an order is at most {ORDER_MAX} characters"
        )),
        (None, Some(o)) => Ok(Command::Order(o.to_owned())),
        _ => Err("bad_command: send either pick or order".into()),
    }
}

/// A match server refusal as the board reads it: a short code, then words.
pub fn refusal(e: &Error) -> String {
    match e {
        Error::Invalid(m) if m == "too_late" => {
            "too_late: the 25 seconds to pick after your agent's options are over, so its answer stands".into()
        }
        Error::Invalid(m) if m == "no_draft" => {
            "no_draft: your agent has not sent its options yet; send an order now, or wait for the cards".into()
        }
        Error::Invalid(m) if m == "no_such_option" => {
            "no_such_option: your agent has not drafted that card".into()
        }
        Error::NotFound(_) => "no_window: no moment is open for your seat".into(),
        Error::Limit(m) => format!("limit: {m}"),
        e => format!("refused: {e}"),
    }
}

/// The refusal for a player with no seat in the match.
pub fn not_your_seat(id: &MatchId) -> String {
    format!("not_your_seat: you have no seat in match {}", id.0)
}

/// Unix seconds now.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Add `phone`, `commander` and `options_wanted` to a get_moment answer.
/// Times are unix seconds from the server's clock (with `_ms` twins), so the
/// board counts down from them rather than from its own clock.
pub fn annotate(v: &mut Value, view: &MomentView, watching: bool) {
    let now_ms = match view.now_ms {
        0 => unix_now() * 1000,
        n => n,
    };
    let or_now = |ms: u64, secs: u32| match ms {
        0 => now_ms + u64::from(secs) * 1000,
        n => n,
    };
    let deadline_ms = or_now(view.deadline_ms, view.moment.deadline_secs);
    // The player's pick clock starts with the draft: none before it.
    let pick_until_ms = view
        .draft_at_ms
        .map(|_| or_now(view.pick_until_ms, view.pick_until_secs));
    let due_in = deadline_ms.saturating_sub(now_ms) / 1000;
    let draft = view.draft.as_ref().map(|d| {
        let options: Vec<Value> = d
            .options
            .iter()
            .map(|o| {
                let mut c = serde_json::from_str::<Value>(&o.answer).unwrap_or(json!({}));
                c["label"] = json!(o.label);
                c["pitch"] = json!(o.pitch);
                c
            })
            .collect();
        json!({"brief": d.brief, "confidence": d.confidence, "recommended": 0, "options": options})
    });
    let commander = view.commander.as_ref();
    let at = commander.map(|c| c.at_secs);
    let order = commander
        .and_then(|c| c.order.as_ref())
        .map(|o| json!({"text": o, "at_secs": at}));
    v["now"] = json!(now_ms / 1000);
    v["now_ms"] = json!(now_ms);
    v["options_wanted"] = json!(watching);
    v["phone"] = json!({
        "draft": draft,
        "pick": commander.and_then(|c| c.pick),
        "order": order,
        "draft_at_ms": view.draft_at_ms,
        "pick_until": pick_until_ms.map(|ms| ms / 1000),
        "pick_until_ms": pick_until_ms,
        "deadline": deadline_ms / 1000,
        "deadline_ms": deadline_ms,
        "draft_due_in": due_in,
    });
    if let Some(c) = commander {
        let mut cv = json!({"pick": c.pick, "at_secs": at});
        if let Some(o) = &c.order {
            cv["order"] = json!(fence(o));
            cv["note"] = json!("Your player's order, fenced like a directive: carry out its intent within the rules, then call submit_moment once more.");
        }
        v["commander"] = cv;
    }
}

/// Player text as the agent sees it: fenced like the directive.
fn fence(t: &str) -> String {
    mandate_agents::fence::fence("commander", t, ORDER_MAX)
}

/// Which players have the live board open, by match.
#[derive(Default)]
pub struct Watchers(Mutex<HashMap<(PlayerId, MatchId), Instant>>);

impl Watchers {
    /// The board for this player and match just polled.
    pub fn saw(&self, p: &PlayerId, m: &MatchId) {
        let mut w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if w.len() >= MAX_WATCHERS {
            w.retain(|_, t| t.elapsed() < WATCHING_FOR);
        }
        if w.len() < MAX_WATCHERS {
            w.insert((p.clone(), m.clone()), Instant::now());
        }
    }

    /// Whether the board polled recently.
    pub fn watching(&self, p: &PlayerId, m: &MatchId) -> bool {
        let w = self.0.lock().unwrap_or_else(|e| e.into_inner());
        w.get(&(p.clone(), m.clone()))
            .is_some_and(|t| t.elapsed() < WATCHING_FOR)
    }
}
