//! Per-PR fuzz smoke test: seeded random inputs plus the saved corpus, on stable.
//! Deterministic and well under a second, so it runs in `just check`.

use std::path::Path;

use mandate_fuzz::TARGETS;

/// splitmix64: a tiny deterministic generator, so failures reproduce from the seed.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

const CASES: u64 = 2_000;

/// JSON-shaped noise: real tokens glued together reach deeper parser states than raw bytes.
const TOKENS: &[&[u8]] = &[
    b"{",
    b"}",
    b"[",
    b"]",
    b":",
    b",",
    b"\"",
    b"null",
    b"true",
    b"-1",
    b"4294967296",
    b"1e999",
    b"\"\\u0000\"",
    b"\"\\ud800\"",
    b"\"match_id\"",
    b"\"seat\"",
    b"\"season\"",
    b"\"kind\"",
    b"\"Directive\"",
    b"\"deadline_secs\"",
    b"\"from\"",
    b"\"to\"",
    b"\"terms\"",
    b"\"SeasonStarted\"",
    b"\"MomentOpened\"",
    b"\"TerritoryChanged\"",
    b"\"MatchEnded\"",
    b"\"id\"",
    b"\"seats\"",
    b"\"owners\"",
    b"\"House\"",
    b"\"m1\"",
    b"7",
    b" ",
    b"\xff",
];

fn case(seed: u64) -> Vec<u8> {
    let mut s = seed;
    let len = (next(&mut s) % 256) as usize;
    let mut out = Vec::with_capacity(len * 4);
    for _ in 0..len {
        let r = next(&mut s);
        if r.is_multiple_of(4) {
            out.push((r >> 8) as u8);
        } else {
            out.extend_from_slice(TOKENS[(r >> 8) as usize % TOKENS.len()]);
        }
    }
    out
}

#[test]
fn seeded_random_inputs_never_panic() {
    for (name, target) in TARGETS {
        for seed in 0..CASES {
            let input = case(seed ^ name.len() as u64);
            let r = std::panic::catch_unwind(|| target(&input));
            assert!(
                r.is_ok(),
                "target {name} panicked on seed {seed}: {input:?}"
            );
        }
    }
}

#[test]
fn saved_corpus_never_panics() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("corpus");
    let mut n = 0;
    for (name, target) in TARGETS {
        let Ok(dir) = std::fs::read_dir(root.join(name)) else {
            continue;
        };
        for f in dir.flatten() {
            let input = std::fs::read(f.path()).unwrap();
            target(&input);
            n += 1;
        }
    }
    assert!(
        n > 0,
        "corpus is empty: fuzz/corpus/<target>/ seeds are missing"
    );
}

#[test]
fn every_target_has_a_cargo_fuzz_binary() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("libfuzzer/fuzz_targets");
    for (name, _) in TARGETS {
        assert!(
            dir.join(format!("{name}.rs")).exists(),
            "add fuzz/libfuzzer/fuzz_targets/{name}.rs and a [[bin]] entry"
        );
    }
}
