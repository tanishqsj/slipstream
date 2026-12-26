//! Background `tokio` engine handle bridging SQLite, `aria2c` supervisor, WebSocket events,
//! telemetry poller, `dm-bridge` HTTP server, and `dm-postprocess` workers to GPUI.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::Sender;
use dm_aria2::{Aria2Client, Aria2Config, Aria2Supervisor, EngineEvent, PollerCommand, spawn_poller};
use dm_bridge::{BridgeCommand, start_bridge};
use dm_core::{
    AddDownloadRequest, AppSettings, DownloadItem, DownloadStatus, EngineHealth, EngineSnapshot,
    HotSwapRequest, InspectorDetail, PieceOrder, PostProcessOptions, SpeedLimit, TorrentCategory,
    TorrentTree, base64_encode, build_archive_org_fallback_url, build_archive_org_search_url,
    build_torznab_search_url, classify_category, extract_filename, is_supported_url,
    parse_archive_org_response, parse_torrent_metadata, parse_torznab_rss, rank_by_relevance,
};
use dm_storage::Storage;
use dm_win32::toast::{DEFAULT_APP_ID, show_toast};
use serde_json::json;
use tokio::sync::mpsc;

use crate::state::{MagnetEvent, TorrentPreview, TorrentSearchOutcome};

/// Commands emitted from GPUI actions to the background runtime (never blocking the UI thread).
#[derive(Clone, Debug)]
pub enum EngineCommand {
    AddDownload(AddDownloadRequest),
    PickTorrentFile {
        hwnd: isize,
    },
    InspectTorrent(PathBuf),
    FetchMagnetMetadata {
        magnet: String,
    },
    CancelMagnetMetadata {
        gid: Option<String>,
    },
    SearchTorrents {
        query: String,
        category: TorrentCategory,
        page: usize,
        append: bool,
        torznab_url: String,
        torznab_api_key: String,
    },
    FetchTorrentUrl {
        url: String,
        fallback_name: String,
    },
    AddTorrent {
        base64: String,
        name: String,
        dir: PathBuf,
        select_file: Option<String>,
        piece_order: PieceOrder,
        sequential_queue: Vec<usize>,
    },
    SetPieceOrder {
        id: String,
        gid: String,
        piece_order: PieceOrder,
        sequential_queue: Vec<usize>,
    },
    UpdateSelectedFiles {
        gid: String,
        select_file: String,
    },
    AddTrackers {
        gid: String,
        trackers: String,
    },
    SetInspectGid(Option<String>),
    Pause { id: String, gid: Option<String> },
    Resume { id: String, gid: Option<String> },
    StopSeeding { gid: String },
    PauseAll,
    ResumeAll,
    Remove { id: String, gid: Option<String> },
    RemoveCompleted(Vec<(String, Option<String>)>),
    PurgeStopped,
    SaveSession,
    MoveQueue { gid: String, pos: i64, how: String },
    HotSwap { item: DownloadItem, req: HotSwapRequest },
    SetSpeedLimit(SpeedLimit),
    UpdatePostProcess { id: String, opts: PostProcessOptions },
    ApplySettings(AppSettings),
    RegisterBrowserHost,
    UnregisterBrowserHost,
    RegisterTorrentHandlers,
    UnregisterTorrentHandlers,
    OpenFolder(PathBuf),
    OpenFile(PathBuf),
    OpenUrl(String),
    Shutdown,
}

pub fn load_settings_file(config_dir: &Path, fallback_download_dir: &Path) -> AppSettings {
    let path = config_dir.join("settings.json");
    let mut settings: AppSettings = std::fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if settings.default_download_dir.as_os_str().is_empty() {
        settings.default_download_dir = fallback_download_dir.to_path_buf();
    }
    settings
}

