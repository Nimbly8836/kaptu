use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use chrono::Utc;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::state::CaptureMode;
use crate::{KaptuError, Result};

const THUMB_MAX_WIDTH: u32 = 480;
const THUMB_MAX_HEIGHT: u32 = 540;

/// Downscale an already-decoded RGBA8 capture directly into a compact JPEG thumbnail
/// (zero PNG re-decode overhead!). Returns `None` if dimensions are invalid.
pub fn encode_rgba_preview_thumbnail(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    max_w: u32,
    max_h: u32,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_raw(width, height, rgba)?);
    let cropped = if height > width.saturating_mul(3) {
        let band_h = width.saturating_mul(3).min(height);
        img.crop_imm(0, 0, width, band_h)
    } else {
        img
    };
    let (cw, ch) = (cropped.width(), cropped.height());
    let scale = (f64::from(max_w) / f64::from(cw))
        .min(f64::from(max_h) / f64::from(ch))
        .min(1.0);
    let tw = ((f64::from(cw) * scale).round() as u32).max(1);
    let th = ((f64::from(ch) * scale).round() as u32).max(1);
    let resized = if tw < cw || th < ch {
        cropped.resize_exact(tw, th, FilterType::Triangle)
    } else {
        cropped
    };
    let rgb = resized.to_rgb8();
    let mut out = Cursor::new(Vec::with_capacity(24 * 1024));
    let mut enc = JpegEncoder::new_with_quality(&mut out, 84);
    enc.encode(rgb.as_raw(), tw, th, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out.into_inner())
}

