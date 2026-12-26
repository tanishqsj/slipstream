//! Pure torrent metadata parser (bencode), virtualized folder-tree chooser model
//! (ported from `rustyfiles`'s `torrent_choice.rs`), byte-range streaming helpers,
//! and RFC 4648 base64 encoder for `aria2.addTorrent`.

use std::cmp::Ordering;
use std::ops::Range;

/// One row of the flattened torrent tree: either a folder or a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentNode {
    pub name: String,
    pub depth: usize,
    /// Range into `TorrentTree::order` covering all files under this node.
    pub files: Range<usize>,
    /// For folders: index of the first node after this subtree. `None` for files.
    pub end: Option<usize>,
    pub bytes: u64,
}

impl TorrentNode {
    pub fn is_folder(&self) -> bool {
        self.end.is_some()
    }
}

/// Tri-state selection mark for a torrent folder or file row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TorrentMark {
    None,
    Some,
    All,
}

/// Pure folder-tree model backing GPUI's virtualized `uniform_list` chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentTree {
    /// Original file indexes sorted folders-first with natural case-insensitive ordering.
    pub order: Vec<usize>,
    pub nodes: Vec<TorrentNode>,
    /// Selection flags indexed by original file index.
    pub checked: Vec<bool>,
    /// Expansion state indexed by node index.
    pub open: Vec<bool>,
    /// File byte sizes indexed by original file index.
    pub sizes: Vec<u64>,
}

fn path_parts(path: &str) -> Vec<&str> {
    path.split(['/', '\\']).filter(|s| !s.is_empty()).collect()
}

/// Natural case-insensitive comparison (`E2.mkv` < `E10.mkv`).
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    while let (Some(&ac), Some(&bc)) = (ai.peek(), bi.peek()) {
        if ac.is_ascii_digit() && bc.is_ascii_digit() {
            let mut an = String::new();
            while let Some(&d) = ai.peek() {
                if d.is_ascii_digit() {
                    an.push(d);
                    ai.next();
                } else {
                    break;
                }
            }
            let mut bn = String::new();
            while let Some(&d) = bi.peek() {
                if d.is_ascii_digit() {
                    bn.push(d);
                    bi.next();
                } else {
                    break;
                }
            }
            let trimmed_a = an.trim_start_matches('0');
            let trimmed_b = bn.trim_start_matches('0');
            let ord = trimmed_a
                .len()
                .cmp(&trimmed_b.len())
                .then_with(|| trimmed_a.cmp(trimmed_b))
                .then_with(|| an.len().cmp(&bn.len()));
            if ord != Ordering::Equal {
                return ord;
            }
        } else {
            let ord = ac.to_lowercase().cmp(bc.to_lowercase());
            if ord != Ordering::Equal {
                return ord;
            }
            ai.next();
            bi.next();
        }
    }
    ai.next().is_some().cmp(&bi.next().is_some())
}

