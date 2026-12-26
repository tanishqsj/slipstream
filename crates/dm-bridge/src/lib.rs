//! Authenticated local HTTP bridge (`127.0.0.1:<port>`) for the Manifest V3 browser extension
//! and external tooling (such as `rustyfiles`).

pub mod native_host;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use crossbeam_channel::Sender;
use dm_core::{AddDownloadRequest, HotSwapRequest, is_supported_url};
use serde_json::{Value, json};
use tokio::net::TcpListener;

pub use native_host::{
    HOST_NAME, read_native_message, register_native_host, unregister_native_host, write_native_message,
};

#[derive(Clone, Debug)]
pub enum BridgeCommand {
    Add(AddDownloadRequest),
    HotSwap(HotSwapRequest),
}

#[derive(Clone)]
struct BridgeState {
    token: Arc<str>,
    tx: Sender<BridgeCommand>,
}

/// Constant-time byte comparison to prevent token timing leaks.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    if let Some(val) = headers.get("x-slipstream-token").and_then(|v| v.to_str().ok()) {
        return constant_time_eq(val.as_bytes(), expected.as_bytes());
    }
    if let Some(val) = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
    {
        return constant_time_eq(val.as_bytes(), expected.as_bytes());
    }
    false
}

/// Starts the loopback bridge server on `127.0.0.1:0` (or `preferred_port`) and returns its bound address.
pub async fn start_bridge(
    preferred_port: u16,
    token: String,
    tx: Sender<BridgeCommand>,
) -> Result<SocketAddr, String> {
    let bind_addr = SocketAddr::from(([127, 0, 0, 1], preferred_port));
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|e| format!("bridge bind {bind_addr} failed: {e}"))?;
    let local_addr = listener.local_addr().map_err(|e| e.to_string())?;

    let state = BridgeState {
        token: Arc::from(token),
        tx,
    };

    let router = Router::new()
        .route("/v1/health", get(health))
        .route("/v1/downloads", post(add_download))
        .route("/v1/hotswap", post(hot_swap))
        .with_state(state);

    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            log::error!("dm-bridge server error: {e}");
        }
    });

    Ok(local_addr)
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "app": "slipstream" }))
}

async fn add_download(
    State(state): State<BridgeState>,
    headers: HeaderMap,
    Json(req): Json<AddDownloadRequest>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers, &state.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        );
    }
    if !is_supported_url(&req.url) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "unsupported URL scheme" })),
        );
    }
    match state.tx.try_send(BridgeCommand::Add(req)) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "ok": true }))),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "command queue full" })),
        ),
    }
}

async fn hot_swap(
    State(state): State<BridgeState>,
    headers: HeaderMap,
    Json(req): Json<HotSwapRequest>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers, &state.token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        );
    }
    if !is_supported_url(&req.new_url) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "unsupported URL scheme" })),
        );
    }
    match state.tx.try_send(BridgeCommand::HotSwap(req)) {
        Ok(()) => (StatusCode::ACCEPTED, Json(json!({ "ok": true }))),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "command queue full" })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_token_check() {
        assert!(constant_time_eq(b"secret123", b"secret123"));
        assert!(!constant_time_eq(b"secret123", b"secret124"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }
}
