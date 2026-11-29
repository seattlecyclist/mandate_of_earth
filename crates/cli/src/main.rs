//! `moe`: run, replay and balance Mandate of Earth matches locally.
use mandate_cli::cmd::{self, Args};

const USAGE: &str = "usage: moe run|verify|balance|cuts|house|eval|presets|pick [--map grid:WxH:SEED|file.json] [--seed N] [--seats a,b,..] [--tuning t.json] [--set k=v,..] [--log out.json]";

/// `moe eval ...` runs the evals binary installed beside `moe` (crates/evals).
fn eval(args: &[String]) -> ! {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("moe-eval")));
    let status = std::process::Command::new(exe.unwrap_or_else(|| "moe-eval".into()))
        .args(args)
        .status();
    match status {
        Ok(s) => std::process::exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("moe: eval needs moe-eval beside moe (cargo build -p mandate-evals): {e}");
            std::process::exit(1);
        }
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.first().map(String::as_str) == Some("eval") {
        eval(&raw[1..]);
    }
    let res = match raw.first().map(String::as_str) {
        Some(c @ ("run" | "verify" | "balance" | "cuts" | "house" | "presets" | "pick")) => {
            Args::parse(&raw[1..]).and_then(|a| match c {
                "run" => cmd::run(&a),
                "balance" => cmd::balance(&a),
                "cuts" => cmd::cuts(&a),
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
