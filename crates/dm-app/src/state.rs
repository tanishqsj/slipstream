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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AddField {
    #[default]
    Url,
    Filename,
    ExpectedSha256,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    CommandPalette {
        input: String,
        error: Option<String>,
    },
    AddUrl {
        url: String,
        filename: String,
        expected_sha256: String,
        shrink_in_place: bool,
        verify_sha256: bool,
        focused: AddField,
        error: Option<String>,
    },
    HotSwap {
        id: String,
        name: String,
        new_url: String,
        error: Option<String>,
    },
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
            ActiveModal::CommandPalette { input, .. } => input.trim().to_ascii_lowercase(),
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

    pub fn has_text_modal(&self) -> bool {
        !matches!(self.modal, ActiveModal::None)
    }

    pub fn open_command_palette(&mut self, initial: String) {
        self.modal = ActiveModal::CommandPalette {
            input: initial,
            error: None,
        };
    }

    pub fn open_add_modal(&mut self, url: String) {
        self.modal = ActiveModal::AddUrl {
            url,
            filename: String::new(),
            expected_sha256: String::new(),
            shrink_in_place: true,
            verify_sha256: false,
            focused: AddField::Url,
            error: None,
        };
    }

    pub fn open_hot_swap(&mut self, id: String, name: String) {
        self.modal = ActiveModal::HotSwap {
            id,
            name,
            new_url: String::new(),
            error: None,
        };
    }

    pub fn active_input_mut(&mut self) -> Option<&mut String> {
        match &mut self.modal {
            ActiveModal::None => None,
            ActiveModal::CommandPalette { input, .. } => Some(input),
            ActiveModal::AddUrl {
                url,
                filename,
                expected_sha256,
                focused,
                ..
            } => Some(match focused {
                AddField::Url => url,
                AddField::Filename => filename,
                AddField::ExpectedSha256 => expected_sha256,
            }),
            ActiveModal::HotSwap { new_url, .. } => Some(new_url),
        }
    }

    pub fn active_input_value(&self) -> Option<&str> {
        match &self.modal {
            ActiveModal::None => None,
            ActiveModal::CommandPalette { input, .. } => Some(input.as_str()),
            ActiveModal::AddUrl {
                url,
                filename,
                expected_sha256,
                focused,
                ..
            } => Some(match focused {
                AddField::Url => url.as_str(),
                AddField::Filename => filename.as_str(),
                AddField::ExpectedSha256 => expected_sha256.as_str(),
            }),
            ActiveModal::HotSwap { new_url, .. } => Some(new_url.as_str()),
        }
    }

    pub fn clear_modal_error(&mut self) {
        match &mut self.modal {
            ActiveModal::None => {}
            ActiveModal::CommandPalette { error, .. }
            | ActiveModal::AddUrl { error, .. }
            | ActiveModal::HotSwap { error, .. } => *error = None,
        }
    }

    pub fn push_text(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !matches!(c, '\r' | '\n' | '\t')).collect();
        if clean.is_empty() {
            return;
        }
        if let Some(target) = self.active_input_mut() {
            target.push_str(&clean);
        }
        self.clear_modal_error();
    }

    pub fn pop_char(&mut self) {
        if let Some(target) = self.active_input_mut() {
            target.pop();
        }
        self.clear_modal_error();
    }

    pub fn clear_active_input(&mut self) {
        if let Some(target) = self.active_input_mut() {
            target.clear();
        }
        self.clear_modal_error();
    }

    pub fn next_field(&mut self) {
        if let ActiveModal::AddUrl {
            focused,
            verify_sha256,
            ..
        } = &mut self.modal
        {
            *focused = match *focused {
                AddField::Url => AddField::Filename,
                AddField::Filename => {
                    if *verify_sha256 {
                        AddField::ExpectedSha256
                    } else {
                        AddField::Url
                    }
                }
                AddField::ExpectedSha256 => AddField::Url,
            };
        }
    }

    pub fn submit_active_modal(&mut self) {
        let current = self.modal.clone();
        match current {
            ActiveModal::None => {}
            ActiveModal::CommandPalette { input, .. } => {
                let trimmed = input.trim().to_string();
                if dm_core::is_supported_url(&trimmed) {
                    self.submit_add_url(trimmed, String::new(), String::new(), true, false);
                } else if trimmed.is_empty() {
                    self.open_add_modal(String::new());
                } else {
                    self.modal = ActiveModal::CommandPalette {
                        input,
                        error: Some("Paste a full http://, https://, or magnet:? link to download.".into()),
                    };
                }
            }
            ActiveModal::AddUrl {
                url,
                filename,
                expected_sha256,
                shrink_in_place,
                verify_sha256,
                ..
            } => {
                self.submit_add_url(url, filename, expected_sha256, shrink_in_place, verify_sha256);
            }
            ActiveModal::HotSwap { id, new_url, .. } => {
                self.submit_hot_swap(id, new_url);
            }
        }
    }

    pub fn submit_add_url(
        &mut self,
        url: String,
        filename: String,
        expected_sha256: String,
        shrink_in_place: bool,
        verify_sha256: bool,
    ) {
        let trimmed = url.trim().to_string();
        if !dm_core::is_supported_url(&trimmed) {
            if let ActiveModal::AddUrl { error, .. } = &mut self.modal {
                *error = Some("Enter a valid http://, https://, or magnet:? URL.".into());
            }
            return;
        }
        let custom_name = (!filename.trim().is_empty()).then(|| filename.trim().to_string());
        let expected = (!expected_sha256.trim().is_empty()).then(|| expected_sha256.trim().to_string());
        self.engine.send(EngineCommand::AddDownload(AddDownloadRequest {
            url: trimmed,
            filename: custom_name,
            dir: Some(self.default_download_dir.clone()),
            max_connections: 16,
            post_process: dm_core::PostProcessOptions {
                shrink_in_place,
                auto_extract: shrink_in_place,
                verify_sha256,
                expected_sha256: expected,
            },
            ..Default::default()
        }));
        self.modal = ActiveModal::None;
    }

    pub fn submit_hot_swap(&mut self, id: String, new_url: String) {
        let trimmed = new_url.trim().to_string();
        if !dm_core::is_supported_url(&trimmed) {
            if let ActiveModal::HotSwap { error, .. } = &mut self.modal {
                *error = Some("Enter a valid http://, https://, or magnet:? URL.".into());
            }
            return;
        }
        let Some(item) = self.snapshot.items.iter().find(|i| i.id == id).cloned() else {
            self.modal = ActiveModal::None;
            return;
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
