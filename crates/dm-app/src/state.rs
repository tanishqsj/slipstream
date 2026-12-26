//! UI state model held inside GPUI's `Entity<AppState>`.
//! Contains only immutable snapshots pushed from background channels — zero disk/RPC I/O here.

use std::path::PathBuf;

use crossbeam_channel::Receiver;
use dm_bridge::BridgeCommand;
use dm_core::{
    AddDownloadRequest, DownloadItem, EngineSnapshot, FileCategory, HotSwapRequest, Locale,
    LookConfig, QueueFilter, SpeedLimit, Strings,
};

use crate::engine::{EngineCommand, EngineHandle};
use crate::theme::ThemePalette;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    CommandPalette { input: String },
    AddUrl { url: String, shrink_in_place: bool, verify_sha256: bool },
    HotSwap { id: String, name: String, new_url: String },
}

pub struct AppState {
    pub snapshot: EngineSnapshot,
    pub look: LookConfig,
    pub palette: ThemePalette,
    pub strings: Strings,
    pub linked_to_rustyfiles: bool,
    pub default_download_dir: PathBuf,
    pub queue_filter: QueueFilter,
    pub category_filter: Option<FileCategory>,
    pub selected_id: Option<String>,
    pub inspector_open: bool,
    pub settings_open: bool,
    pub modal: ActiveModal,
    pub engine: EngineHandle,
    pub snapshot_rx: Receiver<EngineSnapshot>,
    pub bridge_rx: Receiver<BridgeCommand>,
    pub look_rx: Receiver<LookConfig>,
}

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        look: LookConfig,
        linked_to_rustyfiles: bool,
        default_download_dir: PathBuf,
        snapshot_rx: Receiver<EngineSnapshot>,
        bridge_rx: Receiver<BridgeCommand>,
        look_rx: Receiver<LookConfig>,
        engine: EngineHandle,
    ) -> Self {
        let palette = ThemePalette::from_look(&look);
        let strings = Strings::for_locale(Locale::from_code(&look.language));
        Self {
            snapshot: EngineSnapshot::default(),
            look,
            palette,
            strings,
            linked_to_rustyfiles,
            default_download_dir,
            queue_filter: QueueFilter::All,
            category_filter: None,
            selected_id: None,
            inspector_open: true,
            settings_open: false,
            modal: ActiveModal::None,
            engine,
            snapshot_rx,
            bridge_rx,
            look_rx,
        }
    }

    pub fn apply_look(&mut self, look: LookConfig) {
        self.palette = ThemePalette::from_look(&look);
        self.strings = Strings::for_locale(Locale::from_code(&look.language));
        self.look = look;
    }

    pub fn filtered_items(&self) -> Vec<&DownloadItem> {
        let query = match &self.modal {
            ActiveModal::CommandPalette { input } => input.trim().to_ascii_lowercase(),
            _ => String::new(),
        };
        self.snapshot
            .items
            .iter()
            .filter(|item| item.matches_queue(self.queue_filter))
            .filter(|item| self.category_filter.is_none_or(|cat| item.category == cat))
            .filter(|item| {
                query.is_empty()
                    || query.starts_with("http://")
                    || query.starts_with("https://")
                    || query.starts_with("magnet:")
                    || item.name.to_ascii_lowercase().contains(&query)
            })
            .collect()
    }

    pub fn selected_item(&self) -> Option<&DownloadItem> {
        let id = self.selected_id.as_deref()?;
        self.snapshot.items.iter().find(|i| i.id == id)
    }

    pub fn open_add_modal(&mut self, url: String) {
        self.modal = ActiveModal::AddUrl {
            url,
            shrink_in_place: true,
            verify_sha256: false,
        };
    }

    pub fn open_hot_swap(&mut self, id: String, name: String) {
        self.modal = ActiveModal::HotSwap {
            id,
            name,
            new_url: String::new(),
        };
    }

    pub fn submit_add_url(&mut self, url: String, shrink_in_place: bool, verify_sha256: bool) {
        let trimmed = url.trim().to_string();
        if !dm_core::is_supported_url(&trimmed) {
            return;
        }
        self.engine.send(EngineCommand::AddDownload(AddDownloadRequest {
            url: trimmed,
            dir: Some(self.default_download_dir.clone()),
            max_connections: 16,
            post_process: dm_core::PostProcessOptions {
                shrink_in_place,
                auto_extract: shrink_in_place,
                verify_sha256,
                expected_sha256: None,
            },
            ..Default::default()
        }));
        self.modal = ActiveModal::None;
    }

    pub fn submit_hot_swap(&mut self, id: String, new_url: String) {
        let Some(item) = self.snapshot.items.iter().find(|i| i.id == id).cloned() else {
            return;
        };
        if !dm_core::is_supported_url(new_url.trim()) {
            return;
        }
        self.engine.send(EngineCommand::HotSwap {
            item,
            req: HotSwapRequest {
                id,
                new_url: new_url.trim().to_string(),
                headers: Vec::new(),
                cookies: None,
                referer: None,
            },
        });
        self.modal = ActiveModal::None;
    }

    pub fn cycle_speed_limit(&self) {
        let next = match self.snapshot.speed_limit.bytes_per_sec {
            0 => 10 * 1024 * 1024,
            10_485_760 => 5 * 1024 * 1024,
            5_242_880 => 2 * 1024 * 1024,
            _ => 0,
        };
        self.engine.send(EngineCommand::SetSpeedLimit(SpeedLimit {
            bytes_per_sec: next,
        }));
    }
}
