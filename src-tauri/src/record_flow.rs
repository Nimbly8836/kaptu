use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use image::RgbaImage;
use image::imageops::{self, FilterType};
#[cfg(not(target_os = "linux"))]
use kaptu_core::ScreenCorner;
use kaptu_core::{
    DisplayFrameMeta, GifStreamWriter, HistoryMediaType, InputEvent, InputMonitorGuard,
    KeystrokeDisplayMode, NormalizedRect, RecordingCompleteResult, RecordingFormat,
    RecordingProgress, RecordingSpec, compute_scaled_dimensions,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "linux"))]
use tauri::{LogicalPosition, Position};
use tracing::{info, warn};

use crate::commands::AppState;
use crate::platform::overlay_handle_for_window;
#[cfg(not(target_os = "linux"))]
use crate::platform::span_window_to_display;

const RECORD_BAR_WIDTH: f64 = 440.0;
const RECORD_BAR_WIDTH_WITH_HINT: f64 = 532.0;
const RECORD_BAR_HEIGHT: f64 = 64.0;

#[derive(Debug, Clone, Serialize)]
pub struct InputHudConfigPayload {
    pub show_keystrokes: bool,
    pub show_mouse_clicks: bool,
    pub keystroke_mode: KeystrokeDisplayMode,
    pub cursor_halo: bool,
    pub display_x: f64,
    pub display_y: f64,
    pub display_width: f64,
    pub display_height: f64,
    /// Optional hollow dashed border rendered inside the full-screen `input-hud` layer
    /// (avoids spawning separate windows that tiling WMs like yabai or Hyprland would tile!).
    pub border_rect: Option<NormalizedRect>,
    pub border_color: String,
}

enum RecorderBackendHandle {
    ExternalProcess {
        child: Child,
        supports_sigusr2_pause: bool,
    },
    FrameLoop {
        stop_flag: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    },
}

/// Compact recording status snapshot exposed via `kaptu status` and `$XDG_RUNTIME_DIR/kaptu/recording.json`
/// so external status bars (e.g. Omarchy Quickshell `FileView`) display live state with zero polling.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingStatusSnapshot {
    pub recording: bool,
    pub paused: bool,
    pub elapsed_ms: u64,
    pub format: Option<RecordingFormat>,
    pub width: u32,
    pub height: u32,
    pub output: Option<String>,
}

impl RecordingStatusSnapshot {
    pub fn inactive() -> Self {
        Self {
            recording: false,
            paused: false,
            elapsed_ms: 0,
            format: None,
            width: 0,
            height: 0,
            output: None,
        }
    }
}

pub fn recording_state_file_path() -> PathBuf {
    // Prefer persistent `$XDG_STATE_HOME/kaptu/recording.json` (`~/.local/state/kaptu/recording.json`)
    // matching Omarchy's own Quickshell `FileView` state files so the inode persists across reboots.
    if let Some(state_home) = std::env::var_os("XDG_STATE_HOME")
        && !state_home.is_empty()
    {
        return PathBuf::from(state_home)
            .join("kaptu")
            .join("recording.json");
    }
    if let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".local")
            .join("state")
            .join("kaptu")
            .join("recording.json");
    }
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("kaptu").join("recording.json")
}

pub fn write_recording_state_file(snap: &RecordingStatusSnapshot) {
    let path = recording_state_file_path();
    let Some(dir) = path.parent() else {
        return;
    };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    let Ok(json) = serde_json::to_string(snap) else {
        return;
    };
    // Write IN-PLACE (`truncate(true)`) instead of `fs::rename` so the file inode stays
    // constant and Quickshell `FileView { watchChanges: true }` receives every inotify event.
    if let Ok(mut file) = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&path)
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
        }
        let _ = file.write_all(format!("{json}\n").as_bytes());
        let _ = file.flush();
    }
}

pub fn clear_recording_state_file() {
    write_recording_state_file(&RecordingStatusSnapshot::inactive());
}

pub fn recording_status_snapshot(app: &AppHandle) -> RecordingStatusSnapshot {
    let state = app.state::<AppState>();
    let Ok(guard) = state.active_recording.read() else {
        return RecordingStatusSnapshot::inactive();
    };
    let Some(rec) = guard.as_ref() else {
        return RecordingStatusSnapshot::inactive();
    };
    RecordingStatusSnapshot {
        recording: true,
        paused: rec.paused.load(Ordering::Relaxed),
        elapsed_ms: rec.elapsed_ms.load(Ordering::Relaxed),
        format: Some(rec.format),
        width: rec.width,
        height: rec.height,
        output: Some(rec.output_path.to_string_lossy().into_owned()),
    }
}

pub struct ActiveRecording {
    pub output_path: PathBuf,
    pub format: RecordingFormat,
    pub width: u32,
    pub height: u32,
    pub encoder_name: String,
    pub paused: Arc<AtomicBool>,
    pub elapsed_ms: Arc<AtomicU64>,
    pub show_keystrokes: Arc<AtomicBool>,
    pub show_mouse_clicks: Arc<AtomicBool>,
    pub keystroke_mode: Arc<Mutex<KeystrokeDisplayMode>>,
    pub stop_timer: Arc<AtomicBool>,
    pub display: DisplayFrameMeta,
    pub selection: NormalizedRect,
    pub poster_png: Option<Vec<u8>>,
    pub input_guard: Mutex<Option<Box<dyn InputMonitorGuard>>>,
    pub hint: Arc<Mutex<Option<String>>>,
    backend: Mutex<Option<RecorderBackendHandle>>,
}

#[cfg(any(target_os = "linux", test))]
fn format_recording_notification_body(
    duration_ms: u64,
    size_bytes: u64,
    copied_path: bool,
) -> String {
    let total_sec = (duration_ms / 1000).max(1);
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    let dur = format!("{mins}:{secs:02}");
    let size = if size_bytes >= 1024 * 1024 {
        format!("{:.1} MB", size_bytes as f64 / (1024.0 * 1024.0))
    } else if size_bytes >= 1024 {
        format!("{:.1} KB", size_bytes as f64 / 1024.0)
    } else {
        format!("{size_bytes} B")
    };
    if copied_path {
        format!("{dur} · {size} · Path copied")
    } else {
        format!("{dur} · {size}")
    }
}

