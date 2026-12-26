//! Compatibility helper for `rustyfiles`'s `hyperdownload-history.json`.
//!
//! Reference: `rustyfiles/crates/rf-app/src/hd_history.rs`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

const MAX_ENTRIES: usize = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RfHistoryEntry {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub torrent: bool,
    pub finished_ms: i64,
}

pub fn load(path: &Path) -> Vec<RfHistoryEntry> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn record(path: &Path, entry: RfHistoryEntry) -> std::io::Result<()> {
    let mut list = load(path);
    list.retain(|existing| existing.path != entry.path);
    list.insert(0, entry);
    list.truncate(MAX_ENTRIES);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&list).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}
