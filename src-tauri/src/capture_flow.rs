use std::fs;
use std::path::PathBuf;

use kaptu_core::render::{encode_rgba_to_bmp, encode_rgba_to_png};
use kaptu_core::{
    Action, CaptureMode, CaptureSession, CapturedFrame, DisplayFrameMeta, NormalizedRect,
    WindowInfo,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tracing::{info, warn};
use uuid::Uuid;

use crate::commands::{ActionDispatchResponse, AppState};
use crate::platform::{install_overlay_escape_handler, overlay_handle_for_window};

/// Active frozen capture session kept in memory only while the overlay is open.
pub struct ActiveCapture {
    pub session: CaptureSession,
    pub frame: CapturedFrame,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureCompleteResult {
    pub width: u32,
    pub height: u32,
    pub copied: bool,
    pub saved_path: Option<String>,
}

/// Select the target display for a capture trigger (focused window's display -> primary -> first).
fn pick_target_display(
    displays: &[DisplayFrameMeta],
    windows: &[WindowInfo],
) -> Option<DisplayFrameMeta> {
    if let Some(focused_display_id) = windows
        .iter()
        .find(|w| w.is_focused)
        .and_then(|w| w.display_id.as_deref())
        && let Some(found) = displays.iter().find(|d| d.id == focused_display_id)
    {
        return Some(found.clone());
    }
    displays
        .iter()
        .find(|d| d.is_primary)
        .or_else(|| displays.first())
        .cloned()
}

/// Configure the pre-warmed overlay window once during application startup.
pub fn prewarm_overlay_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("overlay") else {
        warn!("overlay window not found in Tauri config");
        return;
    };
    let state = app.state::<AppState>();
    let handle = overlay_handle_for_window(&window);
    if let Err(err) = state.services.overlay.configure_overlay(&handle) {
        warn!(error = %err, "overlay surface pre-warm returned warning");
    }

    let app_for_esc = app.clone();
    install_overlay_escape_handler(&window, move || {
        let _ = cancel_capture(&app_for_esc);
    });
}

/// Hide the overlay window and release exclusive keyboard focus on the main thread.
pub fn hide_overlay_window(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("overlay") {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.hide_overlay(&handle);
            let _ = window.hide();
        }
    });
}

/// Freeze the target display, store PNG bytes in `FrameStore` (`kaptu://frame/{id}`),
/// and reveal the pre-warmed overlay surface.
pub fn start_capture(app: &AppHandle, mode: CaptureMode) -> Result<CaptureSession, String> {
    let state = app.state::<AppState>();

    // Query window geometry for hover auto-snapping (non-fatal if compositor unavailable).
    let all_windows = match state.services.windows.list_visible_windows() {
        Ok(w) => w,
        Err(err) => {
            warn!(error = %err, "window locator unavailable; continuing without window snap");
            Vec::new()
        }
    };

    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = pick_target_display(&displays, &all_windows)
        .ok_or_else(|| "no active display found for capture".to_string())?;

    let frame = state
        .services
        .capture
        .capture_display(&target.id)
        .map_err(|err| err.to_string())?;

    let full_bmp = encode_rgba_to_bmp(
        frame.meta.physical_width,
        frame.meta.physical_height,
        &frame.rgba,
    )
    .map_err(|err| err.to_string())?;

    let session_id = Uuid::new_v4();
    let display_bounds = frame.meta.logical_rect();
    let visible_windows: Vec<WindowInfo> = all_windows
        .into_iter()
        .filter(|win| win.rect.intersect(display_bounds).is_some())
        .collect();

    let last_selection = state.last_selection.read().ok().and_then(|guard| *guard);

    let session = CaptureSession {
        session_id,
        mode,
        display: frame.meta.clone(),
        windows: visible_windows,
        last_selection,
    };

    // Release any stale frame before installing the new session frame.
    if let Ok(mut active_guard) = state.active_capture.write() {
        if let Some(prev) = active_guard.take() {
            state.frames.remove(&prev.session.session_id.to_string());
        }
        state.frames.insert_bmp(session_id.to_string(), full_bmp);
        *active_guard = Some(ActiveCapture {
            session: session.clone(),
            frame,
        });
    }

    let app_handle = app.clone();
    let display_meta = session.display.clone();
    let session_for_event = session.clone();

    app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("overlay") {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            if let Err(err) = state.services.overlay.show_overlay(&handle, &display_meta) {
                warn!(error = %err, "show_overlay failed");
            }
            let _ = window.show();
            let _ = window.set_focus();
            let _ = window.emit("kaptu://session-started", &session_for_event);
        }
    })
    .map_err(|err| err.to_string())?;

    info!(
        %session_id,
        display = %session.display.id,
        windows = session.windows.len(),
        ?mode,
        "started frozen capture overlay session"
    );

    Ok(session)
}

