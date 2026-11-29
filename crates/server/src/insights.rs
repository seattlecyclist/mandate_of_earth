//! Durable metrics for the admin console, read from the game's Postgres:
//! sign-ups, sessions, connected agents, civilizations, feedback and every
//! finished match. Only counts and pseudonymous ids leave this module; emails
//! live in the pii-vault and are never read here. Match logs are parsed once
//! each and kept as small summaries, so a console poll reads only new rows.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use postgres::{Client, NoTls};
use serde::Serialize;
use serde_json::{json, Value};

/// A match with no early victory runs this many seasons.
const FULL_MATCH: u64 = 40;
/// Days of daily series.
const DAYS: u64 = 30;
/// Finished matches listed individually.
const RECENT: usize = 25;
/// New match logs parsed per poll at most (the rest come on the next poll).
const BATCH: i64 = 500;

const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS admin_signups (
    player TEXT PRIMARY KEY CHECK (length(player) <= 128),
    at     BIGINT NOT NULL
)";

/// One finished match, as the console needs it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MatchSum {
    /// Match id.
    pub id: String,
    /// Country map.
    pub country: String,
    /// Start, unix seconds.
    pub started_at: u64,
    /// When its log was saved (the end), unix seconds.
    pub ended_at: u64,
    /// Seats played by players' own agents.
    pub players: u64,
    /// Winning seat name and who sat there (`player_mcp`, `house`, `autopilot`).
    pub winner: Option<(String, String)>,
    /// Victory path, `score` when nobody won early.
    pub path: String,
    /// Seasons played.
    pub seasons: u64,
    /// Moments by how they were decided: `player`, `model`, `scripted`, `failed`, `deadline`.
    pub moments: BTreeMap<String, u64>,
    /// House fund spent, micro-dollars.
    pub house_micros: u64,
    /// Server build that played it.
    pub build: String,
}

fn snake(kind: &str) -> String {
    match kind {
        "PlayerMcp" => "player_mcp".into(),
        other => other.to_ascii_lowercase(),
    }
}

/// Summarise a match record (the signed log's `body`, parsed).
pub fn summarize(r: &Value, ended_at: u64) -> MatchSum {
    let s = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let seats = r["seats"].as_array().cloned().unwrap_or_default();
    let mut moments = BTreeMap::new();
    let mut house_micros = 0;
    for m in r["moments"].as_array().into_iter().flatten() {
        *moments.entry(s(&m["source"])).or_insert(0) += 1;
        house_micros += m["cost_micros"].as_u64().unwrap_or(0);
    }
    let out = &r["outcome"];
    // No early victory: the top of the final standings won on score.
    let top = r["standings"]
        .as_array()
        .and_then(|st| st.iter().find(|x| x["place"] == 1))
        .and_then(|x| x["bloc"].as_u64());
    let winner = out["winner"]
        .as_u64()
        .or(top)
        .and_then(|i| seats.get(i as usize))
        .map(|seat| (s(&seat["seat"]), snake(&s(&seat["kind"]))));
    MatchSum {
        id: s(&r["match_id"]),
        country: s(&r["country"]),
        started_at: r["started_at"].as_u64().unwrap_or(0),
        ended_at,
        players: seats.iter().filter(|x| x["kind"] == "PlayerMcp").count() as u64,
        winner,
        path: out["path"].as_str().unwrap_or("score").to_owned(),
        seasons: out["season"].as_u64().unwrap_or(FULL_MATCH),
        moments,
        house_micros,
        build: s(&r["build"]),
    }
}

/// Aggregate figures over finished matches, for `now`.
pub fn aggregate(ms: &[MatchSum], now: u64) -> Value {
    let day0 = (now / 86_400).saturating_sub(DAYS - 1);
    let mut daily = vec![(0u64, 0u64); DAYS as usize];
    let (mut paths, mut countries, mut sources) = (
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::<String, u64>::new(),
    );
    let mut wins = BTreeMap::new();
    for m in ms {
        if let Some(d) = (m.ended_at / 86_400).checked_sub(day0) {
            if let Some(slot) = daily.get_mut(d as usize) {
                slot.0 += 1;
                slot.1 += u64::from(m.players > 0);
            }
        }
        *paths.entry(m.path.clone()).or_insert(0u64) += 1;
        *countries.entry(m.country.clone()).or_insert(0u64) += 1;
        for (k, n) in &m.moments {
            *sources.entry(k.clone()).or_default() += n;
        }
        let who = m.winner.as_ref().map_or("none", |w| w.1.as_str());
        *wins.entry(who.to_owned()).or_insert(0u64) += 1;
    }
    let n = ms.len() as u64;
    let answered = sources.get("player").copied().unwrap_or(0);
    let missed = sources.get("deadline").copied().unwrap_or(0);
    let mut recent: Vec<&MatchSum> = ms.iter().collect();
    recent.sort_by_key(|m| std::cmp::Reverse(m.ended_at));
    recent.truncate(RECENT);
    json!({
        "total": n,
        "last_24h": ms.iter().filter(|m| m.ended_at + 86_400 > now).count(),
        "with_players": ms.iter().filter(|m| m.players > 0).count(),
        "avg_seasons": if n == 0 { 0.0 } else { ms.iter().map(|m| m.seasons).sum::<u64>() as f64 / n as f64 },
        "house_micros": ms.iter().map(|m| m.house_micros).sum::<u64>(),
        "max_house_micros": ms.iter().map(|m| m.house_micros).max().unwrap_or(0),
        "paths": paths,
        "countries": countries,
        "winners": wins,
        "moments": sources,
        "player_answer_rate": if answered + missed == 0 { Value::Null } else { json!(answered as f64 / (answered + missed) as f64) },
        "daily": daily.iter().enumerate().map(|(i, (all, pl))| json!({"day": (day0 + i as u64) * 86_400, "matches": all, "with_players": pl})).collect::<Vec<_>>(),
        "recent": recent,
    })
}