pub fn save_settings_file(config_dir: &Path, settings: &AppSettings) {
    let _ = std::fs::create_dir_all(config_dir);
    let path = config_dir.join("settings.json");
    let tmp = path.with_extension("json.tmp");
    if let Ok(bytes) = serde_json::to_vec_pretty(settings)
        && std::fs::write(&tmp, bytes).is_ok()
    {
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[derive(Clone)]
pub struct EngineHandle {
    tx: mpsc::Sender<EngineCommand>,
}

impl EngineHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        data_dir: PathBuf,
        config_dir: PathBuf,
        initial_settings: AppSettings,
        stream_info: Arc<Mutex<Option<(u16, String)>>>,
        snapshot_tx: Sender<EngineSnapshot>,
        bridge_tx: Sender<BridgeCommand>,
        torrent_tx: Sender<TorrentPreview>,
        torrent_search_tx: Sender<TorrentSearchOutcome>,
        detail_tx: Sender<InspectorDetail>,
        magnet_tx: Sender<MagnetEvent>,
    ) -> Self {
        let (cmd_tx, mut cmd_rx) = mpsc::channel::<EngineCommand>(128);
        let cmd_tx_self = cmd_tx.clone();

        std::thread::Builder::new()
            .name("dm-engine-rt".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(3)
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        log::error!("failed to start tokio runtime: {e}");
                        return;
                    }
                };

                rt.block_on(async move {
                    let _ = std::fs::create_dir_all(&data_dir);
                    let db_path = data_dir.join("slipstream.db");
                    let storage = Storage::open(&db_path).await.ok();
                    let initial_items = match &storage {
                        Some(s) => s.list_downloads().await.unwrap_or_default(),
                        None => Vec::new(),
                    };
                    let mut active_download_dir = initial_settings.default_download_dir.clone();
                    if initial_settings.sort_by_type_folders
                        || active_download_dir
                            .file_name()
                            .is_some_and(|n| n == dm_core::SLIPSTREAM_DOWNLOADS_FOLDER)
                    {
                        dm_core::ensure_download_subfolders(&active_download_dir);
                    }
                    let active_dir_shared = Arc::new(Mutex::new(active_download_dir.clone()));
                    let magnet_names: Arc<Mutex<std::collections::HashMap<String, String>>> =
                        Arc::new(Mutex::new(std::collections::HashMap::new()));
                    let toasts_enabled = Arc::new(AtomicBool::new(initial_settings.toast_notifications));

                    let bridge_token = dm_aria2::supervisor::generate_rpc_secret();
                    if let Ok(addr) = start_bridge(0, bridge_token.clone(), bridge_tx).await {
                        let meta = json!({ "port": addr.port(), "token": bridge_token });
                        let _ = std::fs::write(
                            data_dir.join("bridge.json"),
                            serde_json::to_vec_pretty(&meta).unwrap_or_default(),
                        );
                        log::info!("dm-bridge listening on http://{addr}");
                    }

                    let (supervisor, client, ws_url, rpc_port) =
                        match Aria2Config::new(data_dir.clone(), active_download_dir.clone()) {
                            Ok(mut cfg) => {
                                cfg.max_concurrent_downloads =
                                    initial_settings.max_concurrent_downloads.clamp(1, 16);
                                cfg.max_connections_per_server =
                                    initial_settings.max_connections_per_server.clamp(1, 16);
                                cfg.split = initial_settings.max_connections_per_server.clamp(1, 16);
                                cfg.disk_cache_mb = initial_settings.disk_cache_mb;
                                cfg.optimize_concurrent = initial_settings.optimize_concurrent;
                                cfg.max_tries = initial_settings.max_tries;
                                cfg.retry_wait_secs = initial_settings.retry_wait_secs;
                                cfg.timeout_secs = initial_settings.timeout_secs;
                                cfg.stream_piece_selector = initial_settings.stream_piece_selector.clone();
                                cfg.proxy_url = initial_settings.proxy_url.clone();
                                cfg.seed_ratio = initial_settings.seed_ratio.clone();
                                cfg.seed_time_mins = initial_settings.seed_time_mins;
                                cfg.upload_limit_bps = initial_settings.upload_limit_bps;
                                cfg.per_torrent_upload_limit_bps =
                                    initial_settings.per_torrent_upload_limit_bps;
                                cfg.bt_enable_dht = initial_settings.bt_enable_dht;
                                cfg.bt_enable_dht6 = initial_settings.bt_enable_dht6;
                                cfg.bt_enable_pex = initial_settings.bt_enable_pex;
                                cfg.bt_encryption = initial_settings.bt_encryption;
                                cfg.bt_listen_port = initial_settings.bt_listen_port.clone();
                                cfg.bt_dht_listen_port = initial_settings.bt_dht_listen_port.clone();
                                cfg.bt_extra_trackers = initial_settings.bt_extra_trackers.clone();
                                cfg.bt_exclude_trackers =
                                    initial_settings.bt_exclude_trackers.clone();
                                let port = cfg.rpc_port;
                                let rpc_url = cfg.rpc_url();
                                let ws_url = cfg.ws_url();
                                let secret = cfg.rpc_secret.clone();
                                match Aria2Supervisor::start(cfg) {
                                    Ok(sup) => (
                                        Some(sup),
                                        Some(Aria2Client::new(rpc_url, secret)),
                                        ws_url,
                                        port,
                                    ),
                                    Err(reason) => {
                                        emit_unavailable(&snapshot_tx, initial_items.clone(), reason);
                                        (None, None, String::new(), 0)
                                    }
                                }
                            }
                            Err(reason) => {
                                emit_unavailable(&snapshot_tx, initial_items.clone(), reason);
                                (None, None, String::new(), 0)
                            }
                        };

                    let initial_limit = SpeedLimit {
                        bytes_per_sec: initial_settings.speed_limit_bps,
                    };
                    if let Some(c) = &client {
                        let stream_token = dm_aria2::supervisor::generate_rpc_secret();
                        if let Ok(port) =
                            crate::stream::start_stream_server(c.clone(), stream_token.clone()).await
                        {
                            if let Ok(mut guard) = stream_info.lock() {
                                *guard = Some((port, stream_token));
                            }
                            log::info!("stream proxy listening on http://127.0.0.1:{port}");
                        }
                        let _ = c
                            .apply_global_options(
                                initial_settings.max_concurrent_downloads,
                                initial_settings.max_connections_per_server,
                                initial_limit,
                                &active_download_dir,
                                &initial_settings.user_agent,
                                &initial_settings.proxy_url,
                                initial_settings.optimize_concurrent,
                                initial_settings.max_tries,
                                initial_settings.retry_wait_secs,
                                initial_settings.timeout_secs,
                                &initial_settings.stream_piece_selector,
                                &initial_settings.seed_ratio,
                                initial_settings.seed_time_mins,
                            )
                            .await;
                        let _ = c
                            .set_global_upload_limits(
                                initial_settings.upload_limit_bps,
                                initial_settings.per_torrent_upload_limit_bps,
                            )
                            .await;
                    }

                    let (event_tx, mut event_rx) = mpsc::channel::<EngineEvent>(64);
                    let poller = client.as_ref().map(|c| {
                        spawn_poller(
                            c.clone(),
                            ws_url,
                            rpc_port,
                            initial_items.clone(),
                            initial_limit,
                            snapshot_tx.clone(),
                            detail_tx.clone(),
                            event_tx,
                        )
                    });

                    if let Some(p) = &poller {
                        p.send_cmd(PollerCommand::SetBlockSleep(initial_settings.block_sleep));
                    }
                    let storage_ev = storage.clone();
                    let data_dir_ev = data_dir.clone();
                    let toasts_ev = toasts_enabled.clone();
                    let client_ev = client.clone();
                    let torrent_tx_ev = torrent_tx.clone();
                    let magnet_tx_ev = magnet_tx.clone();
                    let active_dir_ev = active_dir_shared.clone();
                    let magnet_names_ev = magnet_names.clone();
                    let rt_handle = tokio::runtime::Handle::current();
                    tokio::spawn(async move {
                        while let Some(ev) = event_rx.recv().await {
                            match ev {
                                EngineEvent::MetadataReady {
                                    gid,
                                    info_hash,
                                    meta_dir,
                                } => {
                                    if let Some(c) = &client_ev {
                                        let _ = c.remove_download_result(&gid).await;
                                    }
                                    let preferred_name = magnet_names_ev
                                        .lock()
                                        .ok()
                                        .and_then(|mut m| m.remove(&gid));
                                    let dl_dir = active_dir_ev
                                        .lock()
                                        .ok()
                                        .map(|d| d.clone())
                                        .unwrap_or_else(|| data_dir_ev.clone());
                                    let tx_p = torrent_tx_ev.clone();
                                    let tx_m = magnet_tx_ev.clone();
                                    tokio::task::spawn_blocking(move || {
                                        let res = read_saved_metadata_torrent(
                                            &meta_dir,
                                            &info_hash,
                                            preferred_name.as_deref(),
                                            &dl_dir,
                                        );
                                        match res {
                                            Ok((display_name, meta, bytes, tree)) => {
                                                let magnet_uri = meta.magnet_uri();
                                                let _ = tx_p.try_send(TorrentPreview {
                                                    name: display_name,
                                                    info_hash: meta.info_hash,
                                                    magnet_uri,
                                                    base64: base64_encode(&bytes),
                                                    tree,
                                                    error: None,
                                                });
                                            }
                                            Err(reason) => {
                                                let _ = tx_m.try_send(MagnetEvent::Failed { reason });
                                            }
                                        }
                                    });
                                }
                                EngineEvent::MetadataFailed { gid, reason } => {
                                    if let Ok(mut m) = magnet_names_ev.lock() {
                                        m.remove(&gid);
                                    }
                                    if let Some(c) = &client_ev {
                                        let _ = c.remove_download_result(&gid).await;
                                    }
                                    let _ = magnet_tx_ev.try_send(MagnetEvent::Failed { reason });
                                }
                                EngineEvent::Completed(item) => {
                                    if let Some(s) = &storage_ev {
                                        let _ = s.upsert_download(&item).await;
                                    }
                                    let _ = dm_storage::rf_history::record(
                                        &data_dir_ev.join("hyperdownload-history.json"),
                                        dm_storage::rf_history::RfHistoryEntry {
                                            name: item.name.clone(),
                                            path: item.dest_path(),
                                            size: item.total_bytes.max(item.completed_bytes),
                                            source: item.url.clone(),
                                            torrent: item.is_torrent,
                                            finished_ms: chrono::Utc::now().timestamp_millis(),
                                        },
                                    );
                                    if toasts_ev.load(Ordering::Relaxed) {
                                        let _ = show_toast(
                                            DEFAULT_APP_ID,
                                            "Download complete",
                                            &item.name,
                                        );
                                    }
                                    let client_clean = client_ev.clone();
                                    let item_clean = item.clone();
                                    tokio::spawn(async move {
                                        cleanup_aria2_control_files(&item_clean, client_clean.as_ref()).await;
                                    });
                                    run_post_process(item, storage_ev.clone(), rt_handle.clone());
                                }
                                EngineEvent::LinkExpired(item) => {
                                    if let Some(s) = &storage_ev {
                                        let msg = item
                                            .error_message
                                            .as_deref()
                                            .unwrap_or("Signed link expired (403/410)");
                                        let _ = s.mark_link_expired(&item.id, msg).await;
                                    }
                                    if toasts_ev.load(Ordering::Relaxed) {
                                        let _ = show_toast(
                                            DEFAULT_APP_ID,
                                            "Link expired — ready to hot-swap",
                                            &item.name,
                                        );
                                    }
                                }
                                EngineEvent::Failed(item) => {
                                    if let Some(s) = &storage_ev {
                                        let _ = s.upsert_download(&item).await;
                                    }
                                }
                            }
                        }
                    });

                    let mut current_max_conn = initial_settings.max_connections_per_server.clamp(1, 16);
                    let mut current_ua = initial_settings.user_agent.clone();
                    let mut sort_by_type = initial_settings.sort_by_type_folders;
                    let mut current_head_mb = initial_settings.sequential_head_mb;
                    let mut current_pick_magnet = initial_settings.pick_magnet_files;

                    while let Some(cmd) = cmd_rx.recv().await {
                        match cmd {
                            EngineCommand::AddDownload(mut req) => {
                                if !is_supported_url(&req.url) {
                                    continue;
                                }
                                if req.max_connections == 0 {
                                    req.max_connections = current_max_conn;
                                }
                                if req.user_agent.is_none() && !current_ua.trim().is_empty() {
                                    req.user_agent = Some(current_ua.clone());
                                }
                                let raw_out = req
                                    .filename
                                    .clone()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or_else(|| extract_filename(&req.url));
                                let out = dm_core::sanitize_filename(&raw_out);
                                if !req.url.trim_start().to_ascii_lowercase().starts_with("magnet:") {
                                    req.filename = Some(out.clone());
                                }
                                let cat = classify_category(&out);
                                let base_dir = req.dir.clone().unwrap_or_else(|| active_download_dir.clone());
                                let dir = dm_core::resolve_download_dir(&base_dir, &out, sort_by_type);
                                let mut item = DownloadItem::new_queued(
                                    uuid::Uuid::new_v4().to_string(),
                                    req.url.clone(),
                                    dir.clone(),
                                    out.clone(),
                                    cat,
                                    req.max_connections,
                                );
                                item.referer = req.referer.clone();
                                item.user_agent = req.user_agent.clone();
                                item.headers = req.headers.clone();
                                item.post_process = req.post_process.clone();

                                if let Some(c) = &client {
                                    match c.add_uri(&req, &dir).await {
                                        Ok(gid) => {
                                            item.gid = Some(gid);
                                            item.status = DownloadStatus::Active;
                                        }
                                        Err(e) => {
                                            item.status = DownloadStatus::Error;
                                            item.error_message = Some(e.to_string());
                                        }
                                    }
                                }
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::Upsert(item.clone()));
                                }
                                if let Some(s) = &storage {
                                    let _ = s.upsert_download(&item).await;
                                }
                            }
                            EngineCommand::SearchTorrents {
                                query,
                                category,
                                page,
                                append,
                                torznab_url,
                                torznab_api_key,
                            } => {
                                let tx = torrent_search_tx.clone();
                                tokio::spawn(async move {
                                    let outcome = run_torrent_search(
                                        query,
                                        category,
                                        page,
                                        append,
                                        torznab_url,
                                        torznab_api_key,
                                    )
                                    .await;
                                    let _ = tx.try_send(outcome);
                                });
                            }
                            EngineCommand::FetchMagnetMetadata { magnet } => {
                                if let Some(c) = &client {
                                    let meta_dir = data_dir.join("metadata-cache");
                                    match c.add_magnet_metadata(&magnet, &meta_dir).await {
                                        Ok(gid) => {
                                            if let Some(p) = &poller {
                                                p.send_cmd(PollerCommand::TrackMetadata {
                                                    gid: gid.clone(),
                                                    meta_dir,
                                                });
                                            }
                                            let _ = magnet_tx.try_send(MagnetEvent::Started { gid });
                                        }
                                        Err(e) => {
                                            let _ = magnet_tx.try_send(MagnetEvent::Failed {
                                                reason: e.to_string(),
                                            });
                                        }
                                    }
                                }
                            }
                            EngineCommand::CancelMagnetMetadata { gid } => {
                                if let Some(g) = gid {
                                    if let Some(p) = &poller {
                                        p.send_cmd(PollerCommand::UntrackMetadata {
                                            gid: g.clone(),
                                        });
                                    }
                                    if let Some(c) = &client {
                                        let _ = c.force_remove(&g).await;
                                        let _ = c.remove_download_result(&g).await;
                                    }
                                }
                            }
                            EngineCommand::FetchTorrentUrl { url, fallback_name } => {
                                if url.to_ascii_lowercase().starts_with("magnet:?") {
                                    if current_pick_magnet {
                                        if let Some(c) = &client {
                                            let meta_dir = data_dir.join("metadata-cache");
                                            match c.add_magnet_metadata(&url, &meta_dir).await {
                                                Ok(gid) => {
                                                    if !fallback_name.trim().is_empty()
                                                        && let Ok(mut m) = magnet_names.lock()
                                                    {
                                                        m.insert(gid.clone(), fallback_name);
                                                    }
                                                    if let Some(p) = &poller {
                                                        p.send_cmd(PollerCommand::TrackMetadata {
                                                            gid: gid.clone(),
                                                            meta_dir,
                                                        });
                                                    }
                                                    let _ = magnet_tx
                                                        .try_send(MagnetEvent::Started { gid });
                                                }
                                                Err(e) => {
                                                    let _ = magnet_tx.try_send(
                                                        MagnetEvent::Failed {
                                                            reason: e.to_string(),
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    } else {
                                        let req = AddDownloadRequest {
                                            url,
                                            filename: (!fallback_name.is_empty())
                                                .then_some(fallback_name),
                                            dir: Some(active_download_dir.clone()),
                                            max_connections: current_max_conn,
                                            ..Default::default()
                                        };
                                        let _ = cmd_tx_self
                                            .try_send(EngineCommand::AddDownload(req));
                                    }
                                } else {
                                    let tx = torrent_tx.clone();
                                    let dl_dir = active_download_dir.clone();
                                    tokio::spawn(async move {
                                        let preview = fetch_and_parse_torrent(
                                            &url,
                                            &fallback_name,
                                            dl_dir,
                                        )
                                        .await;
                                        let _ = tx.try_send(preview);
                                    });
                                }
                            }
                            EngineCommand::PickTorrentFile { hwnd } => {
                                let tx = cmd_tx_self.clone();
                                std::thread::Builder::new()
                                    .name("dm-file-dialog".into())
                                    .spawn(move || {
                                        if let Some(path) = dm_win32::pick_torrent_file(hwnd) {
                                            let _ = tx.try_send(EngineCommand::InspectTorrent(path));
                                        }
                                    })
                                    .ok();
                            }
                            EngineCommand::InspectTorrent(path) => {
                                let tx = torrent_tx.clone();
                                tokio::task::spawn_blocking(move || {
                                    let preview = match std::fs::read(&path)
                                        .map_err(|e| format!("cannot read {}: {e}", path.display()))
                                        .and_then(|bytes| {
                                            let meta = parse_torrent_metadata(&bytes)?;
                                            let count = meta.files.len();
                                            let suggested: Vec<usize> = (0..count).collect();
                                            let tree = TorrentTree::new(&meta.files, &suggested);
                                            Ok((meta, base64_encode(&bytes), tree))
                                        }) {
                                        Ok((meta, base64, tree)) => {
                                            let magnet_uri = meta.magnet_uri();
                                            TorrentPreview {
                                                name: meta.name,
                                                info_hash: meta.info_hash,
                                                magnet_uri,
                                                base64,
                                                tree,
                                                error: None,
                                            }
                                        }
                                        Err(e) => TorrentPreview::err(
                                            path.file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_else(|| "torrent".into()),
                                            e,
                                        ),
                                    };
                                    let _ = tx.try_send(preview);
                                });
                            }
                            EngineCommand::AddTorrent {
                                base64,
                                name,
                                dir,
                                select_file,
                                piece_order,
                                sequential_queue,
                            } => {
                                if let Some(c) = &client {
                                    let name = dm_core::sanitize_filename(&name);
                                    let dir = dm_core::resolve_download_dir(&dir, &name, sort_by_type);
                                    // For SequentialFiles, start strictly with the first queued file.
                                    let initial_select = if piece_order == PieceOrder::SequentialFiles {
                                        sequential_queue.first().map(|i| i.to_string()).or(select_file)
                                    } else {
                                        select_file
                                    };
                                    match c
                                        .add_torrent_with_files(
                                            &base64,
                                            &dir,
                                            initial_select.as_deref(),
                                            piece_order,
                                            current_head_mb,
                                        )
                                        .await
                                    {
                                        Ok(gid) => {
                                            let mut item = DownloadItem::new_queued(
                                                uuid::Uuid::new_v4().to_string(),
                                                format!("torrent:{name}"),
                                                dir,
                                                name,
                                                dm_core::FileCategory::Other,
                                                current_max_conn,
                                            );
                                            item.gid = Some(gid);
                                            item.is_torrent = true;
                                            item.piece_order = piece_order;
                                            item.sequential_queue = sequential_queue;
                                            item.status = DownloadStatus::Active;
                                            if let Some(p) = &poller {
                                                p.send_cmd(PollerCommand::Upsert(item.clone()));
                                            }
                                            if let Some(s) = &storage {
                                                let _ = s.upsert_download(&item).await;
                                            }
                                        }
                                        Err(e) => {
                                            log::error!("addTorrent failed: {e}");
                                        }
                                    }
                                }
                            }
                            EngineCommand::SetPieceOrder {
                                id,
                                gid,
                                piece_order,
                                sequential_queue,
                            } => {
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::SetPieceOrder {
                                        id,
                                        order: piece_order,
                                        queue: sequential_queue,
                                    });
                                }
                                if let Some(c) = &client {
                                    let _ = c
                                        .set_piece_order(&gid, piece_order, current_head_mb)
                                        .await;
                                }
                            }
                            EngineCommand::UpdateSelectedFiles { gid, select_file } => {
                                if let Some(c) = &client {
                                    let _ = c.set_selected_files(&gid, &select_file).await;
                                }
                            }
                            EngineCommand::AddTrackers { gid, trackers } => {
                                if let Some(c) = &client {
                                    let mut opts = serde_json::Map::new();
                                    opts.insert("bt-tracker".into(), json!(trackers.trim()));
                                    let _ = c.change_option(&gid, opts).await;
                                }
                            }
                            EngineCommand::SetInspectGid(gid) => {
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::SetInspectGid(gid));
                                }
                            }
                            EngineCommand::StopSeeding { gid } => {
                                if let Some(c) = &client {
                                    let _ = c.stop_seeding(&gid).await;
                                }
                            }
                            EngineCommand::Pause { gid: Some(gid), .. } => {
                                if let Some(c) = &client {
                                    let _ = c.pause(&gid).await;
                                }
                            }
                            EngineCommand::Resume { gid: Some(gid), .. } => {
                                if let Some(c) = &client {
                                    let _ = c.unpause(&gid).await;
                                }
                            }
                            EngineCommand::PauseAll => {
                                if let Some(c) = &client {
                                    let _ = c.pause_all().await;
                                }
                            }
                            EngineCommand::ResumeAll => {
                                if let Some(c) = &client {
                                    let _ = c.unpause_all().await;
                                }
                            }
                            EngineCommand::Remove { id, gid } => {
                                if let Some(g) = gid
                                    && let Some(c) = &client
                                {
                                    let _ = c.remove(&g).await;
                                    let _ = c.remove_download_result(&g).await;
                                }
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::Remove(id.clone()));
                                }
                                if let Some(s) = &storage {
                                    let _ = s.delete_download(&id).await;
                                }
                            }
                            EngineCommand::RemoveCompleted(entries) => {
                                for (id, gid) in entries {
                                    if let Some(g) = gid
                                        && let Some(c) = &client
                                    {
                                        let _ = c.remove_download_result(&g).await;
                                    }
                                    if let Some(p) = &poller {
                                        p.send_cmd(PollerCommand::Remove(id.clone()));
                                    }
                                    if let Some(s) = &storage {
                                        let _ = s.delete_download(&id).await;
                                    }
                                }
                            }
                            EngineCommand::PurgeStopped => {
                                if let Some(c) = &client {
                                    let _ = c.purge_download_result().await;
                                }
                            }
                            EngineCommand::SaveSession => {
                                if let Some(c) = &client {
                                    let _ = c.save_session().await;
                                }
                            }
                            EngineCommand::MoveQueue { gid, pos, how } => {
                                if let Some(c) = &client {
                                    let _ = c.change_position(&gid, pos, &how).await;
                                }
                            }
                            EngineCommand::HotSwap { item, req } => {
                                if let Some(c) = &client {
                                    let mut headers = req.headers.clone();
                                    if let Some(cookie) = req.cookies.as_deref().filter(|s| !s.is_empty()) {
                                        headers.push(format!("Cookie: {cookie}"));
                                    }
                                    if let Ok(new_gid) = c
                                        .hot_swap_url(
                                            item.gid.as_deref(),
                                            &req.new_url,
                                            &item.dir,
                                            &item.out,
                                            item.max_connections,
                                            &headers,
                                            req.referer.as_deref(),
                                        )
                                        .await
                                    {
                                        if let Some(p) = &poller {
                                            p.send_cmd(PollerCommand::HotSwapped {
                                                id: item.id.clone(),
                                                new_url: req.new_url.clone(),
                                                new_gid: new_gid.clone(),
                                            });
                                        }
                                        if let Some(s) = &storage {
                                            let _ = s
                                                .update_after_hot_swap(&item.id, &req.new_url, &new_gid)
                                                .await;
                                        }
                                    }
                                }
                            }
                            EngineCommand::SetSpeedLimit(limit) => {
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::SetSpeedLimit(limit));
                                }
                                if let Some(c) = &client {
                                    let _ = c.set_global_speed_limit(limit).await;
                                }
                                if let Some(s) = &storage {
                                    let _ = s
                                        .set_setting("speed_limit_bps", &limit.bytes_per_sec.to_string())
                                        .await;
                                }
                            }
                            EngineCommand::UpdatePostProcess { id, opts } => {
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::UpdatePostProcess {
                                        id: id.clone(),
                                        opts: opts.clone(),
                                    });
                                }
                                if let Some(s) = &storage {
                                    let _ = s.update_post_process(&id, &opts).await;
                                }
                            }
                            EngineCommand::ApplySettings(settings) => {
                                save_settings_file(&config_dir, &settings);
                                active_download_dir = settings.default_download_dir.clone();
                                if let Ok(mut guard) = active_dir_shared.lock() {
                                    *guard = active_download_dir.clone();
                                }
                                current_max_conn = settings.max_connections_per_server.clamp(1, 16);
                                current_ua = settings.user_agent.clone();
                                sort_by_type = settings.sort_by_type_folders;
                                if sort_by_type
                                    || active_download_dir
                                        .file_name()
                                        .is_some_and(|n| n == dm_core::SLIPSTREAM_DOWNLOADS_FOLDER)
                                {
                                    dm_core::ensure_download_subfolders(&active_download_dir);
                                }
                                current_head_mb = settings.sequential_head_mb;
                                current_pick_magnet = settings.pick_magnet_files;
                                toasts_enabled.store(settings.toast_notifications, Ordering::Relaxed);
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = dm_win32::set_autostart(settings.start_with_windows, &exe);
                                }
                                let limit = SpeedLimit {
                                    bytes_per_sec: settings.speed_limit_bps,
                                };
                                if let Some(p) = &poller {
                                    p.send_cmd(PollerCommand::SetSpeedLimit(limit));
                                    p.send_cmd(PollerCommand::SetBlockSleep(settings.block_sleep));
                                }
                                if let Some(c) = &client {
                                    let _ = c
                                        .apply_global_options(
                                            settings.max_concurrent_downloads,
                                            current_max_conn,
                                            limit,
                                            &active_download_dir,
                                            &current_ua,
                                            &settings.proxy_url,
                                            settings.optimize_concurrent,
                                            settings.max_tries,
                                            settings.retry_wait_secs,
                                            settings.timeout_secs,
                                            &settings.stream_piece_selector,
                                            &settings.seed_ratio,
                                            settings.seed_time_mins,
                                        )
                                        .await;
                                    let _ = c
                                        .set_global_upload_limits(
                                            settings.upload_limit_bps,
                                            settings.per_torrent_upload_limit_bps,
                                        )
                                        .await;
                                }
                                if let Some(s) = &storage
                                    && let Ok(json_str) = serde_json::to_string(&settings)
                                {
                                    let _ = s.set_setting("app_settings", &json_str).await;
                                }
                            }
                            EngineCommand::RegisterBrowserHost => {
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = dm_bridge::register_native_host(&exe, &data_dir, &[]);
                                }
                            }
                            EngineCommand::UnregisterBrowserHost => {
                                dm_bridge::unregister_native_host(Some(&data_dir));
                            }
                            EngineCommand::RegisterTorrentHandlers => {
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = dm_win32::register_torrent_handlers(&exe);
                                }
                            }
                            EngineCommand::UnregisterTorrentHandlers => {
                                dm_win32::unregister_torrent_handlers();
                            }
                            EngineCommand::OpenFolder(path) => {
                                open_in_explorer(path);
                            }
                            EngineCommand::OpenFile(path) => {
                                open_default_app(path);
                            }
                            EngineCommand::OpenUrl(url) => {
                                open_url_external(url);
                            }
                            EngineCommand::Shutdown => {
                                if let Some(p) = &poller {
                                    p.stop();
                                }
                                if let Some(c) = &client {
                                    let _ = c.save_session().await;
                                    let _ = c.shutdown().await;
                                }
                                if let Some(sup) = &supervisor {
                                    sup.shutdown();
                                }
                                break;
                            }
                            _ => {}
                        }
                    }
                });
            })
            .expect("spawn dm-engine-rt thread");

        Self { tx: cmd_tx }
    }

    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.tx.try_send(cmd);
    }
}

