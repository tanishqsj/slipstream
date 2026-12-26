//! Off-thread telemetry poller (350 ms) that queries `aria2c`, computes chunk heatmaps
//! and speed sparklines, and pushes compact immutable `EngineSnapshot` values over a
//! bounded channel to GPUI's UI thread.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Utc;
use crossbeam_channel::Sender;
use dm_core::bitfield::{heatmap_to_segments, hex_to_buckets};
use dm_core::{
    DownloadItem, DownloadStatus, EngineHealth, EngineSnapshot, InspectorDetail, PieceOrder,
    PostProcessOptions, SpeedLimit, SpeedRingBuffer, classify_category, extract_filename,
    is_link_expired_error, next_sequential_selection,
};
use dm_win32::{SleepLock, list_drives};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::rpc::{Aria2Client, parse_files_json, parse_peers_json, parse_trackers_json};
use crate::ws::{Aria2Event, spawn_ws_listener};

#[derive(Clone, Debug)]
pub enum EngineEvent {
    Completed(DownloadItem),
    LinkExpired(DownloadItem),
    Failed(DownloadItem),
    MetadataReady { gid: String, info_hash: String, meta_dir: PathBuf },
    MetadataFailed { gid: String, reason: String },
}

#[derive(Clone, Debug)]
pub enum PollerCommand {
    Upsert(DownloadItem),
    Remove(String),
    HotSwapped { id: String, new_url: String, new_gid: String },
    UpdatePostProcess { id: String, opts: PostProcessOptions },
    SetPieceOrder { id: String, order: PieceOrder, queue: Vec<usize> },
    TrackMetadata { gid: String, meta_dir: PathBuf },
    UntrackMetadata { gid: String },
    SetInspectGid(Option<String>),
    SetSpeedLimit(SpeedLimit),
    SetBlockSleep(bool),
}

pub struct PollerHandle {
    stop: Arc<AtomicBool>,
    cmd_tx: mpsc::Sender<PollerCommand>,
}

