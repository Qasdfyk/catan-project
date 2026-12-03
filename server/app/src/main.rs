//! `catan-server`: the game server on the `catan-rules` crate. It keeps the
//! contract of the FastAPI backend (HTTP API, Redis keys, the `catan:events`
//! stream, game records on disk), so the gateway, the bots and the frontend
//! work with either. See server/README.md.

mod admission;
mod api;
mod config;
mod error;
mod hooks;
mod records;
mod room;
mod rooms;
mod store;

use std::process::ExitCode;
use std::time::Duration;

use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use crate::config::Config;
use crate::hooks::Hooks;
use crate::records::RecordStore;
use crate::rooms::Rooms;
use crate::store::Store;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt().with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"))).init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            tracing::error!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    // The URL may hold a password, so it stays out of the message
    let store =
        Store::connect(&config.redis_url, config.events_stream_maxlen).await.map_err(|e| format!("cannot connect to Redis: {e}"))?;
    let hooks = if config.test_hooks {
        tracing::warn!("Test hooks are on: Redis keys under test:hooks: set the clock, the dice and the disk.");
        Hooks::on(store.conn())
    } else {
        Hooks::off()
    };
    let rooms = Rooms::new(
        store,
        RecordStore::new(&config.records_dir, "records", hooks.clone()),
        RecordStore::new(&config.human_records_dir, "human", hooks.clone()),
        hooks,
    );

    let listener =
        TcpListener::bind((config.host.as_str(), config.port)).await.map_err(|e| format!("cannot listen on port {}: {e}", config.port))?;
    tracing::info!("catan-server listening on {}", listener.local_addr().map_err(|e| e.to_string())?);
    axum::serve(
        listener,
        api::router(rooms, &config.internal_api_key, config.max_in_flight, Duration::from_millis(config.admission_wait_ms)),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .map_err(|e| format!("server stopped: {e}"))
}

/// Ctrl+C or SIGTERM (docker stop, scripts/dev.sh): stop taking new requests
/// and let the running ones finish.
async fn shutdown() {
    let interrupt = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}