/// Notify Omarchy's native top-bar system recording indicator (no-op on non-Omarchy systems).
fn refresh_omarchy_recording_indicator() {
    #[cfg(target_os = "linux")]
    {
        if let Some(shell_bin) =
            find_executable(&["omarchy-shell", "/usr/share/omarchy/bin/omarchy-shell"])
        {
            std::thread::spawn(move || {
                let _ = Command::new(shell_bin)
                    .args(["-q", "omarchy.indicators", "refresh"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            });
        }
    }
}

/// Send a native Omarchy (or freedesktop) transient notification when screen recording starts.
fn notify_recording_started(format: RecordingFormat, encoder: &str) {
    #[cfg(target_os = "linux")]
    {
        let fmt_label = match format {
            RecordingFormat::Mp4 => "MP4",
            RecordingFormat::Gif => "GIF",
        };
        let body = format!("{fmt_label} · {encoder}");
        std::thread::spawn(move || {
            if let Some(omarchy_notify) = find_executable(&[
                "omarchy-notification-send",
                "/usr/share/omarchy/bin/omarchy-notification-send",
            ]) {
                let _ = Command::new(omarchy_notify)
                    .args([
                        "--app-name",
                        "Kaptu",
                        "-u",
                        "low",
                        "-t",
                        "2200",
                        "--transient",
                        "Recording Started",
                        &body,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            } else if let Some(notify_send) = find_executable(&["notify-send"]) {
                let _ = Command::new(notify_send)
                    .args([
                        "-a",
                        "Kaptu",
                        "-t",
                        "2200",
                        "-h",
                        "int:transient:1",
                        "Recording Started",
                        &body,
                    ])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (format, encoder);
    }
}

/// Send a native Omarchy completion notification with thumbnail preview & Open/Cut actions.
fn notify_recording_saved(
    output_path: &str,
    duration_ms: u64,
    size_bytes: u64,
    copied_path: bool,
    poster_png: Option<Vec<u8>>,
) {
    #[cfg(target_os = "linux")]
    {
        let path_owned = output_path.to_string();
        let body = format_recording_notification_body(duration_ms, size_bytes, copied_path);
        std::thread::spawn(move || {
            let preview_path = poster_png.and_then(|bytes| {
                if bytes.is_empty() {
                    return None;
                }
                let base = std::env::var_os("XDG_RUNTIME_DIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let p = base.join(format!(
                    "kaptu-rec-preview-{}.png",
                    uuid::Uuid::new_v4().simple()
                ));
                fs::write(&p, bytes).ok()?;
                Some(p)
            });

            if let Some(omarchy_notify) = find_executable(&[
                "omarchy-notification-send",
                "/usr/share/omarchy/bin/omarchy-notification-send",
            ]) {
                let mut cmd = Command::new(omarchy_notify);
                cmd.args(["--app-name", "Kaptu", "-t", "8000"]);
                if let Some(ref preview) = preview_path {
                    cmd.arg("--image").arg(preview);
                }
                cmd.args(["Recording Saved", &body]);
                if find_executable(&["omaview"]).is_some() {
                    cmd.args(["--action", "Open", "omaview", "open"]);
                } else {
                    cmd.args(["--action", "Open", "xdg-open"]);
                }
                if find_executable(&["omacut"]).is_some() && path_owned.ends_with(".mp4") {
                    cmd.args(["--action", "Cut", "omacut"]);
                }
                cmd.args(["--with", &path_owned]);
                let _ = cmd
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            } else if let Some(notify_send) = find_executable(&["notify-send"]) {
                let mut cmd = Command::new(notify_send);
                cmd.args(["-a", "Kaptu", "-t", "6000"]);
                if let Some(ref preview) = preview_path {
                    cmd.arg("-i").arg(preview);
                }
                cmd.args(["Recording Saved", &body]);
                let _ = cmd
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }

            if let Some(preview) = preview_path {
                std::thread::sleep(Duration::from_secs(25));
                let _ = fs::remove_file(preview);
            }
        });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (
            output_path,
            duration_ms,
            size_bytes,
            copied_path,
            poster_png,
        );
    }
}

fn find_executable(candidates: &[&str]) -> Option<PathBuf> {
    for candidate in candidates {
        let p = PathBuf::from(candidate);
        if p.is_absolute() && p.exists() {
            return Some(p);
        }
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let full = dir.join(candidate);
                if full.exists() {
                    return Some(full);
                }
            }
        }
    }
    None
}

/// Show the single full-screen click-through `input-hud` layer (yabai & Hyprland safe!)
/// rendering the hollow dashed capture/recording border, keystroke pills, and click ripples.
pub fn show_hud_layer(
    app: &AppHandle,
    display: &DisplayFrameMeta,
    show_keystrokes: bool,
    show_mouse_clicks: bool,
    border_rect: Option<NormalizedRect>,
    border_color: &str,
    exclude_from_capture: bool,
) {
    let app_handle = app.clone();
    let display_meta = display.clone();
    let (keystroke_mode, cursor_halo) = app
        .state::<AppState>()
        .config
        .read()
        .map(|cfg| {
            (
                cfg.general.recording_keystroke_mode,
                cfg.general.recording_cursor_halo,
            )
        })
        .unwrap_or((KeystrokeDisplayMode::ShortcutsOnly, false));
    let payload = InputHudConfigPayload {
        show_keystrokes,
        show_mouse_clicks,
        keystroke_mode,
        cursor_halo,
        display_x: display.logical_x,
        display_y: display.logical_y,
        display_width: display.logical_width,
        display_height: display.logical_height,
        border_rect,
        border_color: border_color.to_string(),
    };

    if let Ok(mut guard) = app.state::<AppState>().input_hud_config.write() {
        *guard = Some(payload.clone());
    }

    std::thread::spawn(move || {
        if app_handle.get_webview_window("input-hud").is_none() {
            let _ = WebviewWindowBuilder::new(
                &app_handle,
                "input-hud",
                WebviewUrl::App("index.html?view=input-hud".into()),
            )
            .title("Kaptu Input HUD")
            .inner_size(
                display_meta.logical_width.max(320.0),
                display_meta.logical_height.max(200.0),
            )
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .resizable(false)
            .focused(false)
            .skip_taskbar(true)
            .visible(false)
            .build();
        }

        let app_main = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            let Some(window) = app_main.get_webview_window("input-hud") else {
                return;
            };
            let state = app_main.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state
                .services
                .overlay
                .set_capture_excluded(&handle, exclude_from_capture);
            let _ = window.emit("kaptu://input-hud-config", &payload);

            // On Linux, `show_passive_overlay(..., true)` places `input-hud` on Layer::Top
            // (strictly BELOW `record-bar` / `scroll-bar` on Layer::Overlay) and realizes it cleanly.
            // On macOS, it uses NSScreenSaverWindowLevel + Stationary + IgnoresMouseEvents.
            let handled = state
                .services
                .overlay
                .show_passive_overlay(&handle, Some(&display_meta), true)
                .unwrap_or(false);
            if !handled {
                let _ = state.services.overlay.show_overlay(&handle, &display_meta);
                let _ = window.show();
                #[cfg(not(target_os = "linux"))]
                span_window_to_display(&window, &display_meta);
            }
            // On Linux, `show_passive_overlay(..., true)` applies a truly empty 0x0 Cairo input
            // region synchronously on the realized GtkWidget/GdkWindow (avoiding tao's async
            // `CursorIgnoreEvents` `.unwrap()` panic). On macOS/Windows, also call Tauri's API.
            #[cfg(not(target_os = "linux"))]
            let _ = window.set_ignore_cursor_events(true);
        });
    });
}

/// Read current click-through HUD configuration (fetched by `InputHudView` on first mount).
pub fn current_input_hud_config(state: &AppState) -> Option<InputHudConfigPayload> {
    state
        .input_hud_config
        .read()
        .ok()
        .and_then(|guard| guard.clone())
}

/// Close and destroy the unified click-through `input-hud` layer so its full-screen
/// WebKitWebProcess & backing store are completely freed when recording/scrolling ends.
pub fn hide_hud_layer(app: &AppHandle) {
    if let Ok(mut guard) = app.state::<AppState>().input_hud_config.write() {
        *guard = None;
    }
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("input-hud") {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&win);
            let _ = state.services.overlay.hide_overlay(&handle);
            let _ = win.destroy();
        }
    });
}

/// Compute a smart initial position for a freely draggable floating pill (`record-bar`,
/// `scroll-bar`, or `countdown`) strictly OUTSIDE `selection`
/// (`below -> above -> right -> left -> top-center`).
pub fn compute_floating_bar_position(
    display: &DisplayFrameMeta,
    selection: NormalizedRect,
    bar_w: f64,
    bar_h: f64,
) -> (f64, f64) {
    let margin = 18.0;
    let gap = 16.0;
    let min_x = display.logical_x + margin;
    let max_x = (display.logical_x + display.logical_width - bar_w - margin).max(min_x);
    let min_y = display.logical_y + 42.0;
    let max_y = (display.logical_y + display.logical_height - bar_h - 24.0).max(min_y);

    let center_x = (selection.x + selection.width * 0.5 - bar_w * 0.5).clamp(min_x, max_x);
    let center_y = (selection.y + selection.height * 0.5 - bar_h * 0.5).clamp(min_y, max_y);

    let below_y = selection.y + selection.height + gap;
    if below_y <= max_y {
        return (center_x, below_y);
    }

    let above_y = selection.y - bar_h - gap;
    if above_y >= min_y {
        return (center_x, above_y);
    }

    let right_x = selection.x + selection.width + gap;
    if right_x <= max_x {
        return (right_x, center_y);
    }

    let left_x = selection.x - bar_w - gap;
    if left_x >= min_x {
        return (left_x, center_y);
    }

    // Fullscreen fallback: park unobtrusively at top-center (also excluded from capture).
    (center_x, min_y)
}

