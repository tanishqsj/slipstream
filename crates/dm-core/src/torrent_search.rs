//! TorrDroid-style torrent search model, query builders, and parsers:
//! - Built-in legal default: **Internet Archive** (`archive.org/advancedsearch.php` JSON API)
//!   returning real `_archive.torrent` files that open directly in Slipstream's folder-tree picker.
//! - Optional user-configured **Torznab** (Prowlarr / Jackett / self-hosted) RSS XML indexer.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// TorrDroid-style torrent search categories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TorrentCategory {
    #[default]
    All,
    Audio,
    Video,
    Ebook,
    Software,
    Game,
}

impl TorrentCategory {
    pub const ALL_TABS: [Self; 6] = [
        Self::All,
        Self::Audio,
        Self::Video,
        Self::Ebook,
        Self::Software,
        Self::Game,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Audio => "Audio",
            Self::Video => "Video",
            Self::Ebook => "Ebook",
            Self::Software => "Software",
            Self::Game => "Game",
        }
    }

    /// Internet Archive `mediatype` filter combined with `format:"Archive BitTorrent"`.
    pub fn archive_org_clause(self) -> &'static str {
        match self {
            Self::All => "(mediatype:audio OR mediatype:movies OR mediatype:texts OR mediatype:software)",
            Self::Audio => "mediatype:audio",
            Self::Video => "mediatype:movies",
            Self::Ebook => "mediatype:texts",
            Self::Software => "mediatype:software",
            Self::Game => "mediatype:software AND (subject:game OR subject:games OR collection:softwarelibrary_msdos_games OR collection:consolelivingroom OR collection:internetarcade)",
        }
    }

    /// Standard Newznab/Torznab numeric category codes.
    pub fn torznab_cats(self) -> &'static str {
        match self {
            Self::All => "",
            Self::Audio => "3000",
            Self::Video => "2000",
            Self::Ebook => "7000",
            Self::Software => "4000",
            Self::Game => "1000,4050",
        }
    }

    fn from_torznab_code(code: u32, fallback: Self) -> Self {
        match code / 1000 {
            1 => Self::Game,
            2 | 5 => Self::Video,
            3 => Self::Audio,
            4 => {
                if code == 4050 {
                    Self::Game
                } else {
                    Self::Software
                }
            }
            7 => Self::Ebook,
            _ => fallback,
        }
    }
}

/// Result sort modes for Torrent Search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TorrentSort {
    #[default]
    Relevance,
    Size,
    Seeders,
}

impl TorrentSort {
    pub const ALL: [Self; 3] = [Self::Relevance, Self::Size, Self::Seeders];

    pub fn label(self) -> &'static str {
        match self {
            Self::Relevance => "Relevance",
            Self::Size => "Size",
            Self::Seeders => "Seeders",
        }
    }
}

/// Normalized result returned by Internet Archive or a user-configured Torznab indexer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TorrentSearchResult {
    pub title: String,
    pub category: TorrentCategory,
    pub source: String,
    pub size_bytes: u64,
    pub seeders: Option<u32>,
    pub leechers: Option<u32>,
    pub creator: Option<String>,
    /// Either a direct `.torrent` URL or a `magnet:?` URI.
    pub download_url: String,
    pub is_magnet: bool,
}

/// RFC 3986 percent-encoder for query parameters (zero external dependency).
pub fn url_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() * 2);
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push(hex_upper(other >> 4));
                out.push(hex_upper(other & 0x0f));
            }
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

fn query_tokens(query: &str) -> Vec<String> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .map(|s| s.trim_matches(['-', '_']))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Builds the public Internet Archive JSON search URL filtered to items with `.torrent` archives.
/// Uses strict `title:(w1 AND w2)` matching sorted by downloads to eliminate irrelevant OCR/readme hits.
pub fn build_archive_org_search_url(
    query: &str,
    category: TorrentCategory,
    rows: usize,
    page: usize,
) -> String {
    build_archive_org_search_url_mode(query, category, rows, page, false)
}