fn open_default_app(path: PathBuf) {
    std::thread::Builder::new()
        .name("dm-open-file".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                if path.exists() {
                    let _ = std::process::Command::new("explorer.exe").arg(&path).spawn();
                }
            }
            #[cfg(not(windows))]
            let _ = path;
        })
        .ok();
}

fn open_url_external(url: String) {
    std::thread::Builder::new()
        .name("dm-open-url".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                if url.starts_with("http://127.0.0.1:") {
                    let _ = std::process::Command::new("explorer.exe").arg(&url).spawn();
                }
            }
            #[cfg(not(windows))]
            let _ = url;
        })
        .ok();
}

async fn run_torrent_search(
    query: String,
    category: TorrentCategory,
    page: usize,
    append: bool,
    torznab_url: String,
    torznab_api_key: String,
) -> TorrentSearchOutcome {
    let page = page.max(1);
    let page_size = 40usize;
    let http = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Slipstream/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return TorrentSearchOutcome {
                query,
                page,
                append,
                has_more: false,
                results: Vec::new(),
                error: Some(format!("HTTP client init failed: {e}")),
            };
        }
    };

    let mut results = Vec::new();
    let mut errors = Vec::new();
    let mut has_more = false;

    // 1. Optional user-configured Torznab endpoint (Prowlarr / Jackett / self-hosted).
    if !torznab_url.trim().is_empty() {
        let offset = (page - 1) * page_size;
        let t_url = build_torznab_search_url(
            &torznab_url,
            &torznab_api_key,
            &query,
            category,
            offset,
            page_size,
        );
        match http.get(&t_url).send().await {
            Ok(resp) if resp.status().is_success() => match resp.text().await {
                Ok(xml) => {
                    let parsed = parse_torznab_rss(&xml, category);
                    if parsed.len() >= page_size / 2 {
                        has_more = true;
                    }
                    results.extend(parsed);
                }
                Err(e) => errors.push(format!("Torznab read failed: {e}")),
            },
            Ok(resp) => errors.push(format!("Torznab returned HTTP {}", resp.status().as_u16())),
            Err(e) => errors.push(format!("Torznab request failed: {e}")),
        }
    }

    // 2. Built-in public-domain / open-source Internet Archive torrent search.
    //    Strict `title:(w1 AND w2)` first for high precision; fall back to `title OR subject`
    //    only when strict title search returns zero rows.
    let ia_url = build_archive_org_search_url(&query, category, page_size, page);
    let mut ia_count = 0usize;
    match http.get(&ia_url).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(body) => match parse_archive_org_response(&body, category) {
                Ok(items) => {
                    ia_count = items.len();
                    results.extend(items);
                }
                Err(e) => errors.push(e),
            },
            Err(e) => errors.push(format!("Internet Archive read failed: {e}")),
        },
        Ok(resp) => errors.push(format!(
            "Internet Archive returned HTTP {}",
            resp.status().as_u16()
        )),
        Err(e) => errors.push(format!("Internet Archive request failed: {e}")),
    }

    if ia_count == 0 && !query.trim().is_empty() {
        let fb_url = build_archive_org_fallback_url(&query, category, page_size, page);
        if let Ok(resp) = http.get(&fb_url).send().await
            && resp.status().is_success()
            && let Ok(body) = resp.text().await
            && let Ok(items) = parse_archive_org_response(&body, category)
        {
            ia_count = items.len();
            results.extend(items);
        }
    }
    if ia_count >= page_size {
        has_more = true;
    }
    rank_by_relevance(&mut results, &query);

    let error = if results.is_empty() && !errors.is_empty() {
        Some(errors.join(" • "))
    } else {
        for err in &errors {
            log::warn!("torrent search partial error: {err}");
        }
        None
    };

    TorrentSearchOutcome {
        query,
        page,
        append,
        has_more,
        results,
        error,
    }
}

