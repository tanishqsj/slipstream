//! UI state model held inside GPUI's `Entity<AppState>`.
//! Contains only immutable snapshots pushed from background channels — zero disk/RPC I/O here.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use dm_bridge::BridgeCommand;
use dm_core::{
    AddDownloadRequest, AppSettings, DownloadItem, DownloadStatus, EngineSnapshot, FileCategory,
    HotSwapRequest, InspectorDetail, Locale, LookColors, LookConfig, PieceOrder, QueueFilter,
    SpeedLimit, Strings, TorrentCategory, TorrentSearchResult, TorrentSort, TorrentTree,
    WindowMaterial, merge_unique_results, rank_by_relevance, sort_search_results,
};

use crate::engine::{EngineCommand, EngineHandle};
use crate::theme::ThemePalette;

/// Parsed `.torrent` metadata returned off-thread to open the virtualized folder-tree picker.
#[derive(Clone, Debug)]
pub struct TorrentPreview {
    pub name: String,
    pub info_hash: String,
    pub magnet_uri: String,
    pub base64: String,
    pub tree: TorrentTree,
    pub error: Option<String>,
}

impl TorrentPreview {
    pub fn err(name: String, reason: String) -> Self {
        Self {
            name,
            info_hash: String::new(),
            magnet_uri: String::new(),
            base64: String::new(),
            tree: TorrentTree::new(&[], &[]),
            error: Some(reason),
        }
    }
}

/// Completed torrent search response returned off-thread from Internet Archive / Torznab.
#[derive(Clone, Debug)]
pub struct TorrentSearchOutcome {
    pub query: String,
    pub page: usize,
    pub append: bool,
    pub has_more: bool,
    pub results: Vec<TorrentSearchResult>,
    pub error: Option<String>,
}

