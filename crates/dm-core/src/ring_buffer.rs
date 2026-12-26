//! Fixed 60-sample ring buffer for live Inspector and Status Center speed sparklines.

use serde::{Deserialize, Serialize};

/// Number of samples retained per active download and for aggregate throughput.
pub const SPARKLINE_SAMPLES: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeedRingBuffer {
    samples: Vec<u64>,
    capacity: usize,
}

impl Default for SpeedRingBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeedRingBuffer {
    pub fn new() -> Self {
        Self::with_capacity(SPARKLINE_SAMPLES)
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            samples: Vec::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
        }
    }

    pub fn push(&mut self, bytes_per_sec: u64) {
        if self.samples.len() == self.capacity {
            self.samples.remove(0);
        }
        self.samples.push(bytes_per_sec);
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    pub fn as_slice(&self) -> &[u64] {
        &self.samples
    }

    pub fn len(&self) -> usize {
        self.samples.len()
    }

    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn peak(&self) -> u64 {
        self.samples.iter().copied().max().unwrap_or(0)
    }

    /// Returns normalized heights in `0.0..=1.0`, padded on the left with `0.0` to `capacity`.
    /// Floor of 1 MiB/s keeps slow trickles visually calm instead of pegging the chart.
    pub fn normalized(&self) -> Vec<f32> {
        let ceiling = (self.peak() as f64 * 1.25).max(1_048_576.0);
        let pad = self.capacity.saturating_sub(self.samples.len());
        let mut out = vec![0.0f32; pad];
        for &s in &self.samples {
            out.push((s as f64 / ceiling).clamp(0.0, 1.0) as f32);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_oldest_samples_beyond_capacity() {
        let mut rb = SpeedRingBuffer::with_capacity(3);
        rb.push(10);
        rb.push(20);
        rb.push(30);
        rb.push(40);
        assert_eq!(rb.as_slice(), &[20, 30, 40]);
        assert_eq!(rb.peak(), 40);
        assert_eq!(rb.normalized().len(), 3);
    }
}