fn choose_torrent_display_name(preferred: Option<&str>, meta_name: &str) -> String {
    let raw = preferred
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(meta_name.trim());
    let without_ext = if raw.len() >= 8
        && raw.is_char_boundary(raw.len() - 8)
        && raw[raw.len() - 8..].eq_ignore_ascii_case(".torrent")
    {
        &raw[..raw.len() - 8]
    } else {
        raw
    };
    dm_core::sanitize_filename(without_ext)
}

fn read_saved_metadata_torrent(
    meta_dir: &Path,
    info_hash: &str,
    preferred_name: Option<&str>,
    downloads_dir: &Path,
) -> Result<(String, dm_core::TorrentMetadata, Vec<u8>, TorrentTree), String> {
    let mut candidate = if !info_hash.trim().is_empty() {
        let p = meta_dir.join(format!("{}.torrent", info_hash.trim().to_ascii_lowercase()));
        p.is_file().then_some(p)
    } else {
        None
    };
    if candidate.is_none()
        && let Ok(entries) = std::fs::read_dir(meta_dir)
    {
        candidate = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("torrent")))
            .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    }
    let path = candidate
        .ok_or_else(|| "aria2c completed metadata fetch but no .torrent file was found".to_string())?;
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read metadata torrent: {e}"))?;
    let _ = std::fs::remove_file(&path);
    let meta = parse_torrent_metadata(&bytes)?;
    let display_name = choose_torrent_display_name(preferred_name, &meta.name);
    if let Err(e) = dm_core::save_torrent_file(downloads_dir, &display_name, &bytes) {
        log::warn!("failed to save resolved .torrent file: {e}");
    }
    let suggested: Vec<usize> = (0..meta.files.len()).collect();
    let tree = TorrentTree::new(&meta.files, &suggested);
    Ok((display_name, meta, bytes, tree))
}

