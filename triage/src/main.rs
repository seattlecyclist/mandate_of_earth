//! Scheduled triage job. Reads the private feedback database, triages pending reports and
//! prints each qualifying public issue as one JSON line on stdout. `triage/export.sh` files them.
//! The database URL comes from the file named by `DATABASE_URL_FILE`; nothing is printed to
//! stdout except sanitized issue drafts.

use mandate_feedback::PgStore;
use mandate_triage::{run_once, NoReplay, RuleLabeller};

fn main() {
    let url = std::env::var("DATABASE_URL_FILE")
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_else(|| {
            eprintln!("triage: DATABASE_URL_FILE must name a readable file");
            std::process::exit(2);
        });
    let consent_url = std::env::var("CONSENT_URL").unwrap_or_default();
    let store = PgStore::connect(url.trim(), consent_url).unwrap_or_else(|e| {
        eprintln!("triage: {e}");
        std::process::exit(1);
    });
    if let Err(e) = store.purge_expired() {
        eprintln!("triage: retention purge failed: {e}");
    }
    let outcomes = run_once(&store, &RuleLabeller, &NoReplay).unwrap_or_else(|e| {
        eprintln!("triage: {e}");
        std::process::exit(1);
    });
    eprintln!("triage: {} group(s)", outcomes.len());
    for o in outcomes.iter().filter_map(|o| o.issue.as_ref()) {
        println!(
            "{}",
            serde_json::json!({"title": o.title, "body": o.body, "labels": o.labels})
        );
    }
}