/// Live magnet metadata fetch progress updates returned from the background engine.
#[derive(Clone, Debug)]
pub enum MagnetEvent {
    Started { gid: String },
    Failed { reason: String },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorTab {
    #[default]
    Overview,
    Files,
    Peers,
    Trackers,
}

impl InspectorTab {
    pub const ALL: [Self; 4] = [Self::Overview, Self::Files, Self::Peers, Self::Trackers];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Files => "Files",
            Self::Peers => "Peers",
            Self::Trackers => "Trackers",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuId {
    Tasks,
    File,
    Downloads,
    View,
    Options,
    Help,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OptionsTab {
    #[default]
    General,
    Connection,
    BitTorrent,
    PostProcess,
    Interface,
    Integration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    CommandPalette { error: Option<String> },
    AddUrl { shrink_in_place: bool, verify_sha256: bool, error: Option<String> },
    HotSwap { id: String, name: String, error: Option<String> },
    TorrentPicker {
        name: String,
        info_hash: String,
        magnet_uri: String,
        duplicate: bool,
        base64: String,
        tree: TorrentTree,
        piece_order: PieceOrder,
        error: Option<String>,
    },
    FetchingMagnet {
        gid: Option<String>,
        magnet: String,
    },
    TorrentSearch,
    Options { tab: OptionsTab },
    Shortcuts,
    About,
}

pub struct AppState {
    pub snapshot: EngineSnapshot,
    pub look: LookConfig,
    pub palette: ThemePalette,
    pub strings: Strings,
    pub settings: AppSettings,
    pub config_dir: PathBuf,
    pub linked_to_rustyfiles: bool,
    pub queue_filter: QueueFilter,
    pub category_filter: Option<FileCategory>,
    pub search_query: String,
    pub selected_id: Option<String>,
    pub inspector_open: bool,
    pub inspector_tab: InspectorTab,
    pub detail: Option<InspectorDetail>,
    pub open_menu: Option<MenuId>,
    pub row_menu: Option<(String, f32, f32)>,
    pub status_toast: Option<(String, Instant)>,
    pub modal: ActiveModal,
    pub window_hwnd: isize,
    pub tor_category: TorrentCategory,
    pub tor_sort: TorrentSort,
    pub tor_loading: bool,
    pub tor_loading_more: bool,
    pub tor_page: usize,
    pub tor_has_more: bool,
    pub tor_results: Vec<TorrentSearchResult>,
    pub tor_error: Option<String>,
    pub tor_last_query: String,
    pub engine: EngineHandle,
    pub stream_info: Arc<Mutex<Option<(u16, String)>>>,
    pub snapshot_rx: Receiver<EngineSnapshot>,
    pub bridge_rx: Receiver<BridgeCommand>,
    pub look_rx: Receiver<LookConfig>,
    pub torrent_rx: Receiver<TorrentPreview>,
    pub torrent_search_rx: Receiver<TorrentSearchOutcome>,
    pub detail_rx: Receiver<InspectorDetail>,
    pub magnet_rx: Receiver<MagnetEvent>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        look: LookConfig,
        linked_to_rustyfiles: bool,
        settings: AppSettings,
        config_dir: PathBuf,
        stream_info: Arc<Mutex<Option<(u16, String)>>>,
        snapshot_rx: Receiver<EngineSnapshot>,
        bridge_rx: Receiver<BridgeCommand>,
        look_rx: Receiver<LookConfig>,
        torrent_rx: Receiver<TorrentPreview>,
        torrent_search_rx: Receiver<TorrentSearchOutcome>,
        detail_rx: Receiver<InspectorDetail>,
        magnet_rx: Receiver<MagnetEvent>,
        engine: EngineHandle,
    ) -> Self {
        let mut effective = look.clone();
        if let Some(mode) = settings.theme_override {
            effective.theme = mode;
            effective.colors = LookColors::for_mode(mode);
            effective.accent = effective.colors.accent.clone();
        }
        let palette = ThemePalette::from_look(&effective);
        let strings = Strings::for_locale(Locale::from_code(&look.language));
        Self {
            snapshot: EngineSnapshot::default(),
            look,
            palette,
            strings,
            settings,
            config_dir,
            linked_to_rustyfiles,
            queue_filter: QueueFilter::All,
            category_filter: None,
            search_query: String::new(),
            selected_id: None,
            inspector_open: true,
            inspector_tab: InspectorTab::Overview,
            detail: None,
            open_menu: None,
            row_menu: None,
            status_toast: None,
            modal: ActiveModal::None,
            window_hwnd: 0,
            tor_category: TorrentCategory::All,
            tor_sort: TorrentSort::Relevance,
            tor_loading: false,
            tor_loading_more: false,
            tor_page: 1,
            tor_has_more: false,
            tor_results: Vec::new(),
            tor_error: None,
            tor_last_query: String::new(),
            engine,
            stream_info,
            snapshot_rx,
            bridge_rx,
            look_rx,
            torrent_rx,
            torrent_search_rx,
            detail_rx,
            magnet_rx,
        }
    }

    pub fn effective_look(&self) -> LookConfig {
        let mut effective = self.look.clone();
        if let Some(mode) = self.settings.theme_override {
            effective.theme = mode;
            effective.colors = LookColors::for_mode(mode);
            effective.accent = effective.colors.accent.clone();
        }
        if let Some(mat) = self.settings.material_override {
            effective.material = mat;
        }
        effective
    }

    pub fn effective_material(&self) -> WindowMaterial {
        let eff = self.effective_look();
        eff.effective_material()
    }

    pub fn rebuild_theme(&mut self) {
        let eff = self.effective_look();
        self.palette = ThemePalette::from_look(&eff);
        self.strings = Strings::for_locale(Locale::from_code(&eff.language));
    }

    pub fn apply_look(&mut self, look: LookConfig) {
        self.look = look;
        self.rebuild_theme();
    }

    pub fn persist_settings(&mut self) {
        self.rebuild_theme();
        self.engine.send(EngineCommand::ApplySettings(self.settings.clone()));
    }

    pub fn filtered_items(&self) -> Vec<&DownloadItem> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let filtering = !q.is_empty()
            && !q.starts_with("http://")
            && !q.starts_with("https://")
            && !q.starts_with("magnet:");
        self.snapshot
            .items
            .iter()
            .filter(|item| item.matches_queue(self.queue_filter))
            .filter(|item| self.category_filter.is_none_or(|cat| item.category == cat))
            .filter(|item| !filtering || item.name.to_ascii_lowercase().contains(&q))
            .collect()
    }

    pub fn selected_item(&self) -> Option<&DownloadItem> {
        let id = self.selected_id.as_deref()?;
        self.snapshot.items.iter().find(|i| i.id == id)
    }

    pub fn open_command_palette(&mut self) {
        self.open_menu = None;
        self.modal = ActiveModal::CommandPalette { error: None };
    }

    pub fn open_add_modal(&mut self, _prefill_ignored_here: String) {
        self.open_menu = None;
        self.modal = ActiveModal::AddUrl {
            shrink_in_place: self.settings.default_shrink_in_place,
            verify_sha256: self.settings.default_verify_sha256,
            error: None,
        };
    }

    pub fn open_hot_swap(&mut self, id: String, name: String) {
        self.open_menu = None;
        self.modal = ActiveModal::HotSwap {
            id,
            name,
            error: None,
        };
    }

