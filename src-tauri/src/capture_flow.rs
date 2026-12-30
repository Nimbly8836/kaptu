use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use kaptu_core::render::{encode_rgba_to_bmp, encode_rgba_to_png};
use kaptu_core::{
    Action, CaptureMode, CaptureSession, CapturedFrame, DisplayFrameMeta, LogicalPoint,
    NormalizedRect, QuickAccessItem, WindowInfo,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tracing::{info, warn};
use uuid::Uuid;

use crate::commands::{ActionDispatchResponse, AppState};
use crate::gallery;
use crate::platform::{
    install_overlay_escape_handler, overlay_handle_for_window, span_window_to_display,
};
use crate::quick_access;

/// Error returned by a blocking shell-pipeline capture (`kaptu shot`).
#[derive(Debug, Clone)]
pub enum ShotError {
    Cancelled,
    Failed(String),
}

/// One-shot channel waiting for the interactive overlay to deliver raw PNG bytes to `kaptu shot`.
pub struct PendingShot {
    pub tx: std::sync::mpsc::SyncSender<Result<Vec<u8>, ShotError>>,
}

/// Active capture session kept in memory only while the overlay is open.
/// When `frame` is `None`, the overlay is live & transparent over the real desktop
/// (CleanShot X default) and captures fresh pixels on confirm.
pub struct ActiveCapture {
    pub session: CaptureSession,
    pub frame: Option<CapturedFrame>,
    pub revealed: AtomicBool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CaptureCompleteResult {
    pub width: u32,
    pub height: u32,
    pub copied: bool,
    pub saved_path: Option<String>,
    pub quick_access_item: Option<QuickAccessItem>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OcrCompleteResult {
    pub text: String,
    pub char_count: usize,
    pub copied: bool,
}

/// Select the target display for a capture trigger
/// (cursor's display -> focused window's display -> primary -> first).
fn pick_target_display(
    displays: &[DisplayFrameMeta],
    windows: &[WindowInfo],
    cursor: Option<LogicalPoint>,
) -> Option<DisplayFrameMeta> {
    if let Some(pt) = cursor
        && let Some(found) = displays
            .iter()
            .find(|d| d.logical_rect().contains_point(pt))
    {
        return Some(found.clone());
    }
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
            let _ = window.emit("kaptu://overlay-hidden", ());
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.hide_overlay(&handle);
            let _ = window.hide();
        }
    });
}

/// Synchronously wait for the main thread to hide/orderOut the overlay window
/// before grabbing live pixels so the overlay scrim is NEVER baked into the capture.
pub fn hide_overlay_window_sync(app: &AppHandle) {
    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let app_handle = app.clone();
    if app
        .run_on_main_thread(move || {
            if let Some(window) = app_handle.get_webview_window("overlay") {
                let _ = window.emit("kaptu://overlay-hidden", ());
                let state = app_handle.state::<AppState>();
                let handle = overlay_handle_for_window(&window);
                let _ = state.services.overlay.hide_overlay(&handle);
                let _ = window.hide();
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_millis(250));
    }
}

/// Reveal the overlay once the frontend has painted the frozen frame onto Canvas 2D
/// (eliminating the brief transparent/scrim flicker on trigger).
pub fn reveal_overlay_for_session(app: &AppHandle, session_id: Uuid) {
    let state = app.state::<AppState>();
    let display_meta = {
        let Ok(guard) = state.active_capture.read() else {
            return;
        };
        let Some(active) = guard.as_ref() else {
            return;
        };
        if active.session.session_id != session_id {
            return;
        }
        if active.revealed.swap(true, Ordering::SeqCst) {
            return;
        }
        active.session.display.clone()
    };

    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("overlay") {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            if let Err(err) = state.services.overlay.show_overlay(&handle, &display_meta) {
                warn!(error = %err, "show_overlay failed");
            }
            #[cfg(target_os = "windows")]
            {
                let _ = window.unminimize();
                let _ = window.show();
                span_window_to_display(&window, &display_meta);
                let _ = window.set_always_on_top(true);
                let _ = window.set_focus();
            }
            #[cfg(not(target_os = "windows"))]
            {
                span_window_to_display(&window, &display_meta);
                let _ = window.show();
                let _ = window.set_focus();
            }
            info!(
                %session_id,
                display = %display_meta.id,
                logical_w = display_meta.logical_width,
                logical_h = display_meta.logical_height,
                "revealed capture overlay window"
            );
        }
    });
}