impl TorrentTree {
    /// Builds a folder tree from `(relative_path, size_bytes)` entries.
    /// When the torrent wraps everything in a single root folder, opens down to the first branch.
    pub fn new(files: &[(String, u64)], suggested: &[usize]) -> Self {
        let mut order: Vec<usize> = (0..files.len()).collect();
        order.sort_by(|&a, &b| {
            let pa = path_parts(&files[a].0);
            let pb = path_parts(&files[b].0);
            let n = pa.len().min(pb.len());
            for i in 0..n {
                let last_a = i + 1 == pa.len();
                let last_b = i + 1 == pb.len();
                if last_a != last_b {
                    return if last_a { Ordering::Greater } else { Ordering::Less };
                }
                let ord = natural_cmp(pa[i], pb[i]);
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            pa.len().cmp(&pb.len())
        });

        let mut nodes: Vec<TorrentNode> = Vec::new();
        let mut stack: Vec<(String, usize)> = Vec::new();
        for (pos, &ix) in order.iter().enumerate() {
            let p = path_parts(&files[ix].0);
            let dirs = &p[..p.len().saturating_sub(1)];
            let mut keep = 0;
            while keep < stack.len() && keep < dirs.len() && stack[keep].0 == dirs[keep] {
                keep += 1;
            }
            while stack.len() > keep {
                let (_, n) = stack.pop().expect("folder on stack");
                nodes[n].end = Some(nodes.len());
            }
            for d in &dirs[keep..] {
                nodes.push(TorrentNode {
                    name: (*d).to_string(),
                    depth: stack.len(),
                    files: pos..pos,
                    end: Some(0),
                    bytes: 0,
                });
                stack.push(((*d).to_string(), nodes.len() - 1));
            }
            let bytes = files[ix].1;
            for (_, n) in &stack {
                nodes[*n].files.end = pos + 1;
                nodes[*n].bytes = nodes[*n].bytes.saturating_add(bytes);
            }
            let name = p
                .last()
                .map(|s| (*s).to_string())
                .unwrap_or_else(|| files[ix].0.clone());
            nodes.push(TorrentNode {
                name,
                depth: stack.len(),
                files: pos..pos + 1,
                end: None,
                bytes,
            });
        }
        while let Some((_, n)) = stack.pop() {
            nodes[n].end = Some(nodes.len());
        }

        let mut checked = vec![false; files.len()];
        for &i in suggested {
            if let Some(c) = checked.get_mut(i) {
                *c = true;
            }
        }

        let mut open = vec![false; nodes.len()];
        let top = nodes.iter().filter(|n| n.depth == 0).count();
        let mut i = if top == 1 { 0 } else { nodes.len() };
        while i < nodes.len() && nodes[i].is_folder() {
            open[i] = true;
            let end = nodes[i].end.expect("folder end");
            let children = (i + 1..end)
                .filter(|&c| nodes[c].depth == nodes[i].depth + 1)
                .count();
            if children != 1 {
                break;
            }
            i += 1;
        }

        Self {
            order,
            nodes,
            checked,
            open,
            sizes: files.iter().map(|f| f.1).collect(),
        }
    }

    /// Returns node indexes currently visible (skipping descendants of closed folders).
    pub fn visible_rows(&self) -> Vec<usize> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.nodes.len() {
            out.push(i);
            i = match self.nodes[i].end {
                Some(end) if !self.open[i] => end,
                _ => i + 1,
            };
        }
        out
    }

    pub fn mark(&self, node: usize) -> TorrentMark {
        let r = self.nodes[node].files.clone();
        let on = self.order[r.clone()].iter().filter(|&&f| self.checked[f]).count();
        if on == 0 {
            TorrentMark::None
        } else if on == r.len() {
            TorrentMark::All
        } else {
            TorrentMark::Some
        }
    }

    pub fn toggle(&mut self, node: usize) {
        let to = self.mark(node) != TorrentMark::All;
        for &f in &self.order[self.nodes[node].files.clone()] {
            self.checked[f] = to;
        }
    }

    pub fn set_all(&mut self, on: bool) {
        self.checked.iter_mut().for_each(|c| *c = on);
    }

    pub fn toggle_open(&mut self, node: usize) {
        if node < self.open.len() && self.nodes[node].is_folder() {
            self.open[node] = !self.open[node];
        }
    }

    pub fn chosen_bytes(&self) -> u64 {
        self.checked
            .iter()
            .zip(&self.sizes)
            .filter(|(c, _)| **c)
            .map(|(_, b)| *b)
            .sum()
    }

    /// Original 0-based file indexes currently ticked.
    pub fn chosen(&self) -> Vec<usize> {
        (0..self.checked.len()).filter(|&i| self.checked[i]).collect()
    }

    /// Formats ticked files as aria2's **1-indexed** `--select-file` argument (`"1,3,5"`).
    /// Returns `None` if all files are selected (or none exist).
    pub fn aria2_select_file_arg(&self) -> Option<String> {
        let chosen = self.chosen();
        if chosen.is_empty() || chosen.len() == self.checked.len() {
            return None;
        }
        Some(
            chosen
                .into_iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}

/// Parsed `.torrent` name and `(relative_path, size_bytes)` file list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TorrentMetadata {
    pub name: String,
    pub files: Vec<(String, u64)>,
}

/// Minimal strict bencode decoder to inspect `.torrent` files locally before calling `aria2.addTorrent`.
#[derive(Clone, Debug)]
enum BVal<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<BVal<'a>>),
    Dict(Vec<(&'a [u8], BVal<'a>)>),
}

