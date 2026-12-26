//! Authenticated loopback HTTP range streaming proxy (`GET /stream/{gid}/{file_idx}?token=...`).
//!
//! Enables instant Watch-while-downloading for HTTP and BitTorrent media files and exposes
//! `hd.streamUrl` compatible with `rustyfiles`'s DirectLook (`hdstream:\`).
//! Uses `aria2.changeOption(gid, { "bt-prioritize-piece": "head" })` for sequential start.

use std::io::{Read, Seek, SeekFrom};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use dm_aria2::Aria2Client;
use dm_core::{media_content_type, parse_byte_range};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tokio::net::TcpListener;

/// Maximum bytes read per single Range response chunk (4 MiB).
const MAX_CHUNK_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct StreamState {
    pub client: Aria2Client,
    pub token: Arc<str>,
}

#[derive(Deserialize)]
pub struct StreamQuery {
    pub token: Option<String>,
}

/// Builds the authenticated loopback URL for a 1-indexed file inside `gid`.
pub fn build_stream_url(port: u16, token: &str, gid: &str, file_idx: usize) -> String {
    format!("http://127.0.0.1:{port}/stream/{gid}/{file_idx}?token={token}")
}

/// Constant-time equality to prevent token timing leaks.
fn token_matches(provided: &str, expected: &str) -> bool {
    if provided.len() != expected.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in provided.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

enum ReadSliceError {
    NotReady,
    RangeNotSatisfiable,
    Io,
}

/// Axum route handler for `GET /stream/{gid}/{file_idx}?token=...`.
pub async fn handle_stream_request(
    State(state): State<StreamState>,
    AxumPath((gid, file_idx)): AxumPath<(String, usize)>,
    Query(query): Query<StreamQuery>,
    headers: HeaderMap,
) -> Response {
    let provided = query.token.as_deref().unwrap_or_default();
    if !token_matches(provided, &state.token) {
        return (StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    if file_idx == 0 {
        return (StatusCode::BAD_REQUEST, "file index is 1-based").into_response();
    }

    // Best-effort sequential piece priority for torrents starting playback.
    let mut opts = Map::new();
    opts.insert("bt-prioritize-piece".into(), json!("head"));
    let _ = state.client.change_option(&gid, opts).await;

    let files = match state.client.get_files(&gid).await {
        Ok(list) => list,
        Err(_) => return (StatusCode::NOT_FOUND, "download not found").into_response(),
    };
    let Some(entry) = files.get(file_idx - 1) else {
        return (StatusCode::NOT_FOUND, "file index out of range").into_response();
    };
    let path_str = entry.get("path").and_then(Value::as_str).unwrap_or_default();
    if path_str.is_empty() {
        return (StatusCode::CONFLICT, "file path not yet allocated").into_response();
    }
    let file_path = PathBuf::from(path_str);
    let reported_len = entry
        .get("length")
        .and_then(|v| v.as_str().and_then(|s| s.parse::<u64>().ok()).or_else(|| v.as_u64()))
        .unwrap_or(0);
    let content_type = media_content_type(
        file_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("stream.bin"),
    );
    let range_owned = headers
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let read_res = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, u64, u64, u64, bool), ReadSliceError> {
        let mut file = std::fs::File::open(&file_path).map_err(|_| ReadSliceError::NotReady)?;
        let disk_len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let total = reported_len.max(disk_len);
        if total == 0 {
            return Err(ReadSliceError::NotReady);
        }
        let (start, req_end, partial) = if let Some(hdr) = range_owned.as_deref() {
            match parse_byte_range(hdr, total) {
                Some((s, e)) => (s, e, true),
                None => return Err(ReadSliceError::RangeNotSatisfiable),
            }
        } else {
            (0, total.saturating_sub(1), false)
        };
        if start >= disk_len {
            return Err(ReadSliceError::RangeNotSatisfiable);
        }
        let capped_end = req_end
            .min(start.saturating_add(MAX_CHUNK_BYTES - 1))
            .min(total - 1)
            .min(disk_len - 1);
        let to_read = (capped_end - start + 1) as usize;
        file.seek(SeekFrom::Start(start))
            .map_err(|_| ReadSliceError::Io)?;
        let mut buf = vec![0u8; to_read];
        file.read_exact(&mut buf).map_err(|_| ReadSliceError::Io)?;
        Ok((buf, start, capped_end, total, partial))
    })
    .await;

    let (buf, start, actual_end, total, partial) = match read_res {
        Ok(Ok(ok)) => ok,
        Ok(Err(ReadSliceError::NotReady)) => {
            return (StatusCode::CONFLICT, "file not ready on disk yet").into_response();
        }
        Ok(Err(ReadSliceError::RangeNotSatisfiable)) => {
            return (StatusCode::RANGE_NOT_SATISFIABLE, "range not yet available").into_response();
        }
        _ => return (StatusCode::INTERNAL_SERVER_ERROR, "stream read failed").into_response(),
    };

    let len = buf.len();
    let effective_partial = partial || actual_end + 1 < total;
    let status = if effective_partial {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let mut resp = (status, buf).into_response();
    let h = resp.headers_mut();
    h.insert(ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        h.insert(CONTENT_LENGTH, v);
    }
    if effective_partial
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{actual_end}/{total}"))
    {
        h.insert(CONTENT_RANGE, v);
    }
    resp
}

/// Spawns a standalone loopback streaming server on `127.0.0.1:0` and returns the bound port.
pub async fn start_stream_server(client: Aria2Client, token: String) -> Result<u16, String> {
    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
        .await
        .map_err(|e| format!("stream proxy bind failed: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let router = Router::new()
        .route("/stream/{gid}/{file_idx}", get(handle_stream_request))
        .with_state(StreamState {
            client,
            token: Arc::from(token),
        });
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, router).await {
            log::error!("stream server error: {e}");
        }
    });
    Ok(port)
}
