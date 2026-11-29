//! The JSON API. One [`Session`] holds a loaded map and at most one match. Every call
//! takes JSON text and returns JSON text: `{"ok": ...}` or `{"error": "..."}`.
//!
//! | op | argument | `ok` |
//! |---|---|---|
//! | `version` | none | engine and log versions |
//! | `load_map` | `MapData` | map id, hash, regions, adjacency |
//! | `new_match` | `{seed, blocs}` | snapshot |
//! | `persona_moment` | `{bloc, persona, phase?}` | snapshot (the scripted persona proposes when a moment is due and answers offers) |
//! | `set_charter` | `{bloc, charter}` (before season 1) | snapshot |
//! | `set_policy` | `{bloc, policy}` (a `PolicyInput`) | snapshot |
//! | `apply` | `{bloc, input}` (a `MomentInput`) | events |
//! | `offer` | `{from, to, offer}` (an `OfferInput`) | offer id |
//! | `step` | none | events, snapshot |
//! | `run_to_end` | none | snapshot |
//! | `snapshot` | none | snapshot |
//! | `log` | none | the `MatchLog` so far |
//! | `replay` | a `MatchLog` | per-season hashes and final snapshot |

use mandate_agents::persona::Persona;
use mandate_cli::seats::Seat;
use mandate_engine::{game::LOG_VERSION, Tuning};
use mandate_engine::{
    replay, Charter, Map, Match, MatchLog, MomentInput, OfferInput, PolicyInput, State,
};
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
struct PersonaMoment {
    bloc: usize,
    persona: String,
    /// `propose`, `respond` or empty for both.
    #[serde(default)]
    phase: String,
}

#[derive(Deserialize)]
struct SetCharter {
    bloc: usize,
    charter: Charter,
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
                let snap = view(&m);
                self.game = Some(m);
                Ok(snap)
            }
            "persona_moment" => {
                let a: PersonaMoment = parse(arg)?;
                let p = Persona::from_key(&a.persona).ok_or("unknown persona")?;
                let g = self.game()?;
                if a.bloc >= g.state().blocs.len() {
                    return Err(format!("no bloc {}", a.bloc));
                }
                // As `moe run` plays it: propose only when a moment is due, answering offers in a second phase.
                let due = g.moments_due().iter().any(|(b, _)| *b as usize == a.bloc);
                if due && a.phase != "respond" {
                    Seat::House(p).propose(g, a.bloc)?;
                }
                if a.phase != "propose" {
                    Seat::House(p).respond(g, a.bloc)?;
                }
                Ok(view(g))
            }
            "set_charter" => {
                let a: SetCharter = parse(arg)?;
                let g = self.game()?;
                g.set_charter(a.bloc, a.charter)
                    .map_err(|e| e.to_string())?;
                Ok(view(g))
            }
            "set_policy" => {
                let a: SetPolicy = parse(arg)?;
                let g = self.game()?;
                g.set_policy(a.bloc, &a.policy).map_err(|e| e.to_string())?;
                Ok(view(g))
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
                Ok(json!({ "events": ev, "snapshot": view(g) }))
            }
            "run_to_end" => {
                let g = self.game()?;
                g.run_to_end();
                Ok(view(g))
            }
            "snapshot" => Ok(view(self.game()?)),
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

/// A live match for a viewer: the state snapshot plus how it ends (`over`, `outcome`), the placings, the
/// moments due and each bloc's progress toward the five victory paths (0 to 1).
fn view(m: &Match) -> Value {
    let mut v = snapshot(m.state());
    v["over"] = json!(m.is_over());
    v["outcome"] = json!(m.outcome());
    v["standings"] = json!(m.standings());
    v["due"] = json!(m.moments_due());
    v["progress"] = json!((0..m.state().blocs.len())
        .map(|b| m.progress(b).map(|x| x.to_f64()))
        .collect::<Vec<_>>());
    v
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
        let view = ok(&mut s, "snapshot", "");
        assert_eq!(view["over"], true);
        assert_eq!(view["standings"].as_array().unwrap().len(), 4);
        assert_eq!(view["progress"][0].as_array().unwrap().len(), 5);
        let hash = view["hash"].clone();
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