fn show_record_bar_window(
    app: &AppHandle,
    display: &DisplayFrameMeta,
    selection: NormalizedRect,
    progress: &RecordingProgress,
) {
    let app_handle = app.clone();
    let display_meta = display.clone();
    let bar_w = if progress.hint.is_some() {
        RECORD_BAR_WIDTH_WITH_HINT
    } else {
        RECORD_BAR_WIDTH
    };
    let (bar_x, bar_y) =
        compute_floating_bar_position(display, selection, bar_w, RECORD_BAR_HEIGHT);
    let progress_payload = progress.clone();

    std::thread::spawn(move || {
        if app_handle.get_webview_window("record-bar").is_none() {
            let _ = WebviewWindowBuilder::new(
                &app_handle,
                "record-bar",
                WebviewUrl::App("index.html?view=record-bar".into()),
            )
            .title("Kaptu Recording")
            .inner_size(bar_w, RECORD_BAR_HEIGHT)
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
            let Some(window) = app_main.get_webview_window("record-bar") else {
                return;
            };
            let state = app_main.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.set_capture_excluded(&handle, true);
            // On macOS, NSStatusWindowLevel + Stationary prevents yabai from tiling the floating pill;
            // on Linux, `position_floating_window` anchors TOP|LEFT at exact monitor-local offsets
            // strictly OUTSIDE `selection` (and `show_passive_overlay` sets `no_screen_share = true`).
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
                .position_floating_window(&handle, pos_x, pos_y, bar_w, RECORD_BAR_HEIGHT)
                .unwrap_or(false);
            #[cfg(not(target_os = "linux"))]
            if !positioned {
                let _ = window.set_position(Position::Logical(LogicalPosition::new(bar_x, bar_y)));
            }
            #[cfg(target_os = "linux")]
            let _ = positioned;
            let _ = window.emit("kaptu://recording-progress", &progress_payload);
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

fn try_start_input_monitor(
    app: &AppHandle,
    show_keys: Arc<AtomicBool>,
    show_clicks: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
) -> Result<Box<dyn InputMonitorGuard>, String> {
    let state = app.state::<AppState>();
    let app_ev = app.clone();
    state
        .services
        .input
        .start(Arc::new(move |event: InputEvent| {
            if paused.load(Ordering::Relaxed) {
                return;
            }
            let allow = match &event {
                InputEvent::KeyDown { .. } => show_keys.load(Ordering::Relaxed),
                InputEvent::MouseClick { .. }
                | InputEvent::MouseUp { .. }
                | InputEvent::MouseMove { .. } => show_clicks.load(Ordering::Relaxed),
            };
            if allow && let Some(win) = app_ev.get_webview_window("input-hud") {
                let _ = win.emit("kaptu://input-event", &event);
            }
        }))
        .map_err(|err| err.to_string())
}

fn emit_record_bar_progress(app: &AppHandle, progress: Option<&RecordingProgress>) {
    let app_handle = app.clone();
    let payload = progress.cloned();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("record-bar") {
            let _ = window.emit("kaptu://recording-progress", &payload);
            if payload.is_none() {
                let state = app_handle.state::<AppState>();
                let handle = overlay_handle_for_window(&window);
                let _ = state.services.overlay.hide_overlay(&handle);
                let _ = window.destroy();
            }
        }
    });
}

/// Read current recording progress (called by `RecordBarView` on mount).
pub fn current_recording_progress(state: &AppState) -> Option<RecordingProgress> {
    let guard = state.active_recording.read().ok()?;
    let active = guard.as_ref()?;
    let keystroke_mode = active
        .keystroke_mode
        .lock()
        .map(|m| *m)
        .unwrap_or(KeystrokeDisplayMode::ShortcutsOnly);
    Some(RecordingProgress {
        active: true,
        paused: active.paused.load(Ordering::Relaxed),
        elapsed_ms: active.elapsed_ms.load(Ordering::Relaxed),
        width: active.width,
        height: active.height,
        format: active.format,
        show_keystrokes: active.show_keystrokes.load(Ordering::Relaxed),
        show_mouse_clicks: active.show_mouse_clicks.load(Ordering::Relaxed),
        keystroke_mode,
        encoder: active.encoder_name.clone(),
        hint: active.hint.lock().ok().and_then(|h| h.clone()),
    })
}

/// Start an interactive Screen Recording (MP4 or GIF) with optional Audio, Pause/Resume,
/// Keystroke & Mouse Click HUD, and a freely draggable floating control pill.
pub fn start_recording(app: &AppHandle, spec: RecordingSpec) -> Result<RecordingProgress, String> {
    if spec.selection.width < 16.0 || spec.selection.height < 16.0 {
        return Err("recording region is too small".to_string());
    }

    if app
        .state::<AppState>()
        .active_recording
        .read()
        .is_ok_and(|g| g.is_some())
    {
        let _ = stop_recording(app);
    }

    if let Ok(mut guard) = app.state::<AppState>().active_capture.write()
        && let Some(prev) = guard.take()
    {
        app.state::<AppState>()
            .frames
            .remove(&prev.session.session_id.to_string());
    }
    crate::quick_access::suspend_for_activity(app);
    crate::capture_flow::hide_overlay_window_sync(app);
    crate::capture_flow::schedule_overlay_idle_reap(app);
    std::thread::sleep(Duration::from_millis(120));

    let state = app.state::<AppState>();
    let displays = state
        .services
        .capture
        .list_displays()
        .map_err(|err| err.to_string())?;
    let target = displays
        .iter()
        .find(|d| spec.selection.intersect(d.logical_rect()).is_some())
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first())
        .cloned()
        .ok_or_else(|| "no active display found for recording".to_string())?;

    // If the user explicitly chose a keystroke display mode in the quick recording card,
    // apply and auto-persist it into config.toml right away.
    if let Some(requested_mode) = spec.keystroke_mode
        && let Ok(mut cfg_guard) = state.config.write()
        && cfg_guard.general.recording_keystroke_mode != requested_mode
    {
        cfg_guard.general.recording_keystroke_mode = requested_mode;
        let _ = cfg_guard.save_default();
        let _ = app.emit("kaptu://config-updated", &*cfg_guard);
    }

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();
    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;

    let show_keys = Arc::new(AtomicBool::new(spec.show_keystrokes));
    let show_clicks = Arc::new(AtomicBool::new(spec.show_mouse_clicks));
    let keystroke_mode = Arc::new(Mutex::new(
        spec.keystroke_mode
            .unwrap_or(config.general.recording_keystroke_mode),
    ));
    let paused = Arc::new(AtomicBool::new(false));
    let elapsed_ms = Arc::new(AtomicU64::new(0));
    let mut hud_hint: Option<String> = None;

    // Capture a lightweight PNG poster thumbnail of the recorded region before starting the
    // encoder so finished videos & GIFs appear immediately in the 3×3 Capture Gallery.
    let poster_png = state
        .services
        .capture
        .capture_region(&target.id, spec.selection)
        .ok()
        .and_then(|(rect, rgba)| {
            let (tw, th) = compute_scaled_dimensions(rect.width, rect.height, 960);
            if tw == rect.width && th == rect.height {
                kaptu_core::render::encode_rgba_to_png(rect.width, rect.height, &rgba).ok()
            } else {
                let img = RgbaImage::from_raw(rect.width, rect.height, rgba)?;
                let resized = imageops::resize(&img, tw, th, FilterType::Triangle);
                kaptu_core::render::encode_rgba_to_png(tw, th, resized.as_raw()).ok()
            }
        });

    // Single yabai/Hyprland-safe click-through overlay renders the dashed border + keystrokes + clicks.
    // Exclude from capture only when neither keystrokes nor clicks are requested.
    show_hud_layer(
        app,
        &target,
        spec.show_keystrokes,
        spec.show_mouse_clicks,
        Some(spec.selection),
        "#f43f5e",
        !spec.show_keystrokes && !spec.show_mouse_clicks,
    );

    let input_guard = if spec.show_keystrokes || spec.show_mouse_clicks {
        match try_start_input_monitor(app, show_keys.clone(), show_clicks.clone(), paused.clone()) {
            Ok(guard) => Some(guard),
            Err(err) => {
                warn!(error = %err, "input monitor unavailable; continuing recording without key/click HUD");
                hud_hint = Some(err);
                None
            }
        }
    } else {
        None
    };

    let phys_rect = spec
        .selection
        .to_physical_in_display(&target)
        .ok_or_else(|| "recording selection outside display".to_string())?;

    let (actual_format, output_path, out_w, out_h, encoder_name, backend_handle) =
        match spawn_recorder_backend(
            app,
            &target,
            spec.selection,
            phys_rect.width,
            phys_rect.height,
            &spec,
            &config,
            paused.clone(),
        ) {
            Ok(started) => started,
            Err(err) => {
                hide_hud_layer(app);
                clear_recording_state_file();
                crate::quick_access::resume_after_activity(app);
                return Err(err);
            }
        };

    let stop_timer = Arc::new(AtomicBool::new(false));

    let initial_keystroke_mode = keystroke_mode
        .lock()
        .map(|m| *m)
        .unwrap_or(KeystrokeDisplayMode::ShortcutsOnly);
    let initial_progress = RecordingProgress {
        active: true,
        paused: false,
        elapsed_ms: 0,
        width: out_w,
        height: out_h,
        format: actual_format,
        show_keystrokes: spec.show_keystrokes,
        show_mouse_clicks: spec.show_mouse_clicks,
        keystroke_mode: initial_keystroke_mode,
        encoder: encoder_name.clone(),
        hint: hud_hint.clone(),
    };

    let hint_shared = Arc::new(Mutex::new(hud_hint.clone()));

    if let Ok(mut guard) = state.active_recording.write() {
        *guard = Some(ActiveRecording {
            output_path,
            format: actual_format,
            width: out_w,
            height: out_h,
            encoder_name: encoder_name.clone(),
            paused: paused.clone(),
            elapsed_ms: elapsed_ms.clone(),
            show_keystrokes: show_keys.clone(),
            show_mouse_clicks: show_clicks.clone(),
            keystroke_mode: keystroke_mode.clone(),
            stop_timer: stop_timer.clone(),
            display: target.clone(),
            selection: spec.selection,
            poster_png,
            input_guard: Mutex::new(input_guard),
            hint: hint_shared.clone(),
            backend: Mutex::new(Some(backend_handle)),
        });
    }

    show_record_bar_window(app, &target, spec.selection, &initial_progress);
    write_recording_state_file(&recording_status_snapshot(app));
    refresh_omarchy_recording_indicator();
    crate::tray::set_recording_indicator(app, true);
    notify_recording_started(actual_format, &encoder_name);

    // Timer thread tracks active (unpaused) elapsed milliseconds cleanly.
    let app_timer = app.clone();
    let mode_for_timer = keystroke_mode.clone();
    let hint_for_timer = hint_shared.clone();
    std::thread::Builder::new()
        .name("kaptu-record-timer".to_string())
        .spawn(move || {
            let mut last_tick = Instant::now();
            let mut last_file_sec: u64 = 0;
            while !stop_timer.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
                if stop_timer.load(Ordering::SeqCst) {
                    break;
                }
                let now = Instant::now();
                let is_paused = paused.load(Ordering::Relaxed);
                if !is_paused {
                    let delta = now.duration_since(last_tick).as_millis() as u64;
                    elapsed_ms.fetch_add(delta, Ordering::Relaxed);
                }
                last_tick = now;

                let cur_ms = elapsed_ms.load(Ordering::Relaxed);
                let cur_sec = cur_ms / 1000;
                if cur_sec != last_file_sec {
                    last_file_sec = cur_sec;
                    write_recording_state_file(&recording_status_snapshot(&app_timer));
                }

                let cur_mode = mode_for_timer
                    .lock()
                    .map(|m| *m)
                    .unwrap_or(KeystrokeDisplayMode::ShortcutsOnly);
                let cur_hint = hint_for_timer.lock().ok().and_then(|h| h.clone());
                let progress = RecordingProgress {
                    active: true,
                    paused: is_paused,
                    elapsed_ms: cur_ms,
                    width: out_w,
                    height: out_h,
                    format: actual_format,
                    show_keystrokes: show_keys.load(Ordering::Relaxed),
                    show_mouse_clicks: show_clicks.load(Ordering::Relaxed),
                    keystroke_mode: cur_mode,
                    encoder: encoder_name.clone(),
                    hint: cur_hint,
                };
                emit_record_bar_progress(&app_timer, Some(&progress));
            }
        })
        .ok();

    info!(
        width = out_w,
        height = out_h,
        ?actual_format,
        mic = spec.record_microphone,
        system_audio = spec.record_system_audio,
        "started screen recording"
    );
    Ok(initial_progress)
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Default)]
struct LinuxAudioSources {
    system_monitor: Option<String>,
    microphone: Option<String>,
}

