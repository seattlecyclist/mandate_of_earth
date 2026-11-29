//! `moe-eval`: archive corpora and regression evals for Mandate of Earth.
use mandate_evals::{case, climb, fun, knobs, pull, regress, sim, synth, Res};
use std::collections::HashMap;

const USAGE: &str =
    "usage: moe-eval synth --maps M1,M2 --matches N [--seed S] [--blocs 4] --out corpus.jsonl
       moe-eval replay corpus.jsonl --maps M1,M2 [--mode exact|resim|replay] [--tuning t.json] [--set k=v,..]
       moe-eval regress corpus.jsonl --maps M1,M2 [--tuning t.json] [--set k=v,..] [--mode resim|replay] [--md out.md] [--json out.json]
       moe-eval climb --maps M1,M2 [--matches 200] [--rounds 4] [--step 0.15] [--knobs a,b] [--corpus c.jsonl] [--md out.md] [--json out.json]
       moe-eval pull --db-url-file F [--since UNIX] [--limit N] --out evals/local/real.jsonl
       moe-eval fun corpus.jsonl --maps M1,M2 [--mode resim|replay] [--json out.json]";

fn flags(raw: &[String]) -> Res<(HashMap<String, String>, Vec<String>)> {
    let (mut f, mut pos) = (HashMap::new(), vec![]);
    let mut it = raw.iter();
    while let Some(a) = it.next() {
        match a.strip_prefix("--") {
            Some(k) => {
                f.insert(
                    k.to_string(),
                    it.next().ok_or(format!("--{k} needs a value"))?.clone(),
                );
            }
            None => pos.push(a.clone()),
        }
    }
    Ok((f, pos))
}

fn num(f: &HashMap<String, String>, k: &str, d: u64) -> Res<u64> {
    f.get(k).map_or(Ok(d), |v| {
        v.parse().map_err(|_| format!("--{k}: bad number"))
    })
}

fn run(raw: &[String]) -> Res<String> {
    let (f, pos) = flags(raw.get(1..).unwrap_or_default())?;
    let maps = case::Maps::load(
        f.get("maps")
            .map_or("data/maps/us.json,data/maps/brazil.json", |s| s),
    )?;
    let tuning = knobs::load(
        f.get("tuning").map(String::as_str),
        f.get("set").map(String::as_str),
    )?;
    match raw.first().map(String::as_str) {
        Some("synth") => {
            let out = f.get("out").ok_or("--out is required")?;
            let list: Vec<_> = maps.all();
            let cases = synth::corpus(
                &list,
                &tuning,
                num(&f, "seed", 1)?,
                num(&f, "matches", 40)?,
                num(&f, "blocs", 4)? as usize,
            )?;
            case::write(out, &cases)?;
            Ok(format!("wrote {} matches to {out}\n", cases.len()))
        }
        Some("replay") => {
            let path = pos.first().ok_or(USAGE)?;
            let mode = match f.get("mode").map_or("exact", |s| s) {
                "exact" => sim::Mode::Exact,
                "resim" => sim::Mode::Resim,
                "replay" => sim::Mode::Replay,
                m => return Err(format!("unknown mode {m:?}")),
            };
            let mut out = String::new();
            for c in case::read(path)? {
                let (map, same) = maps.get(&c)?;
                let t = sim::run(&c, map, tuning.clone(), mode)?;
                out += &format!(
                    "{:<20} map {} winner {}->{} {:<10} seasons {:>2} wars {:>2} diverged {}\n",
                    c.match_id,
                    if same { "same" } else { "NEW " },
                    c.winner().map_or("?".into(), |w| w.to_string()),
                    t.winner(),
                    t.path(),
                    t.seasons.len(),
                    t.seasons.iter().map(|s| s.wars).sum::<u32>(),
                    t.diverged_at
                        .map_or("-".into(), |s| format!("at season {s}")),
                );
            }
            Ok(out)
        }
        Some("regress") => {
            let path = pos.first().ok_or(USAGE)?;
            let mode = match f.get("mode").map(String::as_str) {
                Some("resim") => sim::Mode::Resim,
                _ => sim::Mode::Replay,
            };
            let r = regress::run(&case::read(path)?, &maps, tuning, mode)?;
            let md = regress::markdown(&r);
            if let Some(p) = f.get("md") {
                std::fs::write(p, &md).map_err(|e| e.to_string())?;
            }
            if let Some(p) = f.get("json") {
                let j = serde_json::to_string(&r).map_err(|e| e.to_string())?;
                std::fs::write(p, j).map_err(|e| e.to_string())?;
            }
            if r.divergences > 0 {
                return Err(format!(
                    "{md}\n{} replays under the recorded rules diverged",
                    r.divergences
                ));
            }
            Ok(md)
        }
        Some("pull") => {
            let file = f
                .get("db-url-file")
                .ok_or("--db-url-file is required (the URL never goes on the command line)")?;
            let url = std::fs::read_to_string(file).map_err(|e| format!("read {file}: {e}"))?;
            let out = f.get("out").ok_or("--out is required")?;
            let since = num(&f, "since", 0)? as i64;
            let cases = pull::pull(url.trim(), since, num(&f, "limit", 10_000)? as i64)?;
            case::write(out, &cases)?;
            let fb: u32 = cases.iter().flat_map(|c| c.feedback.values()).sum();
            Ok(format!(
                "pulled {} matches ({fb} feedback reports) to {out}\n",
                cases.len()
            ))
        }
        Some("climb") => {
            let step = f
                .get("step")
                .map_or(Ok(0.15), |v| v.parse().map_err(|_| "--step: bad number"))?;
            let o = climb::Opts {
                maps: maps.all(),
                corpus: f.get("corpus").map(|p| case::read(p)).transpose()?,
                matches: num(&f, "matches", 200)?,
                blocs: num(&f, "blocs", 4)? as usize,
                seed0: num(&f, "seed", 1)?,
                knobs: f
                    .get("knobs")
                    .map_or(climb::KNOBS.map(String::from).to_vec(), |k| {
                        k.split(',').map(String::from).collect()
                    }),
                rounds: num(&f, "rounds", 4)? as usize,
                step,
            };
            let r = climb::climb(&o, &tuning)?;
            let md = climb::markdown(&r);
            if let Some(p) = f.get("md") {
                std::fs::write(p, &md).map_err(|e| e.to_string())?;
            }
            if let Some(p) = f.get("json") {
                let j = serde_json::to_string(&r).map_err(|e| e.to_string())?;
                std::fs::write(p, j).map_err(|e| e.to_string())?;
            }
            Ok(md)
        }
        Some("fun") => {
            let path = pos.first().ok_or(USAGE)?;
            let mode = match f.get("mode").map(String::as_str) {
                Some("replay") => sim::Mode::Replay,
                _ => sim::Mode::Resim,
            };
            let cases = case::read(path)?;
            let mut profiles = vec![];
            for c in &cases {
                let (map, _) = maps.get(c)?;
                profiles.push(fun::measure(c, map, tuning.clone(), mode)?.1);
            }
            let s = fun::summarize(&cases, &profiles);
            if let Some(p) = f.get("json") {
                let j = serde_json::json!({"summary": s, "matches": profiles});
                std::fs::write(p, j.to_string()).map_err(|e| e.to_string())?;
            }
            Ok(serde_json::to_string_pretty(&s).map_err(|e| e.to_string())? + "\n")
        }
        _ => Err(USAGE.into()),
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    match run(&raw) {
        Ok(s) => print!("{s}"),
        Err(e) => {
            eprintln!("moe-eval: {e}");
            std::process::exit(1);
        }
    }
}