#[derive(Default)]
struct Cache {
    seen: HashSet<String>,
    sums: Vec<MatchSum>,
    upto: f64,
}

/// The console's Postgres reader (its own connection).
pub struct Insights {
    client: Mutex<Client>,
    cache: Mutex<Cache>,
    session_ttl: u64,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Insights {
    /// Connect and create the sign-up table. `session_ttl` dates sign-ups recovered from sessions.
    pub fn connect(url: &str, session_ttl: u64) -> Result<Insights, String> {
        let mut client = Client::connect(url, NoTls).map_err(|e| format!("insights db: {e}"))?;
        client
            .batch_execute(SCHEMA)
            .map_err(|e| format!("insights db: {e}"))?;
        Ok(Insights {
            client: Mutex::new(client),
            cache: Mutex::new(Cache::default()),
            session_ttl,
        })
    }

    /// Record a new account. Blocking.
    pub fn signed_up(&self, player: &str, at: u64) {
        let r = lock(&self.client).execute(
            "INSERT INTO admin_signups (player, at) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            &[&player, &(at as i64)],
        );
        if r.is_err() {
            crate::obs::line("admin", &[("outcome", &"signup_not_saved")]);
        }
    }

    fn count(c: &mut Client, sql: &str, args: &[&(dyn postgres::types::ToSql + Sync)]) -> Value {
        c.query_one(sql, args)
            .ok()
            .and_then(|r| r.try_get::<_, i64>(0).ok())
            .map_or(Value::Null, |n| json!(n))
    }

    /// Every durable figure. Blocking. A query that fails shows as `null`.
    pub fn read(&self, now: u64) -> Value {
        let mut c = lock(&self.client);
        let now_i = now as i64;
        // Accounts made before this table existed: dated by their first session.
        let _ = c.execute(
            "INSERT INTO admin_signups (player, at) SELECT player, min(exp) - $1 FROM gw_sessions \
             GROUP BY player ON CONFLICT DO NOTHING",
            &[&(self.session_ttl as i64)],
        );
        let day0 = (now / 86_400).saturating_sub(DAYS - 1) as i64 * 86_400;
        let daily: Vec<Value> = c
            .query(
                "SELECT (at / 86400) * 86400 AS d, count(*) FROM admin_signups WHERE at >= $1 GROUP BY d ORDER BY d",
                &[&day0],
            )
            .map(|rows| rows.iter().map(|r| json!({"day": r.get::<_, i64>(0), "signups": r.get::<_, i64>(1)})).collect())
            .unwrap_or_default();
        let feedback: BTreeMap<String, i64> = c
            .query(
                "SELECT status, count(*) FROM feedback_reports GROUP BY status",
                &[],
            )
            .map(|rows| rows.iter().map(|r| (r.get(0), r.get(1))).collect())
            .unwrap_or_default();
        let out = json!({
            "signups": {
                "total": Self::count(&mut c, "SELECT count(*) FROM admin_signups", &[]),
                "last_24h": Self::count(&mut c, "SELECT count(*) FROM admin_signups WHERE at > $1", &[&(now_i - 86_400)]),
                "last_7d": Self::count(&mut c, "SELECT count(*) FROM admin_signups WHERE at > $1", &[&(now_i - 7 * 86_400)]),
                "daily": daily,
            },
            "players": {
                "signed_in_now": Self::count(&mut c, "SELECT count(DISTINCT player) FROM gw_sessions WHERE exp > $1", &[&now_i]),
                "agents_connected": Self::count(&mut c, "SELECT count(DISTINCT player) FROM gw_families WHERE exp > $1", &[&now_i]),
                "civilizations": Self::count(&mut c, "SELECT count(*) FROM world_civs", &[]),
                "played": Self::count(&mut c, "SELECT count(DISTINCT player_key) FROM match_player_links", &[]),
                "returned": Self::count(&mut c, "SELECT count(*) FROM (SELECT player_key FROM match_player_links GROUP BY player_key HAVING count(*) > 1) t", &[]),
            },
            "feedback": {
                "total": feedback.values().sum::<i64>(),
                "last_7d": Self::count(&mut c, "SELECT count(*) FROM feedback_reports WHERE created > $1", &[&(now_i - 7 * 86_400)]),
                "by_status": feedback,
            },
        });
        let matches = self.matches(&mut c, now);
        let mut out = out;
        out["matches"] = matches;
        out
    }

    /// One finished match for the console's replay view: seats, outcome and
    /// every moment with its public statement. Player pseudonyms and agents'
    /// private reasons stay out. Blocking.
    pub fn match_record(&self, id: &str) -> Option<Value> {
        let row = lock(&self.client)
            .query_opt("SELECT signed FROM match_logs WHERE match_id = $1", &[&id])
            .ok()??;
        let signed: Value = serde_json::from_str(&row.get::<_, String>(0)).ok()?;
        let r: Value = serde_json::from_str(signed["body"].as_str()?).ok()?;
        let pick = |v: &Value, keys: &[&str]| {
            json!(keys
                .iter()
                .map(|k| (k.to_string(), v[*k].clone()))
                .collect::<serde_json::Map<_, _>>())
        };
        let list = |k: &str, keys: &[&str]| {
            r[k].as_array()
                .into_iter()
                .flatten()
                .map(|x| pick(x, keys))
                .collect::<Vec<_>>()
        };
        Some(json!({
            "match_id": r["match_id"], "country": r["country"], "started_at": r["started_at"],
            "build": r["build"], "outcome": r["outcome"],
            "seats": list("seats", &["seat", "kind", "persona", "civ"]),
            "moments": list("moments", &["season", "seat", "round", "source", "cost_micros", "statement"]),
        }))
    }

    fn matches(&self, c: &mut Client, now: u64) -> Value {
        let mut cache = lock(&self.cache);
        let rows = c.query(
            "SELECT match_id, signed, extract(epoch FROM saved_at)::float8 FROM match_logs \
             WHERE saved_at >= to_timestamp($1) ORDER BY saved_at LIMIT $2",
            &[&cache.upto, &BATCH],
        );
        if let Ok(rows) = rows {
            for r in rows {
                let (id, signed, at): (String, String, f64) = (r.get(0), r.get(1), r.get(2));
                cache.upto = cache.upto.max(at);
                if !cache.seen.insert(id) {
                    continue;
                }
                let body = serde_json::from_str::<Value>(&signed).ok().and_then(|v| {
                    v["body"]
                        .as_str()
                        .and_then(|b| serde_json::from_str(b).ok())
                });
                if let Some(b) = body {
                    cache.sums.push(summarize(&b, at as u64));
                }
            }
        }
        aggregate(&cache.sums, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(winner: u64, path: &str) -> Value {
        json!({
            "match_id": "us-1-1", "country": "us", "started_at": 100, "build": "abc",
            "seats": [
                {"seat": "red", "kind": "PlayerMcp", "player": "x"},
                {"seat": "blue", "kind": "House", "persona": "hawk"},
            ],
            "moments": [
                {"source": "player", "cost_micros": 0},
                {"source": "deadline", "cost_micros": 0},
                {"source": "model", "cost_micros": 1200},
            ],
            "outcome": {"winner": winner, "path": path, "season": 25},
        })
    }

    #[test]
    fn summaries_read_the_record() {
        let m = summarize(&record(1, "prosperity"), 5_000);
        assert_eq!(m.players, 1);
        assert_eq!(m.winner, Some(("blue".into(), "house".into())));
        assert_eq!(
            (m.path.as_str(), m.seasons, m.house_micros),
            ("prosperity", 25, 1200)
        );
        assert_eq!(m.moments["deadline"], 1);
        let mut full = record(0, "x");
        full["outcome"] = Value::Null;
        let f = summarize(&full, 5_000);
        assert_eq!((f.path.as_str(), f.seasons, f.winner), ("score", 40, None));
        full["standings"] = json!([{"bloc": 1, "place": 2}, {"bloc": 0, "place": 1}]);
        let w = summarize(&full, 5_000).winner;
        assert_eq!(w, Some(("red".into(), "player_mcp".into())));
    }

    #[test]
    fn aggregates_count_paths_days_and_answer_rate() {
        let now = 40 * 86_400 + 3_600;
        let a = summarize(&record(0, "dominion"), now - 10);
        let b = summarize(&record(1, "renown"), now - 3 * 86_400);
        let v = aggregate(&[a, b], now);
        assert_eq!(
            (v["total"].as_u64(), v["last_24h"].as_u64()),
            (Some(2), Some(1))
        );
        assert_eq!(v["paths"]["dominion"], 1);
        assert_eq!(v["winners"]["player_mcp"], 1);
        assert_eq!(v["player_answer_rate"], 0.5);
        let daily = v["daily"].as_array().unwrap();
        assert_eq!(daily.len(), 30);
        assert_eq!(daily[29]["matches"], 1);
        assert_eq!(v["recent"][0]["path"], "dominion");
    }
}
