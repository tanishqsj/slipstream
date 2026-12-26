//! Typed async JSON-RPC 2.0 client for `aria2c`, including expired-link Hot-Swap
//! and HyperDownload-compatible status decoration (`hdKind`, `hdSegments`, `hdMap`, `hdEta`).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use dm_core::bitfield::{bitfield_to_hd_map, heatmap_to_segments, hex_to_buckets};
use dm_core::{
    AddDownloadRequest, PieceOrder, SpeedLimit, TorrentFileEntry, TorrentPeerEntry, TrackerEntry,
    decode_peer_id, format_peer_flags, peer_progress_from_bitfield,
};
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
        if req.post_process.verify_sha256
            && let Some(expected) = req.post_process.expected_sha256.as_deref().map(str::trim)
            && expected.len() == 64
            && expected.bytes().all(|b| b.is_ascii_hexdigit())
        {
            opts.insert("checksum".into(), json!(format!("sha-256={}", expected.to_ascii_lowercase())));
            opts.insert("check-integrity".into(), json!("true"));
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
        proxy_url: &str,
        optimize_concurrent: bool,
        max_tries: u32,
        retry_wait_secs: u32,
        timeout_secs: u32,
        stream_piece_selector: &str,
        seed_ratio: &str,
        seed_time_mins: u32,
    ) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        opts.insert("max-concurrent-downloads".into(), json!(max_concurrent.clamp(1, 16).to_string()));
        opts.insert("max-connection-per-server".into(), json!(max_connections.clamp(1, 16).to_string()));
        opts.insert("split".into(), json!(max_connections.clamp(1, 16).to_string()));
        opts.insert("max-overall-download-limit".into(), json!(speed_limit.to_aria2_value()));
        opts.insert("optimize-concurrent-downloads".into(), json!(if optimize_concurrent { "true" } else { "false" }));
        opts.insert("max-tries".into(), json!(max_tries.to_string()));
        opts.insert("retry-wait".into(), json!(retry_wait_secs.to_string()));
        opts.insert("timeout".into(), json!(timeout_secs.max(5).to_string()));
        let selector = match stream_piece_selector {
            "inorder" => "inorder",
            "geom" => "geom",
            "random" => "random",
            _ => "default",
        };
        opts.insert("stream-piece-selector".into(), json!(selector));
        opts.insert("all-proxy".into(), json!(proxy_url.trim()));
        opts.insert("seed-ratio".into(), json!(if seed_ratio.trim().is_empty() { "0.0" } else { seed_ratio.trim() }));
        opts.insert("seed-time".into(), json!(seed_time_mins.to_string()));
        if !default_dir.as_os_str().is_empty() {
            opts.insert("dir".into(), json!(default_dir.display().to_string()));
        }
        if !user_agent.trim().is_empty() {
            opts.insert("user-agent".into(), json!(user_agent.trim()));
        }
        self.call("aria2.changeGlobalOption", vec![Value::Object(opts)]).await
    }

    pub async fn add_torrent(&self, torrent_base64: &str, dir: &Path) -> Result<String, RpcError> {
        self.add_torrent_with_files(torrent_base64, dir, None, PieceOrder::SwarmRandom, 16)
            .await
    }

    pub async fn add_torrent_with_files(
        &self,
        torrent_base64: &str,
        dir: &Path,
        select_file: Option<&str>,
        piece_order: PieceOrder,
        head_mb: u32,
    ) -> Result<String, RpcError> {
        let mut opts = Map::new();
        opts.insert("dir".into(), json!(dir.display().to_string()));
        if let Some(sel) = select_file.filter(|s| !s.trim().is_empty()) {
            opts.insert("select-file".into(), json!(sel.trim()));
        }
        if let Some(prio) = piece_order.aria2_prioritize_value(head_mb) {
            opts.insert("bt-prioritize-piece".into(), json!(prio));
        }
        let res = self
            .call(
                "aria2.addTorrent",
                vec![json!(torrent_base64), json!([]), Value::Object(opts)],
            )
            .await?;
        Ok(res.as_str().unwrap_or_default().to_string())
    }

    /// Starts a metadata-only fetch for a `magnet:?` link so Slipstream can open its folder-tree
    /// picker before downloading payload files.
    pub async fn add_magnet_metadata(
        &self,
        magnet_url: &str,
        meta_dir: &Path,
    ) -> Result<String, RpcError> {
        let _ = std::fs::create_dir_all(meta_dir);
        let mut opts = Map::new();
        opts.insert("dir".into(), json!(meta_dir.display().to_string()));
        opts.insert("bt-metadata-only".into(), json!("true"));
        opts.insert("bt-save-metadata".into(), json!("true"));
        opts.insert("follow-torrent".into(), json!("false"));
        let res = self
            .call("aria2.addUri", vec![json!([magnet_url]), Value::Object(opts)])
            .await?;
        Ok(res.as_str().unwrap_or_default().to_string())
    }

    pub async fn set_piece_order(
        &self,
        gid: &str,
        piece_order: PieceOrder,
        head_mb: u32,
    ) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        let val = piece_order
            .aria2_prioritize_value(head_mb)
            .unwrap_or_default();
        opts.insert("bt-prioritize-piece".into(), json!(val));
        self.change_option(gid, opts).await
    }

    pub async fn set_selected_files(
        &self,
        gid: &str,
        select_file: &str,
    ) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        opts.insert("select-file".into(), json!(select_file.trim()));
        self.change_option(gid, opts).await
    }

    pub async fn change_option(&self, gid: &str, opts: Map<String, Value>) -> Result<Value, RpcError> {
        self.call("aria2.changeOption", vec![json!(gid), Value::Object(opts)])
            .await
    }

    /// Stops active seeding cleanly by clearing ratio/time targets (and pausing if still active).
    pub async fn stop_seeding(&self, gid: &str) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        opts.insert("seed-time".into(), json!("0"));
        opts.insert("seed-ratio".into(), json!("0.0"));
        let _ = self.change_option(gid, opts).await;
        self.force_pause(gid).await
    }

    pub async fn add_metalink(&self, metalink_base64: &str, dir: &Path) -> Result<String, RpcError> {
        let res = self
            .call(
                "aria2.addMetalink",
                vec![json!(metalink_base64), json!({ "dir": dir.display().to_string() })],
            )
            .await?;
        Ok(res
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string())
    }

    /// Reorders a waiting download in aria2's queue (`how`: `POS_SET`, `POS_CUR`, `POS_END`).
    pub async fn change_position(&self, gid: &str, pos: i64, how: &str) -> Result<Value, RpcError> {
        self.call("aria2.changePosition", vec![json!(gid), json!(pos), json!(how)]).await
    }

    /// Replaces or appends mirror URIs on an existing download without dropping its GID.
    pub async fn change_uri(
        &self,
        gid: &str,
        file_index: u32,
        del_uris: &[String],
        add_uris: &[String],
    ) -> Result<Value, RpcError> {
        self.call(
            "aria2.changeUri",
            vec![json!(gid), json!(file_index), json!(del_uris), json!(add_uris)],
        )
        .await
    }

    pub async fn get_files(&self, gid: &str) -> Result<Vec<Value>, RpcError> {
        match self.call("aria2.getFiles", vec![json!(gid)]).await? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn get_peers(&self, gid: &str) -> Result<Vec<Value>, RpcError> {
        match self.call("aria2.getPeers", vec![json!(gid)]).await? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn get_servers(&self, gid: &str) -> Result<Vec<Value>, RpcError> {
        match self.call("aria2.getServers", vec![json!(gid)]).await? {
            Value::Array(arr) => Ok(arr),
            _ => Ok(Vec::new()),
        }
    }

    pub async fn get_global_stat(&self) -> Result<Value, RpcError> {
        self.call("aria2.getGlobalStat", vec![]).await
    }

    pub async fn force_pause(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.forcePause", vec![json!(gid)]).await
    }

    pub async fn force_remove(&self, gid: &str) -> Result<Value, RpcError> {
        self.call("aria2.forceRemove", vec![json!(gid)]).await
    }

    pub async fn purge_download_result(&self) -> Result<Value, RpcError> {
        self.call("aria2.purgeDownloadResult", vec![]).await
    }

    pub async fn save_session(&self) -> Result<Value, RpcError> {
        self.call("aria2.saveSession", vec![]).await
    }

    pub async fn pause_all(&self) -> Result<Value, RpcError> {
        self.call("aria2.pauseAll", vec![]).await
    }

    pub async fn unpause_all(&self) -> Result<Value, RpcError> {
        self.call("aria2.unpauseAll", vec![]).await
    }

    pub async fn set_global_upload_limits(
        &self,
        overall_bps: u64,
        per_torrent_bps: u64,
    ) -> Result<Value, RpcError> {
        let mut opts = Map::new();
        opts.insert("max-overall-upload-limit".into(), json!(overall_bps.to_string()));
        opts.insert("max-upload-limit".into(), json!(per_torrent_bps.to_string()));
        self.call("aria2.changeGlobalOption", vec![Value::Object(opts)])
            .await
    }

    pub async fn shutdown(&self) -> Result<Value, RpcError> {
        self.call("aria2.shutdown", vec![]).await
    }
}

/// Converts `aria2.getFiles` JSON array into typed `TorrentFileEntry` rows.
pub fn parse_files_json(raw: &[Value]) -> Vec<TorrentFileEntry> {
    let parse_u64 = |v: &Value, k: &str| {
        v.get(k)
            .and_then(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()))
            .unwrap_or(0)
    };
    raw.iter()
        .enumerate()
        .map(|(i, v)| {
            let index = parse_u64(v, "index").max((i + 1) as u64) as usize;
            let selected = v
                .get("selected")
                .and_then(|s| s.as_bool().or_else(|| s.as_str().map(|t| t == "true")))
                .unwrap_or(true);
            TorrentFileEntry {
                index,
                path: v
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                length: parse_u64(v, "length"),
                completed: parse_u64(v, "completedLength"),
                selected,
            }
        })
        .collect()
}

