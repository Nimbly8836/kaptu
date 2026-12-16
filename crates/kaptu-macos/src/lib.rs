//! macOS platform backend for Kaptu.
//!
//! Uses Apache-2.0 `xcap` (CoreGraphics / ScreenCaptureKit) for capture & window
//! enumeration, and MIT/Apache-2.0 `arboard` (`NSPasteboard`) for clipboard.

use std::sync::Arc;

use kaptu_core::{
    CaptureBackend, CapturedFrame, ClipboardBackend, DisplayFrameMeta, KaptuError, OcrBackend,
    OcrResult, OverlayHandle, OverlaySurface, PlatformServices, Result, WindowInfo, WindowLocator,
};

#[derive(Debug, Default)]
pub struct MacOsCaptureBackend;

#[cfg(target_os = "macos")]
impl MacOsCaptureBackend {
    fn monitor_to_meta(
        monitor: &xcap::Monitor,
        override_physical: Option<(u32, u32)>,
    ) -> Result<DisplayFrameMeta> {
        let id = monitor
            .id()
            .map_err(|e| KaptuError::Capture(e.to_string()))?
            .to_string();
        let name = monitor.name().unwrap_or_else(|_| format!("Display {id}"));
        let x = monitor.x().unwrap_or(0) as f64;
        let y = monitor.y().unwrap_or(0) as f64;
        let scale = f64::from(monitor.scale_factor().unwrap_or(1.0)).max(0.1);
        let is_primary = monitor.is_primary().unwrap_or(false);
        let logical_w = monitor.width().unwrap_or(0) as f64;
        let logical_h = monitor.height().unwrap_or(0) as f64;

        let (physical_width, physical_height) = override_physical.unwrap_or_else(|| {
            (
                (logical_w * scale).round() as u32,
                (logical_h * scale).round() as u32,
            )
        });

        let final_logical_w = if logical_w > 0.0 {
            logical_w
        } else {
            (physical_width as f64) / scale
        };
        let final_logical_h = if logical_h > 0.0 {
            logical_h
        } else {
            (physical_height as f64) / scale
        };

        Ok(DisplayFrameMeta {
            id,
            name,
            logical_x: x,
            logical_y: y,
            logical_width: final_logical_w,
            logical_height: final_logical_h,
            physical_width,
            physical_height,
            scale_factor: (physical_width as f64 / final_logical_w.max(1.0)).max(0.1),
            is_primary,
        })
    }
}

#[cfg(target_os = "macos")]
impl CaptureBackend for MacOsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        monitors
            .iter()
            .map(|m| Self::monitor_to_meta(m, None))
            .collect()
    }

    fn capture_display(&self, display_id: &str) -> Result<CapturedFrame> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        let monitor = monitors
            .into_iter()
            .find(|m| m.id().map(|id| id.to_string()).ok().as_deref() == Some(display_id))
            .ok_or_else(|| {
                KaptuError::Capture(format!("macOS display '{display_id}' not found"))
            })?;
        let img = monitor
            .capture_image()
            .map_err(|e| KaptuError::Capture(e.to_string()))?;
        let (w, h) = img.dimensions();
        let meta = Self::monitor_to_meta(&monitor, Some((w, h)))?;
        CapturedFrame::new(meta, img.into_raw())
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        let mut frames = Vec::with_capacity(monitors.len());
        for monitor in monitors {
            let img = monitor
                .capture_image()
                .map_err(|e| KaptuError::Capture(e.to_string()))?;
            let (w, h) = img.dimensions();
            let meta = Self::monitor_to_meta(&monitor, Some((w, h)))?;
            frames.push(CapturedFrame::new(meta, img.into_raw())?);
        }
        Ok(frames)
    }
}

#[cfg(not(target_os = "macos"))]
impl CaptureBackend for MacOsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsWindowLocator;

#[cfg(target_os = "macos")]
impl WindowLocator for MacOsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        let raw_windows =
            xcap::Window::all().map_err(|e| KaptuError::WindowLocator(e.to_string()))?;
        let mut out = Vec::new();
        for win in raw_windows {
            if win.is_minimized().unwrap_or(false) {
                continue;
            }
            let width = win.width().unwrap_or(0) as f64;
            let height = win.height().unwrap_or(0) as f64;
            if width <= 1.0 || height <= 1.0 {
                continue;
            }
            let title = win.title().unwrap_or_default();
            let app_id = win.app_name().unwrap_or_default();
            if title == "Kaptu Overlay" || title == "Kaptu Quick Access" || title == "Kaptu Gallery"
            {
                continue;
            }
            let display_id = win
                .current_monitor()
                .ok()
                .and_then(|m| m.id().ok())
                .map(|id| id.to_string());
            out.push(WindowInfo {
                id: win.id().unwrap_or(0).to_string(),
                title,
                app_id,
                rect: kaptu_core::NormalizedRect {
                    x: win.x().unwrap_or(0) as f64,
                    y: win.y().unwrap_or(0) as f64,
                    width,
                    height,
                },
                display_id,
                z_order: win.z().unwrap_or(0),
                is_focused: win.is_focused().unwrap_or(false),
            });
        }
        out.sort_by_key(|w| std::cmp::Reverse(w.z_order));
        Ok(out)
    }
}

#[cfg(not(target_os = "macos"))]
impl WindowLocator for MacOsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(KaptuError::NotImplemented(
            "MacOsWindowLocator is macOS-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsOverlaySurface;

impl OverlaySurface for MacOsOverlaySurface {
    fn configure_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }

    fn show_overlay(&self, _handle: &OverlayHandle, _display: &DisplayFrameMeta) -> Result<()> {
        Ok(())
    }

    fn hide_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MacOsClipboardBackend;

#[cfg(target_os = "macos")]
impl ClipboardBackend for MacOsClipboardBackend {
    fn write_png(&self, png_bytes: &[u8]) -> Result<()> {
        let img = image::load_from_memory(png_bytes)
            .map_err(|e| KaptuError::Clipboard(e.to_string()))?
            .to_rgba8();
        let (w, h) = img.dimensions();
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        clipboard
            .set_image(arboard::ImageData {
                width: w as usize,
                height: h as usize,
                bytes: std::borrow::Cow::Owned(img.into_raw()),
            })
            .map_err(|e| KaptuError::Clipboard(e.to_string()))
    }

    fn write_text(&self, text: &str) -> Result<()> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| KaptuError::Clipboard(e.to_string()))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        match clipboard.get_image() {
            Ok(data) => {
                let png = kaptu_core::render::encode_rgba_to_png(
                    data.width as u32,
                    data.height as u32,
                    data.bytes.as_ref(),
                )?;
                Ok(Some(png))
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(err.to_string())),
        }
    }

    fn read_text(&self) -> Result<Option<String>> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        match clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(err.to_string())),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl ClipboardBackend for MacOsClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsOcrBackend;

impl OcrBackend for MacOsOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(KaptuError::NotImplemented(
            "kaptu-macos: Apple Vision OCR (Milestone 4)",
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
