//! The commands: `run` and `verify`.

use crate::seats::{self, Seat};
use crate::{balance, report};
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

/// Constants that are whole numbers, not fixed point, in [`Tuning`].
const WHOLE: [&str; 7] = [
    "seasons",
    "unrest_seasons",
    "renown_from",
    "dominion_from",
    "prosperity_from",
    "prosperity_seasons",
    "assembly_season",
];

/// Default constants, then `--tuning file.json`, then `--set name=value,name=value`
/// (plain decimals; fixed-point scaling is done here).
fn tuning(a: &Args) -> Res<Arc<Tuning>> {
    let mut v = match a.get("tuning") {
        None => serde_json::to_value(Tuning::default()).map_err(|e| e.to_string())?,
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("parse {p}: {e}"))?
        }
    };
    let base = serde_json::to_value(Tuning::default()).map_err(|e| e.to_string())?;
    for kv in a.get("set").into_iter().flat_map(|s| s.split(',')) {
        let (k, x) = kv
            .split_once('=')
            .ok_or(format!("--set wants name=value, got {kv:?}"))?;
        let x: f64 = x
            .parse()
            .map_err(|_| format!("--set {k}: bad number {x:?}"))?;
        if base.get(k).is_none_or(|b| !b.is_number()) {
            return Err(format!("--set: no scalar constant {k:?}"));
        }
        let raw = if WHOLE.contains(&k) {
            x.round()
        } else {
            (x * (1u64 << 20) as f64).round()
        };
        v[k] = serde_json::json!(raw as i64);
    }
    serde_json::from_value(v)
        .map(Arc::new)
        .map_err(|e| e.to_string())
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

/// `moe balance --maps M1,M2 --matches N --pool a,b,c --blocs 4 [--seed S] [--tuning T.json] [--json out.json]`
pub fn balance(a: &Args) -> Res<String> {
    let names: Vec<String> = a
        .get("maps")
        .unwrap_or("grid:10x8:7")
        .split(',')
        .map(String::from)
        .collect();
    let maps = names
        .iter()
        .map(|n| maps::load(n).map(|m| (n.clone(), m)))
        .collect::<Res<Vec<_>>>()?;
    let pool = Seat::parse_list(
        a.get("pool")
            .unwrap_or("industrialist,steward,connector,opportunist,scholar"),
    )?;
    let o = balance::Opts {
        maps,
        pool,
        blocs: a.num("blocs", 4usize)?,
        matches: a.num("matches", 200u64)?,
        seed0: a.num("seed", 1u64)?,
        tuning: tuning(a)?,
    };
    let rows = balance::simulate(&o)?;
    if let Some(p) = a.get("json") {
        let json = serde_json::to_string(&rows).map_err(|e| e.to_string())?;
        std::fs::write(p, json).map_err(|e| format!("write {p}: {e}"))?;
    }
    Ok(report::render(&rows, &names))
}

/// `moe cuts --map data/maps/us.json [--blocs 4] [--candidates 150] [--matches 100] [--keep 5] [--refine 20] [--pool ..] [--seed S] [--set ..] [--write]`:
/// find the most even starting cuts; `--write` stores them in the map file, replacing
/// its cuts for that many blocs.
pub fn cuts(a: &Args) -> Res<String> {
    let path = a.get("map").ok_or("--map file.json is required")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let mut data: mandate_types::MapData =
        serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))?;
    let s = crate::cuts::Search {
        data: data.clone(),
        blocs: a.num("blocs", 4usize)?,
        candidates: a.num("candidates", 150usize)?,
        matches: a.num("matches", 100u64)?,
        keep: a.num("keep", 5usize)?,
        pool: Seat::parse_list(
            a.get("pool")
                .unwrap_or("industrialist,steward,connector,opportunist,scholar"),
        )?,
        tuning: tuning(a)?,
        seed: a.num("seed", 1u64)?,
        refine: a.num("refine", 20usize)?,
    };
    let kept = crate::cuts::search(&s)?;
    let mut out = format!(
        "{path}, {} blocs\n\n{}",
        s.blocs,
        crate::cuts::render(&kept)
    );
    if a.get("write").is_some_and(|w| w != "0") {
        data.cuts.retain(|c| c.blocs.len() != s.blocs);
        data.cuts
            .extend(crate::cuts::to_data(&s.data, &kept, s.blocs));
        let json = crate::cuts::splice(&text, &data.cuts, &data.balance)?;
        std::fs::write(path, json).map_err(|e| format!("write {path}: {e}"))?;
        out += &format!("\nwrote {} cuts to {path}\n", kept.len());
    }
    Ok(out)
}

