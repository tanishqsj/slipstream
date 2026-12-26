use std::path::PathBuf;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::bitfield::{HEATMAP_BUCKETS, SegmentRange};
use crate::ring_buffer::SpeedRingBuffer;

/// Queue status for a tracked download.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    #[default]
    Waiting,
    Active,
    Paused,
    Complete,
    LinkExpired,
    Error,
    Removed,
}

impl DownloadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Active => "active",
            Self::Paused => "paused",
            Self::Complete => "complete",
            Self::LinkExpired => "link_expired",
            Self::Error => "error",
            Self::Removed => "removed",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "active" => Self::Active,
            "paused" => Self::Paused,
            "complete" => Self::Complete,
            "link_expired" => Self::LinkExpired,
            "error" => Self::Error,
            "removed" => Self::Removed,
            _ => Self::Waiting,
        }
    }
}

/// Sidebar queue filters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueueFilter {
    #[default]
    All,
    Active,
    Paused,
    Complete,
    Failed,
}

/// File category buckets shown in the sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileCategory {
    Archives,
    Media,
    Software,
    #[default]
    Other,
}

impl FileCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Archives => "Archives",
            Self::Media => "Media",
            Self::Software => "Software",
            Self::Other => "Other",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "archives" => Self::Archives,
            "media" => Self::Media,
            "software" => Self::Software,
            _ => Self::Other,
        }
    }
}

/// Per-download post-processing configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostProcessOptions {
    pub shrink_in_place: bool,
    pub auto_extract: bool,
    pub verify_sha256: bool,
    pub expected_sha256: Option<String>,
}

/// Global download bandwidth cap (0 = unlimited).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeedLimit {
    pub bytes_per_sec: u64,
}

impl SpeedLimit {
    pub const UNLIMITED: Self = Self { bytes_per_sec: 0 };

    pub fn is_unlimited(self) -> bool {
        self.bytes_per_sec == 0
    }

    pub fn to_aria2_value(self) -> String {
        if self.bytes_per_sec == 0 {
            "0".to_string()
        } else {
            self.bytes_per_sec.to_string()
        }
    }
}

/// Health state of the supervised `aria2c.exe` sidecar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineHealth {
    #[default]
    Starting,
    Healthy { version: String, rpc_port: u16 },
    Restarting { attempt: u32, reason: String },
    Unavailable { reason: String },
}

/// BitTorrent piece ordering strategy backed by `aria2c 1.37.0` options.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceOrder {
    /// Native `aria2c` rarest-first / random swarm order (fastest & healthiest).
    #[default]
    SwarmRandom,
    /// `bt-prioritize-piece=head=<SIZE>M,tail=4M` for fast streaming preview.
    SequentialPreview,
    /// Rolling `select-file` queue: downloads selected files strictly one after another.
    SequentialFiles,
}

impl PieceOrder {
    pub const ALL: [Self; 3] = [
        Self::SwarmRandom,
        Self::SequentialPreview,
        Self::SequentialFiles,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SwarmRandom => "Random / Swarm",
            Self::SequentialPreview => "Sequential Preview",
            Self::SequentialFiles => "Sequential Files",
        }
    }

    /// Returns the `bt-prioritize-piece` value for `aria2c`, or `None` for swarm order.
    pub fn aria2_prioritize_value(self, head_mb: u32) -> Option<String> {
        let mb = head_mb.clamp(1, 256);
        match self {
            Self::SwarmRandom => None,
            Self::SequentialPreview | Self::SequentialFiles => {
                Some(format!("head={mb}M,tail=4M"))
            }
        }
    }
}

/// BitTorrent encryption mode mapped directly to `aria2c 1.37.0` flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BtEncryption {
    #[default]
    AllowPlain,
    RequireCrypto,
    ForceArc4,
}

impl BtEncryption {
    pub const ALL: [Self; 3] = [Self::AllowPlain, Self::RequireCrypto, Self::ForceArc4];

    pub fn label(self) -> &'static str {
        match self {
            Self::AllowPlain => "Allow Plain",
            Self::RequireCrypto => "Require Crypto",
            Self::ForceArc4 => "Force ARC4",
        }
    }
}

/// Per-file detail returned on demand from `aria2.getFiles(gid)`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentFileEntry {
    pub index: usize,
    pub path: String,
    pub length: u64,
    pub completed: u64,
    pub selected: bool,
}

impl TorrentFileEntry {
    pub fn name(&self) -> String {
        std::path::Path::new(&self.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.clone())
    }