/// Fallback broadened search (`title` OR `subject`) used only when strict title search returns 0 rows.
pub fn build_archive_org_fallback_url(
    query: &str,
    category: TorrentCategory,
    rows: usize,
    page: usize,
) -> String {
    build_archive_org_search_url_mode(query, category, rows, page, true)
}

fn build_archive_org_search_url_mode(
    query: &str,
    category: TorrentCategory,
    rows: usize,
    page: usize,
    include_subject: bool,
) -> String {
    let tokens = query_tokens(query);
    let page = page.max(1);
    let q = if tokens.is_empty() {
        format!("{} AND format:\"Archive BitTorrent\"", category.archive_org_clause())
    } else {
        let joined = tokens.join(" AND ");
        let matcher = if include_subject {
            format!("(title:({joined}) OR subject:({joined}))")
        } else {
            format!("title:({joined})")
        };
        format!(
            "{matcher} AND {} AND format:\"Archive BitTorrent\"",
            category.archive_org_clause()
        )
    };
    format!(
        "https://archive.org/advancedsearch.php?q={}&sort[]=downloads+desc&fl[]=identifier&fl[]=title&fl[]=mediatype&fl[]=item_size&fl[]=creator&fl[]=downloads&output=json&rows={rows}&page={page}",
        url_encode(&q)
    )
}

/// Parses JSON returned by `archive.org/advancedsearch.php`.
pub fn parse_archive_org_response(
    json_text: &str,
    fallback_cat: TorrentCategory,
) -> Result<Vec<TorrentSearchResult>, String> {
    let root: Value =
        serde_json::from_str(json_text).map_err(|e| format!("invalid archive.org JSON: {e}"))?;
    let docs = root
        .pointer("/response/docs")
        .and_then(Value::as_array)
        .ok_or_else(|| "archive.org response missing docs array".to_string())?;

    let mut out = Vec::with_capacity(docs.len());
    for doc in docs {
        let Some(identifier) = doc
            .get("identifier")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let title = doc
            .get("title")
            .and_then(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.as_array().and_then(|a| a.first()).and_then(Value::as_str).map(str::to_string))
            })
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| identifier.to_string());
        let mediatype = doc
            .get("mediatype")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let category = match mediatype {
            "audio" => TorrentCategory::Audio,
            "movies" => TorrentCategory::Video,
            "texts" => TorrentCategory::Ebook,
            "software" => {
                if fallback_cat == TorrentCategory::Game
                    || title.to_ascii_lowercase().contains("game")
                {
                    TorrentCategory::Game
                } else {
                    TorrentCategory::Software
                }
            }
            _ => fallback_cat,
        };
        let size_bytes = doc
            .get("item_size")
            .and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
            .unwrap_or(0);
        let creator = doc.get("creator").and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_array().and_then(|a| a.first()).and_then(Value::as_str).map(str::to_string))
        });
        let download_url = format!(
            "https://archive.org/download/{identifier}/{identifier}_archive.torrent"
        );
        out.push(TorrentSearchResult {
            title,
            category,
            source: "Internet Archive".to_string(),
            size_bytes,
            seeders: None,
            leechers: None,
            creator,
            download_url,
            is_magnet: false,
        });
    }
    Ok(out)
}

/// Builds a standard Torznab `t=search` URL for a user-configured Prowlarr/Jackett endpoint.
pub fn build_torznab_search_url(
    base_url: &str,
    api_key: &str,
    query: &str,
    category: TorrentCategory,
    offset: usize,
    limit: usize,
) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let endpoint = if trimmed.contains("t=") || trimmed.ends_with("/api") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/api")
    };
    let sep = if endpoint.contains('?') { '&' } else { '?' };
    let mut url = format!("{endpoint}{sep}t=search&q={}&limit={limit}&offset={offset}", url_encode(query.trim()));
    let cats = category.torznab_cats();
    if !cats.is_empty() {
        url.push_str("&cat=");
        url.push_str(cats);
    }
    let key = api_key.trim();
    if !key.is_empty() {
        url.push_str("&apikey=");
        url.push_str(&url_encode(key));
    }
    url
}

