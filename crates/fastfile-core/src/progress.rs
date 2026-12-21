//! Progress reporting: bytes, smoothed speed and ETA, throttled so UIs are not flooded.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub transferred_bytes: u64,
    pub total_bytes: u64,
    /// Index and name of the file currently being transferred.
    pub file_index: u32,
    pub file_name: String,
    /// Averaged over a short sliding window.
    pub bytes_per_second: f64,
    /// `None` while the speed is still unknown.
    pub eta_seconds: Option<f64>,
}

const EMIT_INTERVAL: Duration = Duration::from_millis(100);
const SPEED_WINDOW: Duration = Duration::from_secs(2);

pub struct ProgressTracker<F> {
    listener: F,
    total: u64,
    transferred: u64,
    file_index: u32,
    file_name: String,
    last_emit: Option<Instant>,
    samples: VecDeque<(Instant, u64)>,
}

impl<F: FnMut(Progress)> ProgressTracker<F> {
    pub fn new(total: u64, listener: F) -> Self {
        Self {
            listener,
            total,
            transferred: 0,
            file_index: 0,
            file_name: String::new(),
            last_emit: None,
            samples: VecDeque::new(),
        }
    }

    pub fn start_file(&mut self, index: u32, name: &str) {
        self.file_index = index;
        name.clone_into(&mut self.file_name);
        self.emit(Instant::now(), true);
    }

    /// Counts bytes that need no transfer (already at the receiver) without affecting the speed.
    pub fn skip(&mut self, bytes: u64) {
        self.transferred += bytes;
        for (_, transferred) in &mut self.samples {
            *transferred += bytes;
        }
    }

    pub fn add(&mut self, bytes: u64) {
        self.transferred += bytes;
        self.emit(Instant::now(), false);
    }

    pub fn finish(&mut self) {
        self.emit(Instant::now(), true);
    }

    fn emit(&mut self, now: Instant, force: bool) {
        if !force && self.last_emit.is_some_and(|last| now - last < EMIT_INTERVAL) {
            return;
        }
        self.last_emit = Some(now);
        let snapshot = self.snapshot(now);
        (self.listener)(snapshot);
    }

    #[allow(clippy::cast_precision_loss)] // Byte counts far below 2^52 in practice.
    fn snapshot(&mut self, now: Instant) -> Progress {
        self.samples.push_back((now, self.transferred));
        while self.samples.len() > 2 && self.samples.front().is_some_and(|(time, _)| now - *time > SPEED_WINDOW) {
            self.samples.pop_front();
        }
        let (oldest_time, oldest_bytes) = self.samples.front().copied().unwrap_or((now, 0));
        let elapsed = (now - oldest_time).as_secs_f64();
        let bytes_per_second = if elapsed > 0.0 { (self.transferred - oldest_bytes) as f64 / elapsed } else { 0.0 };
        let remaining = self.total.saturating_sub(self.transferred) as f64;
        Progress {
            transferred_bytes: self.transferred,
            total_bytes: self.total,
            file_index: self.file_index,
            file_name: self.file_name.clone(),
            bytes_per_second,
            eta_seconds: (bytes_per_second > 0.0).then(|| remaining / bytes_per_second),
        }
    }
}

impl<F> std::fmt::Debug for ProgressTracker<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProgressTracker")
            .field("transferred", &self.transferred)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skipped_bytes_count_as_done_but_not_as_speed() {
        let mut seen = Vec::new();
        let mut tracker = ProgressTracker::new(100, |progress| seen.push(progress));
        tracker.start_file(0, "a");
        tracker.skip(60);
        tracker.finish();
        let last = seen.last().unwrap();
        assert_eq!(last.transferred_bytes, 60);
        assert!(last.bytes_per_second < 1.0, "a resume is not a burst of speed: {}", last.bytes_per_second);
    }
}
