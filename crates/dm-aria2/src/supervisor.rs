//! `aria2c.exe` sidecar supervisor:
//! - Binds `127.0.0.1:0` briefly to grab an ephemeral free loopback port
//! - Generates a 32-byte CSPRNG `--rpc-secret`
//! - Launches `aria2c.exe` with `CREATE_NO_WINDOW` (`0x0800_0000`)
//! - Immediately binds the child to a Win32 Job Object (`KILL_ON_JOB_CLOSE`)
//! - Persists `session.aria2` and writes `rpc.json` (`{ port, token }`) for `rustyfiles` interop
//! - Automatically restarts `aria2c.exe` if it exits unexpectedly

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dm_core::BtEncryption;
use dm_win32::JobObject;
use parking_lot::Mutex;
use rand::RngCore;
use serde::{Deserialize, Serialize};

/// Discovery payload written beside the daemon's data directory (matches `rustyfiles/hyperdownload.rs`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RpcDescriptor {
    pub port: u16,
    pub token: String,
}

#[derive(Clone, Debug)]
pub struct Aria2Config {
    pub binary_path: PathBuf,
    pub data_dir: PathBuf,
    pub default_download_dir: PathBuf,
    pub max_concurrent_downloads: u32,
    pub max_connections_per_server: u32,
    pub split: u32,
    pub disk_cache_mb: u32,
    pub optimize_concurrent: bool,
    pub max_tries: u32,
    pub retry_wait_secs: u32,
    pub timeout_secs: u32,
    pub stream_piece_selector: String,
    pub proxy_url: String,
    pub seed_ratio: String,
    pub seed_time_mins: u32,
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
    pub rpc_port: u16,
    pub rpc_secret: String,
}

impl Aria2Config {
    pub fn new(data_dir: PathBuf, default_download_dir: PathBuf) -> Result<Self, String> {
        let binary_path = locate_aria2c().ok_or_else(|| {
            "aria2c.exe not found (expected beside slipstream.exe, in assets/bin/, or on PATH)".to_string()
        })?;
        let rpc_port = pick_free_loopback_port()?;
        let rpc_secret = generate_rpc_secret();
        Ok(Self {
            binary_path,
            data_dir,
            default_download_dir,
            max_concurrent_downloads: 5,
            max_connections_per_server: 16,
            split: 16,
            disk_cache_mb: 32,
            optimize_concurrent: false,
            max_tries: 5,
            retry_wait_secs: 3,
            timeout_secs: 30,
            stream_piece_selector: "default".to_string(),
            proxy_url: String::new(),
            seed_ratio: "0.0".to_string(),
            seed_time_mins: 0,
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
            rpc_port,
            rpc_secret,
        })
    }

    pub fn session_file(&self) -> PathBuf {
        self.data_dir.join("session.aria2")
    }

    pub fn rpc_json_path(&self) -> PathBuf {
        self.data_dir.join("rpc.json")
    }

    pub fn rpc_url(&self) -> String {
        format!("http://127.0.0.1:{}/jsonrpc", self.rpc_port)
    }