/// Appends new search results while skipping duplicates already present by `download_url`.
pub fn merge_unique_results(
    existing: &mut Vec<TorrentSearchResult>,
    incoming: Vec<TorrentSearchResult>,
) -> usize {
    let mut seen: std::collections::HashSet<String> =
        existing.iter().map(|r| r.download_url.clone()).collect();
    let mut added = 0usize;
    for item in incoming {
        if seen.insert(item.download_url.clone()) {
            existing.push(item);
            added += 1;
        }
    }
    added
}

/// Parses Torznab RSS 2.0 XML `<item>` entries without pulling in an external XML crate.
pub fn parse_torznab_rss(xml: &str, fallback_cat: TorrentCategory) -> Vec<TorrentSearchResult> {
    let mut results = Vec::new();
    let mut cursor = xml;
    while let Some(item_start) = cursor.find("<item") {
        let rest = &cursor[item_start..];
        let Some(open_end) = rest.find('>') else {
            break;
        };
        let after_open = &rest[open_end + 1..];
        let Some(item_end) = after_open.find("</item>") else {
            break;
        };
        let body = &after_open[..item_end];
        cursor = &after_open[item_end + 7..];

        let title = extract_tag_text(body, "title").unwrap_or_default();
        if title.is_empty() {
            continue;
        }
        let link = extract_tag_text(body, "link").unwrap_or_default();
        let mut size_bytes = extract_tag_text(body, "size")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let mut enclosure_url = String::new();
        if let Some(enc) = find_tag_attrs(body, "enclosure") {
            if let Some(u) = extract_attr(enc, "url") {
                enclosure_url = u;
            }
            if size_bytes == 0
                && let Some(len) = extract_attr(enc, "length").and_then(|s| s.parse::<u64>().ok())
            {
                size_bytes = len;
            }
        }

        let mut magnet = String::new();
        let mut seeders: Option<u32> = None;
        let mut peers: Option<u32> = None;
        let mut category = fallback_cat;

        let mut scan = body;
        while let Some(idx) = scan.find("torznab:attr") {
            let chunk = &scan[idx..];
            let Some(end) = chunk.find('>') else {
                break;
            };
            let attrs = &chunk[..end];
            scan = &chunk[end + 1..];
            let name = extract_attr(attrs, "name").unwrap_or_default();
            let val = extract_attr(attrs, "value").unwrap_or_default();
            match name.as_str() {
                "magneturl" if val.to_ascii_lowercase().starts_with("magnet:?") => {
                    magnet = val;
                }
                "seeders" => seeders = val.parse::<u32>().ok(),
                "peers" => peers = val.parse::<u32>().ok(),
                "size" if size_bytes == 0 => {
                    size_bytes = val.parse::<u64>().unwrap_or(0);
                }
                "category" => {
                    if let Ok(code) = val.parse::<u32>() {
                        category = TorrentCategory::from_torznab_code(code, fallback_cat);
                    }
                }
                _ => {}
            }
        }

        let download_url = if !magnet.is_empty() {
            magnet
        } else if !enclosure_url.is_empty() {
            enclosure_url
        } else {
            link
        };
        if download_url.is_empty() {
            continue;
        }
        let is_magnet = download_url.to_ascii_lowercase().starts_with("magnet:?");
        let leechers = match (peers, seeders) {
            (Some(p), Some(s)) => Some(p.saturating_sub(s)),
            _ => None,
        };

        results.push(TorrentSearchResult {
            title,
            category,
            source: "Torznab".to_string(),
            size_bytes,
            seeders,
            leechers,
            creator: None,
            download_url,
            is_magnet,
        });
    }
    results
}

fn extract_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let after = &xml[start + open.len()..];
    // Reject partial tag-name prefix matches (`<title2>`).
    if let Some(first) = after.chars().next()
        && !matches!(first, '>' | ' ' | '\t' | '\r' | '\n')
    {
        return None;
    }
    let gt = after.find('>')?;
    let content_start = &after[gt + 1..];
    let end = content_start.find(&close)?;
    let raw = content_start[..end].trim();
    if let Some(cdata) = raw
        .strip_prefix("<![CDATA[")
        .and_then(|s| s.strip_suffix("]]>"))
    {
        return Some(cdata.to_string());
    }
    Some(xml_unescape(raw))
}

