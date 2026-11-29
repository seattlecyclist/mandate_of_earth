//! `moe-server`: run the game. Configured only by environment variables and
//! secret files; see the crate README for the list.

use mandate_server::{build, mail, obs, router, watch, Settings};

fn run() -> Result<(), String> {
    let s = Settings::from_env()?;
    obs::init();
    // Blocking Postgres clients connect here, before the runtime starts.
    let game = build(&s, mail::mailer(&s)?)?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(s.workers)
        .max_blocking_threads(16)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    rt.block_on(async {
        tokio::spawn(watch::run(game.matches.clone()));
        let listener = tokio::net::TcpListener::bind(&s.listen)
            .await
            .map_err(|e| format!("bind {}: {e}", s.listen))?;
        eprintln!(
            "moe-server listening on {} (countries {:?})",
            s.listen, s.countries
        );
        mandate_api_gateway::serve(listener, router(&game))
            .await
            .map_err(|e| e.to_string())
    })?;
    drop(game.operator);
    // The console holds the gateway too; let go of it so persistence can flush.
    drop(game.admin);
    if let Ok(api) = std::sync::Arc::try_unwrap(game.api) {
        api.shutdown_persistence();
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("moe-server: {e}");
        std::process::exit(1);
    }
}
