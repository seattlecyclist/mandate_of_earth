//! The JSON API. One [`Session`] holds a loaded map and at most one match. Every call
//! takes JSON text and returns JSON text: `{"ok": ...}` or `{"error": "..."}`.
//!
//! | op | argument | `ok` |
//! |---|---|---|
//! | `version` | none | engine and log versions |
//! | `load_map` | `MapData` | map id, hash, regions, adjacency |
//! | `new_match` | `{seed, blocs}` | snapshot |
//! | `set_policy` | `{bloc, policy}` (a `PolicyInput`) | snapshot |
//! | `apply` | `{bloc, input}` (a `MomentInput`) | events |
//! | `offer` | `{from, to, offer}` (an `OfferInput`) | offer id |
//! | `step` | none | events, snapshot |
//! | `run_to_end` | none | snapshot |
//! | `snapshot` | none | snapshot |
//! | `log` | none | the `MatchLog` so far |
//! | `replay` | a `MatchLog` | per-season hashes and final snapshot |

use mandate_engine::{game::LOG_VERSION, Tuning};
use mandate_engine::{replay, Map, Match, MatchLog, MomentInput, OfferInput, PolicyInput, State};
use mandate_types::MapData;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

/// A loaded map and the match being played on it.
#[derive(Default)]
pub struct Session {
    map: Option<Arc<Map>>,
    game: Option<Match>,
}

#[derive(Deserialize)]
struct NewMatch {
    seed: u64,
    blocs: usize,
}

#[derive(Deserialize)]
struct SetPolicy {
    bloc: usize,
    policy: PolicyInput,
}

#[derive(Deserialize)]
struct Apply {
    bloc: usize,
    input: MomentInput,
}

#[derive(Deserialize)]
struct MakeOffer {
    from: usize,
    to: usize,
    offer: OfferInput,
}

impl Session {
    /// Run one operation and return the JSON reply.
    pub fn call(&mut self, op: &str, arg: &str) -> String {
        match self.dispatch(op, arg) {
            Ok(v) => json!({ "ok": v }),
            Err(e) => json!({ "error": e }),
        }
        .to_string()
    }

    fn game(&mut self) -> Result<&mut Match, String> {
        self.game
            .as_mut()
            .ok_or_else(|| "no match: call new_match first".to_string())
    }

    fn dispatch(&mut self, op: &str, arg: &str) -> Result<Value, String> {
        fn parse<'a, T: Deserialize<'a>>(arg: &'a str) -> Result<T, String> {
            serde_json::from_str(arg).map_err(|e| format!("bad argument: {e}"))
        }
        match op {
            "version" => Ok(json!({
                "engine": env!("CARGO_PKG_VERSION"),
                "log_version": LOG_VERSION,
                "protocol": mandate_types::PROTOCOL_VERSION,
            })),
            "load_map" => {
                let data: MapData = parse(arg)?;
                let map = Map::load(&data).map_err(|e| e.to_string())?;
                let info = map_info(&map);
                self.map = Some(Arc::new(map));
                self.game = None;
                Ok(info)
            }
            "new_match" => {
                let a: NewMatch = parse(arg)?;
                let map = self.map.clone().ok_or("no map: call load_map first")?;
                let m = Match::new(map, Arc::new(Tuning::default()), a.seed, a.blocs)
                    .map_err(|e| e.to_string())?;
                let snap = snapshot(m.state());
                self.game = Some(m);
                Ok(snap)
            }
            "set_policy" => {
                let a: SetPolicy = parse(arg)?;
                let g = self.game()?;
                g.set_policy(a.bloc, &a.policy).map_err(|e| e.to_string())?;
                Ok(snapshot(g.state()))
            }
            "apply" => {
                let a: Apply = parse(arg)?;
                let ev = self
                    .game()?
                    .apply(a.bloc, a.input)
                    .map_err(|e| e.to_string())?;
                Ok(json!(ev))
            }
            "offer" => {
                let a: MakeOffer = parse(arg)?;
                let id = self
                    .game()?
                    .offer(a.from, a.to, &a.offer)
                    .map_err(|e| e.to_string())?;
                Ok(json!(id))
            }
            "step" => {
                let g = self.game()?;
                let ev = g.step().map_err(|e| e.to_string())?;
                Ok(json!({ "events": ev, "snapshot": snapshot(g.state()) }))
            }
            "run_to_end" => {
                let g = self.game()?;
                g.run_to_end();
                Ok(snapshot(g.state()))
            }
            "snapshot" => Ok(snapshot(self.game()?.state())),
            "log" => Ok(json!(self.game()?.log())),
            "replay" => {
                let log: MatchLog = parse(arg)?;
                let map = self.map.clone().ok_or("no map: call load_map first")?;
                let state =
                    replay(map, Arc::new(Tuning::default()), &log).map_err(|e| e.to_string())?;
                Ok(
                    json!({ "hashes": log.hashes.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>(),
                           "snapshot": snapshot(&state) }),
                )
            }
            other => Err(format!("unknown op {other:?}")),
        }
    }
}

