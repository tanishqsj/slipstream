//! Background watcher for `rustyfiles`'s `look.json`.
//!
//! `rustyfiles` writes `look.json` atomically (`json.tmp` -> rename), so polling raw bytes
//! every 500 ms off the UI thread is simple, resilient to atomic renames, and uses near-zero CPU.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use crossbeam_channel::Sender;
use dm_core::{LookConfig, load_look_file};

pub struct LookWatcher {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl LookWatcher {
    /// Spawns a background thread watching `path`. Emits a new `LookConfig` whenever the file
    /// changes cleanly (skipping transient missing/rename windows).
    pub fn spawn(path: PathBuf, tx: Sender<LookConfig>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("dm-look-watch".into())
            .spawn(move || {
                let mut last_bytes: Vec<u8> = std::fs::read(&path).unwrap_or_default();
                while !stop_flag.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(500));
                    if let Ok(bytes) = std::fs::read(&path)
                        && bytes != last_bytes
                    {
                        if let Ok(cfg) = load_look_file(&path) {
                            last_bytes = bytes;
                            let _ = tx.send(cfg);
                        }
                    }
                }
            })
            .ok();
        Self { stop, handle }
    }
}

impl Drop for LookWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