fn find_tag_attrs<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let start = xml.find(&open)?;
    let after = &xml[start + open.len()..];
    let end = after.find('>')?;
    Some(&after[..end])
}

fn extract_attr(attrs: &str, name: &str) -> Option<String> {
    let needle_dq = format!("{name}=\"");
    if let Some(i) = attrs.find(&needle_dq) {
        let rest = &attrs[i + needle_dq.len()..];
        let end = rest.find('"')?;
        return Some(xml_unescape(&rest[..end]));
    }
    let needle_sq = format!("{name}='");
    if let Some(i) = attrs.find(&needle_sq) {
        let rest = &attrs[i + needle_sq.len()..];
        let end = rest.find('\'')?;
        return Some(xml_unescape(&rest[..end]));
    }
    None
}

fn xml_unescape(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    if out.contains("&#39;") {
        out = out.replace("&#39;", "'");
    }
    out
}

/// Sorts search results in place according to user's selected sort chip.
pub fn sort_search_results(results: &mut [TorrentSearchResult], sort: TorrentSort) {
    match sort {
        TorrentSort::Relevance => {}
        TorrentSort::Size => results.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes)),
        TorrentSort::Seeders => results.sort_by(|a, b| {
            b.seeders
                .unwrap_or(0)
                .cmp(&a.seeders.unwrap_or(0))
                .then_with(|| b.size_bytes.cmp(&a.size_bytes))
        }),
    }
}