async fn fetch_and_parse_torrent(
    url: &str,
    fallback_name: &str,
    downloads_dir: PathBuf,
) -> TorrentPreview {
    let http = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Slipstream/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return TorrentPreview::err(
                fallback_name.to_string(),
                format!("HTTP client init failed: {e}"),
            );
        }
    };
    let resp = match http.get(url).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            return TorrentPreview::err(
                fallback_name.to_string(),
                format!("Failed to download .torrent (HTTP {})", r.status().as_u16()),
            );
        }
        Err(e) => {
            return TorrentPreview::err(
                fallback_name.to_string(),
                format!("Failed to download .torrent: {e}"),
            );
        }
    };
    let bytes = match resp.bytes().await {
        Ok(b) if b.len() <= 16 * 1024 * 1024 => b,
        Ok(_) => {
            return TorrentPreview::err(
                fallback_name.to_string(),
                ".torrent file exceeds 16 MiB limit".into(),
            );
        }
        Err(e) => {
            return TorrentPreview::err(
                fallback_name.to_string(),
                format!("Failed reading .torrent bytes: {e}"),
            );
        }
    };
    match parse_torrent_metadata(&bytes) {
        Ok(meta) => {
            let display_name = choose_torrent_display_name(Some(fallback_name), &meta.name);
            if let Err(e) = dm_core::save_torrent_file(&downloads_dir, &display_name, &bytes) {
                log::warn!("failed to save .torrent file: {e}");
            }
            let suggested: Vec<usize> = (0..meta.files.len()).collect();
            let magnet_uri = meta.magnet_uri();
            TorrentPreview {
                name: display_name,
                info_hash: meta.info_hash,
                magnet_uri,
                base64: base64_encode(&bytes),
                tree: TorrentTree::new(&meta.files, &suggested),
                error: None,
            }
        }
        Err(e) => TorrentPreview::err(fallback_name.to_string(), e),
    }
}

