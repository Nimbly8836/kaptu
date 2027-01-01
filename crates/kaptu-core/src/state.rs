use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::geometry::{DisplayFrameMeta, NormalizedRect, WindowInfo};
use crate::history::HistoryMediaType;
use crate::input::InputMonitor;
use crate::traits::{CaptureBackend, ClipboardBackend, OcrBackend, OverlaySurface, WindowLocator};

/// Active capture interaction mode shown in the All-in-One overlay HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    #[default]
    AllInOne,
    Area,
    Window,
    Fullscreen,
    Scrolling,
    Record,
    Ocr,
}

/// Snapshot of an active overlay capture session exposed to the frontend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CaptureSession {
    pub session_id: Uuid,
    pub mode: CaptureMode,
    pub display: DisplayFrameMeta,
    pub windows: Vec<WindowInfo>,
    pub last_selection: Option<NormalizedRect>,
    /// When `false`, the overlay stays transparent over the live desktop (CleanShot X default);
    /// when `true`, a frozen frame is available at `kaptu://frame/{session_id}`.
    pub frozen: bool,
}

/// Persisted lightweight local history entry for Quick Access & History browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub width: u32,
    pub height: u32,
    pub image_path: PathBuf,
    pub mode: CaptureMode,
}

/// Metadata for a single card in the Quick Access floating preview stack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuickAccessItem {
    pub id: Uuid,
    pub created_at_unix_ms: i64,
    pub width: u32,
    pub height: u32,
    pub copied: bool,
    pub saved_path: Option<String>,
    /// Key inside `FrameStore`, served via `kaptu://frame/{frame_key}`.
    pub frame_key: String,
    #[serde(default)]
    pub media_type: HistoryMediaType,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub media_path: Option<String>,
}

/// Container assembling the OS-specific trait implementations for runtime injection.
#[derive(Clone)]
pub struct PlatformServices {
    pub capture: Arc<dyn CaptureBackend>,
    pub windows: Arc<dyn WindowLocator>,
    pub overlay: Arc<dyn OverlaySurface>,
    pub clipboard: Arc<dyn ClipboardBackend>,
    pub ocr: Arc<dyn OcrBackend>,
    pub input: Arc<dyn InputMonitor>,
}