/// Start a capture overlay session.
///
/// Respects `config.general.freeze_screen`:
/// - `false` (default, CleanShot X style): opens an instant transparent overlay over the live
///   desktop (no frozen desktop feel, zero Dock ghosting) and grabs fresh pixels upon confirm.
/// - `true`: freezes the display into `FrameStore` (`kaptu://frame/{id}`) first, notifies the
///   hidden overlay to paint synchronously, then reveals with zero flicker.
pub fn start_capture(app: &AppHandle, mode: CaptureMode) -> Result<CaptureSession, String> {
    // Hide the corner Quick Access preview cleanly while capturing so it never clutters the screen.
    quick_access::suspend_for_activity(app);

    let state = app.state::<AppState>();
    let freeze_screen = state
        .config
        .read()
        .map(|cfg| cfg.general.freeze_screen)
        .unwrap_or(false);

    let all_windows = match state.services.windows.list_visible_windows() {
        Ok(w) => w,
        Err(err) => {
            warn!(error = %err, "window locator unavailable; continuing without window snap");
            Vec::new()
        }
    };

    let cursor = state.services.windows.cursor_position();
    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = pick_target_display(&displays, &all_windows, cursor)
        .ok_or_else(|| "no active display found for capture".to_string())?;

    let session_id = Uuid::new_v4();

    let (display_meta, captured_frame, full_bmp) = if freeze_screen {
        let frame = state
            .services
            .capture
            .capture_display(&target.id)
            .map_err(|err| err.to_string())?;
        let bmp = encode_rgba_to_bmp(
            frame.meta.physical_width,
            frame.meta.physical_height,
            &frame.rgba,
        )
        .map_err(|err| err.to_string())?;
        let meta = frame.meta.clone();
        (meta, Some(frame), Some(bmp))
    } else {
        (target, None, None)
    };

    let display_bounds = display_meta.logical_rect();
    // Clip cross-monitor or partially off-screen windows cleanly into the active display.
    let visible_windows: Vec<WindowInfo> = all_windows
        .into_iter()
        .filter_map(|mut win| {
            let clipped = win.rect.intersect(display_bounds)?;
            if clipped.width < 24.0 || clipped.height < 24.0 {
                return None;
            }
            win.rect = clipped;
            Some(win)
        })
        .collect();

    let last_selection = state.last_selection.read().ok().and_then(|guard| *guard);

    let session = CaptureSession {
        session_id,
        mode,
        display: display_meta,
        windows: visible_windows,
        last_selection,
        frozen: captured_frame.is_some(),
    };

    if let Ok(mut active_guard) = state.active_capture.write() {
        if let Some(prev) = active_guard.take() {
            state.frames.remove(&prev.session.session_id.to_string());
        }
        if let Some(bmp) = full_bmp {
            state.frames.insert_bmp(session_id.to_string(), bmp);
        }
        *active_guard = Some(ActiveCapture {
            session: session.clone(),
            frame: captured_frame,
            revealed: AtomicBool::new(false),
        });
    }

    let app_handle = app.clone();
    let session_for_event = session.clone();
    app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("overlay") {
            let _ = window.emit("kaptu://session-started", &session_for_event);
        }
    })
    .map_err(|err| err.to_string())?;

    let fallback_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        reveal_overlay_for_session(&fallback_app, session_id);
    });

    info!(
        %session_id,
        display = %session.display.id,
        windows = session.windows.len(),
        frozen = session.frozen,
        ?mode,
        "prepared capture overlay session"
    );

    Ok(session)
}

