use kaptu_core::{DisplayFrameMeta, OverlayHandle, PlatformServices};
use serde::Serialize;
use tauri::WebviewWindow;

/// Display hint for modifier keycaps in the UI (`⌘` on macOS vs `Ctrl` elsewhere).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Each OS target constructs its own variant via `modifier_style()`.
pub enum ModifierStyle {
    Meta,
    Ctrl,
}

/// Position and size a full-screen overlay/gallery window on non-layer-shell platforms (macOS/Windows).
/// On Linux, `gtk-layer-shell` 4-edge anchoring handles sizing natively.
pub fn span_window_to_display(window: &WebviewWindow, display: &DisplayFrameMeta) {
    #[cfg(not(target_os = "linux"))]
    {
        use tauri::{LogicalPosition, LogicalSize, Position, Size};
        let _ = window.set_position(Position::Logical(LogicalPosition::new(
            display.logical_x,
            display.logical_y,
        )));
        let _ = window.set_size(Size::Logical(LogicalSize::new(
            display.logical_width,
            display.logical_height,
        )));
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (window, display);
    }
}

/// Assemble the OS-specific 5-trait backend bundle.
///
/// This is the sole OS branching point inside the Tauri host.
pub fn build_platform_services() -> PlatformServices {
    #[cfg(target_os = "linux")]
    {
        kaptu_linux::create_platform_services()
    }
    #[cfg(target_os = "macos")]
    {
        kaptu_macos::create_platform_services()
    }
    #[cfg(target_os = "windows")]
    {
        kaptu_windows::create_platform_services()
    }
}

/// Return the modifier keycap display style for the current OS.
pub const fn modifier_style() -> ModifierStyle {
    #[cfg(target_os = "macos")]
    {
        ModifierStyle::Meta
    }
    #[cfg(not(target_os = "macos"))]
    {
        ModifierStyle::Ctrl
    }
}

/// Extract an opaque [`OverlayHandle`] from a Tauri `WebviewWindow`.
///
/// On Linux, extracts the underlying `GtkWindow*` pointer so `kaptu-linux` can
/// attach a `gtk-layer-shell` `Layer::Overlay` surface without leaking GTK into `kaptu-core`.
pub fn overlay_handle_for_window(window: &WebviewWindow) -> OverlayHandle {
    let label = window.label().to_string();

    #[cfg(target_os = "linux")]
    {
        use gtk::glib::object::ObjectType;
        let native_ptr = window
            .gtk_window()
            .ok()
            .map(|gtk_win| gtk_win.as_ptr() as usize);
        OverlayHandle {
            window_label: label,
            native_ptr,
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        OverlayHandle {
            window_label: label,
            native_ptr: None,
        }
    }
}

/// Install a native Escape-key safety handler directly on the overlay window.
///
/// Guarantees `Esc` always dismisses a `gtk-layer-shell` `EXCLUSIVE` overlay and
/// releases keyboard focus even if WebKitGTK has not finished loading or failed.
pub fn install_overlay_escape_handler<F>(window: &WebviewWindow, on_escape: F)
where
    F: Fn() + 'static,
{
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::WidgetExt;

        const GDK_KEY_ESCAPE: u32 = 0xff1b;

        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.connect_key_press_event(move |_win, event| {
                if *event.keyval() == GDK_KEY_ESCAPE {
                    on_escape();
                    return gtk::glib::Propagation::Stop;
                }
                gtk::glib::Propagation::Proceed
            });
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, on_escape);
    }
}

/// Ensure Wayland/Hyprland display environment variables point to a live socket
/// before GTK initializes.
///
/// Handles tmux/herdr/multiplexer panes or systemd units where `WAYLAND_DISPLAY`
/// is unset or stale (e.g. pointing to a dead `wayland-0` after a compositor restart).
/// Must be called on the main thread before spawning background threads.
pub fn ensure_display_env() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::net::UnixStream;
        use std::path::PathBuf;

        let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);

        let Some(runtime_dir) = runtime_dir else {
            return;
        };

        let current_wayland_alive = std::env::var("WAYLAND_DISPLAY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .is_some_and(|val| {
                let candidate = if val.starts_with('/') {
                    PathBuf::from(&val)
                } else {
                    runtime_dir.join(&val)
                };
                UnixStream::connect(candidate).is_ok()
            });

        if !current_wayland_alive && let Ok(entries) = std::fs::read_dir(&runtime_dir) {
            let mut candidates: Vec<(std::time::SystemTime, String)> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    if !name.starts_with("wayland-") || name.ends_with(".lock") {
                        return None;
                    }
                    let path = entry.path();
                    if UnixStream::connect(&path).is_err() {
                        return None;
                    }
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((mtime, name))
                })
                .collect();

            candidates.sort_by_key(|(mtime, _)| *mtime);
            if let Some((_, socket_name)) = candidates.pop() {
                tracing::info!(
                    wayland_display = %socket_name,
                    "detected live Wayland socket for unset/stale WAYLAND_DISPLAY"
                );
                // SAFETY: Called once at process startup before spawning background threads.
                unsafe {
                    std::env::set_var("WAYLAND_DISPLAY", &socket_name);
                }
            }
        }
    }
}
