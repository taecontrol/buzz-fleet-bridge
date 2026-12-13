//! Wakes Buzz agents: when someone mentions an agent or writes to it in a DM,
//! the bridge calls the agent's webhook. See docs/shape.md.

mod agent;
mod config;
mod health;
mod wake;
mod webhook;

use std::net::{Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// How long a deploy waits for webhook calls already under way.
const DRAIN_LIMIT: Duration = Duration::from_secs(20);

#[tokio::main]
async fn main() -> Result<()> {
    // The WebSocket and HTTP stacks can log raw frames and headers, the
    // agent's NIP-OA tag and webhook secrets included, so they stay at info
    // whatever RUST_LOG says.
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    use tracing_subscriber::Layer;
    let operator =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    let quiet = tracing_subscriber::filter::Targets::new()
        .with_default(tracing::Level::TRACE)
        .with_targets(
            [
                "buzz_ws_client",
                "tungstenite",
                "tokio_tungstenite",
                "reqwest",
                "hyper",
                "hyper_util",
                "h2",
            ]
            .map(|target| (target, tracing::Level::INFO)),
        );
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::fmt::layer()
                .with_filter(operator)
                .with_filter(quiet),
        )
        .init();

    // reqwest and the WebSocket client both use rustls; pick its provider once.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    let config = config::Config::from_env()?;
    let board = health::Board::default();
    let shared = Arc::new(agent::Shared {
        http: webhook::client()?,
        fleet: config.agents.iter().map(config::Agent::pubkey).collect(),
        catchup: config.catchup,
        board: board.clone(),
        calls: TaskTracker::new(),
    });

    let stop = CancellationToken::new();
    let agents = TaskTracker::new();
    for agent in config.agents {
        tracing::info!(agent = %agent.slug, relay = %agent.relay_url, "starting");
        board.starting(&agent.slug);
        agents.spawn(agent::run(agent, Arc::clone(&shared), stop.clone()));
    }
    agents.close();

    let address = SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.port));
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .with_context(|| format!("cannot listen on {address}"))?;
    tracing::info!(%address, "serving /up");
    axum::serve(listener, health::router(board))
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    tracing::info!("stopping");
    stop.cancel();
    agents.wait().await;
    shared.calls.close();
    if tokio::time::timeout(DRAIN_LIMIT, shared.calls.wait())
        .await
        .is_err()
    {
        tracing::warn!("stopped with webhook calls still under way");
    }
    Ok(())
}

async fn shutdown_signal() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .expect("cannot listen for SIGTERM");
        tokio::select! {
            _ = interrupt => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = interrupt.await;
}