/// Re-ranks results by title relevance to `query` (exact > prefix > phrase > all words > partial).
pub fn rank_by_relevance(results: &mut [TorrentSearchResult], query: &str) {
    let tokens: Vec<String> = query_tokens(query)
        .into_iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    if tokens.is_empty() {
        return;
    }
    let phrase = tokens.join(" ");
    let score = |title: &str| -> i32 {
        let lower = title.trim().to_ascii_lowercase();
        let mut pts = 0i32;
        if lower == phrase {
            pts += 1000;
        } else if lower.starts_with(&phrase) {
            pts += 500;
        } else if lower.contains(&phrase) {
            pts += 300;
        }
        let hits = tokens
            .iter()
            .filter(|t| lower.contains(t.as_str()))
            .count() as i32;
        if hits == tokens.len() as i32 {
            pts += 150;
        }
        pts += (hits * 100) / (tokens.len() as i32).max(1);
        // Slightly prefer shorter, focused titles over giant collection dumps.
        if lower.len() <= phrase.len() + 24 {
            pts += 40;
        }
        pts
    };
    results.sort_by(|a, b| score(&b.title).cmp(&score(&a.title)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_archive_org_json() {
        let url = build_archive_org_search_url("ubuntu linux", TorrentCategory::Software, 40, 2);
        assert!(url.contains("archive.org/advancedsearch.php"));
        assert!(url.contains("title%3A%28ubuntu+AND+linux%29"));
        assert!(url.contains("mediatype%3Asoftware"));
        assert!(url.contains("&page=2"));
        let fb = build_archive_org_fallback_url("ubuntu linux", TorrentCategory::Software, 40, 1);
        assert!(fb.contains("subject%3A%28ubuntu+AND+linux%29"));

        let sample = r#"{
            "response": {
                "docs": [
                    {
                        "identifier": "big-buck-bunny",
                        "title": "Big Buck Bunny",
                        "mediatype": "movies",
                        "item_size": "276134947",
                        "creator": ["Blender Foundation"]
                    },
                    {
                        "identifier": "dos-classics",
                        "title": "Classic DOS Game Pack",
                        "mediatype": "software",
                        "item_size": 102400
                    }
                ]
            }
        }"#;
        let items = parse_archive_org_response(sample, TorrentCategory::All).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].category, TorrentCategory::Video);
        assert_eq!(items[0].size_bytes, 276_134_947);
        assert_eq!(items[0].creator.as_deref(), Some("Blender Foundation"));
        assert_eq!(
            items[0].download_url,
            "https://archive.org/download/big-buck-bunny/big-buck-bunny_archive.torrent"
        );
        assert_eq!(items[1].category, TorrentCategory::Game);
    }

    #[test]
    fn parses_torznab_rss_and_sorts() {
        let xml = r#"
        <rss><channel>
          <item>
            <title><![CDATA[Libre Audio &amp; Sounds]]></title>
            <enclosure url="https://idx.local/get/1.torrent" length="50000" type="application/x-bittorrent" />
            <torznab:attr name="seeders" value="12" />
            <torznab:attr name="peers" value="15" />
            <torznab:attr name="category" value="3000" />
          </item>
          <item>
            <title>Open Source ISO</title>
            <enclosure url="https://idx.local/get/2.torrent" length="900000" />
            <torznab:attr name="magneturl" value="magnet:?xt=urn:btih:abc&amp;dn=OpenISO" />
            <torznab:attr name="seeders" value="80" />
            <torznab:attr name="peers" value="90" />
            <torznab:attr name="category" value="4000" />
          </item>
        </channel></rss>"#;
        let mut items = parse_torznab_rss(xml, TorrentCategory::All);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].category, TorrentCategory::Audio);
        assert_eq!(items[0].seeders, Some(12));
        assert_eq!(items[0].leechers, Some(3));
        assert!(!items[0].is_magnet);
        assert!(items[1].is_magnet);
        assert_eq!(items[1].download_url, "magnet:?xt=urn:btih:abc&dn=OpenISO");

        sort_search_results(&mut items, TorrentSort::Seeders);
        assert_eq!(items[0].title, "Open Source ISO");
    }

    #[test]
    fn builds_torznab_url_cleanly() {
        let u = build_torznab_search_url("http://127.0.0.1:9117/", "secret", "linux iso", TorrentCategory::Software, 40, 40);
        assert_eq!(u, "http://127.0.0.1:9117/api?t=search&q=linux+iso&limit=40&offset=40&cat=4000&apikey=secret");
    }

    #[test]
    fn deduplicates_paginated_results() {
        let mk = |u: &str| TorrentSearchResult {
            title: u.to_string(),
            category: TorrentCategory::Video,
            source: "Internet Archive".into(),
            size_bytes: 100,
            seeders: None,
            leechers: None,
            creator: None,
            download_url: u.to_string(),
            is_magnet: false,
        };
        let mut base = vec![mk("a"), mk("b")];
        let added = merge_unique_results(&mut base, vec![mk("b"), mk("c")]);
        assert_eq!(added, 1);
        assert_eq!(base.len(), 3);
        let mut ranked = vec![
            mk("Huge random linux collection with ubuntu inside somewhere"),
            mk("Ubuntu Linux 24.04"),
            mk("Ubuntu Linux"),
        ];
        rank_by_relevance(&mut ranked, "ubuntu linux");
        assert_eq!(ranked[0].title, "Ubuntu Linux");
        assert_eq!(ranked[1].title, "Ubuntu Linux 24.04");
    }

    #[test]
    fn sequential_piece_order_and_queue_progression() {
        use crate::models::{PieceOrder, TorrentFileEntry, decode_peer_id, peer_progress_from_bitfield, next_sequential_selection};
        assert_eq!(PieceOrder::SwarmRandom.aria2_prioritize_value(16), None);
        assert_eq!(
            PieceOrder::SequentialPreview.aria2_prioritize_value(16).as_deref(),
            Some("head=16M,tail=4M")
        );
        let files = vec![
            TorrentFileEntry { index: 1, path: "ep1.mkv".into(), length: 100, completed: 100, selected: true },
            TorrentFileEntry { index: 2, path: "ep2.mkv".into(), length: 100, completed: 10, selected: false },
            TorrentFileEntry { index: 3, path: "ep3.mkv".into(), length: 100, completed: 0, selected: false },
        ];
        assert_eq!(next_sequential_selection(&files, &[1, 2, 3]).as_deref(), Some("1,2"));
        assert!((peer_progress_from_bitfield("f0") - 0.5).abs() < 0.01);
        assert_eq!(decode_peer_id("-qB4650-xyz"), "qB4650");
    }
}
