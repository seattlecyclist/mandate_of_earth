//! `adapt <edition-dir> <port-id> <ports.json> [--allow-unlicensed] [--supplement <dir>] [--out <prefix>]`:
//! print the game map as JSON, or with `--out` write `<prefix>.json` (the engine's `MapData`, what
//! `moe balance --maps` loads) and `<prefix>.meta.json` (attribution, licence, grade; no hex lists).

use mandate_adapter::{load_edition, Options};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() < 3 {
        eprintln!("usage: adapt <edition-dir> <port-id> <ports.json> [--allow-unlicensed]");
        std::process::exit(2);
    }
    let ports: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&a[2]).expect("read ports.json"))
            .expect("parse ports.json");
    let entry = ports["ports"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == a[1].as_str())
        .cloned();
    let Some(entry) = entry else {
        eprintln!("port {} not in {}", a[1], a[2]);
        std::process::exit(1);
    };
    let port = serde_json::from_value(entry).expect("port entry");
    let opts = Options {
        allow_unlicensed: a.iter().any(|x| x == "--allow-unlicensed"),
        supplement: a
            .iter()
            .position(|x| x == "--supplement")
            .and_then(|i| a.get(i + 1))
            .map(std::path::PathBuf::from),
    };
    match load_edition(Path::new(&a[0]), &port, &opts) {
        Ok(mut m) => match a
            .iter()
            .position(|x| x == "--out")
            .and_then(|i| a.get(i + 1))
        {
            None => println!("{}", serde_json::to_string_pretty(&m).unwrap()),
            Some(prefix) => {
                m.meta.hexes.clear();
                let write = |suffix: &str, json: String| {
                    let path = format!("{prefix}{suffix}");
                    std::fs::write(&path, json + "\n")
                        .unwrap_or_else(|e| panic!("write {path}: {e}"));
                    eprintln!("wrote {path}");
                };
                write(".json", serde_json::to_string_pretty(&m.map).unwrap());
                write(".meta.json", serde_json::to_string_pretty(&m.meta).unwrap());
            }
        },
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
    }
}