/// Converts `aria2.getPeers` JSON array into typed `TorrentPeerEntry` rows.
pub fn parse_peers_json(raw: &[Value]) -> Vec<TorrentPeerEntry> {
    let parse_u64 = |v: &Value, k: &str| {
        v.get(k)
            .and_then(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()))
            .unwrap_or(0)
    };
    let parse_bool = |v: &Value, k: &str| {
        v.get(k)
            .and_then(|x| x.as_bool().or_else(|| x.as_str().map(|t| t == "true")))
            .unwrap_or(false)
    };
    raw.iter()
        .map(|v| {
            let ip = v.get("ip").and_then(Value::as_str).unwrap_or_default();
            let port = v.get("port").and_then(Value::as_str).unwrap_or("0");
            let seeder = parse_bool(v, "seeder");
            let am_choking = parse_bool(v, "amChoking");
            let peer_choking = parse_bool(v, "peerChoking");
            let bf = v.get("bitfield").and_then(Value::as_str).unwrap_or_default();
            let pid = v.get("peerId").and_then(Value::as_str).unwrap_or_default();
            TorrentPeerEntry {
                addr: format!("{ip}:{port}"),
                peer_id: decode_peer_id(pid),
                down_bps: parse_u64(v, "downloadSpeed"),
                up_bps: parse_u64(v, "uploadSpeed"),
                seeder,
                progress: peer_progress_from_bitfield(bf),
                flags: format_peer_flags(seeder, am_choking, peer_choking),
            }
        })
        .collect()
}

