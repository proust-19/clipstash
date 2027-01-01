use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::util::{ensure_private_parent, write_private_file};

struct HistoryLock(File);

impl HistoryLock {
    fn acquire(path: &Path) -> Result<Self> {
        ensure_private_parent(path)?;
        let lock_path = lock_path(path);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&lock_path)
            .with_context(|| format!("Failed to open lock file {}", lock_path.display()))?;
        file.lock()
            .with_context(|| format!("Failed to lock {}", lock_path.display()))?;
        Ok(Self(file))
    }
}

impl Drop for HistoryLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn lock_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_else(|| OsStr::new("clipstash"));
    let mut lock_name = OsString::from(".");
    lock_name.push(name);
    lock_name.push(".lock");
    path.with_file_name(lock_name)
}

fn daemon_lock_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_else(|| OsStr::new("clipstash"));
    let mut lock_name = OsString::from(".");
    lock_name.push(name);
    lock_name.push(".daemon.lock");
    path.with_file_name(lock_name)
}

fn pause_flag_path(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_else(|| OsStr::new("clipstash"));
    let mut flag_name = OsString::from(".");
    flag_name.push(name);
    flag_name.push(".paused");
    path.with_file_name(flag_name)
}

/// Returns true when recording is paused (shared between GUI and daemon).
pub fn is_paused(history_path: &Path) -> bool {
    pause_flag_path(history_path).exists()
}

/// Persists the shared pause flag so both GUI and daemon honor Pause/Resume.
pub fn set_paused(history_path: &Path, paused: bool) -> Result<()> {
    let path = pause_flag_path(history_path);
    if paused {
        write_private_file(&path, b"paused\n")
    } else {
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err).with_context(|| format!("Failed to remove {}", path.display())),
        }
    }
}

fn open_private_lock(path: &Path) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("Failed to open lock file {}", path.display()))
}

/// Held for the lifetime of the clipboard monitoring daemon.
pub struct DaemonLock(File);

impl DaemonLock {
    pub fn acquire(history_path: &Path) -> Result<Self> {
        ensure_private_parent(history_path)?;
        let path = daemon_lock_path(history_path);
        let file = open_private_lock(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(Self(file)),
            Err(std::fs::TryLockError::WouldBlock) => {
                anyhow::bail!("Another ClipStash daemon is already running for this history file.")
            }
            Err(std::fs::TryLockError::Error(err)) => {
                Err(err).with_context(|| format!("Failed to lock {}", path.display()))
            }
        }
    }

    pub fn is_running(history_path: &Path) -> bool {
        let path = daemon_lock_path(history_path);
        if !path.exists() {
            return false;
        }
        let Ok(file) = open_private_lock(&path) else {
            return false;
        };
        match file.try_lock() {
            Ok(()) => {
                let _ = file.unlock();
                false
            }
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(_)) => false,
        }
    }
}

impl Drop for DaemonLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub pinned: bool,
}