    pub fn open_options(&mut self, tab: OptionsTab) {
        self.open_menu = None;
        self.modal = ActiveModal::Options { tab };
    }

    pub fn open_torrent_search(&mut self) {
        self.open_menu = None;
        self.modal = ActiveModal::TorrentSearch;
        if self.tor_results.is_empty() && !self.tor_loading {
            self.trigger_torrent_search(self.tor_last_query.clone());
        }
    }

    pub fn trigger_torrent_search(&mut self, query: String) {
        let q = query.trim().to_string();
        self.tor_last_query = q.clone();
        self.tor_page = 1;
        self.tor_has_more = false;
        self.tor_loading = true;
        self.tor_loading_more = false;
        self.tor_error = None;
        self.engine.send(EngineCommand::SearchTorrents {
            query: q,
            category: self.tor_category,
            page: 1,
            append: false,
            torznab_url: self.settings.torznab_url.clone(),
            torznab_api_key: self.settings.torznab_api_key.clone(),
        });
    }

    pub fn load_more_torrents(&mut self) {
        if self.tor_loading || self.tor_loading_more || !self.tor_has_more {
            return;
        }
        let next_page = self.tor_page + 1;
        self.tor_loading_more = true;
        self.engine.send(EngineCommand::SearchTorrents {
            query: self.tor_last_query.clone(),
            category: self.tor_category,
            page: next_page,
            append: true,
            torznab_url: self.settings.torznab_url.clone(),
            torznab_api_key: self.settings.torznab_api_key.clone(),
        });
    }

    pub fn apply_search_outcome(&mut self, outcome: TorrentSearchOutcome) {
        self.tor_loading = false;
        self.tor_loading_more = false;
        self.tor_error = outcome.error;
        self.tor_page = outcome.page.max(1);
        self.tor_has_more = outcome.has_more;
        if outcome.append {
            merge_unique_results(&mut self.tor_results, outcome.results);
        } else {
            self.tor_results = outcome.results;
        }
        if self.tor_sort == TorrentSort::Relevance {
            rank_by_relevance(&mut self.tor_results, &self.tor_last_query);
        } else {
            sort_search_results(&mut self.tor_results, self.tor_sort);
        }
    }

    pub fn submit_pasted_magnet(&mut self, raw: String) -> bool {
        let trimmed = raw.trim().trim_matches('"').to_string();
        if !trimmed.to_ascii_lowercase().starts_with("magnet:?") {
            self.open_menu = None;
            self.modal = ActiveModal::AddUrl {
                shrink_in_place: self.settings.default_shrink_in_place,
                verify_sha256: self.settings.default_verify_sha256,
                error: Some("Clipboard does not contain a magnet:? link. Paste it below or upload a .torrent file.".into()),
            };
            return false;
        }
        self.open_menu = None;
        if self.settings.pick_magnet_files {
            self.engine
                .send(EngineCommand::FetchMagnetMetadata { magnet: trimmed.clone() });
            self.modal = ActiveModal::FetchingMagnet {
                gid: None,
                magnet: trimmed,
            };
        } else {
            self.engine.send(EngineCommand::AddDownload(AddDownloadRequest {
                url: trimmed,
                dir: Some(self.settings.default_download_dir.clone()),
                max_connections: self.settings.max_connections_per_server,
                ..Default::default()
            }));
            self.modal = ActiveModal::None;
        }
        true
    }

    pub fn sync_inspect_gid(&self) {
        let gid = if self.inspector_open {
            self.selected_item().and_then(|i| i.gid.clone())
        } else {
            None
        };
        self.engine.send(EngineCommand::SetInspectGid(gid));
    }

