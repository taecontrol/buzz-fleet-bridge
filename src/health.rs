//! `/up`: answers 200 while the process runs, with each agent's connection state.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::{routing::get, Json, Router};
use serde::Serialize;

#[derive(Clone, Default, Serialize)]
pub struct AgentState {
    pub connected: bool,
    pub since: u64,
    pub last_error: Option<String>,
}

#[derive(Clone, Default)]
pub struct Board(Arc<Mutex<BTreeMap<String, AgentState>>>);

impl Board {
    /// Lists the agent before its first connection attempt ends.
    pub fn starting(&self, slug: &str) {
        self.set(slug, |_| {});
    }

    pub fn connected(&self, slug: &str) {
        self.set(slug, |s| {
            s.connected = true;
            s.last_error = None;
        });
    }

    pub fn disconnected(&self, slug: &str, error: String) {
        self.set(slug, |s| {
            s.connected = false;
            s.last_error = Some(error);
        });
    }

    fn set(&self, slug: &str, change: impl FnOnce(&mut AgentState)) {
        let mut agents = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = agents.entry(slug.to_owned()).or_default();
        change(state);
        state.since = now();
    }

    fn snapshot(&self) -> BTreeMap<String, AgentState> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

pub fn router(board: Board) -> Router {
    Router::new().route(
        "/up",
        get(move || {
            let board = board.clone();
            async move { Json(serde_json::json!({ "agents": board.snapshot() })) }
        }),
    )
}

fn now() -> u64 {
    nostr::Timestamp::now().as_secs()
}
