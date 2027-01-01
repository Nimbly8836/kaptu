use crate::Result;
use crate::config::ScreenCorner;
use crate::geometry::{
    CapturedFrame, DisplayFrameMeta, LogicalPoint, NormalizedRect, PhysicalRect, WindowInfo,
};
pub use crate::ocr::{OcrLine, OcrResult, OcrWord};

/// Opaque native handle descriptor passed from the Tauri host to [`OverlaySurface`].
///
/// Keeping this opaque preserves zero GUI/OS crate leakage into `kaptu-core`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayHandle {
    pub window_label: String,
    /// Optional raw platform pointer (e.g., `GtkApplicationWindow*`, `NSWindow*`, `HWND`)
    /// encoded as `usize` for safe cross-boundary transport inside the same process.
    pub native_ptr: Option<usize>,
}

/// Trait 1/5: Capture raw RGBA screen frames and normalized display geometry.
pub trait CaptureBackend: Send + Sync {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>>;
    fn capture_display(&self, display_id: &str) -> Result<CapturedFrame>;
    fn capture_all(&self) -> Result<Vec<CapturedFrame>>;

    /// Capture only a logical sub-region of `display_id` (much faster for scrolling/recording
    /// on 4K/5K displays). Defaults to capturing the full display and cropping.
    fn capture_region(
        &self,
        display_id: &str,
        selection: NormalizedRect,
    ) -> Result<(PhysicalRect, Vec<u8>)> {
        let frame = self.capture_display(display_id)?;
        frame.crop_logical(selection)
    }
}

/// Trait 2/5: Enumerate visible windows in normalized logical coordinates for hover snapping.
pub trait WindowLocator: Send + Sync {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>>;

    /// Return the current global cursor position in normalized logical desktop coordinates
    /// (used to target the monitor under the pointer in multi-monitor setups).
    fn cursor_position(&self) -> Option<LogicalPoint> {
        None
    }

    /// Return the global logical rectangle of a named Wayland layer-shell surface
    /// (e.g. `"kaptu-quick-access"` on Hyprland) when standard window position APIs
    /// cannot report layer coordinates.
    fn layer_surface_rect(&self, _namespace: &str) -> Option<NormalizedRect> {
        None
    }
}

/// Trait 3/5: Configure and control full-screen overlay and floating corner panels
/// (`gtk-layer-shell` on Linux, transparent always-on-top frameless windows on macOS/Windows).
pub trait OverlaySurface: Send + Sync {
    fn configure_overlay(&self, handle: &OverlayHandle) -> Result<()>;
    fn show_overlay(&self, handle: &OverlayHandle, display: &DisplayFrameMeta) -> Result<()>;
    fn hide_overlay(&self, handle: &OverlayHandle) -> Result<()>;

    /// Display an instant (<5ms) native full-screen transition curtain (crosshair cursor +
    /// smooth subtle scrim fade-in) while a cold/reaped overlay WebView finishes booting.
    /// Default no-op on platforms without a native curtain.
    fn show_launch_curtain(&self, _display: &DisplayFrameMeta) -> Result<()> {
        Ok(())
    }

    /// Dismiss the native transition curtain immediately once the overlay WebView paints
    /// its first frame or capture is cancelled.
    fn hide_launch_curtain(&self) -> Result<()> {
        Ok(())
    }

    /// Configure a non-focus-stealing floating corner surface (e.g. Quick Access toast).
    fn configure_floating_panel(
        &self,
        _handle: &OverlayHandle,
        _corner: ScreenCorner,
        _margin_x: i32,
        _margin_y: i32,
    ) -> Result<()> {
        Ok(())
    }

    /// Reveal a floating panel or click-through HUD without activating the app or
    /// stealing keyboard/scroll focus from the user's foreground window.
    /// Returns `Ok(true)` when the OS backend handled presentation natively.
    fn show_passive_overlay(
        &self,
        _handle: &OverlayHandle,
        _display: Option<&DisplayFrameMeta>,
        _click_through: bool,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Configure and reveal a centered floating overlay panel above tiled desktop windows
    /// with exclusive keyboard focus (e.g. `gtk-layer-shell` centered `Layer::Overlay` on Linux
    /// so tiling WMs like Hyprland never split or shift the workspace).
    /// Returns `Ok(true)` when the OS backend handled presentation natively.
    fn show_centered_overlay(
        &self,
        _handle: &OverlayHandle,
        _display: Option<&DisplayFrameMeta>,
        _width: f64,
        _height: f64,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Control whether this window is excluded from OS screen capture streams
    /// (e.g. `NSWindowSharingNone` on macOS so scrolling/recording HUD bars are
    /// visible to the user but NEVER baked into captured screenshots or recordings).
    fn set_capture_excluded(&self, _handle: &OverlayHandle, _excluded: bool) -> Result<()> {
        Ok(())
    }

    /// Position and size a floating bar/panel directly in global top-left logical coordinates
    /// (bypasses `tao` multi-monitor/menu-bar offset drift on macOS via `NSWindow::setFrame_display`).
    /// Returns `Ok(true)` when the OS backend positioned the window natively.
    fn position_floating_window(
        &self,
        _handle: &OverlayHandle,
        _x: f64,
        _y: f64,
        _width: f64,
        _height: f64,
    ) -> Result<bool> {
        Ok(false)
    }

    /// Ensure a frameless application window (Editor, Gallery, Settings, Pin) remains
    /// recognizable and closable by native window managers (e.g. `yabai -m window --close`
    /// via `AXCloseButton` on macOS) without displaying native window chrome or traffic lights.
    fn configure_frameless_closable(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }

    /// Apply OS-specific native optimizations for a floating `Kaptu Pin` window (e.g.
    /// hardware-composited opaque `NSWindow` + zero-IPC AppKit drag monitor on macOS).
    fn configure_pin_window(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }

    /// Set native window opacity (`0.2..=1.0`) directly in the OS compositor when supported.
    /// Returns `Ok(true)` when applied natively.
    fn set_window_opacity(&self, _handle: &OverlayHandle, _opacity: f64) -> Result<bool> {
        Ok(false)
    }

    /// Synchronously prepare OS window-manager rules (e.g. Hyprland `float + pin`)
    /// immediately BEFORE creating/showing a `Kaptu Pin` window so it floats from frame 0.
    fn prepare_floating_pin(&self, _width: f64, _height: f64) -> Result<()> {
        Ok(())
    }

    /// Post-show verification that any newly mapped `Kaptu Pin` window is floating & pinned
    /// (recovers gracefully if a tiling WM ignored initial map rules).
    fn ensure_floating_pin(&self, _width: f64, _height: f64) -> Result<()> {
        Ok(())
    }
}

/// Trait 4/5: Read and write PNG image bytes and UTF-8 text via the native clipboard.
pub trait ClipboardBackend: Send + Sync {
    fn write_png(&self, png_bytes: &[u8]) -> Result<()>;
    fn write_text(&self, text: &str) -> Result<()>;
    fn read_png(&self) -> Result<Option<Vec<u8>>>;
    fn read_text(&self) -> Result<Option<String>>;
}

/// Trait 5/5: Extract text from a cropped RGBA8 pixel buffer.
pub trait OcrBackend: Send + Sync {
    fn recognize_rgba(&self, width: u32, height: u32, rgba: &[u8]) -> Result<OcrResult>;
}
