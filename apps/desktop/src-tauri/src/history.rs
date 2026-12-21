//! A record of finished transfers, both directions, kept as `history.json` next to the settings.
//!
//! Only what is needed to show and act on a past transfer is kept: who, what (top-level names,
//! not every file of a folder), how it ended, and where the received files went.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use fastfile_core::ErrorKind;
use fastfile_core::messages::FileMeta;
use serde::{Deserialize, Serialize};

use crate::state::{PeerSummary, lock};

/// Older entries are dropped beyond this.
const MAX_ENTRIES: usize = 500;
/// Names kept per entry; the rest only counts.
const MAX_ITEMS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Direction {
    Outgoing,
    Incoming,
}

/// How a transfer ended, as the transfer list shows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    #[default]
    Completed,
    Declined,
    Cancelled,
    Failed,
}

impl Outcome {
    pub fn of_error(kind: ErrorKind) -> Self {
        match kind {
            ErrorKind::Rejected => Self::Declined,
            ErrorKind::Cancelled | ErrorKind::PeerCancelled => Self::Cancelled,
            _ => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub direction: Direction,
    pub peer: PeerSummary,
    /// Top-level file and folder names, at most [`MAX_ITEMS`].
    pub items: Vec<String>,
    pub file_count: usize,
    pub text: Option<String>,
    #[cfg_attr(test, ts(type = "number"))]
    pub total_bytes: u64,
    /// Milliseconds since the Unix epoch.
    #[cfg_attr(test, ts(type = "number"))]
    pub finished_at: u64,
    pub outcome: Outcome,
    pub error_kind: Option<ErrorKind>,
    pub error: Option<String>,
    /// A received file, to show it in its folder.
    #[cfg_attr(test, ts(type = "string | null"))]
    pub saved_path: Option<PathBuf>,
    pub duration_secs: Option<f64>,
}

/// What is known about a transfer before it ends.
#[derive(Debug, Clone)]
pub struct Started {
    pub direction: Direction,
    pub peer: PeerSummary,
    pub items: Vec<String>,
    pub file_count: usize,
    pub text: Option<String>,
    pub total_bytes: u64,
}

impl Started {
    /// Files inside folders are listed by their top-level folder, like in the request dialog.
    pub fn incoming(peer: PeerSummary, files: &[FileMeta], text: Option<String>, total_bytes: u64) -> Self {
        let mut items: Vec<String> = Vec::new();
        for file in files {
            let top = file.name.split('/').next().unwrap_or(&file.name);
            if !items.iter().any(|item| item == top) {
                items.push(top.to_owned());
            }
        }
        Self { direction: Direction::Incoming, peer, items, file_count: files.len(), text, total_bytes }
    }

    pub fn finish(self, id: String, end: End) -> HistoryEntry {
        let mut items = self.items;
        items.truncate(MAX_ITEMS);
        HistoryEntry {
            id,
            direction: self.direction,
            peer: self.peer,
            items,
            file_count: self.file_count,
            text: self.text,
            total_bytes: end.total_bytes.unwrap_or(self.total_bytes),
            finished_at: now_millis(),
            outcome: end.outcome,
            error_kind: end.error_kind,
            error: end.error,
            saved_path: end.saved_path,
            duration_secs: end.duration_secs,
        }
    }
}

/// How it ended.
#[derive(Debug, Default)]
pub struct End {
    pub outcome: Outcome,
    pub error_kind: Option<ErrorKind>,
    pub error: Option<String>,
    pub saved_path: Option<PathBuf>,
    pub duration_secs: Option<f64>,
    /// When the final size is only known at the end (outgoing folders).
    pub total_bytes: Option<u64>,
}

impl End {
    pub fn failed(kind: ErrorKind, error: String) -> Self {
        Self { outcome: Outcome::of_error(kind), error_kind: Some(kind), error: Some(error), ..Self::default() }
    }
}

pub struct History {
    file: PathBuf,
    entries: Mutex<VecDeque<HistoryEntry>>,
}

impl History {
    pub fn load(home: &Path) -> Self {
        let file = home.join("history.json");
        let entries = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<VecDeque<HistoryEntry>>(&bytes).ok())
            .unwrap_or_default();
        Self { file, entries: Mutex::new(entries) }
    }

    /// Newest first.
    pub fn entries(&self) -> Vec<HistoryEntry> {
        lock(&self.entries).iter().cloned().collect()
    }

    pub fn add(&self, entry: HistoryEntry) -> std::io::Result<()> {
        let snapshot = {
            let mut entries = lock(&self.entries);
            entries.push_front(entry);
            entries.truncate(MAX_ENTRIES);
            serde_json::to_vec(&*entries)?
        };
        self.write(&snapshot)
    }

    pub fn clear(&self) -> std::io::Result<()> {
        lock(&self.entries).clear();
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn write(&self, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(parent) = self.file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = self.file.with_extension("json.tmp");
        std::fs::write(&temp, bytes)?;
        std::fs::rename(temp, &self.file)
    }
}

fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use fastfile_core::messages::DeviceType;

    use super::*;

    fn peer() -> PeerSummary {
        PeerSummary {
            fingerprint: "ab".repeat(32),
            alias: "Phone".into(),
            device_type: DeviceType::Mobile,
            platform: "android".into(),
        }
    }

    fn meta(index: u32, name: &str) -> FileMeta {
        FileMeta { index, name: name.into(), size: 10, mime_type: None, modified: None }
    }

    #[test]
    fn folders_are_listed_once_and_entries_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("fastfile-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let history = History::load(&dir);
        assert_eq!(history.entries().len(), 0);

        let files = [meta(0, "Album/a.jpg"), meta(1, "Album/b.jpg"), meta(2, "notes.txt")];
        let started = Started::incoming(peer(), &files, Some("hi".into()), 30);
        assert_eq!(started.items, ["Album", "notes.txt"]);
        history.add(started.clone().finish("1".into(), End::default())).unwrap();
        history.add(started.finish("2".into(), End::failed(ErrorKind::Rejected, "no".into()))).unwrap();

        let reloaded = History::load(&dir);
        let entries = reloaded.entries();
        assert_eq!(entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["2", "1"], "newest first");
        assert_eq!(entries[0].outcome, Outcome::Declined);
        assert_eq!(entries[1].file_count, 3);

        reloaded.clear().unwrap();
        assert_eq!(History::load(&dir).entries().len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_newest_entries_are_kept() {
        let dir = std::env::temp_dir().join(format!("fastfile-history-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let history = History::load(&dir);
        for id in 0..MAX_ENTRIES + 5 {
            history.add(Started::incoming(peer(), &[], None, 0).finish(id.to_string(), End::default())).unwrap();
        }
        let entries = History::load(&dir).entries();
        assert_eq!(entries.len(), MAX_ENTRIES);
        assert_eq!(entries[0].id, (MAX_ENTRIES + 4).to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