#[cfg(target_os = "linux")]
fn run_pactl_stdout(args: &[&str]) -> Option<String> {
    let out = Command::new("pactl")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

/// Parse `pactl list short sources` and select the best desktop monitor (`.monitor`) and
/// real microphone (non-`.monitor`) source names, preferring `default_sink` / `default_source`.
#[cfg(any(target_os = "linux", test))]
fn pick_linux_audio_sources(
    default_sink: Option<&str>,
    default_source: Option<&str>,
    short_sources_output: &str,
) -> (Option<String>, Option<String>) {
    let sources: Vec<&str> = short_sources_output
        .lines()
        .filter_map(|line| line.split_whitespace().nth(1))
        .collect();

    let system_monitor = default_sink
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|sink| {
            if sink.ends_with(".monitor") {
                sink.to_string()
            } else {
                format!("{sink}.monitor")
            }
        })
        .or_else(|| {
            sources
                .iter()
                .find(|name| name.ends_with(".monitor"))
                .map(|s| (*s).to_string())
        });

    let microphone = default_source
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.ends_with(".monitor"))
        .map(ToString::to_string)
        .or_else(|| {
            sources
                .iter()
                .find(|name| !name.ends_with(".monitor"))
                .map(|s| (*s).to_string())
        });

    (system_monitor, microphone)
}

