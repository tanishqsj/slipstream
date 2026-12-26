//! Core domain types, chunk-heatmap bitfield decoder, speed sparkline ring buffer,
//! `rustyfiles` `look.json` v1 contract, CLI argument parser, and lightweight i18n.

pub mod bitfield;
pub mod i18n;
pub mod look;
pub mod models;
pub mod motion;
pub mod ring_buffer;
pub mod torrent_search;
pub mod torrent_tree;

pub use bitfield::{HEATMAP_BUCKETS, SegmentRange, bitfield_to_hd_map, decode_bitfield, hex_to_buckets};
pub use i18n::{Locale, Strings};
pub use look::{
    GlassConfig, LaunchArgs, LookColors, LookConfig, Rgba8, ThemeMode, ThemeSetting, WindowMaterial,
    discover_look_path, load_look_file, parse_hex_color,
};
pub use models::{
    AddDownloadRequest, AppSettings, BtEncryption, DownloadItem, DownloadStatus, DriveInfo,
    EngineHealth, EngineSnapshot, FileCategory, HostRule, HotSwapRequest, InspectorDetail,
    PieceOrder, PostProcessOptions, QueueFilter, RowDisplayCache, SpeedLimit, TorrentFileEntry,
    TorrentPeerEntry, TrackerEntry, decode_peer_id, format_peer_flags, next_sequential_selection,
    peer_progress_from_bitfield,
};
pub use motion::{MotionPreset, RectSpring, Spring};
pub use ring_buffer::{SPARKLINE_SAMPLES, SpeedRingBuffer};
pub use torrent_search::{
    TorrentCategory, TorrentSearchResult, TorrentSort, build_archive_org_fallback_url,
    build_archive_org_search_url, build_torznab_search_url, merge_unique_results,
    parse_archive_org_response, parse_torznab_rss, rank_by_relevance, sort_search_results,
    url_encode,
};
pub use torrent_tree::{
    TorrentMark, TorrentMetadata, TorrentNode, TorrentTree, base64_encode, hd_stream_path,
    is_streamable_media, media_content_type, parse_byte_range, parse_torrent_metadata, sha1_hex,
};

/// Returns true when `raw` points to a local `.torrent` file path.
pub fn is_torrent_file_path(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('"');
    let lower = trimmed.to_ascii_lowercase();
    lower.ends_with(".torrent") && !lower.starts_with("http://") && !lower.starts_with("https://")
}

/// Validates URLs accepted by Slipstream (`http://`, `https://`, `magnet:?`).
pub fn is_supported_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("magnet:?")
}

/// Extracts a human-readable display filename from a URL or magnet link.
pub fn extract_filename(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.to_ascii_lowercase().starts_with("magnet:") {
        if let Some(dn) = trimmed
            .split(['?', '&'])
            .find_map(|kv| kv.strip_prefix("dn="))
            .filter(|s| !s.is_empty())
        {
            return sanitize_filename(&percent_decode_lite(&dn.replace('+', " ")));
        }
        return "magnet-download".to_string();
    }
    let no_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    no_query
        .rsplit('/')
        .find(|seg| !seg.is_empty())
        .map(percent_decode_lite)
        .map(|s| sanitize_filename(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "download".to_string())
}

/// Sanitizes a display title or URL filename so it is safe and clean on Windows filesystems.
/// Replaces illegal characters (`:`, `<`, `>`, `"`, `/`, `\`, `|`, `?`, `*`), collapses extra
/// whitespace, avoids reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1..9`, `LPT1..9`),
/// and preserves the file extension when capping length.
pub fn sanitize_filename(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() {
            cleaned.push(' ');
            continue;
        }
        match ch {
            ':' => cleaned.push_str(" - "),
            '<' | '>' | '"' | '/' | '\\' | '|' | '?' | '*' => cleaned.push(' '),
            c => cleaned.push(c),
        }
    }
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed_raw = collapsed.trim_matches(|c| c == '.' || c == ' ');
    let trimmed = if let Some((stem, ext)) = trimmed_raw.rsplit_once('.')
        && !ext.is_empty()
        && ext.chars().count() <= 12
        && !ext.contains(' ')
        && stem.ends_with(' ')
    {
        format!("{}.{}", stem.trim_end_matches([' ', '.']), ext)
    } else {
        trimmed_raw.to_string()
    };
    if trimmed.is_empty() {
        return "download".to_string();
    }

    // Preserve extension while capping total length at 180 chars (leaves room for paths/suffixes).
    const MAX_CHARS: usize = 180;
    let capped = if trimmed.chars().count() > MAX_CHARS {
        if let Some((stem, ext)) = trimmed.rsplit_once('.')
            && !ext.is_empty()
            && ext.chars().count() <= 12
            && !ext.contains(' ')
        {
            let keep = MAX_CHARS.saturating_sub(ext.chars().count() + 1);
            let stem_cut: String = stem.chars().take(keep).collect();
            format!("{}.{}", stem_cut.trim_end_matches(['.', ' ']), ext)
        } else {
            trimmed
                .chars()
                .take(MAX_CHARS)
                .collect::<String>()
                .trim_end_matches(['.', ' '])
                .to_string()
        }
    } else {
        trimmed.to_string()
    };

    let stem_upper = capped
        .split('.')
        .next()
        .unwrap_or(&capped)
        .trim()
        .to_ascii_uppercase();
    let is_reserved = matches!(
        stem_upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        format!("_{capped}")
    } else if capped.is_empty() {
        "download".to_string()
    } else {
        capped
    }
}