    pub fn progress(&self) -> f32 {
        if self.length == 0 {
            return 0.0;
        }
        (self.completed as f64 / self.length as f64).clamp(0.0, 1.0) as f32
    }

    pub fn is_complete(&self) -> bool {
        self.length > 0 && self.completed >= self.length
    }
}

/// Per-peer detail returned on demand from `aria2.getPeers(gid)`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TorrentPeerEntry {
    pub addr: String,
    pub peer_id: String,
    pub down_bps: u64,
    pub up_bps: u64,
    pub seeder: bool,
    pub progress: f32,
    pub flags: String,
}

/// Tracker or HTTP mirror entry shown in Inspector → Trackers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackerEntry {
    pub url: String,
    pub tier: usize,
}

/// Live on-demand detail snapshot for the currently selected download in the Inspector.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InspectorDetail {
    pub gid: String,
    pub files: Vec<TorrentFileEntry>,
    pub peers: Vec<TorrentPeerEntry>,
    pub trackers: Vec<TrackerEntry>,
}

/// Computes the next `select-file` argument for `SequentialFiles` mode: keeps completed files
/// plus the single next incomplete file from `ordered_queue` (1-indexed).
pub fn next_sequential_selection(
    files: &[TorrentFileEntry],
    ordered_queue: &[usize],
) -> Option<String> {
    if ordered_queue.is_empty() || files.is_empty() {
        return None;
    }
    let mut keep = Vec::new();
    let mut added_active = false;
    for &idx in ordered_queue {
        let Some(entry) = files.iter().find(|f| f.index == idx) else {
            continue;
        };
        if entry.is_complete() {
            keep.push(idx);
        } else if !added_active {
            keep.push(idx);
            added_active = true;
        }
    }
    if keep.is_empty() {
        return None;
    }
    let current_selected: Vec<usize> = files
        .iter()
        .filter(|f| f.selected)
        .map(|f| f.index)
        .collect();
    let mut sorted_keep = keep.clone();
    sorted_keep.sort_unstable();
    let mut sorted_cur = current_selected;
    sorted_cur.sort_unstable();
    if sorted_keep == sorted_cur {
        return None;
    }
    Some(
        sorted_keep
            .into_iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(","),
    )
}

/// Computes fraction of set bits in a peer hex bitfield.
pub fn peer_progress_from_bitfield(hex: &str) -> f32 {
    let mut set = 0u32;
    let mut total = 0u32;
    for b in hex.bytes() {
        let nibble = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => continue,
        };
        set += nibble.count_ones();
        total += 4;
    }
    if total == 0 {
        0.0
    } else {
        (set as f32 / total as f32).clamp(0.0, 1.0)
    }
}

/// Formats compact peer choking/seeding flags (`S` = seeder, `D` = downloading, `U` = uploading).
pub fn format_peer_flags(seeder: bool, am_choking: bool, peer_choking: bool) -> String {
    let mut out = String::with_capacity(4);
    if seeder {
        out.push('S');
    } else {
        out.push('L');
    }
    if !peer_choking {
        out.push('D');
    }
    if !am_choking {
        out.push('U');
    }
    out
}

/// Decodes aria2's percent-encoded 20-byte `peerId` into a compact readable tag.
pub fn decode_peer_id(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return "Peer".to_string();
    }
    // Common Azureus-style prefix `-qB4650-`, `-TR4050-`, `-UT360W-`, `A2-1-37-`
    let cleaned = s.replace("%2D", "-").replace("%2d", "-");
    if cleaned.starts_with('-') && cleaned.chars().count() >= 8 {
        return cleaned.chars().skip(1).take(6).collect();
    }
    cleaned.chars().take(8).collect()
}

/// Precomputed formatted strings & disk status produced off-thread in `dm-aria2::poller`
/// so GPUI's `uniform_list` paint loop does zero formatting or disk I/O per frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RowDisplayCache {
    pub size_label: String,
    pub speed_label: String,
    pub eta_label: String,
    pub source_short: String,
    pub dir_label: String,
    pub percent_label: String,
    pub file_exists: bool,
}

impl Default for RowDisplayCache {
    fn default() -> Self {
        Self {
            size_label: String::new(),
            speed_label: String::new(),
            eta_label: String::new(),
            source_short: String::new(),
            dir_label: String::new(),
            percent_label: String::new(),
            file_exists: true,
        }
    }
}

