//! OS-agnostic core contracts, state, configuration, and rendering primitives for Kaptu.

pub mod action;
pub mod config;
pub mod error;
pub mod geometry;
pub mod history;
pub mod input;
pub mod ocr;
pub mod pack;
pub mod recording;
pub mod render;
pub mod scene;
pub mod scroll;
pub mod state;
pub mod traits;

pub use action::Action;
pub use config::{KaptuConfig, KeystrokeDisplayMode, OcrConfig, OcrEngineMode, ScreenCorner};
pub use error::{KaptuError, Result};
pub use geometry::{
    CapturedFrame, DisplayFrameMeta, LogicalPoint, LogicalSize, NormalizedRect, PhysicalRect,
    WindowInfo,
};
pub use history::{HistoryMediaType, HistoryRecord, HistoryStore};
pub use input::{InputEvent, InputMonitor, InputMonitorGuard, MouseButton, NoopInputGuard};
pub use ocr::{
    OcrLine, OcrResult, OcrWord, parse_http_ocr_json, parse_tesseract_tsv, reflow_ocr_lines,
};
pub use recording::{
    GifStreamWriter, RecordingCompleteResult, RecordingFormat, RecordingProgress, RecordingSpec,
    compute_scaled_dimensions,
};
pub use scene::{
    AnnotationItem, AnnotationScene, AnnotationTool, AspectRatioPreset, BackgroundFill,
    BackgroundSpec, ExportFormat, ExportSpec, RgbaColor,
};
pub use scroll::{ScrollStitchOutcome, ScrollStitcher};
pub use state::{CaptureMode, CaptureSession, HistoryEntry, PlatformServices, QuickAccessItem};
pub use traits::{
    CaptureBackend, ClipboardBackend, OcrBackend, OverlayHandle, OverlaySurface, WindowLocator,
};