#[cfg(target_os = "linux")]
fn resolve_linux_audio_sources() -> LinuxAudioSources {
    let mut default_sink = run_pactl_stdout(&["get-default-sink"]);
    let mut default_source = run_pactl_stdout(&["get-default-source"]);

    if (default_sink.is_none() || default_source.is_none())
        && let Some(info_out) = run_pactl_stdout(&["info"])
    {
        for line in info_out.lines() {
            if default_sink.is_none()
                && let Some(val) = line.strip_prefix("Default Sink:")
            {
                let v = val.trim();
                if !v.is_empty() {
                    default_sink = Some(v.to_string());
                }
            } else if default_source.is_none()
                && let Some(val) = line.strip_prefix("Default Source:")
            {
                let v = val.trim();
                if !v.is_empty() {
                    default_source = Some(v.to_string());
                }
            }
        }
    }

    let short_sources = run_pactl_stdout(&["list", "short", "sources"]).unwrap_or_default();
    let (system_monitor, microphone) = pick_linux_audio_sources(
        default_sink.as_deref(),
        default_source.as_deref(),
        &short_sources,
    );

    info!(
        system_monitor = ?system_monitor,
        microphone = ?microphone,
        "resolved Linux PipeWire/PulseAudio recording sources"
    );

    LinuxAudioSources {
        system_monitor,
        microphone,
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_recorder_backend(
    app: &AppHandle,
    target: &DisplayFrameMeta,
    selection: NormalizedRect,
    phys_w: u32,
    phys_h: u32,
    spec: &RecordingSpec,
    config: &kaptu_core::KaptuConfig,
    paused: Arc<AtomicBool>,
) -> Result<
    (
        RecordingFormat,
        PathBuf,
        u32,
        u32,
        String,
        RecorderBackendHandle,
    ),
    String,
> {
    if spec.format == RecordingFormat::Mp4 {
        #[cfg(target_os = "linux")]
        let linux_audio = if spec.record_microphone || spec.record_system_audio {
            resolve_linux_audio_sources()
        } else {
            LinuxAudioSources::default()
        };

        let ffmpeg_candidates: &[&str] = &[
            "ffmpeg",
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
            "/usr/bin/ffmpeg",
        ];
        let has_ffmpeg = find_executable(ffmpeg_candidates).is_some();

        // 0. Linux GPU zero-copy recorder (`gpu-screen-recorder` — pre-installed on Omarchy!).
        // Uses KMS/VA-API/NVENC/QSV directly on the GPU for locked 60 FPS with VFR content
        // adaptation, <2% CPU, native region crop, native SIGUSR2 pause, and native dual-mix audio.
        #[cfg(target_os = "linux")]
        if let Some(bin) = find_executable(&["gpu-screen-recorder"]) {
            let out_path = config.next_output_path("mp4");
            let is_full_display = selection.width >= target.logical_width - 4.0
                && selection.height >= target.logical_height - 4.0
                && (selection.x - target.logical_x).abs() <= 4.0
                && (selection.y - target.logical_y).abs() <= 4.0;

            let capture_target = if is_full_display && !target.id.trim().is_empty() {
                target.id.clone()
            } else {
                let rw = selection.width.round().max(16.0) as u32;
                let rh = selection.height.round().max(16.0) as u32;
                let rx = selection.x.round() as i32;
                let ry = selection.y.round() as i32;
                format!("{rw}x{rh}+{rx}+{ry}")
            };

            let mut cmd = Command::new(bin);
            cmd.args([
                "-w",
                &capture_target,
                "-f",
                "60",
                "-fm",
                "vfr",
                "-c",
                "mp4",
                "-k",
                "h264",
                "-ac",
                "aac",
                "-fallback-cpu-encoding",
                "yes",
            ]);

            let audio_label = match (spec.record_system_audio, spec.record_microphone) {
                (true, true) => {
                    cmd.args(["-a", "default_output|default_input"]);
                    " + System + Mic"
                }
                (true, false) => {
                    cmd.args(["-a", "default_output"]);
                    " + System"
                }
                (false, true) => {
                    cmd.args(["-a", "default_input"]);
                    " + Mic"
                }
                (false, false) => "",
            };
            cmd.arg("-o").arg(&out_path);

            if let Ok(mut child) = cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            {
                std::thread::sleep(Duration::from_millis(260));
                match child.try_wait() {
                    Ok(None) => {
                        info!(
                            target = %capture_target,
                            audio = audio_label,
                            "started gpu-screen-recorder (60fps VFR GPU)"
                        );
                        return Ok((
                            RecordingFormat::Mp4,
                            out_path,
                            phys_w,
                            phys_h,
                            format!("gpu-screen-recorder (60fps GPU{audio_label})"),
                            RecorderBackendHandle::ExternalProcess {
                                child,
                                supports_sigusr2_pause: true,
                            },
                        ));
                    }
                    Ok(Some(status)) => {
                        let mut err_msg = String::new();
                        if let Some(mut err_pipe) = child.stderr.take() {
                            let _ = std::io::Read::read_to_string(&mut err_pipe, &mut err_msg);
                        }
                        warn!(
                            %status,
                            stderr = err_msg.trim(),
                            "gpu-screen-recorder exited prematurely; falling back to next recorder"
                        );
                        let _ = fs::remove_file(&out_path);
                    }
                    Err(err) => {
                        warn!(error = %err, "failed to probe gpu-screen-recorder; falling back");
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = fs::remove_file(&out_path);
                    }
                }
            }
        }

        // 1. Linux Wayland native hardware GPU recorders (`wl-screenrec` / `wf-recorder`).
        // Note: both tools accept only ONE audio device at a time; when BOTH system audio and
        // microphone are requested and `ffmpeg` is available, skip directly to `ffmpeg` so we can
        // natively mix both PipeWire streams (`amix`).
        #[cfg(target_os = "linux")]
        let skip_single_audio_recorder =
            spec.record_system_audio && spec.record_microphone && has_ffmpeg;

        #[cfg(target_os = "linux")]
        if !skip_single_audio_recorder {
            let geom = format!(
                "{},{} {}x{}",
                selection.x.round() as i32,
                selection.y.round() as i32,
                selection.width.round().max(2.0) as u32,
                selection.height.round().max(2.0) as u32
            );
            let out_path = config.next_output_path("mp4");

            // Resolve the exact PipeWire/PulseAudio source requested by the user:
            // - System Audio -> `<default_sink>.monitor` (NEVER bare `--audio` / `-a`, which records mic!)
            // - Microphone   -> `<default_source>` (non-monitor input)
            let single_audio_device: Option<String> = if spec.record_system_audio {
                linux_audio.system_monitor.clone()
            } else if spec.record_microphone {
                linux_audio.microphone.clone()
            } else {
                None
            };
            let audio_label = if spec.record_system_audio && single_audio_device.is_some() {
                " + System"
            } else if spec.record_microphone {
                " + Mic"
            } else {
                ""
            };

            if let Some(bin) = find_executable(&["wl-screenrec"]) {
                let mut cmd = Command::new(bin);
                cmd.args(["-g", &geom, "-f"]).arg(&out_path);
                if let Some(dev) = &single_audio_device {
                    cmd.args(["--audio", "--audio-device", dev]);
                } else if spec.record_microphone {
                    cmd.arg("--audio");
                }
                if let Ok(mut child) = cmd
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                {
                    // Probe briefly: on ARM64 / Asahi or GPUs without VA-API, `wl-screenrec`
                    // exits immediately; detect that and fall through to wf-recorder / ffmpeg / GIF.
                    std::thread::sleep(Duration::from_millis(180));
                    match child.try_wait() {
                        Ok(None) => {
                            return Ok((
                                RecordingFormat::Mp4,
                                out_path,
                                phys_w,
                                phys_h,
                                format!("wl-screenrec (GPU{audio_label})"),
                                RecorderBackendHandle::ExternalProcess {
                                    child,
                                    supports_sigusr2_pause: false,
                                },
                            ));
                        }
                        Ok(Some(status)) => {
                            let mut err_msg = String::new();
                            if let Some(mut err_pipe) = child.stderr.take() {
                                let _ = std::io::Read::read_to_string(&mut err_pipe, &mut err_msg);
                            }
                            warn!(
                                %status,
                                stderr = err_msg.trim(),
                                "wl-screenrec exited prematurely; falling back to next recorder"
                            );
                            let _ = fs::remove_file(&out_path);
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to probe wl-screenrec; falling back");
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = fs::remove_file(&out_path);
                        }
                    }
                }
            }

            if let Some(bin) = find_executable(&["wf-recorder"]) {
                let mut cmd = Command::new(bin);
                cmd.args(["-g", &geom, "-f"]).arg(&out_path);
                if let Some(dev) = &single_audio_device {
                    // wf-recorder uses getopt_long optional-arg for `--audio=DEVICE`
                    cmd.arg(format!("--audio={dev}"));
                } else if spec.record_microphone {
                    cmd.arg("-a");
                }
                if let Ok(mut child) = cmd
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::piped())
                    .spawn()
                {
                    std::thread::sleep(Duration::from_millis(180));
                    match child.try_wait() {
                        Ok(None) => {
                            return Ok((
                                RecordingFormat::Mp4,
                                out_path,
                                phys_w,
                                phys_h,
                                format!("wf-recorder{audio_label}"),
                                RecorderBackendHandle::ExternalProcess {
                                    child,
                                    supports_sigusr2_pause: false,
                                },
                            ));
                        }
                        Ok(Some(status)) => {
                            let mut err_msg = String::new();
                            if let Some(mut err_pipe) = child.stderr.take() {
                                let _ = std::io::Read::read_to_string(&mut err_pipe, &mut err_msg);
                            }
                            warn!(
                                %status,
                                stderr = err_msg.trim(),
                                "wf-recorder exited prematurely; falling back to next recorder"
                            );
                            let _ = fs::remove_file(&out_path);
                        }
                        Err(err) => {
                            warn!(error = %err, "failed to probe wf-recorder; falling back");
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = fs::remove_file(&out_path);
                        }
                    }
                }
            }
        }

        // 2. External system `ffmpeg` CLI pipe (never statically linked — license-safe, supports true Pause/Resume!)
        let _ = has_ffmpeg;
        if let Some(ffmpeg_bin) = find_executable(ffmpeg_candidates) {
            let out_path = config.next_output_path("mp4");
            let fps = spec.fps.clamp(10, 30);
            let (enc_w, enc_h) = compute_scaled_dimensions(phys_w, phys_h, 1920);
            let stop_flag = Arc::new(AtomicBool::new(false));
            let stop_loop = stop_flag.clone();
            let app_loop = app.clone();
            let display_id = target.id.clone();
            let out_path_thread = out_path.clone();
            let want_mic = spec.record_microphone;
            let want_system = spec.record_system_audio;
            #[cfg(target_os = "linux")]
            let sys_dev = if want_system {
                linux_audio.system_monitor.clone()
            } else {
                None
            };
            #[cfg(target_os = "linux")]
            let mic_dev = if want_mic {
                linux_audio
                    .microphone
                    .clone()
                    .or_else(|| Some("default".to_string()))
            } else {
                None
            };

            let audio_tag = match (want_system, want_mic) {
                (true, true) => "ffmpeg (MP4 + System + Mic)",
                (true, false) => "ffmpeg (MP4 + System)",
                (false, true) => "ffmpeg (MP4 + Mic)",
                (false, false) => "ffmpeg (MP4)",
            };

            let join = std::thread::Builder::new()
                .name("kaptu-ffmpeg-pipe".to_string())
                .spawn(move || {
                    let size_arg = format!("{enc_w}x{enc_h}");
                    let fps_arg = fps.to_string();

                    #[cfg(target_os = "macos")]
                    let codec_args = ["-c:v", "h264_videotoolbox", "-b:v", "8M"];
                    #[cfg(not(target_os = "macos"))]
                    let codec_args = [
                        "-c:v",
                        "libx264",
                        "-preset",
                        "ultrafast",
                        "-tune",
                        "zerolatency",
                        "-crf",
                        "23",
                    ];

                    let spawn_ffmpeg = |with_audio: bool| -> Option<Child> {
                        let mut cmd = Command::new(&ffmpeg_bin);
                        cmd.args([
                            "-y",
                            "-loglevel",
                            "error",
                            "-use_wallclock_as_timestamps",
                            "1",
                            "-f",
                            "rawvideo",
                            "-pixel_format",
                            "rgba",
                            "-video_size",
                            &size_arg,
                            "-framerate",
                            &fps_arg,
                            "-i",
                            "pipe:0",
                        ]);
                        if with_audio {
                            #[cfg(target_os = "macos")]
                            if want_mic {
                                cmd.args([
                                    "-f",
                                    "avfoundation",
                                    "-i",
                                    ":0",
                                    "-c:a",
                                    "aac",
                                    "-ac",
                                    "2",
                                    "-shortest",
                                ]);
                            }
                            #[cfg(target_os = "linux")]
                            match (&sys_dev, &mic_dev) {
                                (Some(sys), Some(mic)) => {
                                    cmd.args([
                                        "-f",
                                        "pulse",
                                        "-i",
                                        sys.as_str(),
                                        "-f",
                                        "pulse",
                                        "-i",
                                        mic.as_str(),
                                        "-filter_complex",
                                        "[1:a][2:a]amix=inputs=2:duration=longest:dropout_transition=2[aout]",
                                        "-map",
                                        "0:v:0",
                                        "-map",
                                        "[aout]",
                                        "-c:a",
                                        "aac",
                                        "-ac",
                                        "2",
                                        "-shortest",
                                    ]);
                                }
                                (Some(sys), None) => {
                                    cmd.args([
                                        "-f",
                                        "pulse",
                                        "-i",
                                        sys.as_str(),
                                        "-map",
                                        "0:v:0",
                                        "-map",
                                        "1:a:0",
                                        "-c:a",
                                        "aac",
                                        "-ac",
                                        "2",
                                        "-shortest",
                                    ]);
                                }
                                (None, Some(mic)) => {
                                    cmd.args([
                                        "-f",
                                        "pulse",
                                        "-i",
                                        mic.as_str(),
                                        "-map",
                                        "0:v:0",
                                        "-map",
                                        "1:a:0",
                                        "-c:a",
                                        "aac",
                                        "-ac",
                                        "2",
                                        "-shortest",
                                    ]);
                                }
                                (None, None) => {}
                            }
                        }
                        cmd.args(codec_args)
                            .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
                            .arg(&out_path_thread)
                            .stdin(Stdio::piped())
                            .stdout(Stdio::null())
                            .stderr(Stdio::piped())
                            .spawn()
                            .ok()
                    };

                    let spawn_and_probe = |with_audio: bool| -> Option<Child> {
                        let mut child = spawn_ffmpeg(with_audio)?;
                        std::thread::sleep(Duration::from_millis(140));
                        match child.try_wait() {
                            Ok(None) => Some(child),
                            Ok(Some(status)) => {
                                let mut err_msg = String::new();
                                if let Some(mut pipe) = child.stderr.take() {
                                    let _ = std::io::Read::read_to_string(&mut pipe, &mut err_msg);
                                }
                                warn!(
                                    with_audio,
                                    %status,
                                    stderr = err_msg.trim(),
                                    "ffmpeg exited during startup"
                                );
                                None
                            }
                            Err(err) => {
                                warn!(with_audio, error = %err, "failed probing ffmpeg child");
                                None
                            }
                        }
                    };

                    let want_any_audio = want_mic || want_system;
                    let mut child = if want_any_audio {
                        spawn_and_probe(true).or_else(|| spawn_and_probe(false))
                    } else {
                        spawn_and_probe(false)
                    };

                    let Some(mut child) = child.take() else {
                        warn!("failed to spawn external ffmpeg process");
                        return;
                    };
                    let mut err_pipe = child.stderr.take();
                    let Some(mut stdin) = child.stdin.take() else {
                        let _ = child.kill();
                        return;
                    };

                    // Decouple region capture and ffmpeg pipe write so encoding overlaps with capture.
                    let (frame_tx, frame_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
                    let writer_join = std::thread::Builder::new()
                        .name("kaptu-ffmpeg-writer".to_string())
                        .spawn(move || {
                            while let Ok(bytes) = frame_rx.recv() {
                                if stdin.write_all(&bytes).is_err() {
                                    break;
                                }
                            }
                            drop(stdin);
                        })
                        .ok();

                    let frame_interval = Duration::from_millis((1000 / u64::from(fps)).max(16));
                    while !stop_loop.load(Ordering::SeqCst) {
                        if paused.load(Ordering::Relaxed) {
                            std::thread::sleep(Duration::from_millis(60));
                            continue;
                        }
                        let tick = Instant::now();
                        let state = app_loop.state::<AppState>();
                        if let Ok((rect, rgba)) =
                            state.services.capture.capture_region(&display_id, selection)
                        {
                            let bytes = if rect.width == enc_w && rect.height == enc_h {
                                rgba
                            } else if let Some(img) =
                                RgbaImage::from_raw(rect.width, rect.height, rgba)
                            {
                                imageops::resize(&img, enc_w, enc_h, FilterType::Nearest)
                                    .into_raw()
                            } else {
                                continue;
                            };
                            if frame_tx.send(bytes).is_err() {
                                break;
                            }
                        }
                        if let Some(rem) = frame_interval.checked_sub(tick.elapsed()) {
                            std::thread::sleep(rem);
                        }
                    }

                    drop(frame_tx);
                    if let Some(h) = writer_join {
                        let _ = h.join();
                    }
                    match child.wait() {
                        Ok(status) if !status.success() => {
                            let mut err_msg = String::new();
                            if let Some(ref mut pipe) = err_pipe {
                                let _ = std::io::Read::read_to_string(pipe, &mut err_msg);
                            }
                            warn!(
                                %status,
                                stderr = err_msg.trim(),
                                "ffmpeg exited with non-zero status"
                            );
                        }
                        Err(err) => {
                            warn!(error = %err, "failed waiting for ffmpeg exit");
                        }
                        _ => {}
                    }
                })
                .map_err(|err| err.to_string())?;

            return Ok((
                RecordingFormat::Mp4,
                out_path,
                enc_w,
                enc_h,
                audio_tag.to_string(),
                RecorderBackendHandle::FrameLoop {
                    stop_flag,
                    join: Some(join),
                },
            ));
        }

        // 3. macOS native zero-dependency fallback (`screencapture -v -R x,y,w,h out.mov`)
        #[cfg(target_os = "macos")]
        {
            let out_path = config.next_output_path("mov");
            let rect_arg = format!(
                "{},{},{},{}",
                selection.x.round() as i32,
                selection.y.round() as i32,
                selection.width.round().max(2.0) as u32,
                selection.height.round().max(2.0) as u32
            );
            let mut cmd = Command::new("/usr/sbin/screencapture");
            cmd.args(["-v", "-x", "-R", &rect_arg]);
            if spec.record_microphone {
                cmd.arg("-g");
            }
            if let Ok(child) = cmd
                .arg(&out_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                return Ok((
                    RecordingFormat::Mp4,
                    out_path,
                    phys_w,
                    phys_h,
                    "macOS Native (MOV)".to_string(),
                    RecorderBackendHandle::ExternalProcess {
                        child,
                        supports_sigusr2_pause: false,
                    },
                ));
            }
        }
    }

    // Pure-Rust MIT animated GIF encoder (supports seamless Pause/Resume on all 3 OSes!).
    let out_path = config.next_output_path("gif");
    let fps = spec.fps.clamp(6, 15);
    let mut writer =
        GifStreamWriter::create(&out_path, phys_w, phys_h, fps, 1200).map_err(|e| e.to_string())?;
    let (gif_w, gif_h) = writer.dimensions();

    let stop_flag = Arc::new(AtomicBool::new(false));
    let stop_loop = stop_flag.clone();
    let app_loop = app.clone();
    let display_id = target.id.clone();

    let join = std::thread::Builder::new()
        .name("kaptu-gif-recorder".to_string())
        .spawn(move || {
            let interval = Duration::from_millis((1000 / u64::from(fps)).max(50));
            while !stop_loop.load(Ordering::SeqCst) {
                if paused.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(60));
                    continue;
                }
                let tick = Instant::now();
                let state = app_loop.state::<AppState>();
                if let Ok(frame) = state.services.capture.capture_display(&display_id)
                    && let Ok((rect, rgba)) = frame.crop_logical(selection)
                    && let Err(err) = writer.write_rgba_frame(rect.width, rect.height, &rgba)
                {
                    warn!(error = %err, "GIF frame write error");
                    break;
                }
                if let Some(rem) = interval.checked_sub(tick.elapsed()) {
                    std::thread::sleep(rem);
                }
            }
        })
        .map_err(|err| err.to_string())?;

    Ok((
        RecordingFormat::Gif,
        out_path,
        gif_w,
        gif_h,
        "Built-in GIF (MIT)".to_string(),
        RecorderBackendHandle::FrameLoop {
            stop_flag,
            join: Some(join),
        },
    ))
}

