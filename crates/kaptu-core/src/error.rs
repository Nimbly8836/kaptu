use std::path::PathBuf;
use thiserror::Error;

/// Canonical result alias for Kaptu crates.
pub type Result<T> = std::result::Result<T, KaptuError>;

/// Top-level error enum shared across Kaptu crates.
#[derive(Debug, Error)]
pub enum KaptuError {
    #[error("operation not implemented on this platform yet: {0}")]
    NotImplemented(&'static str),

    #[error("invalid geometry or selection: {0}")]
    InvalidGeometry(String),

    #[error("capture backend error: {0}")]
    Capture(String),

    #[error("window locator error: {0}")]
    WindowLocator(String),

    #[error("overlay surface error: {0}")]
    Overlay(String),

    #[error("clipboard backend error: {0}")]
    Clipboard(String),

    #[error("OCR backend error: {0}")]
    Ocr(String),

    #[error("rendering or image encoding error: {0}")]
    Render(String),

    #[error("configuration error at {path}: {message}")]
    Config { path: PathBuf, message: String },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
