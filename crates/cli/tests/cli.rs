//! End-to-end checks of the `moe` commands.

use mandate_cli::cmd::{self, Args};

fn args(s: &[&str]) -> Args {
    Args::parse(&s.iter().map(|x| x.to_string()).collect::<Vec<_>>()).unwrap()
}

#[test]
fn run_is_deterministic_and_its_log_verifies() {
    let log = std::env::temp_dir().join("moe-test-log.json");
    let log = log.to_str().unwrap();
    let a = cmd::run(&args(&["--seed", "5", "--log", log])).unwrap();
    let b = cmd::run(&args(&["--seed", "5"])).unwrap();
    assert_eq!(a, b);
    let v = cmd::verify(&args(&[log, "--map", "grid:10x8:7"])).unwrap();
    assert!(v.starts_with("ok:"), "{v}");
}

#[test]
fn verify_rejects_a_tampered_log_and_the_wrong_map() {
    let log = std::env::temp_dir().join("moe-test-tamper.json");
    let p = log.to_str().unwrap();
    cmd::run(&args(&["--seed", "6", "--log", p])).unwrap();
    let text = std::fs::read_to_string(p).unwrap();
    let hash = serde_json::from_str::<serde_json::Value>(&text).unwrap()["hashes"][3]
        .as_str()
        .unwrap()
        .to_string();
    std::fs::write(p, text.replacen(&hash, "0000000000000000", 1)).unwrap();
    assert!(cmd::verify(&args(&[p, "--map", "grid:10x8:7"])).is_err());
    assert!(cmd::verify(&args(&[p, "--map", "grid:9x8:7"])).is_err());
}

#[test]
fn bad_input_is_a_message_not_a_panic() {
    assert!(cmd::run(&args(&["--seats", "nobody,baseline"])).is_err());
    assert!(cmd::run(&args(&["--map", "grid:oops"])).is_err());
    assert!(cmd::run(&args(&["--seed", "x"])).is_err());
    assert!(Args::parse(&["--seed".to_string()]).is_err());
}

#[test]
fn house_personas_deal_and_fight_and_their_logs_verify() {
    let log = std::env::temp_dir().join("moe-test-houses.json");
    let p = log.to_str().unwrap();
    let out = cmd::run(&args(&[
        "--seed",
        "2",
        "--seats",
        "industrialist,steward,connector,opportunist",
        "--log",
        p,
    ]))
    .unwrap();
    let line = out.lines().find(|l| l.starts_with("wars")).unwrap();
    assert!(!line.contains("offers 0,"), "{line}");
    let v = cmd::verify(&args(&[p, "--map", "grid:10x8:7"])).unwrap();
    assert!(v.starts_with("ok:"), "{v}");
}

#[test]
fn balance_report_is_deterministic_and_covers_every_section() {
    let a = args(&["--matches", "20", "--maps", "grid:8x6:1,grid:10x8:7"]);
    let one = cmd::balance(&a).unwrap();
    assert_eq!(one, cmd::balance(&a).unwrap());
    for h in [
        "## How matches end",
        "## Seats",
        "## Starting position",
        "## Maps",
        "Regions taken per match",
    ] {
        assert!(one.contains(h), "missing {h}");
    }
    assert!(cmd::balance(&args(&["--pool", "nobody"])).is_err());
    assert!(cmd::balance(&args(&["--blocs", "1"])).is_err());
}

#[test]
fn set_changes_constants_in_plain_units() {
    let base = cmd::run(&args(&["--seed", "9"])).unwrap();
    let same = cmd::run(&args(&["--seed", "9", "--set", "tax=0.08"])).unwrap();
    let more = cmd::run(&args(&["--seed", "9", "--set", "tax=0.2,seasons=10"])).unwrap();
    assert_eq!(base, same);
    assert!(more.starts_with("seed 9, 10 seasons"), "{more}");
    assert!(cmd::run(&args(&["--set", "nope=1"])).is_err());
    assert!(cmd::run(&args(&["--set", "tax"])).is_err());
}

#[test]
fn presets_report_lists_every_preset_and_is_deterministic() {
    let a = args(&["--maps", "grid:10x8:7", "--matches", "6"]);
    let r = cmd::presets(&a).unwrap();
    assert_eq!(r, cmd::presets(&a).unwrap());
    for p in ["builder", "trader", "fortress", "conqueror"] {
        assert!(r.contains(p), "missing {p}");
    }
}

#[test]
fn pick_ranks_matches_and_its_log_verifies() {
    let log = std::env::temp_dir().join("moe-test-pick.json");
    let p = log.to_str().unwrap();
    let a = args(&[
        "--maps",
        "grid:10x8:7",
        "--matches",
        "12",
        "--top",
        "3",
        "--log",
        p,
    ]);
    let out = cmd::pick(&a).unwrap();
    assert_eq!(out, cmd::pick(&a).unwrap());
    assert_eq!(out.lines().count(), 4, "{out}");
    assert!(out.contains("capital-hits"), "{out}");
    assert!(cmd::verify(&args(&[p, "--map", "grid:10x8:7"]))
        .unwrap()
        .starts_with("ok:"));
}