fn default_max_entries() -> usize {
    100
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ClipboardHistory {
    pub entries: Vec<ClipboardEntry>,
    #[serde(default = "default_max_entries")]
    max_entries: usize,
}

impl ClipboardHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_entries,
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::new(default_max_entries()));
        }
        let data = fs::read_to_string(path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        serde_json::from_str(&data).with_context(|| "Failed to parse clipboard history")
    }

    /// Run a locked load-modify-save transaction against the history file.
    pub fn transact<T>(path: &Path, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<(T, Self)> {
        let _lock = HistoryLock::acquire(path)?;
        let mut history = Self::load(path)?;
        let result = f(&mut history)?;
        history.save(path)?;
        Ok((result, history))
    }

    /// Atomic private save: write a unique temp file, then rename over the target.
    fn save(&self, path: &Path) -> Result<()> {
        let data = serde_json::to_string_pretty(self)
            .with_context(|| "Failed to serialize clipboard history")?;
        write_private_file(path, data.as_bytes())
    }

    pub fn set_max_entries(&mut self, max_entries: usize) {
        self.max_entries = max_entries.max(1);
        self.trim();
    }

    pub fn add_entry(&mut self, content: String) -> bool {
        if content.trim().is_empty() {
            return false;
        }
        // Re-copying an existing entry bumps it to the newest position.
        match self.entries.iter().position(|e| e.content == content) {
            Some(pos) => {
                let mut entry = self.entries.remove(pos);
                entry.timestamp = Utc::now();
                self.entries.push(entry);
            }
            None => {
                let id = self.entries.iter().map(|e| e.id).max().unwrap_or(0) + 1;
                self.entries.push(ClipboardEntry {
                    id,
                    content,
                    timestamp: Utc::now(),
                    pinned: false,
                });
            }
        }
        self.trim();
        true
    }

    /// Move an existing entry to the newest position without changing its content.
    pub fn bump(&mut self, id: u64) -> bool {
        match self.entries.iter().position(|e| e.id == id) {
            Some(pos) => {
                let mut entry = self.entries.remove(pos);
                entry.timestamp = Utc::now();
                self.entries.push(entry);
                true
            }
            None => false,
        }
    }

    /// Drop the oldest unpinned entries until the unpinned count fits the limit.
    fn trim(&mut self) {
        let mut excess = self
            .entries
            .iter()
            .filter(|e| !e.pinned)
            .count()
            .saturating_sub(self.max_entries);
        if excess == 0 {
            return;
        }
        self.entries.retain(|e| {
            let drop = !e.pinned && excess > 0;
            if drop {
                excess -= 1;
            }
            !drop
        });
    }

    pub fn get_entry(&self, id: u64) -> Option<&ClipboardEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn delete_entry(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() < before
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        entry.pinned = !entry.pinned;
        self.trim();
        true
    }

    pub fn clear(&mut self) {
        self.entries.retain(|e| e.pinned);
    }

    pub fn list(&self) -> &[ClipboardEntry] {
        &self.entries
    }

    pub fn search(&self, query: &str) -> Vec<&ClipboardEntry> {
        let q = query.to_lowercase();
        self.entries
            .iter()
            .filter(|e| e.content.to_lowercase().contains(&q))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn temp_history_path(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "clipstash-storage-test-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("history.json");
        (dir, path)
    }

    #[test]
    fn test_save_and_load_round_trip() {
        let (dir, path) = temp_history_path("roundtrip");
        let mut h = ClipboardHistory::new(10);
        h.add_entry("saved text".into());
        h.save(&path).unwrap();

        let loaded = ClipboardHistory::load(&path).unwrap();
        assert_eq!(loaded.list().len(), 1);
        assert_eq!(loaded.list()[0].content, "saved text");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_transact_serializes_concurrent_updates() {
        let (dir, path) = temp_history_path("concurrent");
        let barrier = Arc::new(Barrier::new(2));
        let mut handles = Vec::new();
        for worker in 0..2 {
            let path = path.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                for i in 0..10 {
                    ClipboardHistory::transact(&path, |history| {
                        assert!(history.add_entry(format!("w{worker}-{i}")));
                        Ok(())
                    })
                    .unwrap();
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }

        let history = ClipboardHistory::load(&path).unwrap();
        assert_eq!(history.list().len(), 20);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_add_and_delete_entry() {
        let mut h = ClipboardHistory::new(10);
        h.add_entry("one".into());
        h.add_entry("two".into());
        assert_eq!(h.list().len(), 2);
        let id = h.list()[0].id;
        assert!(h.delete_entry(id));
        assert_eq!(h.list().len(), 1);
        assert!(h.get_entry(id).is_none());
    }

    #[test]
    fn test_toggle_pin() {
        let mut h = ClipboardHistory::new(10);
        h.add_entry("pinned".into());
        let id = h.list()[0].id;
        assert!(!h.list()[0].pinned);
        assert!(h.toggle_pin(id));
        assert!(h.list()[0].pinned);
        assert!(h.toggle_pin(id));
        assert!(!h.list()[0].pinned);
    }

    #[test]
    fn test_deduplication_bumps_to_newest() {
        let mut h = ClipboardHistory::new(10);
        h.add_entry("A".into());
        h.add_entry("B".into());
        h.add_entry("A".into());
        assert_eq!(h.list().len(), 2);
        assert_eq!(h.list()[1].content, "A");
        assert_eq!(h.list()[0].content, "B");
    }

    #[test]
    fn test_limit_keeps_pinned() {
        let mut h = ClipboardHistory::new(2);
        h.add_entry("a".into());
        h.add_entry("b".into());
        h.add_entry("c".into());
        assert_eq!(h.list().len(), 2);
        assert_eq!(h.list()[1].content, "c");

        let pinned_id = h.list()[0].id;
        h.toggle_pin(pinned_id);
        h.add_entry("d".into());
        h.add_entry("e".into());
        assert_eq!(h.list().iter().filter(|e| e.pinned).count(), 1);
        assert!(h.list().iter().filter(|e| !e.pinned).count() <= 2);
    }

    #[test]
    fn test_bump_moves_entry_to_newest() {
        let mut h = ClipboardHistory::new(10);
        h.add_entry("first".into());
        h.add_entry("second".into());
        let id = h.list()[0].id;
        assert!(h.bump(id));
        assert_eq!(h.list()[1].content, "first");
    }

    #[test]
    fn test_daemon_lock_excludes_second_owner() {
        let (dir, path) = temp_history_path("daemon-lock");
        let lock = DaemonLock::acquire(&path).unwrap();
        assert!(DaemonLock::is_running(&path));
        assert!(DaemonLock::acquire(&path).is_err());
        drop(lock);
        assert!(!DaemonLock::is_running(&path));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn test_pause_flag_round_trip() {
        let (dir, path) = temp_history_path("pause-flag");
        assert!(!is_paused(&path));
        set_paused(&path, true).unwrap();
        assert!(is_paused(&path));
        set_paused(&path, false).unwrap();
        assert!(!is_paused(&path));
        // Clearing when already unpaused is a no-op.
        set_paused(&path, false).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }
}
