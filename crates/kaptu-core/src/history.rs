use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::CaptureMode;
use crate::{KaptuError, Result};

/// Durable capture metadata stored in `~/.local/share/kaptu/history/index.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryRecord {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub width: u32,
    pub height: u32,
    pub mode: CaptureMode,
    pub copied: bool,
    pub saved_path: Option<String>,
    pub filename: String,
    /// Frame key served via `kaptu://frame/{frame_key}`.
    pub frame_key: String,
}

/// Persistent local capture history store backing Quick Access and the 3×3 Capture Gallery.
pub struct HistoryStore {
    root_dir: PathBuf,
    records: RwLock<Vec<HistoryRecord>>,
}

impl HistoryStore {
    /// Resolve default history directory (`~/.local/share/kaptu/history`).
    pub fn default_dir() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("kaptu")
            .join("history")
    }

    pub fn open_default() -> Result<Self> {
        Self::open_at(Self::default_dir())
    }

    pub fn open_at(root_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root_dir)?;
        let store = Self {
            root_dir,
            records: RwLock::new(Vec::new()),
        };
        store.refresh()?;
        Ok(store)
    }

    fn index_path(&self) -> PathBuf {
        self.root_dir.join("index.json")
    }

    fn image_path_for(&self, filename: &str) -> PathBuf {
        self.root_dir.join(filename)
    }

    /// Reload history records from disk, pruning entries whose image files were deleted externally.
    pub fn refresh(&self) -> Result<Vec<HistoryRecord>> {
        let index_path = self.index_path();
        let mut loaded: Vec<HistoryRecord> = if index_path.exists() {
            let raw = fs::read_to_string(&index_path)?;
            serde_json::from_str(&raw).unwrap_or_default()
        } else {
            Vec::new()
        };

        loaded.retain(|rec| self.image_path_for(&rec.filename).exists());
        loaded.sort_by_key(|rec| std::cmp::Reverse(rec.created_at_unix_ms));

        if let Ok(mut guard) = self.records.write() {
            *guard = loaded.clone();
        }
        Ok(loaded)
    }

    fn persist_index(&self, records: &[HistoryRecord]) -> Result<()> {
        fs::create_dir_all(&self.root_dir)?;
        let json = serde_json::to_string_pretty(records)
            .map_err(|err| KaptuError::Io(std::io::Error::other(err.to_string())))?;
        fs::write(self.index_path(), json)?;
        Ok(())
    }

    pub fn list(&self) -> Vec<HistoryRecord> {
        self.records
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn get(&self, id: Uuid) -> Option<HistoryRecord> {
        self.records
            .read()
            .ok()
            .and_then(|guard| guard.iter().find(|rec| rec.id == id).cloned())
    }

    pub fn read_png(&self, id: Uuid) -> Result<Option<Vec<u8>>> {
        let Some(rec) = self.get(id) else {
            return Ok(None);
        };
        let path = self.image_path_for(&rec.filename);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(fs::read(path)?))
    }

    pub fn read_png_by_frame_key(&self, frame_key: &str) -> Result<Option<Vec<u8>>> {
        let rec = self
            .records
            .read()
            .ok()
            .and_then(|guard| guard.iter().find(|r| r.frame_key == frame_key).cloned());
        let Some(rec) = rec else {
            return Ok(None);
        };
        let path = self.image_path_for(&rec.filename);
        if !path.exists() {
            return Ok(None);
        }
        Ok(Some(fs::read(path)?))
    }

    /// Persist a new PNG capture into history and enforce `max_entries`.
    #[allow(clippy::too_many_arguments)]
    pub fn push_png(
        &self,
        width: u32,
        height: u32,
        mode: CaptureMode,
        png_bytes: &[u8],
        copied: bool,
        saved_path: Option<String>,
        max_entries: usize,
    ) -> Result<HistoryRecord> {
        fs::create_dir_all(&self.root_dir)?;
        let id = Uuid::new_v4();
        let filename = format!("{}.png", id.simple());
        let frame_key = format!("hist-{}", id.simple());
        fs::write(self.image_path_for(&filename), png_bytes)?;

        let record = HistoryRecord {
            id,
            created_at_unix_ms: Utc::now().timestamp_millis(),
            width,
            height,
            mode,
            copied,
            saved_path,
            filename,
            frame_key,
        };

        let mut guard = self
            .records
            .write()
            .map_err(|_| KaptuError::Io(std::io::Error::other("history lock poisoned")))?;
        guard.insert(0, record.clone());

        let cap = max_entries.max(1);
        while guard.len() > cap {
            if let Some(evicted) = guard.pop() {
                let _ = fs::remove_file(self.image_path_for(&evicted.filename));
            }
        }
        self.persist_index(&guard)?;
        Ok(record)
    }

    pub fn mark_copied(&self, id: Uuid) -> Result<()> {
        let mut guard = self
            .records
            .write()
            .map_err(|_| KaptuError::Io(std::io::Error::other("history lock poisoned")))?;
        if let Some(rec) = guard.iter_mut().find(|r| r.id == id) {
            rec.copied = true;
            self.persist_index(&guard)?;
        }
        Ok(())
    }

    pub fn set_saved_path(&self, id: Uuid, saved_path: String) -> Result<()> {
        let mut guard = self
            .records
            .write()
            .map_err(|_| KaptuError::Io(std::io::Error::other("history lock poisoned")))?;
        if let Some(rec) = guard.iter_mut().find(|r| r.id == id) {
            rec.saved_path = Some(saved_path);
            self.persist_index(&guard)?;
        }
        Ok(())
    }

    pub fn delete(&self, ids: &[Uuid]) -> Result<Vec<HistoryRecord>> {
        let mut guard = self
            .records
            .write()
            .map_err(|_| KaptuError::Io(std::io::Error::other("history lock poisoned")))?;
        let mut removed = Vec::new();
        guard.retain(|rec| {
            if ids.contains(&rec.id) {
                let _ = fs::remove_file(self.image_path_for(&rec.filename));
                removed.push(rec.clone());
                false
            } else {
                true
            }
        });
        self.persist_index(&guard)?;
        Ok(removed)
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_store_persists_refreshes_and_caps_entries() {
        let dir = std::env::temp_dir().join(format!("kaptu-hist-{}", Uuid::new_v4()));
        let store = HistoryStore::open_at(dir.clone()).unwrap();

        let png = b"\x89PNG\r\n\x1a\nfake";
        let r1 = store
            .push_png(100, 80, CaptureMode::Area, png, true, None, 2)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let r2 = store
            .push_png(200, 120, CaptureMode::Window, png, false, None, 2)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let r3 = store
            .push_png(300, 160, CaptureMode::Fullscreen, png, true, None, 2)
            .unwrap();

        let listed = store.list();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].id, r3.id);
        assert_eq!(listed[1].id, r2.id);
        assert!(store.read_png(r1.id).unwrap().is_none());
        assert_eq!(
            store.read_png(r3.id).unwrap().as_deref(),
            Some(png.as_slice())
        );

        // Reopen from disk and confirm persistence.
        let reopened = HistoryStore::open_at(dir.clone()).unwrap();
        assert_eq!(reopened.list().len(), 2);
        assert_eq!(reopened.list()[0].id, r3.id);

        let _ = fs::remove_dir_all(&dir);
    }
}
