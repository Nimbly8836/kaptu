use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(not(target_os = "linux"))]
use kaptu_core::ScreenCorner;
use kaptu_core::{
    CaptureMode, DisplayFrameMeta, NormalizedRect, ScrollStitchOutcome, ScrollStitcher,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "linux"))]
use tauri::{LogicalPosition, Position};
use tracing::{info, warn};

use crate::capture_flow::{CaptureCompleteResult, hide_overlay_window_sync};
use crate::commands::AppState;
use crate::platform::overlay_handle_for_window;
use crate::record_flow::compute_floating_bar_position;
use crate::{gallery, quick_access, record_flow};

const SCROLL_BAR_WIDTH: f64 = 440.0;
const SCROLL_BAR_HEIGHT: f64 = 64.0;

/// Live progress snapshot emitted to the selection-following draggable `scroll-bar` pill.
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
    pub last_progress: Arc<Mutex<ScrollProgress>>,
}

/// Show the scrolling capture dashed border inside the single yabai/Hyprland-safe `input-hud` layer,
/// excluded from screen capture (`NSWindowSharingNone` on macOS) so it never leaks into pixels.
fn show_scroll_frame_window(
    app: &AppHandle,
    display: &DisplayFrameMeta,
    selection: NormalizedRect,
) {
    record_flow::show_hud_layer(app, display, false, false, Some(selection), "#38bdf8", true);
}

fn close_scroll_frame_window(app: &AppHandle) {
    record_flow::hide_hud_layer(app);
}

/// Show the freely draggable, selection-following `scroll-bar` pill strictly OUTSIDE `selection`
/// (excluded from OS capture and presented non-activating so scrolling never loses focus).
fn show_scroll_bar_window(
    app: &AppHandle,
    display: &DisplayFrameMeta,
    selection: NormalizedRect,
    progress: &ScrollProgress,
) {
    let app_handle = app.clone();
    let display_meta = display.clone();
    let (bar_x, bar_y) =
        compute_floating_bar_position(display, selection, SCROLL_BAR_WIDTH, SCROLL_BAR_HEIGHT);
    let payload = progress.clone();

    std::thread::spawn(move || {
        if app_handle.get_webview_window("scroll-bar").is_none() {
            let _ = WebviewWindowBuilder::new(
                &app_handle,
                "scroll-bar",
                WebviewUrl::App("index.html?view=scroll-bar".into()),
            )
            .title("Kaptu Scrolling")
            .inner_size(SCROLL_BAR_WIDTH, SCROLL_BAR_HEIGHT)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .resizable(false)
            .focused(false)
            .skip_taskbar(true)
            .accept_first_mouse(true)
            .visible(false)
            .build();
        }

        let app_main = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            let Some(window) = app_main.get_webview_window("scroll-bar") else {
                return;
            };
            let state = app_main.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.set_capture_excluded(&handle, true);
            #[cfg(not(target_os = "linux"))]
            let _ = state.services.overlay.configure_floating_panel(
                &handle,
                ScreenCorner::TopRight,
                24,
                24,
            );
            #[cfg(target_os = "linux")]
            let (pos_x, pos_y) = (
                (bar_x - display_meta.logical_x).max(0.0),
                (bar_y - display_meta.logical_y).max(0.0),
            );
            #[cfg(not(target_os = "linux"))]
            let (pos_x, pos_y) = (bar_x, bar_y);

            let positioned = state
                .services
                .overlay
                .position_floating_window(
                    &handle,
                    pos_x,
                    pos_y,
                    SCROLL_BAR_WIDTH,
                    SCROLL_BAR_HEIGHT,
                )
                .unwrap_or(false);
            #[cfg(not(target_os = "linux"))]
            if !positioned {
                let _ = window.set_position(Position::Logical(LogicalPosition::new(bar_x, bar_y)));
            }
            #[cfg(target_os = "linux")]
            let _ = positioned;
            let _ = window.emit("kaptu://scroll-progress", &payload);
            let handled = state
                .services
                .overlay
                .show_passive_overlay(&handle, Some(&display_meta), false)
                .unwrap_or(false);
            if !handled {
                let _ = window.show();
            }
        });
    });
}

fn emit_scroll_bar_progress(app: &AppHandle, progress: Option<&ScrollProgress>) {
    let app_handle = app.clone();
    let payload = progress.cloned();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("scroll-bar") {
            let _ = window.emit("kaptu://scroll-progress", &payload);
            if payload.is_none() {
                let state = app_handle.state::<AppState>();
                let handle = overlay_handle_for_window(&window);
                let _ = state.services.overlay.hide_overlay(&handle);
                let _ = window.destroy();
            }
        }
    });
}

/// Read current scrolling progress (fetched by `ScrollBarView` on first mount).
pub fn current_scroll_progress(state: &AppState) -> Option<ScrollProgress> {
    let guard = state.active_scroll.read().ok()?;
    let active = guard.as_ref()?;
    active.last_progress.lock().ok().map(|p| p.clone())
}