impl PollerHandle {
    pub fn send_cmd(&self, cmd: PollerCommand) {
        let _ = self.cmd_tx.try_send(cmd);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for PollerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Spawns the 350 ms polling task + WebSocket listener.
#[allow(clippy::too_many_arguments)]
pub fn spawn_poller(
    client: Aria2Client,
    ws_url: String,
    rpc_port: u16,
    initial_items: Vec<DownloadItem>,
    initial_limit: SpeedLimit,
    snapshot_tx: Sender<EngineSnapshot>,
    detail_tx: Sender<InspectorDetail>,
    event_tx: mpsc::Sender<EngineEvent>,
) -> PollerHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<PollerCommand>(128);

    tokio::spawn(async move {
        let mut ws_rx = spawn_ws_listener(ws_url);
        let mut by_id: HashMap<String, DownloadItem> = initial_items
            .into_iter()
            .map(|item| (item.id.clone(), item))
            .collect();
        let mut removed_gids: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut metadata_gids: HashMap<String, PathBuf> = HashMap::new();
        let mut inspect_gid: Option<String> = None;
        let mut global_history = SpeedRingBuffer::new();
        let mut speed_limit = initial_limit;
        let mut sleep_lock = SleepLock::new();
        let mut block_sleep = true;
        let mut tick = 0u64;
        let mut drives = list_drives();
        let mut version = "unknown".to_string();

        loop {
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            tick += 1;

            // Apply UI-initiated state mutations immediately so rows update before next RPC tick.
            while let Ok(cmd) = cmd_rx.try_recv() {
                match cmd {
                    PollerCommand::Upsert(item) => {
                        if let Some(g) = &item.gid {
                            removed_gids.remove(g);
                        }
                        by_id.insert(item.id.clone(), item);
                    }
                    PollerCommand::Remove(id) => {
                        if let Some(removed) = by_id.remove(&id)
                            && let Some(g) = removed.gid
                        {
                            removed_gids.insert(g);
                        }
                    }
                    PollerCommand::HotSwapped { id, new_url, new_gid } => {
                        removed_gids.remove(&new_gid);
                        if let Some(item) = by_id.get_mut(&id) {
                            if let Some(old_gid) = item.gid.take() {
                                removed_gids.insert(old_gid);
                            }
                            item.url = new_url;
                            item.gid = Some(new_gid);
                            item.status = DownloadStatus::Active;
                            item.error_message = None;
                            item.updated_at = Utc::now();
                        }
                    }
                    PollerCommand::UpdatePostProcess { id, opts } => {
                        if let Some(item) = by_id.get_mut(&id) {
                            item.post_process = opts;
                            item.updated_at = Utc::now();
                        }
                    }
                    PollerCommand::SetPieceOrder { id, order, queue } => {
                        if let Some(item) = by_id.get_mut(&id) {
                            item.piece_order = order;
                            if !queue.is_empty() {
                                item.sequential_queue = queue;
                            }
                            item.updated_at = Utc::now();
                        }
                    }
                    PollerCommand::TrackMetadata { gid, meta_dir } => {
                        metadata_gids.insert(gid, meta_dir);
                    }
                    PollerCommand::UntrackMetadata { gid } => {
                        metadata_gids.remove(&gid);
                        removed_gids.insert(gid);
                    }
                    PollerCommand::SetInspectGid(gid) => {
                        inspect_gid = gid;
                    }
                    PollerCommand::SetSpeedLimit(limit) => {
                        speed_limit = limit;
                    }
                    PollerCommand::SetBlockSleep(enabled) => {
                        block_sleep = enabled;
                    }
                }
            }

            // Drain any push notifications quickly before polling status deltas.
            while let Ok(ev) = ws_rx.try_recv() {
                if let Aria2Event::Error { gid } = ev
                    && let Some(item) = by_id.values_mut().find(|d| d.gid.as_deref() == Some(gid.as_str()))
                {
                    if let Ok(st) = client.tell_status(&gid).await {
                        apply_status_json(item, &st);
                        if item.status == DownloadStatus::LinkExpired {
                            let _ = event_tx.send(EngineEvent::LinkExpired(item.clone())).await;
                        } else {
                            let _ = event_tx.send(EngineEvent::Failed(item.clone())).await;
                        }
                    }
                }
            }

            let health = match client.get_version().await {
                Ok(v) => {
                    version = v.clone();
                    EngineHealth::Healthy { version: v, rpc_port }
                }
                Err(e) => EngineHealth::Restarting {
                    attempt: 1,
                    reason: e.to_string(),
                },
            };

            if matches!(health, EngineHealth::Healthy { .. }) {
                let active = client.tell_active().await.unwrap_or_default();
                let waiting = client.tell_waiting(0, 200).await.unwrap_or_default();
                let stopped = client.tell_stopped(0, 200).await.unwrap_or_default();

                for raw in active.into_iter().chain(waiting).chain(stopped) {
                    let gid = raw.get("gid").and_then(Value::as_str).unwrap_or_default();
                    if gid.is_empty() || removed_gids.contains(gid) {
                        continue;
                    }
                    // Handle temporary magnet metadata fetches without polluting download history.
                    if let Some(meta_dir) = metadata_gids.get(gid).cloned() {
                        let status_s = raw.get("status").and_then(Value::as_str).unwrap_or_default();
                        if status_s == "complete" {
                            metadata_gids.remove(gid);
                            removed_gids.insert(gid.to_string());
                            let info_hash = raw
                                .get("infoHash")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string();
                            let _ = event_tx
                                .send(EngineEvent::MetadataReady {
                                    gid: gid.to_string(),
                                    info_hash,
                                    meta_dir,
                                })
                                .await;
                        } else if status_s == "error" || status_s == "removed" {
                            metadata_gids.remove(gid);
                            removed_gids.insert(gid.to_string());
                            let reason = raw
                                .get("errorMessage")
                                .and_then(Value::as_str)
                                .unwrap_or("Failed to fetch magnet metadata")
                                .to_string();
                            let _ = event_tx
                                .send(EngineEvent::MetadataFailed {
                                    gid: gid.to_string(),
                                    reason,
                                })
                                .await;
                        }
                        continue;
                    }
                    let prev_status = by_id
                        .values()
                        .find(|d| d.gid.as_deref() == Some(gid))
                        .map(|d| d.status);

                    if let Some(item) = by_id.values_mut().find(|d| d.gid.as_deref() == Some(gid)) {
                        apply_status_json(item, &raw);
                        if prev_status != Some(item.status) {
                            match item.status {
                                DownloadStatus::Complete => {
                                    let _ = event_tx.send(EngineEvent::Completed(item.clone())).await;
                                }
                                DownloadStatus::LinkExpired => {
                                    let _ = event_tx.send(EngineEvent::LinkExpired(item.clone())).await;
                                }
                                DownloadStatus::Error => {
                                    let _ = event_tx.send(EngineEvent::Failed(item.clone())).await;
                                }
                                _ => {}
                            }
                        }
                    } else {
                        let item = item_from_status_json(gid, &raw);
                        by_id.insert(item.id.clone(), item);
                    }
                }
            } else {
                // Keep UI aware of last-known version while reconnecting.
                let _ = &version;
            }

            // Advance SequentialFiles rolling queues every ~1.75 s (5 * 350 ms).
            if tick % 5 == 0 {
                let seq_targets: Vec<(String, Vec<usize>)> = by_id
                    .values()
                    .filter(|i| {
                        i.is_torrent
                            && i.status == DownloadStatus::Active
                            && i.piece_order == PieceOrder::SequentialFiles
                            && !i.sequential_queue.is_empty()
                    })
                    .filter_map(|i| i.gid.clone().map(|g| (g, i.sequential_queue.clone())))
                    .collect();
                for (gid, queue) in seq_targets {
                    if let Ok(raw_files) = client.get_files(&gid).await {
                        let parsed = parse_files_json(&raw_files);
                        if let Some(next_sel) = next_sequential_selection(&parsed, &queue) {
                            let _ = client.set_selected_files(&gid, &next_sel).await;
                        }
                    }
                }
            }

            // On-demand Inspector detail polling (~1 s) strictly for the selected download.
            if tick % 3 == 0
                && let Some(gid) = inspect_gid.clone()
                && !gid.is_empty()
            {
                let raw_files = client.get_files(&gid).await.unwrap_or_default();
                let raw_peers = client.get_peers(&gid).await.unwrap_or_default();
                let raw_servers = client.get_servers(&gid).await.unwrap_or_default();
                let raw_status = client.tell_status(&gid).await.unwrap_or(Value::Null);
                let detail = InspectorDetail {
                    gid,
                    files: parse_files_json(&raw_files),
                    peers: parse_peers_json(&raw_peers),
                    trackers: parse_trackers_json(&raw_status, &raw_servers),
                };
                let _ = detail_tx.try_send(detail);
            }

            // Refresh drive free space & completed-file existence every ~5 seconds (15 * 350 ms).
            let check_disk = tick == 1 || tick % 15 == 0;
            if check_disk {
                drives = list_drives();
            }

            // Precompute all row labels & disk checks strictly off the UI thread.
            for item in by_id.values_mut() {
                item.refresh_display_cache(check_disk);
            }

            let mut items: Vec<DownloadItem> = by_id.values().cloned().collect();
            items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

            let aggregate_speed_bps: u64 = items
                .iter()
                .filter(|i| i.status == DownloadStatus::Active)
                .map(|i| i.speed_bps)
                .sum();
            let active_connections: u32 = items
                .iter()
                .filter(|i| i.status == DownloadStatus::Active)
                .map(|i| i.connections)
                .sum();
            let any_active = items.iter().any(|i| i.status == DownloadStatus::Active);

            sleep_lock.set_active(block_sleep && any_active);
            if any_active || aggregate_speed_bps > 0 {
                global_history.push(aggregate_speed_bps);
            } else {
                global_history.clear();
            }

            let snapshot = EngineSnapshot {
                items,
                aggregate_speed_bps,
                active_connections,
                sleep_locked: sleep_lock.is_held(),
                speed_limit,
                health,
                drives: drives.clone(),
                global_speed_history: global_history.clone(),
                tick,
            };
            // Bounded non-blocking send: drop stale frame if UI is temporarily behind.
            let _ = snapshot_tx.try_send(snapshot);

            let _ = &mut speed_limit;
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    });

    PollerHandle { stop, cmd_tx }
}

fn parse_u64(v: &Value, key: &str) -> u64 {
    v.get(key)
        .and_then(|x| x.as_str().and_then(|s| s.parse().ok()).or_else(|| x.as_u64()))
        .unwrap_or(0)
}

fn item_from_status_json(gid: &str, v: &Value) -> DownloadItem {
    let url = v
        .pointer("/files/0/uris/0/uri")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let dir = v
        .get("dir")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .unwrap_or_default();
    let path_name = v
        .pointer("/files/0/path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .and_then(|p| PathBuf::from(p).file_name().map(|n| n.to_string_lossy().into_owned()));
    let out = path_name.unwrap_or_else(|| extract_filename(&url));
    let category = classify_category(&out);
    let mut item = DownloadItem::new_queued(format!("gid-{gid}"), url, dir, out, category, 16);
    item.gid = Some(gid.to_string());
    apply_status_json(&mut item, v);
    item
}

pub fn apply_status_json(item: &mut DownloadItem, v: &Value) {
    let status_str = v.get("status").and_then(Value::as_str).unwrap_or("waiting");
    let err_code = v.get("errorCode").and_then(Value::as_str);
    let err_msg = v
        .get("errorMessage")
        .and_then(Value::as_str)
        .unwrap_or_default();

    item.status = match status_str {
        "active" => DownloadStatus::Active,
        "paused" => DownloadStatus::Paused,
        "complete" => DownloadStatus::Complete,
        "removed" => DownloadStatus::Removed,
        "error" => {
            if is_link_expired_error(err_code, err_msg) {
                DownloadStatus::LinkExpired
            } else {
                DownloadStatus::Error
            }
        }
        _ => DownloadStatus::Waiting,
    };

    item.total_bytes = parse_u64(v, "totalLength");
    item.completed_bytes = parse_u64(v, "completedLength");
    item.uploaded_bytes = parse_u64(v, "uploadLength");
    item.seed_ratio = if item.total_bytes > 0 {
        item.uploaded_bytes as f32 / item.total_bytes as f32
    } else {
        0.0
    };
    item.speed_bps = parse_u64(v, "downloadSpeed");
    item.upload_bps = parse_u64(v, "uploadSpeed");
    item.connections = parse_u64(v, "connections") as u32;
    item.is_torrent = v.get("bittorrent").is_some();
    let seeder_flag = v
        .get("seeder")
        .and_then(|s| s.as_bool().or_else(|| s.as_str().map(|t| t == "true")))
        .unwrap_or(false);
    item.is_seeding = status_str == "active" && seeder_flag;

    if !err_msg.is_empty() {
        item.error_message = Some(err_msg.to_string());
    } else if matches!(item.status, DownloadStatus::Active | DownloadStatus::Complete) {
        item.error_message = None;
    }

    if let Some(p) = v
        .pointer("/files/0/path")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        if let Some(name) = PathBuf::from(p).file_name() {
            let n = name.to_string_lossy().into_owned();
            item.name = n.clone();
            item.out = n;
            item.category = classify_category(&item.out);
        }
    }

    let num_pieces = parse_u64(v, "numPieces") as usize;
    if let Some(bitfield) = v.get("bitfield").and_then(Value::as_str) {
        item.heatmap = hex_to_buckets(bitfield, num_pieces);
        item.segments = heatmap_to_segments(&item.heatmap, item.total_bytes, item.connections);
    }

    if item.status == DownloadStatus::Active {
        item.speed_history.push(item.speed_bps);
    } else if item.status == DownloadStatus::Complete && item.heatmap.iter().any(|&v| v < 1.0) {
        item.heatmap.fill(1.0);
    }
    item.updated_at = Utc::now();
}
