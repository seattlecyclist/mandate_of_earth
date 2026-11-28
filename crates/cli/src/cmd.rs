//! The commands: `run` and `verify`.

use crate::seats::{self, Seat};
use crate::{maps, Res};
use mandate_engine::{replay, Match, MatchLog, MomentInput, Tuning};
use std::collections::HashMap;
use std::sync::Arc;

/// Parsed `--flag value` pairs and positionals.
pub struct Args {
    flags: HashMap<String, String>,
    /// Arguments that are not flags.
    pub pos: Vec<String>,
}

impl Args {
    /// Split raw arguments. Every `--name` takes the next argument as its value.
    pub fn parse(raw: &[String]) -> Res<Args> {
        let (mut flags, mut pos) = (HashMap::new(), Vec::new());
        let mut it = raw.iter();
        while let Some(a) = it.next() {
            match a.strip_prefix("--") {
                Some(name) => {
                    let v = it.next().ok_or(format!("--{name} needs a value"))?;
                    flags.insert(name.to_string(), v.clone());
                }
                None => pos.push(a.clone()),
            }
        }
        Ok(Args { flags, pos })
    }

    fn get(&self, k: &str) -> Option<&str> {
        self.flags.get(k).map(String::as_str)
    }

    fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> Res<T> {
        self.get(k).map_or(Ok(default), |v| {
            v.parse().map_err(|_| format!("--{k}: bad number {v:?}"))
        })
    }
}

fn tuning(a: &Args) -> Res<Arc<Tuning>> {
    match a.get("tuning") {
        None => Ok(Arc::new(Tuning::default())),
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?;
            let t = serde_json::from_str(&text).map_err(|e| format!("parse {p}: {e}"))?;
            Ok(Arc::new(t))
        }
    }
}

/// Wars declared, offers made and offers accepted in a log.
pub fn activity(log: &MatchLog) -> (usize, usize, usize) {
    let count = |f: fn(&MomentInput) -> bool| log.inputs.iter().filter(|i| f(&i.input)).count();
    (
        count(|i| matches!(i, MomentInput::DeclareWar { .. })),
        count(|i| matches!(i, MomentInput::Offer { .. })),
        count(|i| matches!(i, MomentInput::Answer { accept: true, .. })),
    )
}

/// `moe run --map M --seed N --seats a,b,c,d [--tuning T.json] [--log out.json]`
pub fn run(a: &Args) -> Res<String> {
    let map = maps::load(a.get("map").unwrap_or("grid:10x8:7"))?;
    let seats = Seat::parse_list(
        a.get("seats")
            .unwrap_or("baseline,baseline,baseline,baseline"),
    )?;
    let seed = a.num("seed", 1u64)?;
    let mut m = Match::new(map, tuning(a)?, seed, seats.len()).map_err(|e| e.to_string())?;
    seats::play(&mut m, &seats)?;
    if let Some(p) = a.get("log") {
        let json = serde_json::to_string(m.log()).map_err(|e| e.to_string())?;
        std::fs::write(p, json).map_err(|e| format!("write {p}: {e}"))?;
    }
    let mut out = format!(
        "seed {seed}, {} seasons, hash {:016x}\n",
        m.state().season,
        m.state().hash()
    );
    match m.outcome() {
        Some(o) => {
            out += &format!(
                "bloc {} wins by {:?} in season {}\n",
                o.winner, o.path, o.season
            )
        }
        None => out += "no early victory: placings by score\n",
    }
    let (wars, offers, accepted) = activity(m.log());
    out += &format!("wars {wars}, offers {offers}, accepted {accepted}\n");
    for s in m.standings() {
        out += &format!(
            "{}. bloc {} score {:.2}\n",
            s.place,
            s.bloc,
            s.score.to_f64()
        );
    }
    Ok(out)
}

/// `moe verify LOG.json --map M [--tuning T.json]`: replay a log and check every season's hash.
pub fn verify(a: &Args) -> Res<String> {
    let p = a.pos.first().ok_or("usage: moe verify LOG.json --map M")?;
    let text = std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?;
    let log: MatchLog = serde_json::from_str(&text).map_err(|e| format!("parse {p}: {e}"))?;
    let map = maps::load(a.get("map").ok_or("--map is required")?)?;
    let end = replay(map, tuning(a)?, &log).map_err(|e| e.to_string())?;
    Ok(format!(
        "ok: {} seasons replayed, hash {:016x}\n",
        end.season,
        end.hash()
    ))
}
