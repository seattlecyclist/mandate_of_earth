//! `moe`: run, replay and balance Mandate of Earth matches locally.
use mandate_cli::cmd::{self, Args};

const USAGE: &str = "usage: moe run|verify|balance|house|presets|pick [--map grid:WxH:SEED|file.json] [--seed N] [--seats a,b,..] [--tuning t.json] [--set k=v,..] [--log out.json]";

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let res = match raw.first().map(String::as_str) {
        Some(c @ ("run" | "verify" | "balance" | "house" | "presets" | "pick")) => {
            Args::parse(&raw[1..]).and_then(|a| match c {
                "run" => cmd::run(&a),
                "balance" => cmd::balance(&a),
                "house" => cmd::house(&a),
                "presets" => cmd::presets(&a),
                "pick" => cmd::pick(&a),
                _ => cmd::verify(&a),
            })
        }
        _ => Err(USAGE.to_string()),
    };
    match res {
        Ok(s) => print!("{s}"),
        Err(e) => {
            eprintln!("moe: {e}");
            std::process::exit(1);
        }
    }
}