/// Downscale a large PNG screenshot into a compact JPEG thumbnail (max `max_w × max_h`) for
/// 3×3 Gallery grid cards and Quick Access corner previews, avoiding decoding 33 MB 4K bitmaps
/// inside WebViews. Returns original bytes when the source is already small.
pub fn encode_preview_thumbnail(
    png_bytes: &[u8],
    max_w: u32,
    max_h: u32,
) -> Option<(Vec<u8>, &'static str)> {
    let img = image::load_from_memory(png_bytes).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 {
        return None;
    }
    if w <= max_w && h <= max_h && png_bytes.len() <= 160 * 1024 {
        return Some((png_bytes.to_vec(), "image/png"));
    }

    // For ultra-tall scrolling captures (e.g. 1200×12000), crop the top preview band before
    // resizing so thumbnail generation stays fast and legible.
    let cropped = if h > w.saturating_mul(3) {
        let band_h = w.saturating_mul(3).min(h);
        img.crop_imm(0, 0, w, band_h)
    } else {
        img
    };

    let (cw, ch) = (cropped.width(), cropped.height());
    let scale = (f64::from(max_w) / f64::from(cw))
        .min(f64::from(max_h) / f64::from(ch))
        .min(1.0);
    let tw = ((f64::from(cw) * scale).round() as u32).max(1);
    let th = ((f64::from(ch) * scale).round() as u32).max(1);

    let resized = if tw < cw || th < ch {
        cropped.resize_exact(tw, th, FilterType::Triangle)
    } else {
        cropped
    };
    let rgb = resized.to_rgb8();
    let mut out = Cursor::new(Vec::with_capacity(24 * 1024));
    let mut enc = JpegEncoder::new_with_quality(&mut out, 84);
    enc.encode(rgb.as_raw(), tw, th, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some((out.into_inner(), "image/jpeg"))
}

/// Media type stored inside the local Capture Gallery history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HistoryMediaType {
    #[default]
    Image,
    Video,
    Gif,
}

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
    /// Thumbnail / image file name inside the history folder (always PNG for fast 3×3 grid load).
    pub filename: String,
    /// Frame key served via `kaptu://frame/{frame_key}` (thumbnail) and `kaptu://media/{frame_key}`.
    pub frame_key: String,
    #[serde(default)]
    pub media_type: HistoryMediaType,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub media_path: Option<String>,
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

    fn thumb_path_for(&self, id: Uuid) -> PathBuf {
        self.root_dir
            .join("thumbs")
            .join(format!("{}.jpg", id.simple()))
    }

    /// Pre-compute and cache a lightweight 480×540 JPEG thumbnail directly from in-memory RGBA8
    /// pixels so Quick Access & 3×3 Gallery never have to re-decode a 4K PNG from disk.
    pub fn write_thumbnail_from_rgba(&self, id: Uuid, width: u32, height: u32, rgba: Vec<u8>) {
        if let Some(thumb_bytes) =
            encode_rgba_preview_thumbnail(width, height, rgba, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT)
        {
            let thumb_path = self.thumb_path_for(id);
            if let Some(parent) = thumb_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let _ = fs::write(&thumb_path, &thumb_bytes);
        }
    }

    /// Return a lightweight disk-cached preview thumbnail (max 480×540 JPEG) for `frame_key`,
    /// lazily generating it once on first request so Gallery & Quick Access never decode 4K PNGs.
    pub fn read_or_generate_thumb_by_frame_key(
        &self,
        frame_key: &str,
    ) -> Result<Option<(Vec<u8>, &'static str)>> {
        let rec = self
            .records
            .read()
            .ok()
            .and_then(|guard| guard.iter().find(|r| r.frame_key == frame_key).cloned());
        let Some(rec) = rec else {
            return Ok(None);
        };

        let thumb_path = self.thumb_path_for(rec.id);
        if thumb_path.exists()
            && let Ok(bytes) = fs::read(&thumb_path)
            && !bytes.is_empty()
        {
            return Ok(Some((bytes, "image/jpeg")));
        }

        let src_path = self.image_path_for(&rec.filename);
        if !src_path.exists() {
            return Ok(None);
        }
        let png_bytes = fs::read(&src_path)?;
        if let Some((thumb_bytes, mime)) =
            encode_preview_thumbnail(&png_bytes, THUMB_MAX_WIDTH, THUMB_MAX_HEIGHT)
        {
            if mime == "image/jpeg" {
                if let Some(parent) = thumb_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(&thumb_path, &thumb_bytes);
            }
            return Ok(Some((thumb_bytes, mime)));
        }
        Ok(Some((png_bytes, "image/png")))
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

        loaded.retain(|rec| {
            if !self.image_path_for(&rec.filename).exists() {
                return false;
            }
            if let Some(media) = &rec.media_path
                && !Path::new(media).exists()
            {
                return false;
            }
            true
        });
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

    /// Resolve the backing recording file path and MIME type for `kaptu://media/{frame_key}`.
    pub fn media_file_by_frame_key(&self, frame_key: &str) -> Option<(PathBuf, &'static str)> {
        let rec = self
            .records
            .read()
            .ok()
            .and_then(|guard| guard.iter().find(|r| r.frame_key == frame_key).cloned())?;
        let path_str = rec.media_path.as_deref().or(rec.saved_path.as_deref())?;
        let path = PathBuf::from(path_str);
        if !path.is_file() {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let mime = match ext.as_str() {
            "mp4" | "m4v" => "video/mp4",
            "mov" => "video/quicktime",
            "webm" => "video/webm",
            "gif" => "image/gif",
            _ => match rec.media_type {
                HistoryMediaType::Video => "video/mp4",
                HistoryMediaType::Gif => "image/gif",
                HistoryMediaType::Image => "image/png",
            },
        };
        Some((path, mime))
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
            media_type: HistoryMediaType::Image,
            duration_ms: None,
            media_path: None,
        };

        self.insert_record(record, max_entries)
    }

    /// Persist a completed screen recording (MP4/MOV or GIF) with its PNG poster thumbnail
    /// into local history so it appears directly in the 3×3 Capture Gallery.
    #[allow(clippy::too_many_arguments)]
    pub fn push_recording(
        &self,
        width: u32,
        height: u32,
        media_type: HistoryMediaType,
        duration_ms: u64,
        media_path: String,
        poster_png_bytes: &[u8],
        copied: bool,
        max_entries: usize,
    ) -> Result<HistoryRecord> {
        fs::create_dir_all(&self.root_dir)?;
        let id = Uuid::new_v4();
        let filename = format!("{}.png", id.simple());
        let frame_key = format!("hist-{}", id.simple());
        fs::write(self.image_path_for(&filename), poster_png_bytes)?;

        let record = HistoryRecord {
            id,
            created_at_unix_ms: Utc::now().timestamp_millis(),
            width,
            height,
            mode: CaptureMode::AllInOne,
            copied,
            saved_path: Some(media_path.clone()),
            filename,
            frame_key,
            media_type,
            duration_ms: Some(duration_ms),
            media_path: Some(media_path),
        };

        self.insert_record(record, max_entries)
    }

    fn insert_record(&self, record: HistoryRecord, max_entries: usize) -> Result<HistoryRecord> {
        let mut guard = self
            .records
            .write()
            .map_err(|_| KaptuError::Io(std::io::Error::other("history lock poisoned")))?;
        guard.insert(0, record.clone());

        let cap = max_entries.max(1);
        while guard.len() > cap {
            if let Some(evicted) = guard.pop() {
                let _ = fs::remove_file(self.image_path_for(&evicted.filename));
                let _ = fs::remove_file(self.thumb_path_for(evicted.id));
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
                let _ = fs::remove_file(self.thumb_path_for(rec.id));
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

    #[test]
    fn history_store_persists_video_and_gif_recordings() {
        let dir = std::env::temp_dir().join(format!("kaptu-hist-rec-{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let store = HistoryStore::open_at(dir.clone()).unwrap();

        let mp4_path = dir.join("demo.mp4");
        fs::write(&mp4_path, b"ftypmp42").unwrap();
        let poster = b"\x89PNG\r\n\x1a\nposter";

        let rec = store
            .push_recording(
                1280,
                720,
                HistoryMediaType::Video,
                4200,
                mp4_path.to_string_lossy().into_owned(),
                poster,
                true,
                10,
            )
            .unwrap();

        assert_eq!(rec.media_type, HistoryMediaType::Video);
        assert_eq!(rec.duration_ms, Some(4200));
        assert_eq!(
            store.media_file_by_frame_key(&rec.frame_key),
            Some((mp4_path.clone(), "video/mp4"))
        );

        // Reopen and confirm recording survives refresh while media file exists.
        let reopened = HistoryStore::open_at(dir.clone()).unwrap();
        assert_eq!(reopened.list().len(), 1);
        assert_eq!(reopened.list()[0].media_type, HistoryMediaType::Video);
        assert_eq!(reopened.list()[0].duration_ms, Some(4200));

        // If external media file is deleted, refresh prunes the stale entry.
        fs::remove_file(&mp4_path).unwrap();
        reopened.refresh().unwrap();
        assert!(reopened.list().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_store_generates_and_caches_small_jpeg_thumbnail() {
        let dir = std::env::temp_dir().join(format!("kaptu-hist-thumb-{}", Uuid::new_v4()));
        let store = HistoryStore::open_at(dir.clone()).unwrap();

        // Build a synthetic 1200×800 PNG (exceeds 480px thumbnail width).
        let rgba = [30u8, 60, 120, 255].repeat(1200 * 800);
        let png = crate::render::encode_rgba_to_png(1200, 800, &rgba).unwrap();
        let rec = store
            .push_png(1200, 800, CaptureMode::Area, &png, true, None, 10)
            .unwrap();

        let (thumb_bytes, mime) = store
            .read_or_generate_thumb_by_frame_key(&rec.frame_key)
            .unwrap()
            .expect("thumbnail generated");
        assert_eq!(mime, "image/jpeg");
        assert!(store.thumb_path_for(rec.id).exists());

        let decoded = image::load_from_memory(&thumb_bytes).unwrap();
        assert_eq!(decoded.width(), 480);
        assert_eq!(decoded.height(), 320);

        // Deleting the record also removes its cached thumbnail file.
        store.delete(&[rec.id]).unwrap();
        assert!(!store.thumb_path_for(rec.id).exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