/// Static map facts a viewer needs to draw and label regions.
fn map_info(map: &Map) -> Value {
    json!({
        "id": map.id,
        "name": map.name,
        "hash": format!("{:016x}", map.hash),
        "regions": map.regions.iter().map(|r| json!({"id": r.id.0, "name": r.name})).collect::<Vec<_>>(),
        "adjacency": map.adj,
    })
}

/// What a viewer draws: values as plain numbers for display only. The hash, not these
/// numbers, is what proves two runs agree.
fn snapshot(s: &State) -> Value {
    let regions: Vec<Value> = s
        .regions
        .iter()
        .map(|r| {
            json!({
                "owner": r.owner, "population": r.population.to_f64(), "output": r.output.to_f64(),
                "wellbeing": r.wellbeing.to_f64(), "infrastructure": r.infrastructure.to_f64(),
                "forces": r.forces.to_f64(), "garrison": r.garrison, "unrest": r.unrest, "hubs": r.hubs,
            })
        })
        .collect();
    let blocs: Vec<Value> = s
        .blocs
        .iter()
        .enumerate()
        .map(|(i, b)| {
            json!({
                "treasury": b.treasury.to_f64(), "capital": b.capital, "alive": b.alive,
                "stages": b.stages, "renown": b.renown.to_f64(), "at_war": b.at_war,
                "output": s.bloc_output(i).to_f64(), "population": s.bloc_population(i).to_f64(),
                "forces": s.bloc_forces(i).to_f64(), "record": b.record,
            })
        })
        .collect();
    json!({
        "season": s.season, "hash": format!("{:016x}", s.hash()),
        "regions": regions, "blocs": blocs, "pacts": s.pacts,
        "pending": s.pending.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mandate_engine::testmap;

    fn ok(s: &mut Session, op: &str, arg: &str) -> Value {
        let r: Value = serde_json::from_str(&s.call(op, arg)).unwrap();
        assert!(r.get("error").is_none(), "{op}: {r}");
        r["ok"].clone()
    }

    #[test]
    fn a_session_plays_the_same_match_as_the_engine() {
        let data = testmap::grid(10, 8, 7);
        let mut s = Session::default();
        ok(&mut s, "load_map", &serde_json::to_string(&data).unwrap());
        ok(&mut s, "new_match", r#"{"seed":42,"blocs":4}"#);
        ok(&mut s, "run_to_end", "");

        let map = Arc::new(Map::load(&data).unwrap());
        let mut m = Match::new(map, Arc::new(Tuning::default()), 42, 4).unwrap();
        m.run_to_end();
        let hash = ok(&mut s, "snapshot", "")["hash"].clone();
        assert_eq!(hash, json!(format!("{:016x}", m.state().hash())));
        // The log it wrote replays to the same hash.
        let log = ok(&mut s, "log", "");
        let replayed = ok(&mut s, "replay", &log.to_string());
        assert_eq!(replayed["snapshot"]["hash"], hash);
    }

    #[test]
    fn bad_requests_are_errors_not_panics() {
        let mut s = Session::default();
        for (op, arg) in [
            ("step", ""),
            ("new_match", "{}"),
            ("load_map", "[]"),
            ("nope", ""),
            ("replay", "x"),
        ] {
            let r: Value = serde_json::from_str(&s.call(op, arg)).unwrap();
            assert!(r["error"].is_string(), "{op}: {r}");
        }
    }
}