    pub fn ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}/jsonrpc", self.rpc_port)
    }

    pub fn build_command(&self) -> Command {
        let mut cmd = Command::new(&self.binary_path);
        let session = self.session_file();
        cmd.arg("--enable-rpc=true")
            .arg("--rpc-listen-all=false")
            .arg(format!("--rpc-listen-port={}", self.rpc_port))
            .arg(format!("--rpc-secret={}", self.rpc_secret))
            .arg("--rpc-max-request-size=8M")
            .arg(format!("--dir={}", self.default_download_dir.display()))
            .arg(format!("--max-concurrent-downloads={}", self.max_concurrent_downloads))
            .arg(format!("--max-connection-per-server={}", self.max_connections_per_server.clamp(1, 16)))
            .arg(format!("--split={}", self.split.clamp(1, 16)))
            .arg("--min-split-size=1M")
            .arg("--continue=true")
            .arg("--file-allocation=none")
            .arg("--auto-file-renaming=false")
            .arg("--allow-overwrite=false")
            .arg("--async-dns=true")
            .arg("--reuse-uri=true")
            .arg("--force-save=true")
            .arg(format!("--disk-cache={}M", self.disk_cache_mb.clamp(0, 512)))
            .arg(format!("--max-tries={}", self.max_tries))
            .arg(format!("--retry-wait={}", self.retry_wait_secs))
            .arg(format!("--timeout={}", self.timeout_secs.max(5)))
            .arg(format!("--stream-piece-selector={}", sanitize_selector(&self.stream_piece_selector)))
            .arg(format!("--seed-ratio={}", if self.seed_ratio.trim().is_empty() { "0.0" } else { self.seed_ratio.trim() }))
            .arg(format!("--seed-time={}", self.seed_time_mins))
            .arg(format!("--max-overall-upload-limit={}", self.upload_limit_bps))
            .arg(format!("--max-upload-limit={}", self.per_torrent_upload_limit_bps))
            .arg(format!("--enable-dht={}", if self.bt_enable_dht { "true" } else { "false" }))
            .arg(format!("--enable-dht6={}", if self.bt_enable_dht6 { "true" } else { "false" }))
            .arg(format!("--enable-peer-exchange={}", if self.bt_enable_pex { "true" } else { "false" }))
            .arg("--save-session-interval=15")
            .arg(format!("--save-session={}", session.display()))
            .arg("--summary-interval=0")
            .arg("--console-log-level=warn");
        if self.optimize_concurrent {
            cmd.arg("--optimize-concurrent-downloads=true");
        }
        match self.bt_encryption {
            BtEncryption::AllowPlain => {}
            BtEncryption::RequireCrypto => {
                cmd.arg("--bt-require-crypto=true");
            }
            BtEncryption::ForceArc4 => {
                cmd.arg("--bt-force-encryption=true");
            }
        }
        if !self.bt_listen_port.trim().is_empty() {
            cmd.arg(format!("--listen-port={}", self.bt_listen_port.trim()));
        }
        if !self.bt_dht_listen_port.trim().is_empty() {
            cmd.arg(format!("--dht-listen-port={}", self.bt_dht_listen_port.trim()));
        }
        if !self.bt_extra_trackers.trim().is_empty() {
            cmd.arg(format!("--bt-tracker={}", self.bt_extra_trackers.trim()));
        }
        if !self.bt_exclude_trackers.trim().is_empty() {
            cmd.arg(format!("--bt-exclude-tracker={}", self.bt_exclude_trackers.trim()));
        }
        if !self.proxy_url.trim().is_empty() {
            cmd.arg(format!("--all-proxy={}", self.proxy_url.trim()));
        }
        if session.is_file() {
            cmd.arg(format!("--input-file={}", session.display()));
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        cmd
    }
}

/// Validates aria2's `--stream-piece-selector` values.
fn sanitize_selector(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "inorder" => "inorder",
        "geom" => "geom",
        "random" => "random",
        _ => "default",
    }
}