/// Builds a clean, Windows-safe `<Display Name>.torrent` filename without double extensions.
pub fn format_torrent_filename(display_name: &str) -> String {
    let trimmed = display_name.trim();
    let without_ext = if trimmed.len() >= 8
        && trimmed.is_char_boundary(trimmed.len() - 8)
        && trimmed[trimmed.len() - 8..].eq_ignore_ascii_case(".torrent")
    {
        &trimmed[..trimmed.len() - 8]
    } else {
        trimmed
    };
    let clean = sanitize_filename(without_ext);
    let max_stem = 172;
    let stem: String = if clean.chars().count() > max_stem {
        clean
            .chars()
            .take(max_stem)
            .collect::<String>()
            .trim_end_matches(['.', ' '])
            .to_string()
    } else {
        clean
    };
    if stem.is_empty() {
        "download.torrent".to_string()
    } else {
        format!("{stem}.torrent")
    }
}

/// Saves a downloaded or resolved `.torrent` file inside `<base_downloads_dir>\Torrents\`
/// using the proper sanitized display filename.
pub fn save_torrent_file(
    base_downloads_dir: &std::path::Path,
    display_name: &str,
    bytes: &[u8],
) -> std::io::Result<std::path::PathBuf> {
    let dir = base_downloads_dir.join(TORRENTS_SUBFOLDER);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format_torrent_filename(display_name));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

fn percent_decode_lite(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Default subfolder inside the user's Downloads directory.
pub const SLIPSTREAM_DOWNLOADS_FOLDER: &str = "Slipstream Downloads";

/// Subfolder for saved `.torrent` files inside the Slipstream downloads folder.
pub const TORRENTS_SUBFOLDER: &str = "Torrents";

/// Category subfolders automatically created inside the Slipstream downloads folder.
pub const CATEGORY_SUBFOLDERS: [&str; 7] = [
    "Images",
    "Videos",
    "Documents",
    "Compressed",
    "Softwares",
    "Games",
    TORRENTS_SUBFOLDER,
];

/// Returns the target subfolder name (`Images`, `Videos`, `Documents`, `Compressed`,
/// `Softwares`, `Games`, or `Torrents`) for a filename, or `None` to keep it in the root folder.
pub fn subfolder_for_filename(filename: &str) -> Option<&'static str> {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "torrent" => Some(TORRENTS_SUBFOLDER),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "svg" | "ico" | "tif" | "tiff"
        | "avif" | "heic" | "psd" | "raw" => Some("Images"),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg"
        | "ts" | "3gp" => Some("Videos"),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "rtf"
        | "csv" | "odt" | "ods" | "odp" | "epub" | "mobi" | "djvu" | "json" | "xml" => {
            Some("Documents")
        }
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "tgz" | "tbz2" | "txz"
        | "cab" | "lzma" | "iso" => Some("Compressed"),
        "exe" | "msi" | "msix" | "appx" | "dmg" | "deb" | "rpm" | "pkg" | "whl" | "apk"
        | "appimage" | "bat" | "cmd" | "ps1" => Some("Softwares"),
        "nsp" | "xci" | "nsz" | "rom" | "gba" | "gbc" | "nes" | "snes" | "smc" | "n64"
        | "z64" | "nds" | "3ds" | "cia" | "chd" | "wad" | "wbfs" | "rvz" | "vpk" | "cue"
        | "nrg" | "mdf" | "mds" | "pak" | "unitypackage" | "mcpack" | "mcworld" => Some("Games"),
        _ => None,
    }
}