/// Immutable per-download snapshot pushed from the background poller to the UI thread.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DownloadItem {
    /// Stable Slipstream ID (UUID persisted in SQLite).
    pub id: String,
    /// Current aria2 GID (changes after Hot-Swap URL).
    pub gid: Option<String>,
    pub name: String,
    pub url: String,
    pub dir: PathBuf,
    pub out: String,
    pub status: DownloadStatus,
    pub category: FileCategory,
    pub total_bytes: u64,
    pub completed_bytes: u64,
    pub speed_bps: u64,
    pub upload_bps: u64,
    pub connections: u32,
    pub max_connections: u32,
    pub error_message: Option<String>,
    pub sha256_verified: Option<bool>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub headers: Vec<String>,
    pub post_process: PostProcessOptions,
    /// 64-bucket normalized completion array (`0.0..=1.0`) for the live chunk heatmap.
    pub heatmap: Vec<f32>,
    /// Optional byte-range segments (used for HyperDownload-compatible RPC extensions).
    pub segments: Vec<SegmentRange>,
    /// Fixed 60-sample speed sparkline for the Inspector drawer.
    pub speed_history: SpeedRingBuffer,
    pub is_torrent: bool,
    #[serde(default)]
    pub is_seeding: bool,
    #[serde(default)]
    pub uploaded_bytes: u64,
    #[serde(default)]
    pub seed_ratio: f32,
    #[serde(default)]
    pub piece_order: PieceOrder,
    /// Ordered 1-indexed file selection queue used in `PieceOrder::SequentialFiles`.
    #[serde(default)]
    pub sequential_queue: Vec<usize>,
    /// Pre-formatted strings & off-thread disk check for zero-allocation UI frames.
    #[serde(default)]
    pub display: RowDisplayCache,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl DownloadItem {
    pub fn new_queued(
        id: String,
        url: String,
        dir: PathBuf,
        out: String,
        category: FileCategory,
        max_connections: u32,
    ) -> Self {
        let now = Utc::now();
        Self {
            id,
            gid: None,
            name: out.clone(),
            url,
            dir,
            out,
            status: DownloadStatus::Waiting,
            category,
            total_bytes: 0,
            completed_bytes: 0,
            speed_bps: 0,
            upload_bps: 0,
            connections: 0,
            max_connections: max_connections.clamp(1, 16),
            error_message: None,
            sha256_verified: None,
            referer: None,
            user_agent: None,
            headers: Vec::new(),
            post_process: PostProcessOptions::default(),
            heatmap: vec![0.0; HEATMAP_BUCKETS],
            segments: Vec::new(),
            speed_history: SpeedRingBuffer::new(),
            is_torrent: false,
            is_seeding: false,
            uploaded_bytes: 0,
            seed_ratio: 0.0,
            piece_order: PieceOrder::SwarmRandom,
            sequential_queue: Vec::new(),
            display: RowDisplayCache::default(),
            created_at: now,
            updated_at: now,
        }
    }

    /// Recomputes cached display labels strictly off the UI thread.
    pub fn refresh_display_cache(&mut self, check_disk: bool) {
        if check_disk && self.status == DownloadStatus::Complete {
            self.display.file_exists = self.dest_path().exists();
        } else if self.status != DownloadStatus::Complete {
            self.display.file_exists = true;
        }
        let is_searching = self.status == DownloadStatus::Waiting && self.total_bytes == 0;
        self.display.size_label = if is_searching {
            String::new()
        } else if self.total_bytes > 0 {
            format!(
                "{} / {}",
                crate::format_bytes(self.completed_bytes),
                crate::format_bytes(self.total_bytes)
            )
        } else {
            crate::format_bytes(self.completed_bytes)
        };
        self.display.speed_label = if self.is_seeding {
            format!("Seed {:.2}×", self.seed_ratio)
        } else {
            match self.status {
                DownloadStatus::Paused => "Paused".to_string(),
                DownloadStatus::Complete => {
                    if !self.display.file_exists {
                        "Deleted".to_string()
                    } else {
                        "Done".to_string()
                    }
                }
                DownloadStatus::LinkExpired => "Expired".to_string(),
                _ => crate::format_speed(self.speed_bps),
            }
        };
        self.display.eta_label = if matches!(
            self.status,
            DownloadStatus::Complete | DownloadStatus::Paused | DownloadStatus::LinkExpired
        ) {
            "—".to_string()
        } else {
            crate::format_eta(self.eta_seconds())
        };
        self.display.source_short = crate::short_source_label(&self.url, 48);
        self.display.dir_label = self.dir.display().to_string();
        self.display.percent_label = format!("{}%", (self.progress() * 100.0).round() as u32);
    }

    pub fn progress(&self) -> f32 {
        if self.status == DownloadStatus::Complete {
            return 1.0;
        }
        if self.total_bytes == 0 {
            return 0.0;
        }
        (self.completed_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
    }

    pub fn eta_seconds(&self) -> Option<u64> {
        if self.status != DownloadStatus::Active || self.speed_bps == 0 || self.total_bytes <= self.completed_bytes {
            return None;
        }
        Some((self.total_bytes - self.completed_bytes) / self.speed_bps)
    }

    pub fn dest_path(&self) -> PathBuf {
        self.dir.join(&self.out)
    }

    pub fn matches_queue(&self, filter: QueueFilter) -> bool {
        match filter {
            QueueFilter::All => true,
            QueueFilter::Active => matches!(self.status, DownloadStatus::Active | DownloadStatus::Waiting),
            QueueFilter::Paused => self.status == DownloadStatus::Paused,
            QueueFilter::Complete => self.status == DownloadStatus::Complete,
            QueueFilter::Failed => matches!(self.status, DownloadStatus::Error | DownloadStatus::LinkExpired),
        }
    }
}

/// Logical drive space summary for the sidebar and preflight guard.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveInfo {
    pub root: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

/// Per-host header/cookie/connection preset persisted in SQLite.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostRule {
    pub host: String,
    pub max_connections: u32,
    pub user_agent: Option<String>,
    pub referer: Option<String>,
    pub cookies: Option<String>,
    pub extra_headers: Vec<String>,
}