fn open_in_explorer(path: PathBuf) {
    std::thread::Builder::new()
        .name("dm-open-folder".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                let mut cmd = std::process::Command::new("explorer.exe");
                if path.is_file() {
                    cmd.arg("/select,").arg(&path);
                } else if path.is_dir() {
                    cmd.arg(&path);
                } else if let Some(parent) = path.parent().filter(|p| p.exists()) {
                    cmd.arg(parent);
                } else {
                    return;
                }
                let _ = cmd.spawn();
            }
            #[cfg(not(windows))]
            let _ = path;
        })
        .ok();
}

fn append_aria2_suffix(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".aria2");
    PathBuf::from(s)
}

/// Deletes leftover `.aria2` control files once a download is completely finished (never while
/// active, paused, errored, link-expired, or seeding).
async fn cleanup_aria2_control_files(item: &DownloadItem, client: Option<&Aria2Client>) {
    if item.status != DownloadStatus::Complete || item.is_seeding {
        return;
    }
    let mut candidates = vec![
        append_aria2_suffix(&item.dest_path()),
        append_aria2_suffix(&item.dir.join(&item.name)),
    ];
    if let (Some(c), Some(gid)) = (client, item.gid.as_deref())
        && let Ok(files) = c.get_files(gid).await
    {
        for entry in files {
            if let Some(p_str) = entry.get("path").and_then(serde_json::Value::as_str)
                && !p_str.is_empty()
            {
                let p = Path::new(p_str);
                candidates.push(append_aria2_suffix(p));
                if let Some(parent) = p.parent()
                    && parent != item.dir
                    && parent.starts_with(&item.dir)
                {
                    candidates.push(append_aria2_suffix(parent));
                }
            }
        }
    }
    candidates.sort();
    candidates.dedup();

    let mut retry = Vec::new();
    for path in candidates {
        if !path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().ends_with(".aria2"))
            || !path.is_file()
        {
            continue;
        }
        if let Err(e) = std::fs::remove_file(&path) {
            log::debug!("retrying .aria2 cleanup for {}: {e}", path.display());
            retry.push(path);
        }
    }
    if !retry.is_empty() {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        for path in retry {
            if path.is_file()
                && let Err(e) = std::fs::remove_file(&path)
            {
                log::warn!("failed to remove leftover control file {}: {e}", path.display());
            }
        }
    }
}