/// Ensures the root downloads folder and all 6 default category subfolders exist on disk.
pub fn ensure_download_subfolders(base_dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(base_dir);
    for folder in CATEGORY_SUBFOLDERS {
        let _ = std::fs::create_dir_all(base_dir.join(folder));
    }
}

/// Resolves the destination directory for a file, routing into its category subfolder when enabled.
pub fn resolve_download_dir(
    base_dir: &std::path::Path,
    filename: &str,
    sort_by_type: bool,
) -> std::path::PathBuf {
    let target = if sort_by_type {
        match subfolder_for_filename(filename) {
            Some(sub) => base_dir.join(sub),
            None => base_dir.to_path_buf(),
        }
    } else {
        base_dir.to_path_buf()
    };
    let _ = std::fs::create_dir_all(&target);
    target
}

/// Classifies a filename into a sidebar category based on extension.
pub fn classify_category(filename: &str) -> FileCategory {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "zst" | "bz2" | "iso" => FileCategory::Archives,
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "mp3" | "flac" | "wav" | "ogg" | "m4a" | "png"
        | "jpg" | "jpeg" | "webp" | "gif" => FileCategory::Media,
        "exe" | "msi" | "msix" | "appx" | "dmg" | "deb" | "rpm" | "pkg" | "whl" | "apk" => {
            FileCategory::Software
        }
        _ => FileCategory::Other,
    }
}

/// Formats byte sizes with binary IEC units (`KiB`, `MiB`, `GiB`, `TiB`).
pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut val = bytes as f64;
    let mut idx = 0;
    while val >= 1024.0 && idx < UNITS.len() - 1 {
        val /= 1024.0;
        idx += 1;
    }
    if val >= 100.0 {
        format!("{val:.0} {}", UNITS[idx])
    } else {
        format!("{val:.1} {}", UNITS[idx])
    }
}

/// Formats a byte/sec rate as a compact speed string.
pub fn format_speed(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        return "0 B/s".to_string();
    }
    format!("{}/s", format_bytes(bytes_per_sec))
}

/// Formats an optional ETA in seconds into compact `Xh Ym` / `Xm Ys` / `Xs`.
pub fn format_eta(seconds: Option<u64>) -> String {
    let Some(secs) = seconds else {
        return "—".to_string();
    };
    if secs >= 3600 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        format!("{h}h {m}m")
    } else if secs >= 60 {
        let m = secs / 60;
        let s = secs % 60;
        format!("{m}m {s}s")
    } else {
        format!("{secs}s")
    }
}

/// Shortens a download URL to `host/…tail` (stripping signed query/fragment tokens),
/// inspired by `rustyfiles`'s `downloads_view::source_tip`.
pub fn short_source_label(source: &str, max_chars: usize) -> String {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.to_ascii_lowercase().starts_with("magnet:") {
        return format!("magnet: {}", extract_filename(trimmed));
    }
    let rest = trimmed.split_once("://").map_or(trimmed, |(_, r)| r);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    let host = host.rsplit('@').next().unwrap_or(host);
    if path.is_empty() {
        return host.to_string();
    }
    let full = format!("{host}/{path}");
    if full.chars().count() <= max_chars {
        return full;
    }
    let keep_tail = max_chars.saturating_sub(host.chars().count() + 2).max(8);
    let tail: String = path
        .chars()
        .rev()
        .take(keep_tail)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("{host}/…{tail}")
}