/// Freeze the currently active live transparent capture session on demand
/// (used by the Freeze `F` toggle or Color Picker `C`).
pub fn freeze_active_capture(app: &AppHandle) -> Result<CaptureSession, String> {
    let state = app.state::<AppState>();
    let current_session = {
        let guard = state
            .active_capture
            .read()
            .map_err(|_| "failed to lock active capture".to_string())?;
        let Some(active) = guard.as_ref() else {
            return Err("no active capture session".to_string());
        };
        if active.frame.is_some() {
            return Ok(active.session.clone());
        }
        active.session.clone()
    };

    // Hide synchronously so the overlay scrim is completely unmapped before freezing.
    hide_overlay_window_sync(app);
    std::thread::sleep(Duration::from_millis(120));

    let frame = state
        .services
        .capture
        .capture_display(&current_session.display.id)
        .map_err(|err| err.to_string())?;
    let bmp = encode_rgba_to_bmp(
        frame.meta.physical_width,
        frame.meta.physical_height,
        &frame.rgba,
    )
    .map_err(|err| err.to_string())?;

    let mut updated_session = current_session;
    updated_session.display = frame.meta.clone();
    updated_session.frozen = true;

    let session_id = updated_session.session_id;
    state.frames.insert_bmp(session_id.to_string(), bmp);

    if let Ok(mut guard) = state.active_capture.write() {
        *guard = Some(ActiveCapture {
            session: updated_session.clone(),
            frame: Some(frame),
            revealed: AtomicBool::new(false),
        });
    }

    let app_handle = app.clone();
    let session_for_event = updated_session.clone();
    app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("overlay") {
            let _ = window.emit("kaptu://session-started", &session_for_event);
        }
    })
    .map_err(|err| err.to_string())?;

    let fallback_app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(350));
        reveal_overlay_for_session(&fallback_app, session_id);
    });

    Ok(updated_session)
}

/// Hide the current overlay, show a live non-focus-stealing countdown (`delay_secs..=1`),
/// then either capture `selection` freshly or freeze a new overlay frame.
#[allow(clippy::too_many_arguments)]
pub fn schedule_delayed_capture(
    app: &AppHandle,
    delay_secs: u32,
    mode: CaptureMode,
    selection: Option<NormalizedRect>,
    copy_override: Option<bool>,
    save_override: Option<bool>,
    open_editor: bool,
    open_pin: bool,
) -> Result<(), String> {
    cancel_capture(app)?;
    quick_access::suspend_for_activity(app);

    let state = app.state::<AppState>();
    let displays = state.services.capture.list_displays().unwrap_or_default();
    let cursor = state.services.windows.cursor_position();
    let target_display = selection
        .and_then(|sel| {
            displays
                .iter()
                .find(|d| sel.intersect(d.logical_rect()).is_some())
                .cloned()
        })
        .or_else(|| pick_target_display(&displays, &[], cursor));
    let countdown_anchor = target_display.map(|d| (d, selection));

    state.countdown_cancel.store(false, Ordering::SeqCst);
    let cancel_flag = state.countdown_cancel.clone();
    let app_handle = app.clone();

    std::thread::spawn(move || {
        for remaining in (1..=delay_secs).rev() {
            if cancel_flag.load(Ordering::SeqCst) {
                quick_access::set_countdown(&app_handle, None, None);
                quick_access::resume_after_activity(&app_handle);
                return;
            }
            quick_access::set_countdown(&app_handle, Some(remaining), countdown_anchor.clone());
            for _ in 0..10 {
                std::thread::sleep(Duration::from_millis(100));
                if cancel_flag.load(Ordering::SeqCst) {
                    quick_access::set_countdown(&app_handle, None, None);
                    quick_access::resume_after_activity(&app_handle);
                    return;
                }
            }
        }

        // Clear countdown badge and give compositor 100ms to unmap it before screencopy.
        quick_access::set_countdown(&app_handle, None, None);
        std::thread::sleep(Duration::from_millis(100));

        if cancel_flag.load(Ordering::SeqCst) {
            return;
        }

        if let Some(rect) = selection {
            match capture_region_now(
                &app_handle,
                rect,
                copy_override,
                save_override,
                open_editor,
                open_pin,
            ) {
                Ok(res) => info!(
                    width = res.width,
                    height = res.height,
                    copied = res.copied,
                    "delayed region capture completed"
                ),
                Err(err) => warn!(error = %err, "delayed region capture failed"),
            }
        } else {
            match capture_fullscreen_now(&app_handle) {
                Ok(res) => info!(
                    width = res.width,
                    height = res.height,
                    copied = res.copied,
                    ?mode,
                    "delayed fullscreen capture completed"
                ),
                Err(err) => warn!(error = %err, delay_secs, "delayed fullscreen capture failed"),
            }
        }
    });
    Ok(())
}

