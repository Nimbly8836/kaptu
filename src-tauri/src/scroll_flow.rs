use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kaptu_core::{CaptureMode, NormalizedRect, ScrollStitchOutcome, ScrollStitcher};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tracing::{info, warn};

use crate::capture_flow::{CaptureCompleteResult, cancel_capture};
use crate::commands::AppState;
use crate::{gallery, quick_access};

/// Live progress snapshot emitted to the floating Quick Access control bar while scrolling.
#[derive(Debug, Clone, Serialize)]
pub struct ScrollProgress {
    pub active: bool,
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    pub hint: String,
}

pub struct ActiveScroll {
    pub stop_flag: Arc<AtomicBool>,
    pub stitcher: Arc<Mutex<ScrollStitcher>>,
}

/// Show a click-through hollow border frame slightly outside `selection` on macOS/Windows
/// so the user sees the exact scroll box without blocking mouse scrolling or baking the border.
fn show_scroll_frame_window(app: &AppHandle, selection: NormalizedRect) {
    #[cfg(not(target_os = "linux"))]
    {
        use tauri::{
            LogicalPosition, LogicalSize, Position, Size, WebviewUrl, WebviewWindowBuilder,
        };

        let app_handle = app.clone();
        let pad = 4.0;
        let x = (selection.x - pad).max(0.0);
        let y = (selection.y - pad).max(0.0);
        let w = selection.width + pad * 2.0;
        let h = selection.height + pad * 2.0;

        let _ = app.run_on_main_thread(move || {
            if let Some(existing) = app_handle.get_webview_window("scroll-frame") {
                let _ = existing.close();
            }
            if let Ok(win) = WebviewWindowBuilder::new(
                &app_handle,
                "scroll-frame",
                WebviewUrl::App("index.html?view=scroll-frame".into()),
            )
            .title("Kaptu Scroll Frame")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .resizable(false)
            .focused(false)
            .skip_taskbar(true)
            .build()
            {
                let _ = win.set_ignore_cursor_events(true);
                let _ = win.set_position(Position::Logical(LogicalPosition::new(x, y)));
                let _ = win.set_size(Size::Logical(LogicalSize::new(w, h)));
                let _ = win.show();
            }
        });
    }

    #[cfg(target_os = "linux")]
    {
        let _ = (app, selection);
    }
}

fn close_scroll_frame_window(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("scroll-frame") {
            let _ = win.close();
        }
    });
}

/// Begin an interactive Scrolling Capture over `selection`.
///
/// Hides the capture overlay so the underlying app is 100% live and scrollable,
/// captures frames every ~150ms, incrementally stitches them in `kaptu-core::scroll`,
/// and streams live stitched height to the floating corner control bar.
pub fn start_scrolling_capture(
    app: &AppHandle,
    selection: NormalizedRect,
) -> Result<ScrollProgress, String> {
    if selection.width < 16.0 || selection.height < 32.0 {
        return Err("scrolling capture region is too small".to_string());
    }

    // Cancel any existing scroll session cleanly first.
    cancel_scrolling_capture(app);

    // Hide the selection overlay and wait briefly so the scrim unmaps cleanly.
    cancel_capture(app)?;
    std::thread::sleep(Duration::from_millis(90));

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

    let first_frame = state
        .services
        .capture
        .capture_display(&target.id)
        .map_err(|err| err.to_string())?;
    let (phys_rect, first_rgba) = first_frame
        .crop_logical(selection)
        .map_err(|err| err.to_string())?;

    let stitcher = ScrollStitcher::new(phys_rect.width, phys_rect.height, first_rgba)
        .map_err(|err| err.to_string())?;
    let initial = ScrollProgress {
        active: true,
        width: stitcher.width(),
        height: stitcher.total_height(),
        frames: stitcher.frames_stitched(),
        hint: "Scroll down smoothly, then click Done".to_string(),
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stitcher_arc = Arc::new(Mutex::new(stitcher));

    if let Ok(mut guard) = state.active_scroll.write() {
        *guard = Some(ActiveScroll {
            stop_flag: stop_flag.clone(),
            stitcher: stitcher_arc.clone(),
        });
    }

    show_scroll_frame_window(app, selection);
    quick_access::set_scroll_progress(app, Some(initial.clone()));

    let app_handle = app.clone();
    let display_id = target.id.clone();

    std::thread::Builder::new()
        .name("kaptu-scroll-stitcher".to_string())
        .spawn(move || {
            while !stop_flag.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(150));
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let state = app_handle.state::<AppState>();
                let Ok(frame) = state.services.capture.capture_display(&display_id) else {
                    continue;
                };
                let Ok((_, cropped)) = frame.crop_logical(selection) else {
                    continue;
                };

                let progress_update = {
                    let Ok(mut s) = stitcher_arc.lock() else {
                        break;
                    };
                    match s.push_frame(&cropped) {
                        Ok(ScrollStitchOutcome::Appended { total_height, .. }) => {
                            Some(ScrollProgress {
                                active: true,
                                width: s.width(),
                                height: total_height,
                                frames: s.frames_stitched(),
                                hint: "Stitching smoothly…".to_string(),
                            })
                        }
                        Ok(ScrollStitchOutcome::NoOverlap) => Some(ScrollProgress {
                            active: true,
                            width: s.width(),
                            height: s.total_height(),
                            frames: s.frames_stitched(),
                            hint: "Scroll a bit slower for overlap".to_string(),
                        }),
                        Ok(ScrollStitchOutcome::MaxHeightReached { total_height }) => {
                            Some(ScrollProgress {
                                active: true,
                                width: s.width(),
                                height: total_height,
                                frames: s.frames_stitched(),
                                hint: "Max height reached — click Done".to_string(),
                            })
                        }
                        Ok(ScrollStitchOutcome::Unchanged) | Err(_) => None,
                    }
                };

                if let Some(progress) = progress_update {
                    quick_access::set_scroll_progress(&app_handle, Some(progress));
                }
            }
        })
        .map_err(|err| err.to_string())?;

    info!(
        width = initial.width,
        height = initial.height,
        display = %target.id,
        "started Scrolling Capture session"
    );
    Ok(initial)
}

