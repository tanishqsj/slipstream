//! Headless `serve --data <dir> --downloads <dir>` mode compatible with `rustyfiles`'s
//! `hyperdownload` RPC contract (`rpc.json` + `/jsonrpc` with `hdKind`/`hdSegments`/`hdMap`/`hdEta`).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use dm_aria2::rpc::decorate_hd_status;
use dm_aria2::{Aria2Client, Aria2Config, Aria2Supervisor, RpcDescriptor};
use dm_core::is_streamable_media;
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::stream::{StreamState, build_stream_url, handle_stream_request};

#[derive(Clone)]
struct ProxyState {
    client: Aria2Client,
    token: Arc<str>,
    proxy_port: u16,
    shutdown_tx: tokio::sync::mpsc::Sender<()>,
}

/// Attempts to cleanly stop an already-running daemon discovered via `data_dir/rpc.json`.
pub fn try_shutdown_existing(data_dir: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(data_dir.join("rpc.json")).map_err(|e| e.to_string())?;
    let desc: RpcDescriptor = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let client = reqwest::blocking::Client::new();
    let payload = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "aria2.shutdown",
        "params": [format!("token:{}", desc.token)],
    });
    let _ = client
        .post(format!("http://127.0.0.1:{}/jsonrpc", desc.port))
        .json(&payload)
        .send();
    Ok(())
}

/// Runs Slipstream headlessly until `aria2.shutdown` or Ctrl+C.
pub fn run_headless(data_dir: PathBuf, downloads_dir: PathBuf) -> Result<(), String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;

    rt.block_on(async move {
        dm_core::ensure_download_subfolders(&downloads_dir);
        let cfg = Aria2Config::new(data_dir.clone(), downloads_dir)?;
        let secret = cfg.rpc_secret.clone();
        let rpc_url = cfg.rpc_url();
        let supervisor = Aria2Supervisor::start(cfg)?;
        let client = Aria2Client::new(rpc_url, secret.clone());

        // Bind a separate public-facing loopback proxy that decorates status objects for rustyfiles.
        let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .map_err(|e| e.to_string())?;
        let proxy_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let (shutdown_tx, mut shutdown_rx) = tokio::sync::mpsc::channel::<()>(1);

        // Overwrite rpc.json so rustyfiles connects to our decorated `/jsonrpc` endpoint.
        let desc = RpcDescriptor {
            port: proxy_port,
            token: secret.clone(),
        };
        let rpc_path = data_dir.join("rpc.json");
        let tmp = rpc_path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&desc).unwrap_or_default())
            .map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &rpc_path).map_err(|e| e.to_string())?;

        let stream_state = StreamState {
            client: client.clone(),
            token: Arc::from(secret.clone()),
        };
        let router = Router::new()
            .route("/jsonrpc", post(handle_jsonrpc))
            .with_state(ProxyState {
                client,
                token: Arc::from(secret),
                proxy_port,
                shutdown_tx,
            })
            .merge(
                Router::new()
                    .route("/stream/{gid}/{file_idx}", get(handle_stream_request))
                    .with_state(stream_state),
            );

        tokio::select! {
            res = axum::serve(listener, router) => {
                if let Err(e) = res {
                    log::error!("headless proxy error: {e}");
                }
            }
            _ = shutdown_rx.recv() => {
                log::info!("headless serve received shutdown");
            }
            _ = tokio::signal::ctrl_c() => {
                log::info!("headless serve interrupted");
            }
        }
        supervisor.shutdown();
        let _ = std::fs::remove_file(rpc_path);
        Ok(())
    })
}

async fn handle_jsonrpc(
    State(state): State<ProxyState>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let id = body.get("id").cloned().unwrap_or(json!(1));
    let method = body
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = body
        .get("params")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let expected = format!("token:{}", state.token);
    if params.first().and_then(Value::as_str) != Some(expected.as_str()) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": 1, "message": "Unauthorized" } })),
        );
    }
    let inner_params = params.into_iter().skip(1).collect::<Vec<_>>();

    if method == "aria2.shutdown" {
        let _ = state.client.shutdown().await;
        let _ = state.shutdown_tx.send(()).await;
        return (
            StatusCode::OK,
            Json(json!({ "jsonrpc": "2.0", "id": id, "result": "OK" })),
        );
    }

    match state.client.call(method, inner_params).await {
        Ok(res) => {
            let decorate = |val: Value| -> Value {
                let mut d = decorate_hd_status(val);
                inject_stream_url(&mut d, state.proxy_port, &state.token);
                d
            };
            let decorated = match method {
                "aria2.tellStatus" => decorate(res),
                "aria2.tellActive" | "aria2.tellWaiting" | "aria2.tellStopped" => match res {
                    Value::Array(arr) => Value::Array(arr.into_iter().map(decorate).collect()),
                    other => other,
                },
                _ => res,
            };
            (
                StatusCode::OK,
                Json(json!({ "jsonrpc": "2.0", "id": id, "result": decorated })),
            )
        }
        Err(e) => (
            StatusCode::OK,
            Json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": e.to_string() } })),
        ),
    }
}

fn inject_stream_url(status: &mut Value, port: u16, token: &str) {
    let gid = status
        .get("gid")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let file_path = status
        .pointer("/files/0/path")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    if gid.is_empty() || file_path.is_empty() || !is_streamable_media(&file_path) {
        return;
    }
    let url = build_stream_url(port, token, &gid, 1);
    if let Some(obj) = status.as_object_mut() {
        obj.insert("hd".into(), json!({ "streamUrl": url }));
    }
}
