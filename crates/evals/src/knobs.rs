//! Rules constants as plain decimals: load, override and step them.

use crate::Res;
use mandate_engine::Tuning;
use std::sync::Arc;

/// Constants that are whole numbers in [`Tuning`]; the rest are fixed point (× 2^20).
const WHOLE: [&str; 7] = [
    "seasons",
    "unrest_seasons",
    "renown_from",
    "prosperity_seasons",
    "assembly_season",
    "dominion_from",
    "prosperity_from",
];

const ONE: f64 = (1u64 << 20) as f64;

/// A constant's value as a plain decimal.
pub fn get(t: &Tuning, k: &str) -> Res<f64> {
    let v = serde_json::to_value(t).map_err(|e| e.to_string())?;
    let x = v
        .get(k)
        .and_then(|x| x.as_f64())
        .ok_or(format!("no scalar constant {k:?}"))?;
    Ok(if WHOLE.contains(&k) { x } else { x / ONE })
}

/// `t` with `k` set to the plain decimal `x`.
pub fn set(t: &Tuning, k: &str, x: f64) -> Res<Tuning> {
    let mut v = serde_json::to_value(t).map_err(|e| e.to_string())?;
    if v.get(k).is_none_or(|b| !b.is_number()) {
        return Err(format!("no scalar constant {k:?}"));
    }
    let raw = if WHOLE.contains(&k) {
        x.round()
    } else {
        (x * ONE).round()
    };
    v[k] = serde_json::json!(raw as i64);
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Defaults, then a tuning JSON file, then `name=value,...` overrides.
pub fn load(file: Option<&str>, overrides: Option<&str>) -> Res<Arc<Tuning>> {
    let mut t = match file {
        None => Tuning::default(),
        Some(p) => {
            let text = std::fs::read_to_string(p).map_err(|e| format!("read {p}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("parse {p}: {e}"))?
        }
    };
    for kv in overrides
        .into_iter()
        .flat_map(|s| s.split(','))
        .filter(|s| !s.is_empty())
    {
        let (k, x) = kv
            .split_once('=')
            .ok_or(format!("--set wants name=value, got {kv:?}"))?;
        t = set(
            &t,
            k,
            x.parse()
                .map_err(|_| format!("--set {k}: bad number {x:?}"))?,
        )?;
    }
    Ok(Arc::new(t))
}