/// Extracts BitTorrent tracker tiers from `tellStatus` and optional HTTP servers from `getServers`.
pub fn parse_trackers_json(status: &Value, servers: &[Value]) -> Vec<TrackerEntry> {
    let mut out = Vec::new();
    if let Some(tiers) = status
        .pointer("/bittorrent/announceList")
        .and_then(Value::as_array)
    {
        for (tier_idx, tier) in tiers.iter().enumerate() {
            if let Some(list) = tier.as_array() {
                for url in list.iter().filter_map(Value::as_str) {
                    if !url.trim().is_empty() {
                        out.push(TrackerEntry {
                            url: url.trim().to_string(),
                            tier: tier_idx,
                        });
                    }
                }
            }
        }
    }
    for file_entry in servers {
        if let Some(list) = file_entry.get("servers").and_then(Value::as_array) {
            for s in list {
                if let Some(uri) = s.get("currentUri").or_else(|| s.get("uri")).and_then(Value::as_str)
                    && !uri.trim().is_empty()
                {
                    out.push(TrackerEntry {
                        url: uri.trim().to_string(),
                        tier: 99,
                    });
                }
            }
        }
    }
    out
}

/// Decorates an aria2 status JSON object with `rustyfiles` HyperDownload fields:
/// `hdKind`, `hdSegments`, `hdMap`, `hdEta`, and optional `hd.streamUrl` (see `rustyfiles/crates/rf-app/src/downloads_view.rs`).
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