/// Locates `aria2c.exe` sidecar: beside current executable, `assets/bin/aria2c.exe`, or `PATH`.
pub fn locate_aria2c() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "aria2c.exe" } else { "aria2c" };
    if let Ok(me) = std::env::current_exe()
        && let Some(dir) = me.parent()
    {
        let sibling = dir.join(exe_name);
        if sibling.is_file() {
            return Some(sibling);
        }
        let bundled = dir.join("assets").join("bin").join(exe_name);
        if bundled.is_file() {
            return Some(bundled);
        }
    }
    let cwd_bundled = Path::new("assets").join("bin").join(exe_name);
    if cwd_bundled.is_file() {
        return Some(cwd_bundled);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Binds `127.0.0.1:0` briefly to obtain a guaranteed unused loopback port.
pub fn pick_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("bind 127.0.0.1:0 failed: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("local_addr failed: {e}"))?
        .port();
    drop(listener);
    Ok(port)
}

/// Generates a 32-byte CSPRNG secret encoded as 64 lowercase hex characters.
pub fn generate_rpc_secret() -> String {
    let mut buf = [0u8; 32];
    rand::rng().fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Supervises a single `aria2c.exe` daemon lifetime with automatic restart on crash.
pub struct Aria2Supervisor {
    config: Aria2Config,
    job: Arc<JobObject>,
    child: Arc<Mutex<Option<Child>>>,
    stop: Arc<AtomicBool>,
    restart_count: Arc<std::sync::atomic::AtomicU32>,
}

impl Aria2Supervisor {
    pub fn start(config: Aria2Config) -> Result<Self, String> {
        std::fs::create_dir_all(&config.data_dir)
            .map_err(|e| format!("create data dir {} failed: {e}", config.data_dir.display()))?;
        std::fs::create_dir_all(&config.default_download_dir).ok();
        let job = Arc::new(JobObject::new_kill_on_close()?);
        let child_slot = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let restart_count = Arc::new(std::sync::atomic::AtomicU32::new(0));

        let spawned = spawn_bound(&config, &job)?;
        *child_slot.lock() = Some(spawned);
        write_rpc_descriptor(&config)?;

        let supervisor = Self {
            config,
            job,
            child: child_slot,
            stop,
            restart_count,
        };
        supervisor.spawn_watchdog();
        Ok(supervisor)
    }

    pub fn config(&self) -> &Aria2Config {
        &self.config
    }

    pub fn restart_count(&self) -> u32 {
        self.restart_count.load(Ordering::Relaxed)
    }

    fn spawn_watchdog(&self) {
        let cfg = self.config.clone();
        let job = self.job.clone();
        let child_slot = self.child.clone();
        let stop = self.stop.clone();
        let restarts = self.restart_count.clone();

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(750)).await;
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let exited = {
                    let mut guard = child_slot.lock();
                    match guard.as_mut() {
                        Some(child) => match child.try_wait() {
                            Ok(Some(status)) => {
                                log::warn!("aria2c exited unexpectedly ({status}), restarting");
                                *guard = None;
                                true
                            }
                            Ok(None) => false,
                            Err(e) => {
                                log::warn!("aria2c try_wait failed: {e}");
                                false
                            }
                        },
                        None => true,
                    }
                };
                if exited && !stop.load(Ordering::Relaxed) {
                    let attempt = restarts.fetch_add(1, Ordering::Relaxed) + 1;
                    let backoff = Duration::from_millis((500u64 * u64::from(attempt.min(10))).min(5_000));
                    tokio::time::sleep(backoff).await;
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    match spawn_bound(&cfg, &job) {
                        Ok(child) => {
                            *child_slot.lock() = Some(child);
                            let _ = write_rpc_descriptor(&cfg);
                            log::info!("aria2c restarted (attempt {attempt}) on port {}", cfg.rpc_port);
                        }
                        Err(e) => log::error!("aria2c restart attempt {attempt} failed: {e}"),
                    }
                }
            }
        });
    }

    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.lock().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = std::fs::remove_file(self.config.rpc_json_path());
    }
}

impl Drop for Aria2Supervisor {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn spawn_bound(config: &Aria2Config, job: &JobObject) -> Result<Child, String> {
    let child = config
        .build_command()
        .spawn()
        .map_err(|e| format!("failed to spawn {}: {e}", config.binary_path.display()))?;
    if let Err(e) = job.assign_child(&child) {
        log::warn!("JobObject assignment warning: {e}");
    }
    Ok(child)
}

fn write_rpc_descriptor(config: &Aria2Config) -> Result<(), String> {
    let desc = RpcDescriptor {
        port: config.rpc_port,
        token: config.rpc_secret.clone(),
    };
    let tmp = config.rpc_json_path().with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&desc).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, bytes).map_err(|e| format!("write rpc.json.tmp failed: {e}"))?;
    std::fs::rename(&tmp, config.rpc_json_path())
        .map_err(|e| format!("rename rpc.json failed: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_64_char_unique_secrets_and_free_ports() {
        let a = generate_rpc_secret();
        let b = generate_rpc_secret();
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        let p = pick_free_loopback_port().unwrap();
        assert!(p > 0);
    }
}
