//! `moe-server`: run the game. Configured only by environment variables and
//! secret files; see the crate README for the list.

use std::time::Duration;

use mandate_match_server::log::BUILD;
use mandate_match_server::server::MatchServer;
use mandate_server::{build, handover, mail, obs, router, watch, Game, Settings};

/// Most time a stopping process spends handing its matches over. Kamal waits
/// 30 s after SIGTERM before it kills the container.
const DRAIN: Duration = Duration::from_secs(20);

/// Own the running matches: wait for the lock, carry on the matches the last
/// owner saved, tick rooms, and on SIGTERM or a newer process's request hand
/// everything over and let go.
async fn own(url: String, game: &Game, matches: MatchServer) {
    let owner = loop {
        let u = url.clone();
        match tokio::task::spawn_blocking(move || handover::take(&u, BUILD)).await {
            Ok(Ok(o)) => break o,
            Ok(Err(e)) => eprintln!("moe-server: {e}; trying again"),
            Err(e) => eprintln!("moe-server: handover: {e}; trying again"),
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    if let Err(e) = game.reload_ledger() {
        eprintln!("moe-server: house ledger reload: {e}");
    }
    // A failed resume must never stop the server ticking rooms: log it loudly
    // and carry on (its snapshots stay in the store).
    let m = matches.clone();
    match tokio::spawn(async move { m.resume().await })
        .await
        .unwrap_or_else(|e| Err(mandate_types::Error::Internal(format!("panicked: {e}"))))
    {
        Ok((ids, refused)) => {
            for id in &ids {
                obs::line("match", &[("event", &"resume"), ("match", &id.0)]);
            }
            obs::line(
                "handover",
                &[
                    ("event", &"owner"),
                    ("resumed", &ids.len()),
                    ("refused", &refused),
                ],
            );
        }
        Err(e) => {
            eprintln!("moe-server: resume FAILED, running matches not carried over: {e}");
            obs::line("handover", &[("event", &"owner"), ("resume", &"failed")]);
        }
    }
    let ticker = tokio::spawn(watch::run(matches.clone()));
    let mut asked = owner.requested();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
    let why = tokio::select! {
        _ = asked.wait_for(|r| *r) => "requested",
        _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending().await } } => "sigterm",
        _ = tokio::signal::ctrl_c() => "interrupt",
    };
    // No new rooms start here; the next owner ticks them.
    ticker.abort();
    let (n, ok) = matches.drain(DRAIN).await;
    obs::line(
        "handover",
        &[
            ("event", &"drained"),
            ("why", &why),
            ("matches", &n),
            ("saved", &ok),
        ],
    );
    let _ = tokio::task::spawn_blocking(move || owner.release()).await;
    obs::line("handover", &[("event", &"released")]);
}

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
    let game = std::sync::Arc::new(game);
    rt.block_on(async {
        // Serve at once (Kamal's health check), while the matches come over.
        let owning = match game.database_url.clone() {
            Some(url) => {
                let g = game.clone();
                Some(tokio::spawn(async move {
                    own(url, &g, g.matches.clone()).await
                }))
            }
            None => {
                tokio::spawn(watch::run(game.matches.clone()));
                None
            }
        };
        let listener = tokio::net::TcpListener::bind(&s.listen)
            .await
            .map_err(|e| format!("bind {}: {e}", s.listen))?;
        eprintln!(
            "moe-server listening on {} (countries {:?})",
            s.listen, s.countries
        );
        let served = mandate_api_gateway::serve(listener, router(&game))
            .await
            .map_err(|e| e.to_string());
        // Stopping: let the handover finish before the process exits.
        if let Some(t) = owning {
            let _ = tokio::time::timeout(DRAIN + Duration::from_secs(5), t).await;
        }
        served
    })?;
    let Ok(game) = std::sync::Arc::try_unwrap(game) else {
        return Ok(());
    };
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