fn emit_unavailable(tx: &Sender<EngineSnapshot>, items: Vec<DownloadItem>, reason: String) {
    let _ = tx.try_send(EngineSnapshot {
        items,
        health: EngineHealth::Unavailable { reason },
        drives: dm_win32::list_drives(),
        ..Default::default()
    });
}

fn run_post_process(mut item: DownloadItem, storage: Option<Storage>, rt_handle: tokio::runtime::Handle) {
    let opts = item.post_process.clone();
    if !opts.verify_sha256 && !opts.auto_extract {
        return;
    }
    let path = item.dest_path();
    let cancel = Arc::new(AtomicBool::new(false));
    std::thread::Builder::new()
        .name("dm-postprocess".into())
        .spawn(move || {
            if opts.verify_sha256
                && let Some(expected) = opts.expected_sha256.as_deref().filter(|s| !s.trim().is_empty())
            {
                match dm_postprocess::verify_sha256(&path, expected, &cancel) {
                    Ok(ok) => {
                        item.sha256_verified = Some(ok);
                        if let Some(s) = &storage {
                            let _ = rt_handle.block_on(s.upsert_download(&item));
                        }
                    }
                    Err(e) => {
                        item.sha256_verified = Some(false);
                        item.error_message = Some(e.to_string());
                        if let Some(s) = &storage {
                            let _ = rt_handle.block_on(s.upsert_download(&item));
                        }
                        return;
                    }
                }
            }
            if opts.auto_extract
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            {
                let stem = path.file_stem().unwrap_or_default();
                let dest = path.parent().unwrap_or_else(|| std::path::Path::new(".")).join(stem);
                if opts.shrink_in_place {
                    let _ = dm_postprocess::extract_zip_in_place(&path, &dest, &cancel, |_, _, _| {});
                }
            }
        })
        .ok();
}
