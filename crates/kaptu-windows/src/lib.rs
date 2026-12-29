//! Windows platform backend for Kaptu.
//!
//! Uses Apache-2.0 `xcap` (Win32 / DXGI) for screen capture & window enumeration,
//! and MIT/Apache-2.0 `arboard` for Win32 clipboard.

mod input;

use std::sync::Arc;

pub use input::WindowsInputMonitor;

use kaptu_core::{
    CaptureBackend, CapturedFrame, ClipboardBackend, DisplayFrameMeta, KaptuError, OcrBackend,
    OcrResult, OverlayHandle, OverlaySurface, PlatformServices, Result, WindowInfo, WindowLocator,
};

#[derive(Debug, Default)]
pub struct WindowsCaptureBackend;

#[cfg(target_os = "windows")]
impl WindowsCaptureBackend {
    fn monitor_to_meta(
        monitor: &xcap::Monitor,
        override_physical: Option<(u32, u32)>,
    ) -> Result<DisplayFrameMeta> {
        let id = monitor
            .id()
            .map_err(|e| KaptuError::Capture(e.to_string()))?
            .to_string();
        let name = monitor.name().unwrap_or_else(|_| format!("Display {id}"));
        let scale = f64::from(monitor.scale_factor().unwrap_or(1.0)).max(0.1);
        let is_primary = monitor.is_primary().unwrap_or(false);

        let raw_w = monitor.width().unwrap_or(0);
        let raw_h = monitor.height().unwrap_or(0);
        let (physical_width, physical_height) = override_physical.unwrap_or((raw_w, raw_h));

        let logical_x = (monitor.x().unwrap_or(0) as f64) / scale;
        let logical_y = (monitor.y().unwrap_or(0) as f64) / scale;
        let logical_width = (physical_width as f64) / scale;
        let logical_height = (physical_height as f64) / scale;

        Ok(DisplayFrameMeta {
            id,
            name,
            logical_x,
            logical_y,
            logical_width,
            logical_height,
            physical_width,
            physical_height,
            scale_factor: scale,
            is_primary,
        })
    }
}