/// `moe house status|kill on|off [--url U] [--token-file F]` (token file default `$MOE_OPERATOR_TOKEN_FILE`, else the token from `$MOE_OPERATOR_TOKEN`).
pub fn house(a: &Args) -> Res<String> {
    let t = crate::house::Target {
        url: a
            .get("url")
            .unwrap_or("http://127.0.0.1:7390")
            .trim_end_matches('/')
            .to_string(),
        token_file: a
            .get("token-file")
            .map(String::from)
            .or_else(|| std::env::var("MOE_OPERATOR_TOKEN_FILE").ok()),
    };
    match a.pos.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => crate::house::status(&t),
        ["kill", "on"] => crate::house::kill(&t, true),
        ["kill", "off"] => crate::house::kill(&t, false),
        _ => Err("usage: moe house status | kill on|off".into()),
    }
}

/// `moe presets --maps M1,M2 --matches N [--war 0|1] [--defend W] [--defend W] [--seed S] [--set ..]`: win rates of the extension's player presets.
pub fn presets(a: &Args) -> Res<String> {
    let maps: Vec<String> = a
        .get("maps")
        .unwrap_or("data/maps/us.json")
        .split(',')
        .map(String::from)
        .collect();
    crate::presets::report(
        &maps,
        a.num("matches", 200u64)?,
        a.num("seed", 1u64)?,
        tuning(a)?,
        a.num("war", 1u8)? != 0,
        a.num("defend", 0.0f64)?,
    )
}

/// `moe pick --maps M --matches N [--top K] [--log best.json]`: matches worth watching, best first.
/// Same options as `balance`; `--log` writes the best match's replay log.
pub fn pick(a: &Args) -> Res<String> {
    let names: Vec<String> = a
        .get("maps")
        .unwrap_or("data/maps/us.json")
        .split(',')
        .map(String::from)
        .collect();
    let maps = names
        .iter()
        .map(|n| maps::load(n).map(|m| (n.clone(), m)))
        .collect::<Res<Vec<_>>>()?;
    let o = balance::Opts {
        maps,
        pool: Seat::parse_list(
            a.get("pool")
                .unwrap_or("industrialist,steward,connector,opportunist,scholar"),
        )?,
        blocs: a.num("blocs", 4usize)?,
        matches: a.num("matches", 300u64)?,
        seed0: a.num("seed", 1u64)?,
        tuning: tuning(a)?,
    };
    let picks = crate::pick::find(&o, a.num("top", 5usize)?)?;
    if let (Some(p), Some(best)) = (a.get("log"), picks.first()) {
        let json = serde_json::to_string(&best.log).map_err(|e| e.to_string())?;
        std::fs::write(p, json).map_err(|e| format!("write {p}: {e}"))?;
    }
    let mut out = String::from(
        "rating map seed seats ending seasons lead_changes wars taken capital_hits gap\n",
    );
    for p in &picks {
        out += &format!(
            "{:.1} {} seed {} [{}] {} s{} lead-changes {} wars {} taken {} capital-hits {} gap {:.1}\n",
            p.rating,
            names[p.map],
            p.seed,
            p.seats.join(","),
            p.ending,
            p.seasons,
            p.lead_changes,
            p.wars,
            p.land.moved(),
            p.land.capital_assaults,
            p.gap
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