impl<'a> BVal<'a> {
    fn get(&self, key: &[u8]) -> Option<&BVal<'a>> {
        match self {
            BVal::Dict(entries) => entries.iter().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<String> {
        match self {
            BVal::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    }

    fn as_u64(&self) -> Option<u64> {
        match self {
            BVal::Int(n) if *n >= 0 => Some(*n as u64),
            _ => None,
        }
    }
}

fn parse_bencode<'a>(data: &'a [u8], pos: &mut usize, depth: usize) -> Result<BVal<'a>, String> {
    if depth > 64 {
        return Err("bencode nesting too deep".into());
    }
    let &b = data.get(*pos).ok_or_else(|| "unexpected EOF in bencode".to_string())?;
    match b {
        b'i' => {
            *pos += 1;
            let end = data[*pos..]
                .iter()
                .position(|&c| c == b'e')
                .ok_or_else(|| "unterminated bencode int".to_string())?;
            let text = std::str::from_utf8(&data[*pos..*pos + end])
                .map_err(|_| "invalid bencode int bytes".to_string())?;
            let val = text
                .parse::<i64>()
                .map_err(|_| "invalid bencode integer".to_string())?;
            *pos += end + 1;
            Ok(BVal::Int(val))
        }
        b'l' => {
            *pos += 1;
            let mut items = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                items.push(parse_bencode(data, pos, depth + 1)?);
            }
            if *pos >= data.len() {
                return Err("unterminated bencode list".into());
            }
            *pos += 1;
            Ok(BVal::List(items))
        }
        b'd' => {
            *pos += 1;
            let mut entries = Vec::new();
            while *pos < data.len() && data[*pos] != b'e' {
                let key = match parse_bencode(data, pos, depth + 1)? {
                    BVal::Bytes(k) => k,
                    _ => return Err("bencode dict key must be bytes".into()),
                };
                let val = parse_bencode(data, pos, depth + 1)?;
                entries.push((key, val));
            }
            if *pos >= data.len() {
                return Err("unterminated bencode dict".into());
            }
            *pos += 1;
            Ok(BVal::Dict(entries))
        }
        b'0'..=b'9' => {
            let colon = data[*pos..]
                .iter()
                .position(|&c| c == b':')
                .ok_or_else(|| "missing ':' in bencode byte string".to_string())?;
            let len_str = std::str::from_utf8(&data[*pos..*pos + colon])
                .map_err(|_| "invalid bencode length".to_string())?;
            let len = len_str
                .parse::<usize>()
                .map_err(|_| "invalid bencode length integer".to_string())?;
            *pos += colon + 1;
            let end = pos
                .checked_add(len)
                .ok_or_else(|| "bencode length overflow".to_string())?;
            let slice = data
                .get(*pos..end)
                .ok_or_else(|| "truncated bencode byte string".to_string())?;
            *pos = end;
            Ok(BVal::Bytes(slice))
        }
        other => Err(format!("unexpected bencode marker byte {other:#x}")),
    }
}

/// Extracts torrent display name and file list from raw `.torrent` bytes.
pub fn parse_torrent_metadata(bytes: &[u8]) -> Result<TorrentMetadata, String> {
    let mut pos = 0;
    let root = parse_bencode(bytes, &mut pos, 0)?;
    let info = root
        .get(b"info")
        .ok_or_else(|| "invalid .torrent: missing info dictionary".to_string())?;
    let name = info
        .get(b"name.utf-8")
        .or_else(|| info.get(b"name"))
        .and_then(BVal::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "torrent".to_string());

    let mut files = Vec::new();
    if let Some(BVal::List(entries)) = info.get(b"files") {
        for entry in entries {
            let len = entry.get(b"length").and_then(BVal::as_u64).unwrap_or(0);
            let parts: Vec<String> = entry
                .get(b"path.utf-8")
                .or_else(|| entry.get(b"path"))
                .and_then(|p| match p {
                    BVal::List(segs) => Some(segs.iter().filter_map(BVal::as_str).collect()),
                    _ => None,
                })
                .unwrap_or_default();
            if parts.is_empty() {
                continue;
            }
            let rel = if parts.len() == 1 {
                format!("{name}/{}", parts[0])
            } else {
                format!("{name}/{}", parts.join("/"))
            };
            files.push((rel, len));
        }
    } else if let Some(len) = info.get(b"length").and_then(BVal::as_u64) {
        files.push((name.clone(), len));
    }

    if files.is_empty() {
        return Err("invalid .torrent: no files found".into());
    }
    Ok(TorrentMetadata { name, files })
}

/// Returns true when the filename looks like a streamable audio/video container.
pub fn is_streamable_media(filename: &str) -> bool {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "mp3" | "flac" | "wav" | "ogg" | "m4a"
    )
}

/// Maps a media filename extension to a Content-Type header for HTTP streaming.
pub fn media_content_type(filename: &str) -> &'static str {
    let ext = filename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "avi" => "video/x-msvideo",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        _ => "application/octet-stream",
    }
}