#[cfg(target_os = "windows")]
impl CaptureBackend for WindowsCaptureBackend {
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
                KaptuError::Capture(format!("Windows display '{display_id}' not found"))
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

#[cfg(not(target_os = "windows"))]
impl CaptureBackend for WindowsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "WindowsCaptureBackend is Windows-only",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "WindowsCaptureBackend is Windows-only",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "WindowsCaptureBackend is Windows-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsWindowLocator;

#[cfg(target_os = "windows")]
impl WindowLocator for WindowsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        let raw_windows =
            xcap::Window::all().map_err(|e| KaptuError::WindowLocator(e.to_string()))?;
        let mut out = Vec::new();
        for win in raw_windows {
            if win.is_minimized().unwrap_or(false) {
                continue;
            }
            let monitor = win.current_monitor().ok();
            let scale = monitor
                .as_ref()
                .and_then(|m| m.scale_factor().ok())
                .map(f64::from)
                .unwrap_or(1.0)
                .max(0.1);
            let width = (win.width().unwrap_or(0) as f64) / scale;
            let height = (win.height().unwrap_or(0) as f64) / scale;
            if width <= 1.0 || height <= 1.0 {
                continue;
            }
            let title = win.title().unwrap_or_default();
            let app_id = win.app_name().unwrap_or_default();
            if matches!(
                title.as_str(),
                "Kaptu"
                    | "Kaptu Overlay"
                    | "Kaptu Quick Access"
                    | "Kaptu Gallery"
                    | "Kaptu Input HUD"
                    | "Kaptu Recording"
                    | "Kaptu Scrolling"
                    | "Kaptu Editor"
                    | "Kaptu Pin"
            ) {
                continue;
            }
            let display_id = monitor.and_then(|m| m.id().ok()).map(|id| id.to_string());
            out.push(WindowInfo {
                id: win.id().unwrap_or(0).to_string(),
                title,
                app_id,
                rect: kaptu_core::NormalizedRect {
                    x: (win.x().unwrap_or(0) as f64) / scale,
                    y: (win.y().unwrap_or(0) as f64) / scale,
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

#[cfg(not(target_os = "windows"))]
impl WindowLocator for WindowsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(KaptuError::NotImplemented(
            "WindowsWindowLocator is Windows-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsOverlaySurface;

impl OverlaySurface for WindowsOverlaySurface {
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
pub struct WindowsClipboardBackend;

#[cfg(target_os = "windows")]
impl ClipboardBackend for WindowsClipboardBackend {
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

#[cfg(not(target_os = "windows"))]
impl ClipboardBackend for WindowsClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "WindowsClipboardBackend is Windows-only",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "WindowsClipboardBackend is Windows-only",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "WindowsClipboardBackend is Windows-only",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "WindowsClipboardBackend is Windows-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct WindowsOcrBackend;

#[cfg(target_os = "windows")]
impl OcrBackend for WindowsOcrBackend {
    fn recognize_rgba(&self, width: u32, height: u32, rgba: &[u8]) -> Result<OcrResult> {
        use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
        use windows::Media::Ocr::OcrEngine;
        use windows::Storage::Streams::DataWriter;

        if width == 0 || height == 0 || rgba.is_empty() {
            return Err(KaptuError::Ocr(
                "cannot run OCR on an empty image".to_string(),
            ));
        }

        let writer = DataWriter::new().map_err(|e| KaptuError::Ocr(e.to_string()))?;
        writer
            .WriteBytes(rgba)
            .map_err(|e| KaptuError::Ocr(e.to_string()))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| KaptuError::Ocr(e.to_string()))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Rgba8,
            width as i32,
            height as i32,
        )
        .map_err(|e| KaptuError::Ocr(format!("SoftwareBitmap creation failed: {e}")))?;

        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| KaptuError::Ocr(format!("Windows.Media.Ocr engine unavailable: {e}")))?;

        let ocr_result = engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| KaptuError::Ocr(format!("Windows OCR start failed: {e}")))?
            .join()
            .map_err(|e| KaptuError::Ocr(format!("Windows OCR failed: {e}")))?;

        let lines_vec = ocr_result
            .Lines()
            .map_err(|e| KaptuError::Ocr(e.to_string()))?;
        let mut ocr_lines = Vec::new();
        for line in lines_vec {
            let Ok(text) = line.Text() else {
                continue;
            };
            let s = text.to_string();
            if s.trim().is_empty() {
                continue;
            }
            let mut words = Vec::new();
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            if let Ok(w_list) = line.Words() {
                for w in w_list {
                    if let (Ok(wt), Ok(br)) = (w.Text(), w.BoundingRect()) {
                        let w_str = wt.to_string();
                        let rx = f64::from(br.X);
                        let ry = f64::from(br.Y);
                        let rw = f64::from(br.Width).max(1.0);
                        let rh = f64::from(br.Height).max(1.0);
                        min_x = min_x.min(rx);
                        min_y = min_y.min(ry);
                        max_x = max_x.max(rx + rw);
                        max_y = max_y.max(ry + rh);
                        if !w_str.trim().is_empty() {
                            words.push(kaptu_core::OcrWord {
                                text: w_str.trim().to_string(),
                                rect: kaptu_core::NormalizedRect {
                                    x: rx,
                                    y: ry,
                                    width: rw,
                                    height: rh,
                                },
                            });
                        }
                    }
                }
            }
            let rect = if max_x > min_x && max_y > min_y {
                kaptu_core::NormalizedRect {
                    x: min_x,
                    y: min_y,
                    width: max_x - min_x,
                    height: max_y - min_y,
                }
            } else {
                kaptu_core::NormalizedRect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                }
            };
            ocr_lines.push(kaptu_core::OcrLine {
                text: s.trim().to_string(),
                rect,
                confidence: None,
                words,
            });
        }

        let text = kaptu_core::reflow_ocr_lines(&ocr_lines);
        Ok(OcrResult {
            text,
            language: Some("user-profile".to_string()),
            confidence: None,
            lines: ocr_lines,
        })
    }
}

#[cfg(not(target_os = "windows"))]
impl OcrBackend for WindowsOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(KaptuError::NotImplemented(
            "WindowsOcrBackend is Windows-only",
        ))
    }
}

/// Assemble the Windows platform services.
pub fn create_platform_services() -> PlatformServices {
    PlatformServices {
        capture: Arc::new(WindowsCaptureBackend),
        windows: Arc::new(WindowsWindowLocator),
        overlay: Arc::new(WindowsOverlaySurface),
        clipboard: Arc::new(WindowsClipboardBackend),
        ocr: Arc::new(WindowsOcrBackend),
        input: Arc::new(WindowsInputMonitor),
    }
}