/// Abort an in-flight delayed capture countdown.
pub fn cancel_delayed_capture(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.countdown_cancel.store(true, Ordering::SeqCst);
    quick_access::set_countdown(app, None, None);
    quick_access::resume_after_activity(app);
}

/// Capture a fresh frame from the display containing `selection`, crop it, and finish delivery.
fn capture_region_now(
    app: &AppHandle,
    selection: NormalizedRect,
    copy_override: Option<bool>,
    save_override: Option<bool>,
    open_editor: bool,
    open_pin: bool,
) -> Result<CaptureCompleteResult, String> {
    let state = app.state::<AppState>();
    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = displays
        .iter()
        .find(|d| selection.intersect(d.logical_rect()).is_some())
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first())
        .cloned()
        .ok_or_else(|| "no active display found".to_string())?;

    let frame = state
        .services
        .capture
        .capture_display(&target.id)
        .map_err(|err| err.to_string())?;

    if let Ok(mut last) = state.last_selection.write() {
        *last = Some(selection);
    }

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let (phys_rect, cropped_rgba) = frame
        .crop_logical(selection)
        .map_err(|err| err.to_string())?;
    info!(
        sel_x = selection.x.round() as i32,
        sel_y = selection.y.round() as i32,
        sel_w = selection.width.round() as u32,
        sel_h = selection.height.round() as u32,
        phys_x = phys_rect.x,
        phys_y = phys_rect.y,
        phys_w = phys_rect.width,
        phys_h = phys_rect.height,
        disp_log_w = frame.meta.logical_width,
        disp_log_h = frame.meta.logical_height,
        "cropped capture region"
    );
    let png_bytes = encode_rgba_to_png(phys_rect.width, phys_rect.height, &cropped_rgba)
        .map_err(|err| err.to_string())?;

    // If a blocking `kaptu shot` shell pipeline is waiting on this overlay session, deliver raw
    // PNG bytes directly without writing to clipboard, history, save_dir, or Quick Access.
    if let Some(pending) = state
        .pending_shot
        .write()
        .ok()
        .and_then(|mut guard| guard.take())
    {
        let _ = pending.tx.send(Ok(png_bytes));
        quick_access::resume_after_activity(app);
        return Ok(CaptureCompleteResult {
            width: phys_rect.width,
            height: phys_rect.height,
            copied: false,
            saved_path: None,
            quick_access_item: None,
        });
    }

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

    if config.history.enabled {
        if let Err(err) = state.history.push_png(
            phys_rect.width,
            phys_rect.height,
            CaptureMode::Area,
            &png_bytes,
            copied,
            saved_path.clone(),
            config.history.max_entries,
        ) {
            warn!(error = %err, "failed to persist delayed capture into history");
        } else {
            gallery::emit_gallery_update(app);
        }
    }

    let should_push_qa = config.general.show_quick_access || open_editor || open_pin;
    let quick_access_item = if should_push_qa {
        let item = quick_access::push_capture(
            app,
            phys_rect.width,
            phys_rect.height,
            png_bytes,
            copied,
            saved_path.clone(),
        );
        if open_editor {
            let _ = quick_access::open_editor_for_item(app, item.id);
        }
        if open_pin {
            let _ = quick_access::open_pin_for_item(app, item.id);
        }
        Some(item)
    } else {
        None
    };

    Ok(CaptureCompleteResult {
        width: phys_rect.width,
        height: phys_rect.height,
        copied,
        saved_path,
        quick_access_item,
    })
}

