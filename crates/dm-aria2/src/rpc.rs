//! Typed async JSON-RPC 2.0 client for `aria2c`, including expired-link Hot-Swap
//! and HyperDownload-compatible status decoration (`hdKind`, `hdSegments`, `hdMap`, `hdEta`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dm_core::bitfield::{bitfield_to_hd_map, heatmap_to_segments, hex_to_buckets};
use dm_core::{AddDownloadRequest, SpeedLimit};
use reqwest::Client;
use serde_json::{Map, Value, json};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RpcError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("aria2 rpc error ({code}): {message}")]
    Remote { code: i64, message: String },
}

#[derive(Clone)]
pub struct Aria2Client {
    http: Client,
    url: String,
    token_param: String,
    next_id: std::sync::Arc<AtomicU64>,
}

impl Aria2Client {
    pub fn new(rpc_url: String, rpc_secret: String) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            url: rpc_url,
            token_param: format!("token:{rpc_secret}"),
            next_id: std::sync::Arc::new(AtomicU64::new(1)),
        }
    }

    pub async fn call(&self, method: &str, params: Vec<Value>) -> Result<Value, RpcError> {
        let mut full_params = Vec::with_capacity(params.len() + 1);
        full_params.push(Value::String(self.token_param.clone()));
        full_params.extend(params);

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let payload = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": full_params,
        });

        let body: Value = self
            .http
            .post(&self.url)
            .json(&payload)
            .send()
            .await?
            .json()
            .await?;

        if let Some(err) = body.get("error") {
            return Err(RpcError::Remote {
                code: err.get("code").and_then(Value::as_i64).unwrap_or(-1),
                message: err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown aria2 error")
                    .to_string(),
            });
        }
        Ok(body.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn get_version(&self) -> Result<String, RpcError> {
        let v = self.call("aria2.getVersion", vec![]).await?;
        Ok(v.get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string())
    }

    pub async fn add_uri(&self, req: &AddDownloadRequest, fallback_dir: &Path) -> Result<String, RpcError> {
        let dir = req.dir.as_deref().unwrap_or(fallback_dir);
        let mut opts = Map::new();
        opts.insert("dir".into(), json!(dir.display().to_string()));
        if let Some(out) = &req.filename {
            opts.insert("out".into(), json!(out));
        }
        let conn = req.max_connections.clamp(1, 16).to_string();
        opts.insert("split".into(), json!(conn));
        opts.insert("max-connection-per-server".into(), json!(conn));
        opts.insert("continue".into(), json!("true"));
        opts.insert("file-allocation".into(), json!("none"));

        let mut headers = req.headers.clone();
        if let Some(cookie) = req.cookies.as_deref().filter(|s| !s.is_empty()) {
            headers.push(format!("Cookie: {cookie}"));
        }
        if let Some(referer) = req.referer.as_deref().filter(|s| !s.is_empty()) {
            opts.insert("referer".into(), json!(referer));
        }
        if let Some(ua) = req.user_agent.as_deref().filter(|s| !s.is_empty()) {
            opts.insert("user-agent".into(), json!(ua));
        }
        if !headers.is_empty() {
            opts.insert("header".into(), json!(headers));
        }

        let res = self
            .call("aria2.addUri", vec![json!([req.url]), Value::Object(opts)])
            .await?;
        Ok(res.as_str().unwrap_or_default().to_string())
    }

    /// Expired-link Hot-Swap: drops the dead GID result while keeping the partial file + `.aria2`
    /// control file intact, then calls `addUri` with exact `dir`/`out` and `continue=true`.
    #[allow(clippy::too_many_arguments)]
    pub async fn hot_swap_url(
        &self,
        dead_gid: Option<&str>,
        new_url: &str,
        dir: &Path,
        out: &str,
        max_connections: u32,
        headers: &[String],
        referer: Option<&str>,
    ) -> Result<String, RpcError> {
        if let Some(gid) = dead_gid {
            let _ = self.remove_download_result(gid).await;
        }
        let req = AddDownloadRequest {
            url: new_url.to_string(),
            filename: Some(out.to_string()),
            dir: Some(dir.to_path_buf()),
            referer: referer.map(str::to_string),
            headers: headers.to_vec(),
            max_connections: max_connections.clamp(1, 16),
            ..Default::default()
        };
        self.add_uri(&req, dir).await
    }

    pub async fn tell_active(&self) -> Result<Vec<Value>, RpcError> {
        match self.call("aria2.tellActive", vec![]).await? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn tell_waiting(&self, offset: i64, num: i64) -> Result<Vec<Value>, RpcError> {
        match self
            .call("aria2.tellWaiting", vec![json!(offset), json!(num)])
            .await?
        {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn tell_stopped(&self, offset: i64, num: i64) -> Result<Vec<Value>, RpcError> {
        match self
            .call("aria2.tellStopped", vec![json!(offset), json!(num)])
            .await?
        {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn tell_status(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.tellStatus", vec![json!(gid)]).await
    }

    pub async fn pause(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.pause", vec![json!(gid)]).await
    }

    pub async fn unpause(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.unpause", vec![json!(gid)]).await
    }

    pub async fn remove(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.remove", vec![json!(gid)]).await
    }

    pub async fn remove_download_result(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.removeDownloadResult", vec![json!(gid)]).await
    }

    pub async fn set_global_speed_limit(&self, limit: SpeedLimit) -> Result<Value, RpcError> {
        self.call(
            "aria2.changeGlobalOption",
            vec![json!({ "max-overall-download-limit": limit.to_aria2_value() })],
        )
        .await
    }

    pub async fn apply_global_options(
        &self,
        max_concurrent: u32,
        max_connections: u32,
        speed_limit: SpeedLimit,
        default_dir: &Path,
        user_agent: &str,
    ) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        opts.insert("max-concurrent-downloads".into(), json!(max_concurrent.clamp(1, 16).to_string()));
        opts.insert("max-connection-per-server".into(), json!(max_connections.clamp(1, 16).to_string()));
        opts.insert("split".into(), json!(max_connections.clamp(1, 16).to_string()));
        opts.insert("max-overall-download-limit".into(), json!(speed_limit.to_aria2_value()));
        if !default_dir.as_os_str().is_empty() {
            opts.insert("dir".into(), json!(default_dir.display().to_string()));
        }
        if !user_agent.trim().is_empty() {
            opts.insert("user-agent".into(), json!(user_agent.trim()));
        }
        self.call("aria2.changeGlobalOption", vec![Value::Object(opts)]).await
    }

    pub async fn pause_all(&self) -> Result<Value, RpcError> {
        self.call("aria2.pauseAll", vec![]).await
    }

    pub async fn unpause_all(&self) -> Result<Value, RpcError> {
        self.call("aria2.unpauseAll", vec![]).await
    }

    pub async fn shutdown(&self) -> Result<Value, RpcError> {
        self.call("aria2.shutdown", vec![]).await
    }
}

/// Decorates an aria2 status JSON object with `rustyfiles` HyperDownload fields:
/// `hdKind`, `hdSegments`, `hdMap`, and `hdEta` (see `rustyfiles/crates/rf-app/src/downloads_view.rs`).
pub fn decorate_hd_status(mut status: Value) -> Value {
    let parse_u64 = |v: &Value, k: &str| {
        v.get(k)
            .and_then(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()))
            .unwrap_or(0)
    };
    let is_torrent = status.get("bittorrent").is_some();
    let total = parse_u64(&status, "totalLength");
    let done = parse_u64(&status, "completedLength");
    let speed = parse_u64(&status, "downloadSpeed");
    let conns = parse_u64(&status, "connections") as u32;
    let num_pieces = parse_u64(&status, "numPieces") as usize;
    let bitfield = status
        .get("bitfield")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();

    let buckets = hex_to_buckets(&bitfield, num_pieces);
    let segments: Vec<Value> = heatmap_to_segments(&buckets, total, conns)
        .into_iter()
        .map(|s| json!([s.start, s.end, s.written, s.active]))
        .collect();
    let map = bitfield_to_hd_map(&bitfield, num_pieces);
    let eta = (speed > 0 && total > done).then(|| (total - done) / speed);

    if let Some(obj) = status.as_object_mut() {
        obj.insert("hdKind".into(), json!(if is_torrent { "torrent" } else { "http" }));
        obj.insert("hdSegments".into(), json!(segments));
        obj.insert("hdMap".into(), json!(map));
        if let Some(secs) = eta {
            obj.insert("hdEta".into(), json!(secs));
        }
    }
    status
}