/// Compact snapshot pushed from the background tokio runtime to GPUI's UI thread.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EngineSnapshot {
    pub items: Vec<DownloadItem>,
    pub aggregate_speed_bps: u64,
    pub active_connections: u32,
    pub sleep_locked: bool,
    pub speed_limit: SpeedLimit,
    pub health: EngineHealth,
    pub drives: Vec<DriveInfo>,
    pub global_speed_history: SpeedRingBuffer,
    pub tick: u64,
}

impl EngineSnapshot {
    pub fn aggregate_progress(&self) -> Option<f32> {
        let mut total = 0u64;
        let mut done = 0u64;
        let mut any_active = false;
        for item in &self.items {
            if matches!(item.status, DownloadStatus::Active | DownloadStatus::Paused | DownloadStatus::Waiting) {
                any_active |= item.status == DownloadStatus::Active;
                if item.total_bytes > 0 {
                    total = total.saturating_add(item.total_bytes);
                    done = done.saturating_add(item.completed_bytes.min(item.total_bytes));
                }
            }
        }
        if !any_active || total == 0 {
            return None;
        }
        Some((done as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }

    pub fn counts(&self) -> (usize, usize, usize, usize, usize) {
        let all = self.items.len();
        let mut active = 0;
        let mut paused = 0;
        let mut done = 0;
        let mut failed = 0;
        for item in &self.items {
            match item.status {
                DownloadStatus::Active | DownloadStatus::Waiting => active += 1,
                DownloadStatus::Paused => paused += 1,
                DownloadStatus::Complete => done += 1,
                DownloadStatus::Error | DownloadStatus::LinkExpired => failed += 1,
                DownloadStatus::Removed => {}
            }
        }
        (all, active, paused, done, failed)
    }

    /// Returns `(archives, media, software)` item counts for sidebar category badges.
    pub fn category_counts(&self) -> (usize, usize, usize) {
        let mut archives = 0;
        let mut media = 0;
        let mut software = 0;
        for item in &self.items {
            match item.category {
                FileCategory::Archives => archives += 1,
                FileCategory::Media => media += 1,
                FileCategory::Software => software += 1,
                FileCategory::Other => {}
            }
        }
        (archives, media, software)
    }
}

/// Request accepted by both the UI modal and `dm-bridge` HTTP/native-messaging API.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AddDownloadRequest {
    pub url: String,
    pub filename: Option<String>,
    pub dir: Option<PathBuf>,
    pub referer: Option<String>,
    pub user_agent: Option<String>,
    pub cookies: Option<String>,
    #[serde(default)]
    pub headers: Vec<String>,
    #[serde(default = "default_connections")]
    pub max_connections: u32,
    #[serde(default)]
    pub post_process: PostProcessOptions,
}

fn default_connections() -> u32 {
    16
}

/// Request to replace an expired signed URL without losing downloaded progress.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HotSwapRequest {
    pub id: String,
    pub new_url: String,
    #[serde(default)]
    pub headers: Vec<String>,
    pub cookies: Option<String>,
    pub referer: Option<String>,
}

