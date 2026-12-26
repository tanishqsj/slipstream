//! Decodes aria2's hex `bitfield` string into fixed-width buckets (`0.0..=1.0`)
//! for the live 16-connection chunk heatmap, and derives HyperDownload-compatible
//! `hdSegments` / `hdMap` representations.

use serde::{Deserialize, Serialize};

/// Default bucket count rendered inside the Inspector chunk heatmap.
pub const HEATMAP_BUCKETS: usize = 64;

/// HyperDownload's torrent piece map cell count (`crates/rf-app/src/downloads_view.rs`).
pub const HD_MAP_CELLS: usize = 120;

/// Byte-range segment descriptor matching HyperDownload's `hdSegments` tuple:
/// `[start, end, written, active]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentRange {
    pub start: u64,
    pub end: u64,
    pub written: u64,
    pub active: bool,
}

/// Decodes a hex bitfield string into `buckets` normalized completion fractions (`0.0..=1.0`).
///
/// aria2 represents pieces MSB-first in each hex digit (`'8'` = `1000`, `'f'` = `1111`).
/// When `num_pieces` is `0` or unknown, all bits in the hex string are used.
pub fn decode_bitfield(hex_str: &str, num_pieces: usize, buckets: usize) -> Vec<f32> {
    if buckets == 0 {
        return Vec::new();
    }
    let trimmed = hex_str.trim();
    if trimmed.is_empty() {
        return vec![0.0; buckets];
    }

    let mut bits = Vec::with_capacity(trimmed.len() * 4);
    for b in trimmed.bytes() {
        let Some(nibble) = hex_val(b) else {
            return vec![0.0; buckets];
        };
        bits.push((nibble & 0b1000) != 0);
        bits.push((nibble & 0b0100) != 0);
        bits.push((nibble & 0b0010) != 0);
        bits.push((nibble & 0b0001) != 0);
    }

    let total = if num_pieces > 0 {
        num_pieces.min(bits.len())
    } else {
        bits.len()
    };
    if total == 0 {
        return vec![0.0; buckets];
    }

    let mut out = vec![0.0f32; buckets];
    for (bucket_idx, slot) in out.iter_mut().enumerate() {
        let start = bucket_idx * total / buckets;
        let end = ((bucket_idx + 1) * total / buckets).max(start + 1).min(total);
        let span = end.saturating_sub(start);
        if span == 0 {
            continue;
        }
        let done = bits[start..end].iter().filter(|&&set| set).count();
        *slot = (done as f32 / span as f32).clamp(0.0, 1.0);
    }
    out
}

/// Convenience wrapper producing the standard 64-bucket heatmap.
pub fn hex_to_buckets(hex_str: &str, num_pieces: usize) -> Vec<f32> {
    decode_bitfield(hex_str, num_pieces, HEATMAP_BUCKETS)
}

/// Encodes a bitfield into HyperDownload's 120-cell `'0'..='9'` piece map string (`hdMap`).
pub fn bitfield_to_hd_map(hex_str: &str, num_pieces: usize) -> String {
    let cells = decode_bitfield(hex_str, num_pieces, HD_MAP_CELLS);
    cells
        .into_iter()
        .map(|f| {
            let digit = (f.clamp(0.0, 1.0) * 9.0).round() as u8;
            (b'0' + digit.min(9)) as char
        })
        .collect()
}

/// Converts a bucketized heatmap into synthetic byte-range segments compatible with `hdSegments`.
pub fn heatmap_to_segments(buckets: &[f32], total_bytes: u64, active_connections: u32) -> Vec<SegmentRange> {
    if buckets.is_empty() || total_bytes == 0 {
        return Vec::new();
    }
    let count = buckets.len() as u64;
    let mut marked_active = 0u32;
    buckets
        .iter()
        .enumerate()
        .map(|(i, &frac)| {
            let start = (i as u64) * total_bytes / count;
            let end = ((i as u64 + 1) * total_bytes / count).max(start);
            let span = end.saturating_sub(start);
            let written = ((span as f64) * (frac.clamp(0.0, 1.0) as f64)).round() as u64;
            let active = frac > 0.0 && frac < 1.0 && marked_active < active_connections;
            if active {
                marked_active += 1;
            }
            SegmentRange {
                start,
                end,
                written: written.min(span),
                active,
            }
        })
        .collect()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_msb_first_bitfield_accurately() {
        // 0xf0 = 1111_0000
        let buckets = decode_bitfield("f0", 8, 2);
        assert_eq!(buckets, vec![1.0, 0.0]);

        // 0xaa = 1010_1010 -> every bucket is half full
        let half = decode_bitfield("aa", 8, 4);
        assert_eq!(half, vec![0.5, 0.5, 0.5, 0.5]);

        // invalid hex falls back cleanly to zeros
        assert_eq!(decode_bitfield("zz", 8, 4), vec![0.0; 4]);
    }

    #[test]
    fn respects_num_pieces_truncation() {
        // Trailing padding bits in last nibble must not pollute completion percentage.
        // 0xf8 = 1111_1000, with 5 real pieces -> 100% done.
        let buckets = decode_bitfield("f8", 5, 5);
        assert_eq!(buckets, vec![1.0; 5]);
    }

    #[test]
    fn encodes_hyperdownload_map_string() {
        let map = bitfield_to_hd_map("ff00", 16);
        assert_eq!(map.len(), HD_MAP_CELLS);
        assert!(map.starts_with('9'));
        assert!(map.ends_with('0'));
    }
}