/// Computes whether a status string / exit code represents an expired signed CDN link.
pub fn is_link_expired_error(error_code: Option<&str>, error_message: &str) -> bool {
    let msg = error_message.to_ascii_lowercase();
    if msg.contains("403")
        || msg.contains("410")
        || msg.contains("forbidden")
        || msg.contains("gone")
        || msg.contains("expired")
        || msg.contains("signature")
    {
        return true;
    }
    // aria2 error code 22 = HTTP response header was bad or unexpected (commonly 403/410),
    // only treated as expired when message hints at auth/expiration or status error.
    matches!(error_code, Some("22")) && (msg.contains("status") || msg.contains("authorization"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_validation_and_filename_extraction() {
        assert!(is_supported_url("https://example.com/archive.zip?sig=abc"));
        assert!(is_supported_url("http://127.0.0.1:8080/file.bin"));
        assert!(is_supported_url("magnet:?xt=urn:btih:abc&dn=Linux+ISO"));
        assert!(!is_supported_url("C:\\Users\\demo\\file.zip"));
        assert!(!is_supported_url("https://bad url with spaces"));

        assert_eq!(extract_filename("https://cdn.example.com/My%20File.zip?token=1"), "My File.zip");
        assert_eq!(extract_filename("magnet:?xt=urn:btih:abc&dn=Ubuntu+26.04"), "Ubuntu 26.04");
        assert_eq!(classify_category("weights.tar.zst"), FileCategory::Archives);
        assert_eq!(classify_category("clip.mkv"), FileCategory::Media);
        assert_eq!(classify_category("setup.msi"), FileCategory::Software);
        assert_eq!(classify_category("weights.safetensors"), FileCategory::Other);

        assert_eq!(subfolder_for_filename("photo.png"), Some("Images"));
        assert_eq!(subfolder_for_filename("movie.mkv"), Some("Videos"));
        assert_eq!(subfolder_for_filename("manual.pdf"), Some("Documents"));
        assert_eq!(subfolder_for_filename("backup.tar.zst"), Some("Compressed"));
        assert_eq!(subfolder_for_filename("installer.exe"), Some("Softwares"));
        assert_eq!(subfolder_for_filename("mario.nsp"), Some("Games"));
        assert_eq!(subfolder_for_filename("ubuntu.torrent"), Some("Torrents"));
        assert_eq!(subfolder_for_filename("weights.safetensors"), None);

        assert_eq!(sanitize_filename("Dune: Book 1 / Saga?.zip"), "Dune - Book 1 Saga.zip");
        assert_eq!(sanitize_filename("CON.zip"), "_CON.zip");
        assert_eq!(format_torrent_filename("Dune: Books 1-6"), "Dune - Books 1-6.torrent");
        assert_eq!(format_torrent_filename("Ubuntu 24.04.torrent"), "Ubuntu 24.04.torrent");
        assert_eq!(format_torrent_filename("日本語.torrent"), "日本語.torrent");
    }

    #[test]
    fn formatting_helpers() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024 * 1024 * 12), "12.0 MiB");
        assert_eq!(format_speed(0), "0 B/s");
        assert_eq!(format_eta(Some(5520)), "1h 32m");
        assert_eq!(format_eta(Some(95)), "1m 35s");
        assert_eq!(format_eta(None), "—");
    }

    #[test]
    fn short_source_strips_tokens_and_long_paths() {
        assert_eq!(
            short_source_label("https://cdn.example.com/a/b/archive.zip?sig=secret&exp=999", 60),
            "cdn.example.com/a/b/archive.zip"
        );
        let long = short_source_label(
            "https://storage.example.com/very/deep/nested/folder/structure/huge-model-weights.safetensors?token=xyz",
            40,
        );
        assert!(long.starts_with("storage.example.com/…"));
        assert!(long.ends_with("safetensors"));
        assert!(!long.contains("token="));
    }

    #[test]
    fn link_expired_detection() {
        assert!(is_link_expired_error(Some("22"), "The response status is not successful. status=403"));
        assert!(is_link_expired_error(None, "HTTP 410 Gone"));
        assert!(!is_link_expired_error(Some("3"), "Resource not found (404)"));
    }
}