/// Persistent user customization settings (IDM-style Options dialog + `rustyfiles` integration).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    // General & Connections
    pub default_download_dir: PathBuf,
    pub max_connections_per_server: u32,
    pub max_concurrent_downloads: u32,
    pub user_agent: String,
    pub speed_limit_bps: u64,
    // Behavior
    pub block_sleep: bool,
    pub toast_notifications: bool,
    pub start_with_windows: bool,
    pub default_shrink_in_place: bool,
    pub default_verify_sha256: bool,
    // Interface / IDM Customization
    pub show_menu_bar: bool,
    pub show_toolbar: bool,
    pub show_sidebar: bool,
    pub show_status_bar: bool,
    pub compact_rows: bool,
    pub col_size: bool,
    pub col_speed: bool,
    pub col_eta: bool,
    pub col_source: bool,
    // Appearance overrides (None = follow rustyfiles look.json / system)
    pub theme_override: Option<crate::look::ThemeMode>,
    pub material_override: Option<crate::look::WindowMaterial>,
    // Motion & GPU telemetry
    pub motion_preset: crate::motion::MotionPreset,
    pub show_fps_overlay: bool,
    // Advanced aria2c 1.37 capabilities
    pub disk_cache_mb: u32,
    pub optimize_concurrent: bool,
    pub max_tries: u32,
    pub retry_wait_secs: u32,
    pub timeout_secs: u32,
    pub stream_piece_selector: String,
    pub proxy_url: String,
    pub sort_by_type_folders: bool,
    pub seed_ratio: String,
    pub seed_time_mins: u32,
    pub register_torrents: bool,
    // Optional user-configured Torznab (Prowlarr / Jackett) indexer
    pub torznab_url: String,
    pub torznab_api_key: String,
    // Full-scale BitTorrent options
    pub default_piece_order: PieceOrder,
    pub sequential_head_mb: u32,
    pub pick_magnet_files: bool,
    pub upload_limit_bps: u64,
    pub per_torrent_upload_limit_bps: u64,
    pub bt_enable_dht: bool,
    pub bt_enable_dht6: bool,
    pub bt_enable_pex: bool,
    pub bt_encryption: BtEncryption,
    pub bt_listen_port: String,
    pub bt_dht_listen_port: String,
    pub bt_extra_trackers: String,
    pub bt_exclude_trackers: String,
    // Layout persistence
    pub inspector_width_px: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            default_download_dir: PathBuf::new(),
            max_connections_per_server: 16,
            max_concurrent_downloads: 5,
            user_agent: String::new(),
            speed_limit_bps: 0,
            block_sleep: true,
            toast_notifications: true,
            start_with_windows: false,
            default_shrink_in_place: true,
            default_verify_sha256: false,
            show_menu_bar: true,
            show_toolbar: true,
            show_sidebar: true,
            show_status_bar: true,
            compact_rows: false,
            col_size: true,
            col_speed: true,
            col_eta: true,
            col_source: true,
            theme_override: None,
            material_override: None,
            motion_preset: crate::motion::MotionPreset::Snappy,
            show_fps_overlay: false,
            disk_cache_mb: 32,
            optimize_concurrent: false,
            max_tries: 5,
            retry_wait_secs: 3,
            timeout_secs: 30,
            stream_piece_selector: "default".to_string(),
            proxy_url: String::new(),
            sort_by_type_folders: false,
            seed_ratio: "0.0".to_string(),
            seed_time_mins: 0,
            register_torrents: false,
            torznab_url: String::new(),
            torznab_api_key: String::new(),
            default_piece_order: PieceOrder::SwarmRandom,
            sequential_head_mb: 16,
            pick_magnet_files: true,
            upload_limit_bps: 0,
            per_torrent_upload_limit_bps: 0,
            bt_enable_dht: true,
            bt_enable_dht6: true,
            bt_enable_pex: true,
            bt_encryption: BtEncryption::AllowPlain,
            bt_listen_port: "6881-6999".to_string(),
            bt_dht_listen_port: "6881-6999".to_string(),
            bt_extra_trackers: String::new(),
            bt_exclude_trackers: String::new(),
            inspector_width_px: 310,
        }
    }
}
