//! macOS platform backend for Kaptu.
//!
//! Milestone 0 provides compilable trait stubs; Milestone 5 fills in ScreenCaptureKit,
//! CGWindowList, NSPanel overlay placement, NSPasteboard, and Apple Vision OCR.

use std::sync::Arc;

use kaptu_core::{
    CaptureBackend, CapturedFrame, ClipboardBackend, DisplayFrameMeta, KaptuError, OcrBackend,
    OcrResult, OverlayHandle, OverlaySurface, PlatformServices, Result, WindowInfo, WindowLocator,
};

#[derive(Debug, Default)]
pub struct MacOsCaptureBackend;

impl CaptureBackend for MacOsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsCaptureBackend::list_displays (Milestone 5)",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsCaptureBackend::capture_display (Milestone 5)",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsCaptureBackend::capture_all (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsWindowLocator;

impl WindowLocator for MacOsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsWindowLocator::list_visible_windows (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsOverlaySurface;

impl OverlaySurface for MacOsOverlaySurface {
    fn configure_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsOverlaySurface::configure_overlay (Milestone 5)",
        ))
    }

    fn show_overlay(&self, _handle: &OverlayHandle, _display: &DisplayFrameMeta) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsOverlaySurface::show_overlay (Milestone 5)",
        ))
    }

    fn hide_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsOverlaySurface::hide_overlay (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsClipboardBackend;

impl ClipboardBackend for MacOsClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsClipboardBackend::write_png (Milestone 5)",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsClipboardBackend::write_text (Milestone 5)",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsClipboardBackend::read_png (Milestone 5)",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsClipboardBackend::read_text (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsOcrBackend;

impl OcrBackend for MacOsOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: MacOsOcrBackend::recognize_rgba (Milestone 5)",
        ))
    }
}

/// Assemble the 5 macOS platform services.
pub fn create_platform_services() -> PlatformServices {
    PlatformServices {
        capture: Arc::new(MacOsCaptureBackend),
        windows: Arc::new(MacOsWindowLocator),
        overlay: Arc::new(MacOsOverlaySurface),
        clipboard: Arc::new(MacOsClipboardBackend),
        ocr: Arc::new(MacOsOcrBackend),
    }
}