/// Finish the active Scrolling Capture, encode the stitched PNG, copy/save,
/// record into History (3×3 Gallery), and present in Quick Access.
pub fn finish_scrolling_capture(app: &AppHandle) -> Result<CaptureCompleteResult, String> {
    close_scroll_frame_window(app);
    quick_access::set_scroll_progress(app, None);

    let state = app.state::<AppState>();
    let active = state
        .active_scroll
        .write()
        .map_err(|_| "failed to lock active scroll".to_string())?
        .take()
        .ok_or_else(|| "no active scrolling capture".to_string())?;

    active.stop_flag.store(true, Ordering::SeqCst);

    let (w, h, png_bytes) = {
        let guard = active
            .stitcher
            .lock()
            .map_err(|_| "failed to lock scroll stitcher".to_string())?;
        guard.finish_png().map_err(|err| err.to_string())?
    };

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

    let mut saved_path: Option<String> = None;
    if config.general.auto_save {
        let out_path: PathBuf = config.next_output_path("png");
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
        fs::write(&out_path, &png_bytes).map_err(|err| err.to_string())?;
        saved_path = Some(out_path.to_string_lossy().into_owned());
    }

    if config.history.enabled {
        if let Err(err) = state.history.push_png(
            w,
            h,
            CaptureMode::Scrolling,
            &png_bytes,
            copied,
            saved_path.clone(),
            config.history.max_entries,
        ) {
            warn!(error = %err, "failed to persist scrolling capture into history");
        } else {
            gallery::emit_gallery_update(app);
        }
    }

    let quick_access_item = if config.general.show_quick_access {
        Some(quick_access::push_capture(
            app,
            w,
            h,
            png_bytes,
            copied,
            saved_path.clone(),
        ))
    } else {
        None
    };

    info!(w, h, copied, ?saved_path, "scrolling capture finished");
    Ok(CaptureCompleteResult {
        width: w,
        height: h,
        copied,
        saved_path,
        quick_access_item,
    })
}

/// Abort the active Scrolling Capture and free all frame buffers immediately.
pub fn cancel_scrolling_capture(app: &AppHandle) {
    close_scroll_frame_window(app);
    quick_access::set_scroll_progress(app, None);
    let state = app.state::<AppState>();
    if let Ok(mut guard) = state.active_scroll.write()
        && let Some(active) = guard.take()
    {
        active.stop_flag.store(true, Ordering::SeqCst);
    }
}
