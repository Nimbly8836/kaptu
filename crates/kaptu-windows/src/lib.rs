//! Windows platform backend for Kaptu.
//!
//! Milestone 0 provides compilable trait stubs; Milestone 5 fills in Windows.Graphics.Capture,
//! EnumWindows/DWM bounds, transparent overlay placement, Win32 clipboard, and Windows.Media.Ocr.

use std::sync::Arc;

use kaptu_core::{
    CaptureBackend, CapturedFrame, ClipboardBackend, DisplayFrameMeta, KaptuError, OcrBackend,
    OcrResult, OverlayHandle, OverlaySurface, PlatformServices, Result, WindowInfo, WindowLocator,
};

#[derive(Debug, Default)]
pub struct WindowsCaptureBackend;

impl CaptureBackend for WindowsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsCaptureBackend::list_displays (Milestone 5)",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsCaptureBackend::capture_display (Milestone 5)",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsCaptureBackend::capture_all (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsWindowLocator;

impl WindowLocator for WindowsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsWindowLocator::list_visible_windows (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsOverlaySurface;

impl OverlaySurface for WindowsOverlaySurface {
    fn configure_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsOverlaySurface::configure_overlay (Milestone 5)",
        ))
    }

    fn show_overlay(&self, _handle: &OverlayHandle, _display: &DisplayFrameMeta) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsOverlaySurface::show_overlay (Milestone 5)",
        ))
    }

    fn hide_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsOverlaySurface::hide_overlay (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsClipboardBackend;

impl ClipboardBackend for WindowsClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsClipboardBackend::write_png (Milestone 5)",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsClipboardBackend::write_text (Milestone 5)",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsClipboardBackend::read_png (Milestone 5)",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsClipboardBackend::read_text (Milestone 5)",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsOcrBackend;

impl OcrBackend for WindowsOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(KaptuError::NotImplemented(
            "kaptu-windows: WindowsOcrBackend::recognize_rgba (Milestone 5)",
        ))
    }
}

/// Assemble the 5 Windows platform services.
pub fn create_platform_services() -> PlatformServices {
    PlatformServices {
        capture: Arc::new(WindowsCaptureBackend),
        windows: Arc::new(WindowsWindowLocator),
        overlay: Arc::new(WindowsOverlaySurface),
        clipboard: Arc::new(WindowsClipboardBackend),
        ocr: Arc::new(WindowsOcrBackend),
    }
}
