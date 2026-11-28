//! Determinism gate: recorded matches must replay bit for bit.
//! Regenerate after an intended rule change with `UPDATE_GOLDEN=1 cargo test -p mandate-engine --test determinism`
//! and say why in the PR.

use mandate_engine::{replay, testmap, Map, Match, MatchLog, PolicyInput, Tuning};
use std::path::PathBuf;
use std::sync::Arc;

fn map() -> Arc<Map> {
    Arc::new(Map::load(&testmap::grid(10, 8, 7)).unwrap())
}

fn tuning() -> Arc<Tuning> {
    Arc::new(Tuning::default())
}

/// A scripted match: four different policies, changed at the scheduled moments.
fn scripted(seed: u64) -> Match {
    let map = map();
    let mut m = Match::new(map.clone(), tuning(), seed, 4).unwrap();
    let styles = [
        r#"{"weights":{"invest":0.6,"found":0.2,"link":0.2},"sector_focus":["making","energy"],"fund_bid":"return"}"#,
        r#"{"weights":{"fortify":0.5,"care":0.4,"invest":0.1},"fortify_hazards":["storm","flood"],"reserve":0.3}"#,
        r#"{"weights":{"link":0.6,"invest":0.3,"care":0.1},"sector_focus":["trade"]}"#,
        r#"{"weights":{"invest":0.5,"found":0.3,"care":0.2},"sector_focus":["know"],"targets":["t-3-3","t-4-4"]}"#,
    ];
    for season in 0..40u32 {
        if m.is_over() {
            break;
        }
        if [0, 10, 20, 30].contains(&season) {
            for b in 0..4 {
                let i: PolicyInput =
                    serde_json::from_str(styles[(b + season as usize / 10) % 4]).unwrap();
                m.set_policy(b, &i).unwrap();
            }
        }
        m.step().unwrap();
    }
    m
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

#[test]
fn recorded_matches_replay_bit_for_bit() {
    for seed in [1u64, 42, 9001] {
        let path = golden(&format!("grid10x8-seed{seed}.json"));
        let fresh = scripted(seed);
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, serde_json::to_string(fresh.log()).unwrap()).unwrap();
        }
        let recorded: MatchLog =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            fresh.log(),
            &recorded,
            "seed {seed}: rules changed; regenerate goldens if intended"
        );
        let state = replay(map(), tuning(), &recorded).unwrap();
        assert_eq!(state.hash(), *recorded.hashes.last().unwrap());
    }
}

#[test]
fn replay_detects_a_tampered_log() {
    let m = scripted(42);
    let mut log = m.log().clone();
    log.hashes[17] ^= 1;
    let err = replay(map(), tuning(), &log).unwrap_err().to_string();
    assert!(err.contains("season 18 diverged"), "{err}");

    let mut log = m.log().clone();
    log.inputs[3].bloc = (log.inputs[3].bloc + 1) % 4;
    assert!(replay(map(), tuning(), &log).is_err());

    let other = Tuning {
        tax: mandate_engine::Fx::ratio(9, 100),
        ..Tuning::default()
    };
    assert!(replay(map(), Arc::new(other), m.log()).is_err());
}

#[test]
fn same_inputs_same_hashes_different_seed_different_hashes() {
    assert_eq!(scripted(5).log().hashes, scripted(5).log().hashes);
    assert_ne!(scripted(5).log().hashes, scripted(6).log().hashes);
}

#[test]
fn log_roundtrips_json_exactly() {
    let m = scripted(3);
    let j = serde_json::to_string(m.log()).unwrap();
    assert_eq!(&serde_json::from_str::<MatchLog>(&j).unwrap(), m.log());
}