    pub fn set_status_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now() + Duration::from_millis(3200)));
    }

    pub fn active_status_toast(&mut self) -> Option<String> {
        if let Some((msg, until)) = &self.status_toast {
            if Instant::now() < *until {
                return Some(msg.clone());
            }
            self.status_toast = None;
        }
        None
    }

    pub fn set_torrent_sort(&mut self, sort: TorrentSort) {
        self.tor_sort = sort;
        if sort == TorrentSort::Relevance {
            rank_by_relevance(&mut self.tor_results, &self.tor_last_query);
        } else {
            sort_search_results(&mut self.tor_results, sort);
        }
    }

    pub fn submit_add_url(
        &mut self,
        url: String,
        filename: String,
        expected_sha256: String,
        shrink_in_place: bool,
        verify_sha256: bool,
    ) -> bool {
        let trimmed = url.trim().trim_matches('"').to_string();
        if dm_core::is_torrent_file_path(&trimmed) {
            self.engine
                .send(EngineCommand::InspectTorrent(PathBuf::from(trimmed)));
            self.modal = ActiveModal::None;
            return true;
        }
        if trimmed.to_ascii_lowercase().starts_with("magnet:?") && self.settings.pick_magnet_files {
            self.engine
                .send(EngineCommand::FetchMagnetMetadata { magnet: trimmed.clone() });
            self.modal = ActiveModal::FetchingMagnet {
                gid: None,
                magnet: trimmed,
            };
            return true;
        }
        if !dm_core::is_supported_url(&trimmed) {
            if let ActiveModal::AddUrl { error, .. } = &mut self.modal {
                *error = Some("Enter a valid http://, https://, magnet:? URL, or .torrent path.".into());
            }
            return false;
        }
        let custom_name = (!filename.trim().is_empty()).then(|| filename.trim().to_string());
        let expected = (!expected_sha256.trim().is_empty()).then(|| expected_sha256.trim().to_string());
        self.engine.send(EngineCommand::AddDownload(AddDownloadRequest {
            url: trimmed,
            filename: custom_name,
            dir: Some(self.settings.default_download_dir.clone()),
            max_connections: self.settings.max_connections_per_server,
            post_process: dm_core::PostProcessOptions {
                shrink_in_place,
                auto_extract: shrink_in_place,
                verify_sha256,
                expected_sha256: expected,
            },
            ..Default::default()
        }));
        self.modal = ActiveModal::None;
        true
    }

    pub fn submit_hot_swap(&mut self, id: String, new_url: String) -> bool {
        let trimmed = new_url.trim().to_string();
        if !dm_core::is_supported_url(&trimmed) {
            if let ActiveModal::HotSwap { error, .. } = &mut self.modal {
                *error = Some("Enter a valid http://, https://, or magnet:? URL.".into());
            }
            return false;
        }
        let Some(item) = self.snapshot.items.iter().find(|i| i.id == id).cloned() else {
            self.modal = ActiveModal::None;
            return true;
        };
        self.engine.send(EngineCommand::HotSwap {
            item,
            req: HotSwapRequest {
                id,
                new_url: trimmed,
                headers: Vec::new(),
                cookies: None,
                referer: None,
            },
        });
        self.modal = ActiveModal::None;
        true
    }

    pub fn remove_completed(&mut self) {
        let entries: Vec<(String, Option<String>)> = self
            .snapshot
            .items
            .iter()
            .filter(|i| i.status == DownloadStatus::Complete)
            .map(|i| (i.id.clone(), i.gid.clone()))
            .collect();
        if entries.is_empty() {
            return;
        }
        if let Some(sel) = &self.selected_id
            && entries.iter().any(|(id, _)| id == sel)
        {
            self.selected_id = None;
        }
        self.engine.send(EngineCommand::RemoveCompleted(entries));
    }

    pub fn toggle_post_process(&mut self, id: &str, toggle_shrink: bool, toggle_verify: bool) {
        let Some(item) = self.snapshot.items.iter_mut().find(|i| i.id == id) else {
            return;
        };
        if toggle_shrink {
            item.post_process.shrink_in_place = !item.post_process.shrink_in_place;
            item.post_process.auto_extract = item.post_process.shrink_in_place;
        }
        if toggle_verify {
            item.post_process.verify_sha256 = !item.post_process.verify_sha256;
        }
        let opts = item.post_process.clone();
        self.engine.send(EngineCommand::UpdatePostProcess {
            id: id.to_string(),
            opts,
        });
    }

    pub fn watch_download(&self, gid: &str, file_idx: usize) {
        if let Ok(guard) = self.stream_info.lock()
            && let Some((port, token)) = guard.as_ref()
        {
            let url = crate::stream::build_stream_url(*port, token, gid, file_idx);
            self.engine.send(EngineCommand::OpenUrl(url));
        }
    }

    pub fn set_speed_limit_bps(&mut self, bytes_per_sec: u64) {
        self.settings.speed_limit_bps = bytes_per_sec;
        self.engine.send(EngineCommand::SetSpeedLimit(SpeedLimit { bytes_per_sec }));
        self.persist_settings();
    }

    pub fn cycle_speed_limit(&mut self) {
        let next = match self.settings.speed_limit_bps {
            0 => 25 * 1024 * 1024,
            26_214_400 => 10 * 1024 * 1024,
            10_485_760 => 5 * 1024 * 1024,
            5_242_880 => 2 * 1024 * 1024,
            2_097_152 => 1024 * 1024,
            _ => 0,
        };
        self.set_speed_limit_bps(next);
    }
}