/// Begin an interactive Scrolling Capture over `selection`.
///
/// Suspends the corner Quick Access preview, hides the capture overlay synchronously so the
/// underlying app is 100% live and scrollable, captures at ~15 FPS, incrementally stitches in
/// `kaptu-core::scroll`, and streams live progress to the selection-following `scroll-bar` pill.
pub fn start_scrolling_capture(
    app: &AppHandle,
    selection: NormalizedRect,
) -> Result<ScrollProgress, String> {
    if selection.width < 16.0 || selection.height < 32.0 {
        return Err("scrolling capture region is too small".to_string());
    }

    // Cancel any existing scroll session cleanly first.
    cancel_scrolling_capture(app);

    // Hide Quick Access and synchronously orderOut the overlay scrim BEFORE grabbing `first_frame`
    // so neither the dark overlay tint nor corner cards ever appear in frame 1.
    quick_access::suspend_for_activity(app);
    {
        let state = app.state::<AppState>();
        if let Ok(mut guard) = state.active_capture.write()
            && let Some(prev) = guard.take()
        {
            state.frames.remove(&prev.session.session_id.to_string());
        }
    }
    hide_overlay_window_sync(app);
    crate::capture_flow::schedule_overlay_idle_reap(app);
    std::thread::sleep(Duration::from_millis(140));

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

    let (phys_rect, first_rgba) = state
        .services
        .capture
        .capture_region(&target.id, selection)
        .map_err(|err| err.to_string())?;
    let expected_w = phys_rect.width;
    let expected_h = phys_rect.height;

    let stitcher = ScrollStitcher::new(phys_rect.width, phys_rect.height, first_rgba)
        .map_err(|err| err.to_string())?;
    let initial = ScrollProgress {
        active: true,
        width: stitcher.width(),
        height: stitcher.total_height(),
        frames: stitcher.frames_stitched(),
        hint: "Scroll down smoothly".to_string(),
    };

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stitcher_arc = Arc::new(Mutex::new(stitcher));
    let progress_arc = Arc::new(Mutex::new(initial.clone()));

    if let Ok(mut guard) = state.active_scroll.write() {
        *guard = Some(ActiveScroll {
            stop_flag: stop_flag.clone(),
            stitcher: stitcher_arc.clone(),
            last_progress: progress_arc.clone(),
        });
    }

    show_scroll_frame_window(app, &target, selection);
    show_scroll_bar_window(app, &target, selection, &initial);

    let app_handle = app.clone();
    let display_id = target.id.clone();

    std::thread::Builder::new()
        .name("kaptu-scroll-stitcher".to_string())
        .spawn(move || {
            let target_interval = Duration::from_millis(60);
            let mut consecutive_no_overlap = 0u32;
            while !stop_flag.load(Ordering::SeqCst) {
                let tick = Instant::now();
                if stop_flag.load(Ordering::SeqCst) {
                    break;
                }

                let state = app_handle.state::<AppState>();
                let (rect, cropped) = match state
                    .services
                    .capture
                    .capture_region(&display_id, selection)
                {
                    Ok(pair) => pair,
                    Err(err) => {
                        warn!(error = %err, "scroll capture_region error");
                        if let Some(rem) = target_interval.checked_sub(tick.elapsed()) {
                            std::thread::sleep(rem);
                        }
                        continue;
                    }
                };
                if rect.width != expected_w || rect.height != expected_h {
                    warn!(
                        got_w = rect.width,
                        got_h = rect.height,
                        expected_w,
                        expected_h,
                        "scroll frame dimension changed; skipping frame"
                    );
                    continue;
                }

                let progress_update = {
                    let Ok(mut s) = stitcher_arc.lock() else {
                        break;
                    };
                    match s.push_frame(&cropped) {
                        Ok(ScrollStitchOutcome::Appended { total_height, .. }) => {
                            consecutive_no_overlap = 0;
                            Some(ScrollProgress {
                                active: true,
                                width: s.width(),
                                height: total_height,
                                frames: s.frames_stitched(),
                                hint: "Stitching…".to_string(),
                            })
                        }
                        Ok(ScrollStitchOutcome::NoOverlap) => {
                            consecutive_no_overlap += 1;
                            if consecutive_no_overlap == 2
                                || consecutive_no_overlap.is_multiple_of(8)
                            {
                                Some(ScrollProgress {
                                    active: true,
                                    width: s.width(),
                                    height: s.total_height(),
                                    frames: s.frames_stitched(),
                                    hint: "Scroll slower to reconnect".to_string(),
                                })
                            } else {
                                None
                            }
                        }
                        Ok(ScrollStitchOutcome::MaxHeightReached { total_height }) => {
                            Some(ScrollProgress {
                                active: true,
                                width: s.width(),
                                height: total_height,
                                frames: s.frames_stitched(),
                                hint: "Max height reached".to_string(),
                            })
                        }
                        Ok(ScrollStitchOutcome::Unchanged) | Err(_) => None,
                    }
                };

                if let Some(progress) = progress_update {
                    if let Ok(mut slot) = progress_arc.lock() {
                        *slot = progress.clone();
                    }
                    emit_scroll_bar_progress(&app_handle, Some(&progress));
                }

                if let Some(rem) = target_interval.checked_sub(tick.elapsed()) {
                    std::thread::sleep(rem);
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
    emit_scroll_bar_progress(app, None);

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
    emit_scroll_bar_progress(app, None);
    let state = app.state::<AppState>();
    let was_active = if let Ok(mut guard) = state.active_scroll.write()
        && let Some(active) = guard.take()
    {
        active.stop_flag.store(true, Ordering::SeqCst);
        true
    } else {
        false
    };
    if was_active {
        quick_access::resume_after_activity(app);
    }
    crate::platform::trim_process_memory();
}