/// Pause or resume the active screen recording.
pub fn toggle_recording_pause(app: &AppHandle) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let guard = state
        .active_recording
        .read()
        .map_err(|_| "failed to lock active recording".to_string())?;
    let active = guard
        .as_ref()
        .ok_or_else(|| "no active screen recording".to_string())?;

    let next_paused = !active.paused.load(Ordering::SeqCst);
    active.paused.store(next_paused, Ordering::SeqCst);

    #[cfg(unix)]
    if let Ok(backend_guard) = active.backend.lock()
        && let Some(RecorderBackendHandle::ExternalProcess {
            child,
            supports_sigusr2_pause,
        }) = backend_guard.as_ref()
    {
        let sig = if *supports_sigusr2_pause {
            "-USR2"
        } else if next_paused {
            "-STOP"
        } else {
            "-CONT"
        };
        let pid = child.id().to_string();
        let _ = Command::new("kill").args([sig, &pid]).status();
    }

    write_recording_state_file(&recording_status_snapshot(app));

    let cur_mode = active
        .keystroke_mode
        .lock()
        .map(|m| *m)
        .unwrap_or(KeystrokeDisplayMode::ShortcutsOnly);
    let progress = RecordingProgress {
        active: true,
        paused: next_paused,
        elapsed_ms: active.elapsed_ms.load(Ordering::Relaxed),
        width: active.width,
        height: active.height,
        format: active.format,
        show_keystrokes: active.show_keystrokes.load(Ordering::Relaxed),
        show_mouse_clicks: active.show_mouse_clicks.load(Ordering::Relaxed),
        keystroke_mode: cur_mode,
        encoder: active.encoder_name.clone(),
        hint: active.hint.lock().ok().and_then(|h| h.clone()),
    };
    emit_record_bar_progress(app, Some(&progress));

    // Update border color cleanly (amber when paused, rose when actively recording).
    let keys_on = active.show_keystrokes.load(Ordering::Relaxed);
    let clicks_on = active.show_mouse_clicks.load(Ordering::Relaxed);
    show_hud_layer(
        app,
        &active.display,
        keys_on,
        clicks_on,
        Some(active.selection),
        if next_paused { "#fbbf24" } else { "#f43f5e" },
        !keys_on && !clicks_on,
    );

    Ok(next_paused)
}