/// Crop the active frozen frame, copy PNG to clipboard and/or save to disk, and free frame memory.
pub fn confirm_capture(
    app: &AppHandle,
    selection: NormalizedRect,
    copy_override: Option<bool>,
    save_override: Option<bool>,
) -> Result<CaptureCompleteResult, String> {
    // Hide immediately so the desktop feels instantaneous.
    hide_overlay_window(app);

    let state = app.state::<AppState>();

    let active = state
        .active_capture
        .write()
        .map_err(|_| "failed to lock active capture".to_string())?
        .take()
        .ok_or_else(|| "no active capture session".to_string())?;

    // Evict full-screen PNG from FrameStore immediately to keep resident RAM low.
    state.frames.remove(&active.session.session_id.to_string());

    if let Ok(mut last) = state.last_selection.write() {
        *last = Some(selection);
    }

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let (phys_rect, cropped_rgba) = active
        .frame
        .crop_logical(selection)
        .map_err(|err| err.to_string())?;
    let png_bytes = encode_rgba_to_png(phys_rect.width, phys_rect.height, &cropped_rgba)
        .map_err(|err| err.to_string())?;

    let should_copy = copy_override.unwrap_or(config.general.auto_copy);
    let should_save = save_override.unwrap_or(config.general.auto_save);

    let mut copied = false;
    if should_copy {
        state
            .services
            .clipboard
            .write_png(&png_bytes)
            .map_err(|err| err.to_string())?;
        copied = true;
    }

    let mut saved_path: Option<String> = None;
    if should_save {
        let out_path: PathBuf = config.next_output_path("png");
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(&out_path, &png_bytes).map_err(|err| err.to_string())?;
        saved_path = Some(out_path.to_string_lossy().into_owned());
    }

    info!(
        width = phys_rect.width,
        height = phys_rect.height,
        copied,
        ?saved_path,
        "capture completed"
    );

    Ok(CaptureCompleteResult {
        width: phys_rect.width,
        height: phys_rect.height,
        copied,
        saved_path,
    })
}

/// Immediately capture the active display without opening the interactive drag flow.
pub fn capture_fullscreen_now(app: &AppHandle) -> Result<CaptureCompleteResult, String> {
    let state = app.state::<AppState>();
    let all_windows = state
        .services
        .windows
        .list_visible_windows()
        .unwrap_or_default();
    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = pick_target_display(&displays, &all_windows)
        .ok_or_else(|| "no active display found".to_string())?;

    let frame = state
        .services
        .capture
        .capture_display(&target.id)
        .map_err(|err| err.to_string())?;
    let png_bytes = encode_rgba_to_png(
        frame.meta.physical_width,
        frame.meta.physical_height,
        &frame.rgba,
    )
    .map_err(|err| err.to_string())?;

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let mut copied = false;
    if config.general.auto_copy {
        state
            .services
            .clipboard
            .write_png(&png_bytes)
            .map_err(|err| err.to_string())?;
        copied = true;
    }

    let mut saved_path = None;
    if config.general.auto_save {
        let out_path = config.next_output_path("png");
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(&out_path, &png_bytes).map_err(|err| err.to_string())?;
        saved_path = Some(out_path.to_string_lossy().into_owned());
    }

    Ok(CaptureCompleteResult {
        width: frame.meta.physical_width,
        height: frame.meta.physical_height,
        copied,
        saved_path,
    })
}

/// Dismiss the overlay and release all full-screen frame buffers immediately.
pub fn cancel_capture(app: &AppHandle) -> Result<(), String> {
    hide_overlay_window(app);
    let state = app.state::<AppState>();
    if let Ok(mut active_guard) = state.active_capture.write()
        && let Some(prev) = active_guard.take()
    {
        state.frames.remove(&prev.session.session_id.to_string());
    }
    Ok(())
}

/// Central handler for the unified [`Action`] bus (invoked by CLI IPC, frontend, or shortcuts).
pub fn handle_action(app: &AppHandle, action: Action) -> Result<ActionDispatchResponse, String> {
    info!(?action, "handling unified Kaptu action");
    match action {
        Action::CaptureAllInOne => {
            let session = start_capture(app, CaptureMode::AllInOne)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("Capture overlay active on {}", session.display.id),
            })
        }
        Action::CaptureArea => {
            let session = start_capture(app, CaptureMode::Area)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("Area capture active on {}", session.display.id),
            })
        }
        Action::CaptureWindow => {
            let session = start_capture(app, CaptureMode::Window)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("Window capture active on {}", session.display.id),
            })
        }
        Action::CaptureFullscreen => {
            let result = capture_fullscreen_now(app)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!(
                    "Captured {}x{} fullscreen{}",
                    result.width,
                    result.height,
                    if result.copied { " (copied)" } else { "" }
                ),
            })
        }
        Action::CaptureOcr => {
            let session = start_capture(app, CaptureMode::Ocr)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("OCR capture overlay active on {}", session.display.id),
            })
        }
        Action::RepeatLastCapture => {
            let state = app.state::<AppState>();
            let last = state.last_selection.read().ok().and_then(|guard| *guard);
            if let Some(rect) = last {
                let _ = start_capture(app, CaptureMode::Area)?;
                let res = confirm_capture(app, rect, None, None)?;
                Ok(ActionDispatchResponse {
                    accepted: true,
                    action,
                    message: format!("Repeated {}x{} capture", res.width, res.height),
                })
            } else {
                let session = start_capture(app, CaptureMode::Area)?;
                Ok(ActionDispatchResponse {
                    accepted: true,
                    action,
                    message: format!(
                        "No previous region; started area capture on {}",
                        session.display.id
                    ),
                })
            }
        }
        Action::OpenSettings => {
            let app_handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(window) = app_handle.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            });
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: "Settings window focused".to_string(),
            })
        }
        Action::PinClipboard | Action::OpenHistory => Ok(ActionDispatchResponse {
            accepted: true,
            action,
            message: "Action accepted (Pin & History windows wired in Milestone 4)".to_string(),
        }),
    }
}
