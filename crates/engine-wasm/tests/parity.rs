//! The wasm build must give bit-identical results to the native engine: same map hash, same
//! state hash after every season, same log, same rejection of tampered logs. The same logs
//! are replayed natively, replayed inside the wasm module (under Node's V8, as in a browser),
//! and re-driven through the wasm module's live API.
//!
//! Needs `rustup target add wasm32-unknown-unknown` (rust-toolchain.toml lists it) and `node`.

use mandate_cli::seats::Seat;
use mandate_engine::{
    replay, testmap, Map, Match, MatchLog, MomentInput, OfferInput, PolicyInput, Tuning,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

const PERSONAS: [&str; 4] = ["connector", "scholar", "industrialist", "opportunist"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn map_data() -> mandate_types::MapData {
    testmap::grid(10, 8, 7)
}

/// The recorded golden matches from the engine tests.
fn golden_logs() -> Vec<MatchLog> {
    [1, 42, 9001]
        .iter()
        .map(|seed| {
            let p = root().join(format!("../engine/tests/golden/grid10x8-seed{seed}.json"));
            serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
        })
        .collect()
}

/// A match with war, a corridor pact and an answer, so the military and diplomacy paths run too.
fn war_and_diplomacy_log() -> MatchLog {
    let map = Arc::new(Map::load(&map_data()).unwrap());
    let mut m = Match::new(map, Arc::new(Tuning::default()), 77, 4).unwrap();
    let aggressive: PolicyInput = serde_json::from_str(
        r#"{"weights":{"military":0.8,"invest":0.2},"sector_focus":["making"]}"#,
    )
    .unwrap();
    for b in 0..4 {
        m.set_policy(b, &aggressive).unwrap();
    }
    m.step().unwrap();
    let s = m.state().clone();
    let (mut pair, mut ids) = (None, (String::new(), String::new()));
    'find: for i in 0..s.regions.len() {
        for &j in &m.map().adj[i] {
            let (a, b) = (
                s.regions[i].owner as usize,
                s.regions[j as usize].owner as usize,
            );
            if a != b {
                pair = Some((a, b));
                ids = (
                    m.map().regions[i].id.0.clone(),
                    m.map().regions[j as usize].id.0.clone(),
                );
                break 'find;
            }
        }
    }
    let (a, b) = pair.expect("blocs share a border");
    let c = (0..4).find(|x| *x != a && *x != b).unwrap();
    let offer = m
        .offer(
            a,
            b,
            &OfferInput::CorridorPact {
                a: ids.0,
                b: ids.1,
                split: 0.9,
            },
        )
        .unwrap();
    m.apply(
        b,
        MomentInput::Answer {
            offer,
            accept: true,
        },
    )
    .unwrap();
    m.apply(c, MomentInput::DeclareWar { target: a as u8 })
        .unwrap();
    for _ in 0..12 {
        m.step().unwrap();
    }
    m.apply(a, MomentInput::DeclareWar { target: c as u8 })
        .unwrap();
    m.run_to_end();
    let fought = m.state().blocs.iter().any(|b| b.at_war != 0);
    assert!(fought, "scenario should end with a war on");
    m.log().clone()
}

fn build_wasm() -> PathBuf {
    let target = root().join("../../target/wasm-parity");
    let st = Command::new(env!("CARGO"))
        .args([
            "build",
            "-p",
            "mandate-engine-wasm",
            "--target",
            "wasm32-unknown-unknown",
            "--release",
            "--locked",
        ])
        .arg("--target-dir")
        .arg(&target)
        .current_dir(root())
        .status()
        .expect("cargo runs");
    assert!(
        st.success(),
        "wasm build failed: run `rustup target add wasm32-unknown-unknown`"
    );
    target.join("wasm32-unknown-unknown/release/mandate_engine_wasm.wasm")
}

fn run_node(wasm: &Path, scenarios: &Value) -> Value {
    let file = std::env::temp_dir().join(format!("moe-parity-{}.json", std::process::id()));
    std::fs::write(&file, scenarios.to_string()).unwrap();
    let out = Command::new("node")
        .arg(root().join("tests/runner.mjs"))
        .arg(wasm)
        .arg(&file)
        .output()
        .expect("node is installed");
    std::fs::remove_file(&file).ok();
    assert!(
        out.status.success(),
        "node failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn wasm_and_native_agree_on_every_season_hash() {
    let mut logs = golden_logs();
    logs.push(war_and_diplomacy_log());
    let map = Arc::new(Map::load(&map_data()).unwrap());
    let tuning = Arc::new(Tuning::default());
    let got = run_node(
        &build_wasm(),
        &json!({ "map": map_data(), "logs": logs, "persona_seats": PERSONAS, "persona_seed": 5 }),
    );
    assert_eq!(
        got["map_hash"],
        format!("{:016x}", map.hash),
        "map hash differs"
    );
    for (i, log) in logs.iter().enumerate() {
        let native = replay(map.clone(), tuning.clone(), log).unwrap();
        let want: Vec<String> = log.hashes.iter().map(|h| format!("{h:016x}")).collect();
        let sc = &got["scenarios"][i];
        assert_eq!(
            sc["replay_hashes"],
            json!(want),
            "scenario {i}: wasm replay differs"
        );
        assert_eq!(
            sc["live_hashes"],
            json!(want),
            "scenario {i}: wasm live play differs"
        );
        assert_eq!(
            sc["replay_final"],
            format!("{:016x}", native.hash()),
            "scenario {i}"
        );
        assert_eq!(
            sc["log_equal"], true,
            "scenario {i}: wasm wrote a different log"
        );
    }
    // Scripted personas playing all four seats give the same season hashes natively and through wasm.
    let seats: Vec<Seat> = PERSONAS.iter().map(|p| Seat::parse(p).unwrap()).collect();
    let mut m = Match::new(map.clone(), tuning.clone(), 5, 4).unwrap();
    let mut native = Vec::new();
    mandate_cli::seats::play_with(&mut m, &seats, |m| {
        native.push(format!("{:016x}", m.state().hash()))
    })
    .unwrap();
    assert_eq!(got["persona_hashes"], json!(native), "persona play differs");
    // Both engines refuse a tampered log with the same message.
    let mut bad = logs[0].clone();
    bad.hashes[3] = 0;
    let native_err = replay(map, tuning, &bad).unwrap_err().to_string();
    assert_eq!(got["tamper_error"], json!(native_err));
    assert!(native_err.contains("season 4 diverged"), "{native_err}");
}
