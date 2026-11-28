//! Map sources: a synthetic grid or a map JSON file from the adapter.

use crate::Res;
use mandate_engine::{testmap, Map};
use mandate_types::MapData;
use std::sync::Arc;

/// Load a map from `grid:WxH:SEED` (synthetic) or a path to adapter JSON.
pub fn load(spec: &str) -> Res<Arc<Map>> {
    let data: MapData = match spec.strip_prefix("grid:") {
        Some(g) => {
            let p: Vec<&str> = g.split(['x', ':']).collect();
            let n = |i: usize| p.get(i).and_then(|v| v.parse::<u64>().ok());
            let (Some(w), Some(h), Some(s)) = (n(0), n(1), n(2)) else {
                return Err(format!("bad map {spec:?}, want grid:WxH:SEED"));
            };
            testmap::grid(w as u32, h as u32, s)
        }
        None => {
            let text = std::fs::read_to_string(spec).map_err(|e| format!("read {spec}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("parse {spec}: {e}"))?
        }
    };
    Map::load(&data).map(Arc::new).map_err(|e| e.to_string())
}
