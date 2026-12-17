//! Linux / Omarchy (Hyprland + Wayland) platform backend for Kaptu.
//!
//! Milestone 0 provides compilable trait stubs; Milestone 1 fills in `libwayshot`,
//! Hyprland IPC socket window geometry, `gtk-layer-shell`, and `wl-clipboard-rs`.

mod capture;
mod clipboard;
mod input;
mod ocr;
mod overlay;
mod window;

use std::sync::Arc;

use kaptu_core::PlatformServices;

pub use capture::WayshotCaptureBackend;
pub use clipboard::WaylandClipboardBackend;
pub use input::LinuxEvdevInputMonitor;
pub use ocr::LinuxOcrBackend;
pub use overlay::LayerShellOverlaySurface;
pub use window::HyprlandWindowLocator;

/// Assemble the Linux/Omarchy platform services.
pub fn create_platform_services() -> PlatformServices {
    PlatformServices {
        capture: Arc::new(WayshotCaptureBackend),
        windows: Arc::new(HyprlandWindowLocator),
        overlay: Arc::new(LayerShellOverlaySurface),
        clipboard: Arc::new(WaylandClipboardBackend),
        ocr: Arc::new(LinuxOcrBackend),
        input: Arc::new(LinuxEvdevInputMonitor),
    }
}