/// Toggle live keystroke/mouse-click visibility or keystroke display mode while recording.
pub fn toggle_recording_hud(
    app: &AppHandle,
    show_keystrokes: Option<bool>,
    show_mouse_clicks: Option<bool>,
    keystroke_mode: Option<KeystrokeDisplayMode>,
) {
    let state = app.state::<AppState>();
    if let Some(new_mode) = keystroke_mode
        && let Ok(mut cfg_guard) = state.config.write()
        && cfg_guard.general.recording_keystroke_mode != new_mode
    {
        cfg_guard.general.recording_keystroke_mode = new_mode;
        let _ = cfg_guard.save_default();
        let _ = app.emit("kaptu://config-updated", &*cfg_guard);
    }

    if let Ok(guard) = state.active_recording.read()
        && let Some(active) = guard.as_ref()
    {
        if let Some(k) = show_keystrokes {
            active.show_keystrokes.store(k, Ordering::Relaxed);
        }
        if let Some(m) = show_mouse_clicks {
            active.show_mouse_clicks.store(m, Ordering::Relaxed);
        }
        if let Some(mode) = keystroke_mode
            && let Ok(mut m_guard) = active.keystroke_mode.lock()
        {
            *m_guard = mode;
        }
        let keys_on = active.show_keystrokes.load(Ordering::Relaxed);
        let clicks_on = active.show_mouse_clicks.load(Ordering::Relaxed);

        // Lazily start or retry the global input monitor when turning Keys or Clicks ON
        // mid-recording (e.g. if recording started with HUD off, or after granting permissions).
        if (keys_on || clicks_on)
            && let Ok(mut guard_slot) = active.input_guard.lock()
            && guard_slot.is_none()
        {
            match try_start_input_monitor(
                app,
                active.show_keystrokes.clone(),
                active.show_mouse_clicks.clone(),
                active.paused.clone(),
            ) {
                Ok(new_guard) => {
                    *guard_slot = Some(new_guard);
                    if let Ok(mut h) = active.hint.lock() {
                        *h = None;
                    }
                }
                Err(err) => {
                    warn!(error = %err, "input monitor still unavailable after HUD toggle");
                    if let Ok(mut h) = active.hint.lock() {
                        *h = Some(err);
                    }
                }
            }
        }

        let resolved_mode = active
            .keystroke_mode
            .lock()
            .map(|m| *m)
            .unwrap_or(KeystrokeDisplayMode::ShortcutsOnly);
        let cursor_halo = state
            .config
            .read()
            .map(|cfg| cfg.general.recording_cursor_halo)
            .unwrap_or(false);
        let payload = InputHudConfigPayload {
            show_keystrokes: keys_on,
            show_mouse_clicks: clicks_on,
            keystroke_mode: resolved_mode,
            cursor_halo,
            display_x: active.display.logical_x,
            display_y: active.display.logical_y,
            display_width: active.display.logical_width,
            display_height: active.display.logical_height,
            border_rect: Some(active.selection),
            border_color: if active.paused.load(Ordering::Relaxed) {
                "#fbbf24".to_string()
            } else {
                "#f43f5e".to_string()
            },
        };
        if let Ok(mut hud_guard) = state.input_hud_config.write() {
            *hud_guard = Some(payload.clone());
        }
        let exclude_from_capture = !keys_on && !clicks_on;
        let app_hud = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(win) = app_hud.get_webview_window("input-hud") {
                let handle = overlay_handle_for_window(&win);
                let _ = app_hud
                    .state::<AppState>()
                    .services
                    .overlay
                    .set_capture_excluded(&handle, exclude_from_capture);
                let _ = win.emit("kaptu://input-hud-config", &payload);
            }
        });
        let cur_hint = active.hint.lock().ok().and_then(|h| h.clone());
        let progress = RecordingProgress {
            active: true,
            paused: active.paused.load(Ordering::Relaxed),
            elapsed_ms: active.elapsed_ms.load(Ordering::Relaxed),
            width: active.width,
            height: active.height,
            format: active.format,
            show_keystrokes: keys_on,
            show_mouse_clicks: clicks_on,
            keystroke_mode: resolved_mode,
            encoder: active.encoder_name.clone(),
            hint: cur_hint,
        };
        emit_record_bar_progress(app, Some(&progress));
    }
}