/// Parses an HTTP `Range: bytes=...` header into an inclusive `(start, end)` byte window.
pub fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?.trim();
    // Single-range streaming only.
    if spec.contains(',') {
        return None;
    }
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        let suffix = end_s.parse::<u64>().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start = start_s.parse::<u64>().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total - 1)
    };
    (start <= end).then_some((start, end))
}

/// Pure RFC 4648 base64 encoder (used for `aria2.addTorrent` without adding an extra crate).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Formats a `rustyfiles` DirectLook stream pseudo-path (`hdstream:\<url-hex>\<filename>`).
pub fn hd_stream_path(stream_url: &str, name: &str) -> String {
    let hex: String = stream_url.bytes().map(|b| format!("{b:02x}")).collect();
    let leaf = name.rsplit(['\\', '/']).next().unwrap_or(name);
    format!("hdstream:\\{hex}\\{leaf}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<(String, u64)> {
        paths.iter().map(|p| ((*p).to_string(), 10)).collect()
    }

    fn visible_names(t: &TorrentTree) -> Vec<String> {
        t.visible_rows()
            .into_iter()
            .map(|n| format!("{}{}", "  ".repeat(t.nodes[n].depth), t.nodes[n].name))
            .collect()
    }

    #[test]
    fn builds_natural_sorted_folder_tree_and_select_file_arg() {
        let f = files(&["Show/S01/E10.mkv", "Show/S01/E2.mkv", "Show/readme.txt", "Show/S02/E1.mkv"]);
        let mut t = TorrentTree::new(&f, &[0, 1, 2, 3]);
        assert_eq!(visible_names(&t), ["Show", "  S01", "  S02", "  readme.txt"]);
        t.open.iter_mut().for_each(|o| *o = true);
        assert_eq!(
            visible_names(&t),
            ["Show", "  S01", "    E2.mkv", "    E10.mkv", "  S02", "    E1.mkv", "  readme.txt"]
        );
        assert_eq!(t.nodes[0].bytes, 40);
        assert_eq!(t.aria2_select_file_arg(), None);

        // Uncheck S01 (node 1 -> original indexes 0 and 1).
        t.toggle(1);
        assert_eq!(t.mark(0), TorrentMark::Some);
        assert_eq!(t.chosen(), vec![2, 3]);
        assert_eq!(t.aria2_select_file_arg().as_deref(), Some("3,4"));
    }

    #[test]
    fn parses_single_and_multi_file_torrents() {
        let single = b"d4:infod6:lengthi4096e4:name9:movie.mkvee";
        let m = parse_torrent_metadata(single).unwrap();
        assert_eq!(m.name, "movie.mkv");
        assert_eq!(m.files, vec![("movie.mkv".to_string(), 4096)]);

        let multi = b"d4:infod5:filesld6:lengthi100e4:pathl4:sub15:a.txteed6:lengthi200e4:pathl5:b.bineee4:name4:Packee";
        let m2 = parse_torrent_metadata(multi).unwrap();
        assert_eq!(m2.name, "Pack");
        assert_eq!(m2.files.len(), 2);
        assert_eq!(m2.files[0], ("Pack/sub1/a.txt".to_string(), 100));
        assert_eq!(m2.files[1].1, 200);
    }

    #[test]
    fn range_parsing_base64_and_hd_stream_path() {
        assert_eq!(parse_byte_range("bytes=0-99", 500), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=400-", 500), Some((400, 499)));
        assert_eq!(parse_byte_range("bytes=-50", 500), Some((450, 499)));
        assert_eq!(parse_byte_range("bytes=500-600", 500), None);
        assert_eq!(base64_encode(b"Slip"), "U2xpcA==");
        assert_eq!(base64_encode(b"a"), "YQ==");
        assert!(is_streamable_media("clip.mkv"));
        assert!(!is_streamable_media("archive.zip"));
        assert!(hd_stream_path("http://127.0.0.1:9/stream/a/1?token=x", "dir/v.mp4").ends_with("\\v.mp4"));
    }

    #[test]
    fn handles_ten_thousand_files_quickly() {
        let paths: Vec<String> = (0..10_000)
            .map(|i| format!("Big/part{}/file{i}.bin", i / 100))
            .collect();
        let f: Vec<(String, u64)> = paths.iter().map(|p| (p.clone(), 1)).collect();
        let mut t = TorrentTree::new(&f, &(0..10_000).collect::<Vec<_>>());
        t.toggle(0);
        assert_eq!(t.chosen().len(), 0);
        assert_eq!(t.visible_rows().len(), 101); // Big + 100 collapsed part folders
    }
}
