//! Low-priority post-download processing:
//! - Drive free-space preflight guard (`GetDiskFreeSpaceExW`)
//! - Streaming SHA-256 verifier (cancellable)
//! - Safe zip-slip-checked reverse-truncation **shrink-in-place** ZIP extractor (`zip` 9.x + `File::set_len`)

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};
use thiserror::Error;
use zip::ZipArchive;

#[derive(Debug, Error)]
pub enum PostProcessError {
    #[error("io error: {0}")]
    Io(#[from] io::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("operation cancelled")]
    Cancelled,
    #[error("unsafe archive entry path: {0}")]
    UnsafePath(String),
    #[error("sha256 mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("insufficient disk space: need {required} bytes, only {available} bytes free")]
    InsufficientSpace { required: u64, available: u64 },
}

/// Checks whether `target_dir`'s drive has enough free space before starting a download.
/// When `auto_extract` is true without `shrink_in_place`, requires roughly 2x `size_bytes`.
pub fn check_space(
    target_dir: &Path,
    size_bytes: u64,
    auto_extract: bool,
    shrink_in_place: bool,
) -> Result<(), PostProcessError> {
    let Some((available, _total)) = dm_win32::free_space_bytes(target_dir) else {
        return Ok(());
    };
    let multiplier = if auto_extract && !shrink_in_place { 2 } else { 1 };
    let required = size_bytes.saturating_mul(multiplier);
    if available < required {
        return Err(PostProcessError::InsufficientSpace { required, available });
    }
    Ok(())
}

/// Computes the lowercase hex SHA-256 digest of a file using streaming 1 MiB reads.
pub fn compute_sha256(path: &Path, cancel: &AtomicBool) -> Result<String, PostProcessError> {
    let mut reader = BufReader::with_capacity(1024 * 1024, File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(PostProcessError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Verifies a file's SHA-256 digest against `expected_hex` (case-insensitive).
pub fn verify_sha256(
    path: &Path,
    expected_hex: &str,
    cancel: &AtomicBool,
) -> Result<bool, PostProcessError> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    let actual = compute_sha256(path, cancel)?;
    if actual != expected {
        return Err(PostProcessError::HashMismatch { expected, actual });
    }
    Ok(true)
}

/// Rejects absolute paths, drive prefixes, and `..` traversal components (zip-slip defense).
pub fn sanitize_zip_entry(raw_name: &str) -> Result<PathBuf, PostProcessError> {
    let normalized = raw_name.replace('\\', "/");
    let mut clean = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(PostProcessError::UnsafePath(raw_name.to_string()));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(PostProcessError::UnsafePath(raw_name.to_string()));
    }
    Ok(clean)
}

#[derive(Debug)]
struct EntryPlan {
    index: usize,
    header_start: u64,
    rel_path: PathBuf,
    is_dir: bool,
}

/// Extracts a ZIP archive into `dest_dir` in reverse file-offset order, calling
/// `File::set_len(entry.header_start)` after each entry is flushed to disk.
///
/// This shrinks the archive progressively as files are unpacked so multi-100 GB archives
/// do not require 2x free disk space. The archive file is removed once empty.
///
/// Validates every entry path up front before modifying or truncating the archive.
pub fn extract_zip_in_place<F>(
    archive_path: &Path,
    dest_dir: &Path,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<(), PostProcessError>
where
    F: FnMut(usize, usize, &str),
{
    fs::create_dir_all(dest_dir)?;

    // Phase 1: open once so ZipArchive caches the entire central directory in memory,
    // and validate every entry path before modifying a single byte of the archive.
    let reader = BufReader::new(File::open(archive_path)?);
    let mut za = ZipArchive::new(reader)?;
    let mut plans = Vec::with_capacity(za.len());
    for i in 0..za.len() {
        let entry = za.by_index_raw(i)?;
        let name = entry.name()?.to_string();
        let rel_path = sanitize_zip_entry(&name)?;
        plans.push(EntryPlan {
            index: i,
            header_start: entry.header_start(),
            rel_path,
            is_dir: entry.is_dir(),
        });
    }

    // Sort descending by local-header offset so truncating tail bytes never affects earlier entries.
    plans.sort_by(|a, b| b.header_start.cmp(&a.header_start));
    let total = plans.len();
    let trunc_handle = OpenOptions::new().write(true).open(archive_path)?;
    let mut current_len = trunc_handle.metadata()?.len();

    // Phase 2: extract tail-to-head using the single cached ZipArchive handle and shrink after each entry.
    for (step, plan) in plans.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(PostProcessError::Cancelled);
        }
        let target = dest_dir.join(&plan.rel_path);
        let display_name = plan.rel_path.to_string_lossy().into_owned();
        on_progress(step + 1, total, &display_name);

        if plan.is_dir {
            fs::create_dir_all(&target)?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut entry = za.by_index(plan.index)?;
            let mut out = File::create(&target)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            out.sync_all()?;
        }

        // Safe because `plans` is sorted strictly descending by `header_start`,
        // and every remaining entry sits strictly below this offset.
        if plan.header_start < current_len {
            trunc_handle.set_len(plan.header_start)?;
            current_len = plan.header_start;
        }
    }

    drop(za);
    trunc_handle.set_len(0)?;
    drop(trunc_handle);
    let _ = fs::remove_file(archive_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    #[test]
    fn rejects_zip_slip_paths() {
        assert!(sanitize_zip_entry("../evil.txt").is_err());
        assert!(sanitize_zip_entry("/abs/path.txt").is_err());
        assert!(sanitize_zip_entry("sub/../../escape").is_err());
        assert_eq!(sanitize_zip_entry("folder\\ok.bin").unwrap(), PathBuf::from("folder/ok.bin"));
    }

    #[test]
    fn verifies_sha256_and_extracts_zip_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("sample.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            zw.start_file("hello.txt", opts).unwrap();
            zw.write_all(b"slipstream-payload").unwrap();
            zw.finish().unwrap();
        }
        let cancel = AtomicBool::new(false);
        let digest = compute_sha256(&zip_path, &cancel).unwrap();
        assert!(verify_sha256(&zip_path, &digest.to_uppercase(), &cancel).unwrap());

        let dest = tmp.path().join("out");
        extract_zip_in_place(&zip_path, &dest, &cancel, |_, _, _| {}).unwrap();
        assert!(!zip_path.exists());
        assert_eq!(fs::read_to_string(dest.join("hello.txt")).unwrap(), "slipstream-payload");
    }
}