/// Stop the active screen recording, finalize the MP4/MOV/GIF file cleanly,
/// hide the Input HUD & draggable record bar, and copy the saved path to clipboard.
pub fn stop_recording(app: &AppHandle) -> Result<RecordingCompleteResult, String> {
    hide_hud_layer(app);
    emit_record_bar_progress(app, None);

    let state = app.state::<AppState>();
    let active = state
        .active_recording
        .write()
        .map_err(|_| "failed to lock active recording".to_string())?
        .take()
        .ok_or_else(|| "no active screen recording".to_string())?;

    active.stop_timer.store(true, Ordering::SeqCst);
    active.paused.store(false, Ordering::SeqCst);
    if let Ok(mut guard_slot) = active.input_guard.lock() {
        drop(guard_slot.take());
    }

    let duration_ms = active.elapsed_ms.load(Ordering::Relaxed);

    if let Ok(mut backend_guard) = active.backend.lock()
        && let Some(backend) = backend_guard.take()
    {
        match backend {
            RecorderBackendHandle::ExternalProcess {
                mut child,
                supports_sigusr2_pause,
            } => {
                #[cfg(unix)]
                {
                    let pid = child.id().to_string();
                    if !supports_sigusr2_pause {
                        // Ensure SIGSTOP-paused external process resumes before SIGINT so MP4/MOV finalizes cleanly.
                        let _ = Command::new("kill").args(["-CONT", &pid]).status();
                    }
                    let _ = Command::new("kill").args(["-INT", &pid]).status();
                }
                #[cfg(not(unix))]
                {
                    let _ = supports_sigusr2_pause;
                    let _ = child.kill();
                }
                let _ = child.wait();
            }
            RecorderBackendHandle::FrameLoop { stop_flag, join } => {
                stop_flag.store(true, Ordering::SeqCst);
                if let Some(handle) = join {
                    let _ = handle.join();
                }
            }
        }
    }

    let size_bytes = fs::metadata(&active.output_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let path_str = active.output_path.to_string_lossy().into_owned();
    let copied_path = state.services.clipboard.write_text(&path_str).is_ok();

    let poster_for_notify = active.poster_png.clone();
    let media_type = match active.format {
        RecordingFormat::Mp4 => HistoryMediaType::Video,
        RecordingFormat::Gif => HistoryMediaType::Gif,
    };
    let (show_quick_access, history_enabled, max_entries) = state
        .config
        .read()
        .map(|cfg| {
            (
                cfg.general.show_quick_access,
                cfg.history.enabled,
                cfg.history.max_entries,
            )
        })
        .unwrap_or((true, true, 50));

    let poster_bytes = active.poster_png.unwrap_or_else(|| {
        // Minimal 16x9 dark fallback poster PNG if initial capture wasn't available.
        let fallback = [18u8, 20, 28, 255].repeat(16 * 9);
        kaptu_core::render::encode_rgba_to_png(16, 9, &fallback).unwrap_or_default()
    });

    let mut recording_history_id = None;
    if size_bytes > 0 && history_enabled && !poster_bytes.is_empty() {
        match state.history.push_recording(
            active.width,
            active.height,
            media_type,
            duration_ms,
            path_str.clone(),
            &poster_bytes,
            copied_path,
            max_entries,
        ) {
            Ok(rec) => {
                recording_history_id = Some(rec.id);
                crate::gallery::emit_gallery_update(app);
            }
            Err(err) => {
                warn!(error = %err, "failed to add recording to gallery history");
            }
        }
    }

    info!(
        path = %path_str,
        duration_ms,
        size_bytes,
        encoder = %active.encoder_name,
        "screen recording saved"
    );

    clear_recording_state_file();
    refresh_omarchy_recording_indicator();
    crate::tray::set_recording_indicator(app, false);
    if size_bytes > 0 {
        notify_recording_saved(
            &path_str,
            duration_ms,
            size_bytes,
            copied_path,
            poster_for_notify,
        );
        if show_quick_access {
            let _ = crate::quick_access::push_recording_with_meta(
                app,
                active.width,
                active.height,
                media_type,
                duration_ms,
                path_str.clone(),
                poster_bytes,
                copied_path,
                recording_history_id,
            );
        } else {
            crate::quick_access::resume_after_activity(app);
        }
    } else {
        crate::quick_access::resume_after_activity(app);
    }
    crate::platform::trim_process_memory();

    Ok(RecordingCompleteResult {
        path: path_str,
        format: active.format,
        width: active.width,
        height: active.height,
        duration_ms,
        size_bytes,
        copied_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_display() -> DisplayFrameMeta {
        DisplayFrameMeta {
            id: "DP-1".into(),
            name: "DP-1".into(),
            logical_x: 0.0,
            logical_y: 0.0,
            logical_width: 1920.0,
            logical_height: 1080.0,
            physical_width: 1920,
            physical_height: 1080,
            scale_factor: 1.0,
            is_primary: true,
        }
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NormalizedRect {
        NormalizedRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn floating_bar_prefers_below_above_right_left_outside_selection() {
        let disp = sample_display();
        let bar_w = 400.0;
        let bar_h = 56.0;

        // 1. Center box -> placed strictly below.
        let center = rect(400.0, 200.0, 600.0, 400.0);
        let (_, y1) = compute_floating_bar_position(&disp, center, bar_w, bar_h);
        assert!(y1 >= center.y + center.height + 16.0);

        // 2. Bottom box -> placed strictly above.
        let bottom = rect(400.0, 620.0, 600.0, 440.0);
        let (_, y2) = compute_floating_bar_position(&disp, bottom, bar_w, bar_h);
        assert!(y2 + bar_h <= bottom.y - 16.0);

        // 3. Tall left-aligned box -> placed strictly to the right.
        let tall_left = rect(40.0, 20.0, 800.0, 1040.0);
        let (x3, _) = compute_floating_bar_position(&disp, tall_left, bar_w, bar_h);
        assert!(x3 >= tall_left.x + tall_left.width + 16.0);

        // 4. Tall right-aligned box -> placed strictly to the left.
        let tall_right = rect(1080.0, 20.0, 800.0, 1040.0);
        let (x4, _) = compute_floating_bar_position(&disp, tall_right, bar_w, bar_h);
        assert!(x4 + bar_w <= tall_right.x - 16.0);
    }

    #[test]
    fn picks_distinct_system_monitor_and_microphone_sources() {
        let short = "\
58\talsa_output.pci-0000_c4_00.6.analog-stereo.monitor\tPipeWire\ts32le 2ch 48000Hz\tSUSPENDED
128\talsa_output.usb-Topping_E2x2-00.analog-surround-21.monitor\tPipeWire\ts32le 3ch 48000Hz\tSUSPENDED
142\talsa_input.usb-Razer_Inc_Razer_Seiren_X-00.analog-stereo\tPipeWire\ts16le 2ch 48000Hz\tSUSPENDED
";
        let (sys, mic) = pick_linux_audio_sources(
            Some("alsa_output.usb-Topping_E2x2-00.analog-surround-21"),
            Some("alsa_input.usb-Razer_Inc_Razer_Seiren_X-00.analog-stereo"),
            short,
        );
        assert_eq!(
            sys.as_deref(),
            Some("alsa_output.usb-Topping_E2x2-00.analog-surround-21.monitor")
        );
        assert_eq!(
            mic.as_deref(),
            Some("alsa_input.usb-Razer_Inc_Razer_Seiren_X-00.analog-stereo")
        );

        // Even if default_source mistakenly points to a `.monitor`, microphone must pick a real input!
        let (sys2, mic2) = pick_linux_audio_sources(
            None,
            Some("alsa_output.pci-0000_c4_00.6.analog-stereo.monitor"),
            short,
        );
        assert_eq!(
            sys2.as_deref(),
            Some("alsa_output.pci-0000_c4_00.6.analog-stereo.monitor")
        );
        assert_eq!(
            mic2.as_deref(),
            Some("alsa_input.usb-Razer_Inc_Razer_Seiren_X-00.analog-stereo")
        );
    }

    #[test]
    fn formats_recording_notification_duration_and_size() {
        assert_eq!(
            format_recording_notification_body(12_400, 4 * 1024 * 1024 + 512 * 1024, true),
            "0:12 · 4.5 MB · Path copied"
        );
        assert_eq!(
            format_recording_notification_body(65_000, 640 * 1024, false),
            "1:05 · 640.0 KB"
        );
    }
}