/// Crop the active frozen frame, copy/save PNG, optionally show Quick Access / Editor / Pin,
/// and immediately release the full-screen frame buffer from RAM.
pub fn confirm_capture(
    app: &AppHandle,
    selection: NormalizedRect,
    copy_override: Option<bool>,
    save_override: Option<bool>,
    open_editor: bool,
    open_pin: bool,
) -> Result<CaptureCompleteResult, String> {
    let state = app.state::<AppState>();

    let active = state
        .active_capture
        .write()
        .map_err(|_| "failed to lock active capture".to_string())?
        .take()
        .ok_or_else(|| "no active capture session".to_string())?;

    state.frames.remove(&active.session.session_id.to_string());

    if active.frame.is_none() {
        // Wait synchronously for the overlay to orderOut + compositor to flush before live capture.
        hide_overlay_window_sync(app);
    } else {
        hide_overlay_window(app);
    }

    if let Ok(mut last) = state.last_selection.write() {
        *last = Some(selection);
    }

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    // Live transparent overlay mode: wait for compositor to unmap overlay scrim completely,
    // then capture crisp true-color live pixels directly from the display.
    let frame = match active.frame {
        Some(frozen_frame) => frozen_frame,
        None => {
            std::thread::sleep(Duration::from_millis(120));
            state
                .services
                .capture
                .capture_display(&active.session.display.id)
                .map_err(|err| err.to_string())?
        }
    };

    let (phys_rect, cropped_rgba) = frame
        .crop_logical(selection)
        .map_err(|err| err.to_string())?;
    info!(
        sel_x = selection.x.round() as i32,
        sel_y = selection.y.round() as i32,
        sel_w = selection.width.round() as u32,
        sel_h = selection.height.round() as u32,
        phys_x = phys_rect.x,
        phys_y = phys_rect.y,
        phys_w = phys_rect.width,
        phys_h = phys_rect.height,
        disp_log_w = frame.meta.logical_width,
        disp_log_h = frame.meta.logical_height,
        "cropped capture region"
    );
    let png_bytes = encode_rgba_to_png(phys_rect.width, phys_rect.height, &cropped_rgba)
        .map_err(|err| err.to_string())?;

    // If a blocking `kaptu shot` shell pipeline is waiting on this overlay session, deliver raw
    // PNG bytes directly without writing to clipboard, history, save_dir, or Quick Access.
    if let Some(pending) = state
        .pending_shot
        .write()
        .ok()
        .and_then(|mut guard| guard.take())
    {
        let _ = pending.tx.send(Ok(png_bytes));
        quick_access::resume_after_activity(app);
        return Ok(CaptureCompleteResult {
            width: phys_rect.width,
            height: phys_rect.height,
            copied: false,
            saved_path: None,
            quick_access_item: None,
        });
    }

    let should_copy = copy_override.unwrap_or(config.general.auto_copy);
    let should_save = save_override.unwrap_or(config.general.auto_save);

    let mut copied = false;
    let mut prev_clipboard = None;
    if should_copy {
        prev_clipboard = quick_access::snapshot_clipboard(&state);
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

    let mut history_id = None;
    if config.history.enabled {
        match state.history.push_png(
            phys_rect.width,
            phys_rect.height,
            active.session.mode,
            &png_bytes,
            copied,
            saved_path.clone(),
            config.history.max_entries,
        ) {
            Ok(rec) => {
                history_id = Some(rec.id);
                gallery::emit_gallery_update(app);
            }
            Err(err) => {
                warn!(error = %err, "failed to persist capture into history");
            }
        }
    }

    let should_push_qa = config.general.show_quick_access || open_editor || open_pin;
    let quick_access_item = if should_push_qa {
        let item = quick_access::push_capture_with_meta(
            app,
            phys_rect.width,
            phys_rect.height,
            png_bytes,
            copied,
            saved_path.clone(),
            history_id,
            prev_clipboard,
        );
        if open_editor {
            let _ = quick_access::open_editor_for_item(app, item.id);
        }
        if open_pin {
            let _ = quick_access::open_pin_for_item(app, item.id);
        }
        Some(item)
    } else {
        None
    };

    info!(
        width = phys_rect.width,
        height = phys_rect.height,
        copied,
        ?saved_path,
        "capture completed"
    );

    crate::platform::trim_process_memory();

    Ok(CaptureCompleteResult {
        width: phys_rect.width,
        height: phys_rect.height,
        copied,
        saved_path,
        quick_access_item,
    })
}

/// Crop the selected region (frozen or live), run the OS `OcrBackend`, copy extracted UTF-8
/// text to the clipboard, and display a compact selection-anchored confirmation toast.
pub fn confirm_ocr_capture(
    app: &AppHandle,
    selection: NormalizedRect,
) -> Result<OcrCompleteResult, String> {
    let state = app.state::<AppState>();

    let active = state
        .active_capture
        .write()
        .map_err(|_| "failed to lock active capture".to_string())?
        .take()
        .ok_or_else(|| "no active capture session".to_string())?;

    state.frames.remove(&active.session.session_id.to_string());

    if active.frame.is_none() {
        hide_overlay_window_sync(app);
    } else {
        hide_overlay_window(app);
    }

    if let Ok(mut last) = state.last_selection.write() {
        *last = Some(selection);
    }

    let display = active.session.display.clone();
    let (phys_rect, cropped_rgba) = match active.frame {
        Some(frozen_frame) => frozen_frame
            .crop_logical(selection)
            .map_err(|err| err.to_string())?,
        None => {
            std::thread::sleep(Duration::from_millis(120));
            state
                .services
                .capture
                .capture_region(&display.id, selection)
                .map_err(|err| err.to_string())?
        }
    };

    match crate::editor::run_ocr_rgba(&state, phys_rect.width, phys_rect.height, &cropped_rgba) {
        Ok(ocr) => {
            let text = ocr.text.trim().to_string();
            if text.is_empty() {
                quick_access::show_ocr_toast(
                    app,
                    quick_access::OcrToastPayload {
                        ok: false,
                        title: "No text detected".to_string(),
                        preview: "Select a clearer text area and try again.".to_string(),
                    },
                    Some((display, selection)),
                );
                return Ok(OcrCompleteResult {
                    text,
                    char_count: 0,
                    copied: false,
                });
            }

            state
                .services
                .clipboard
                .write_text(&text)
                .map_err(|err| err.to_string())?;

            let char_count = text.chars().count();
            let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let preview: String = if collapsed.chars().count() > 90 {
                let mut s: String = collapsed.chars().take(90).collect();
                s.push('…');
                s
            } else {
                collapsed
            };

            quick_access::show_ocr_toast(
                app,
                quick_access::OcrToastPayload {
                    ok: true,
                    title: format!("Copied {char_count} chars"),
                    preview,
                },
                Some((display, selection)),
            );

            info!(
                width = phys_rect.width,
                height = phys_rect.height,
                char_count,
                "OCR capture completed"
            );

            Ok(OcrCompleteResult {
                text,
                char_count,
                copied: true,
            })
        }
        Err(err) => {
            let msg = err.to_string();
            quick_access::show_ocr_toast(
                app,
                quick_access::OcrToastPayload {
                    ok: false,
                    title: "OCR failed".to_string(),
                    preview: msg.clone(),
                },
                Some((display, selection)),
            );
            Err(msg)
        }
    }
}

/// Immediately capture the active display without opening the interactive drag flow.
pub fn capture_fullscreen_now(app: &AppHandle) -> Result<CaptureCompleteResult, String> {
    quick_access::suspend_for_activity(app);
    std::thread::sleep(Duration::from_millis(40));

    let state = app.state::<AppState>();
    let all_windows = state
        .services
        .windows
        .list_visible_windows()
        .unwrap_or_default();
    let cursor = state.services.windows.cursor_position();
    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = pick_target_display(&displays, &all_windows, cursor)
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

    if config.history.enabled {
        if let Err(err) = state.history.push_png(
            frame.meta.physical_width,
            frame.meta.physical_height,
            CaptureMode::Fullscreen,
            &png_bytes,
            copied,
            saved_path.clone(),
            config.history.max_entries,
        ) {
            warn!(error = %err, "failed to persist fullscreen capture into history");
        } else {
            gallery::emit_gallery_update(app);
        }
    }

    let quick_access_item = if config.general.show_quick_access {
        Some(quick_access::push_capture(
            app,
            frame.meta.physical_width,
            frame.meta.physical_height,
            png_bytes,
            copied,
            saved_path.clone(),
        ))
    } else {
        None
    };

    Ok(CaptureCompleteResult {
        width: frame.meta.physical_width,
        height: frame.meta.physical_height,
        copied,
        saved_path,
        quick_access_item,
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
    if let Some(pending) = state
        .pending_shot
        .write()
        .ok()
        .and_then(|mut guard| guard.take())
    {
        let _ = pending.tx.send(Err(ShotError::Cancelled));
    }
    quick_access::resume_after_activity(app);
    crate::platform::trim_process_memory();
    Ok(())
}

/// Execute a blocking shell-pipeline PNG capture (`kaptu shot`) without touching clipboard,
/// save directory, history, or Quick Access.
pub fn run_blocking_shot(
    app: &AppHandle,
    mode: CaptureMode,
    timeout: Option<Duration>,
) -> Result<Vec<u8>, ShotError> {
    let state = app.state::<AppState>();

    if mode == CaptureMode::Fullscreen {
        let displays = state
            .services
            .capture
            .list_displays()
            .map_err(|err| ShotError::Failed(err.to_string()))?;
        let windows = state
            .services
            .windows
            .list_visible_windows()
            .unwrap_or_default();
        let cursor = state.services.windows.cursor_position();
        let target = pick_target_display(&displays, &windows, cursor)
            .ok_or_else(|| ShotError::Failed("no active display available".to_string()))?;
        let frame = state
            .services
            .capture
            .capture_display(&target.id)
            .map_err(|err| ShotError::Failed(err.to_string()))?;
        return encode_rgba_to_png(
            frame.meta.physical_width,
            frame.meta.physical_height,
            &frame.rgba,
        )
        .map_err(|err| ShotError::Failed(err.to_string()));
    }

    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Vec<u8>, ShotError>>(1);
    {
        let mut guard = state
            .pending_shot
            .write()
            .map_err(|_| ShotError::Failed("failed to lock pending shot state".to_string()))?;
        if guard.is_some() {
            return Err(ShotError::Failed(
                "another blocking shot is already in progress".to_string(),
            ));
        }
        *guard = Some(PendingShot { tx });
    }

    if let Err(err) = start_capture(app, mode) {
        if let Ok(mut guard) = state.pending_shot.write() {
            *guard = None;
        }
        return Err(ShotError::Failed(err));
    }

    match timeout {
        Some(dur) => match rx.recv_timeout(dur) {
            Ok(res) => res,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let _ = cancel_capture(app);
                Err(ShotError::Failed("shot timed out".to_string()))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(ShotError::Cancelled),
        },
        None => rx.recv().unwrap_or(Err(ShotError::Cancelled)),
    }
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
        Action::CaptureScrolling => {
            let session = start_capture(app, CaptureMode::Scrolling)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!(
                    "Scrolling capture region selection active on {}",
                    session.display.id
                ),
            })
        }
        Action::CaptureRecord => {
            let session = start_capture(app, CaptureMode::Record)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!(
                    "Screen recording region selection active on {}",
                    session.display.id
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
                let res = confirm_capture(app, rect, None, None, false, false)?;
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
            crate::open_settings_window(app);
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: "Settings window opened".to_string(),
            })
        }
        Action::OpenHistory => match gallery::toggle_gallery(app)? {
            Some(records) => Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("Capture Gallery opened ({} items)", records.len()),
            }),
            None => Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: "Capture Gallery closed".to_string(),
            }),
        },
        Action::PinClipboard => {
            let state = app.state::<AppState>();
            let Some(png_bytes) = state
                .services
                .clipboard
                .read_png()
                .map_err(|err| err.to_string())?
            else {
                return Err("Clipboard does not contain an image".to_string());
            };
            let (w, h) = image::load_from_memory(&png_bytes)
                .map(|img| (img.width(), img.height()))
                .unwrap_or((480, 320));
            let pin_id = Uuid::new_v4();
            let frame_key = format!("pin-{}", pin_id.simple());
            state.frames.insert_png(frame_key.clone(), png_bytes);

            let label = format!("pin-{}", pin_id.simple());
            let scale = (520.0 / (w.max(1) as f64)).min(1.0);
            let win_w = ((w as f64) * scale).clamp(180.0, 760.0);
            let win_h = ((h as f64) * scale).clamp(120.0, 560.0);
            crate::platform::create_and_show_pin_window(app, &label, &frame_key, win_w, win_h)?;
            Ok(ActionDispatchResponse {
                accepted: true,
                action,
                message: format!("Pinned {w}x{h} clipboard image"),
            })
        }
    }
}
