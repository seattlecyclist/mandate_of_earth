//! `cargo xtask affected [BASE]` prints the workspace crates changed since BASE
//! (default `origin/main`) plus every crate that depends on them, one per line.
//! `just check` feeds this to cargo-nextest so only those crates are tested.
//! Changes to workspace-level files (Cargo.toml, Cargo.lock, rust-toolchain.toml,
//! xtask, justfile) mean "everything".

use std::collections::{BTreeSet, HashMap};
use std::process::Command;

use serde_json::Value;

fn run(cmd: &str, args: &[&str]) -> String {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{cmd}: {e}"));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("affected") {
        eprintln!("usage: cargo xtask affected [BASE]");
        std::process::exit(2);
    }
    let base = args.get(1).map_or("origin/main", String::as_str);
    let root = run("git", &["rev-parse", "--show-toplevel"])
        .trim()
        .to_string();

    let meta: Value = serde_json::from_str(&run(
        "cargo",
        &["metadata", "--format-version", "1", "--no-deps"],
    ))
    .expect("cargo metadata");
    let pkgs = meta["packages"].as_array().expect("packages");
    let mut dir_of: HashMap<String, String> = HashMap::new();
    let mut rdeps: HashMap<String, Vec<String>> = HashMap::new();
    let names: BTreeSet<String> = pkgs
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    for p in pkgs {
        let name = p["name"].as_str().unwrap().to_string();
        let manifest = p["manifest_path"].as_str().unwrap();
        let dir = manifest
            .trim_end_matches("/Cargo.toml")
            .trim_start_matches(&root)
            .trim_start_matches('/');
        dir_of.insert(name.clone(), dir.to_string());
        for d in p["dependencies"].as_array().unwrap() {
            let dn = d["name"].as_str().unwrap().to_string();
            if names.contains(&dn) {
                rdeps.entry(dn).or_default().push(name.clone());
            }
        }
    }

    // Changed files: committed since merge-base, plus working tree and untracked.
    let mb = run("git", &["merge-base", base, "HEAD"]);
    let mb = mb.trim();
    let mut files = String::new();
    if !mb.is_empty() {
        files.push_str(&run("git", &["diff", "--name-only", mb]));
    } else {
        files.push_str(&run("git", &["ls-files"]));
    }
    files.push_str(&run("git", &["ls-files", "--others", "--exclude-standard"]));

    let global = [
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "justfile",
        "xtask/",
        ".github/workflows/",
    ];
    let mut hit: BTreeSet<String> = BTreeSet::new();
    let mut all = false;
    for f in files.lines() {
        if global
            .iter()
            .any(|g| f == *g || (g.ends_with('/') && f.starts_with(g)))
        {
            all = true;
        }
        for (n, d) in &dir_of {
            if !d.is_empty() && f.starts_with(&format!("{d}/")) {
                hit.insert(n.clone());
            }
        }
    }
    if all {
        hit = names.clone();
    }
    let mut stack: Vec<String> = hit.iter().cloned().collect();
    while let Some(n) = stack.pop() {
        for r in rdeps.get(&n).into_iter().flatten() {
            if hit.insert(r.clone()) {
                stack.push(r.clone());
            }
        }
    }
    for n in hit {
        println!("{n}");
    }
}
