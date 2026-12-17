use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use image::RgbaImage;
use image::imageops::{self, FilterType};
use kaptu_core::{
    DisplayFrameMeta, GifStreamWriter, InputEvent, InputMonitorGuard, NormalizedRect,
    RecordingCompleteResult, RecordingFormat, RecordingProgress, RecordingSpec,
    compute_scaled_dimensions,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tracing::{info, warn};

use crate::capture_flow::cancel_capture;
use crate::commands::AppState;
use crate::platform::overlay_handle_for_window;
#[cfg(not(target_os = "linux"))]
use crate::platform::span_window_to_display;
use crate::quick_access;

#[derive(Debug, Clone, Serialize)]
pub struct InputHudConfigPayload {
    pub show_keystrokes: bool,
    pub show_mouse_clicks: bool,
    pub display_x: f64,
    pub display_y: f64,
}

enum RecorderBackendHandle {
    ExternalProcess {
        child: Child,
    },
    FrameLoop {
        stop_flag: Arc<AtomicBool>,
        join: Option<JoinHandle<()>>,
    },
}

pub struct ActiveRecording {
    pub started_at: Instant,
    pub output_path: PathBuf,
    pub format: RecordingFormat,
    pub width: u32,
    pub height: u32,
    pub encoder_name: String,
    pub show_keystrokes: Arc<AtomicBool>,
    pub show_mouse_clicks: Arc<AtomicBool>,
    pub stop_timer: Arc<AtomicBool>,
    pub input_guard: Option<Box<dyn InputMonitorGuard>>,
    backend: Mutex<Option<RecorderBackendHandle>>,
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

fn show_input_hud_window(
    app: &AppHandle,
    display: &DisplayFrameMeta,
    show_keystrokes: bool,
    show_mouse_clicks: bool,
) {
    let app_handle = app.clone();
    #[cfg(not(target_os = "linux"))]
    let display_meta = display.clone();
    let payload = InputHudConfigPayload {
        show_keystrokes,
        show_mouse_clicks,
        display_x: display.logical_x,
        display_y: display.logical_y,
    };

    let _ = app.run_on_main_thread(move || {
        let win = if let Some(existing) = app_handle.get_webview_window("input-hud") {
            Some(existing)
        } else {
            WebviewWindowBuilder::new(
                &app_handle,
                "input-hud",
                WebviewUrl::App("index.html?view=input-hud".into()),
            )
            .title("Kaptu Input HUD")
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .resizable(false)
            .focused(false)
            .skip_taskbar(true)
            .build()
            .ok()
        };

        if let Some(window) = win {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            #[cfg(target_os = "linux")]
            {
                // Layer::Overlay with KEYBOARD_MODE_NONE so it floats above everything without stealing focus.
                let _ = state.services.overlay.configure_overlay(&handle);
            }
            #[cfg(not(target_os = "linux"))]
            {
                let _ = state.services.overlay.show_overlay(&handle, &display_meta);
                span_window_to_display(&window, &display_meta);
            }
            let _ = window.set_ignore_cursor_events(true);
            let _ = window.emit("kaptu://input-hud-config", &payload);
            let _ = window.show();
        }
    });
}

fn hide_input_hud_window(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("input-hud") {
            let _ = win.hide();
        }
    });
}

fn show_record_border(app: &AppHandle, selection: NormalizedRect) {
    #[cfg(not(target_os = "linux"))]
    {
        use tauri::{LogicalPosition, LogicalSize, Position, Size};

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
            .title("Kaptu Record Frame")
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

fn close_record_border(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_handle.get_webview_window("scroll-frame") {
            let _ = win.close();
        }
    });
}

/// Start an interactive Screen Recording (MP4 or GIF) with optional Keystroke & Mouse Click HUD.
pub fn start_recording(app: &AppHandle, spec: RecordingSpec) -> Result<RecordingProgress, String> {
    if spec.selection.width < 16.0 || spec.selection.height < 16.0 {
        return Err("recording region is too small".to_string());
    }

    // Stop any previous recording cleanly first.
    if app
        .state::<AppState>()
        .active_recording
        .read()
        .is_ok_and(|g| g.is_some())
    {
        let _ = stop_recording(app);
    }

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
        .find(|d| spec.selection.intersect(d.logical_rect()).is_some())
        .or_else(|| displays.iter().find(|d| d.is_primary))
        .or_else(|| displays.first())
        .cloned()
        .ok_or_else(|| "no active display found for recording".to_string())?;

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();
    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;

    let show_keys = Arc::new(AtomicBool::new(spec.show_keystrokes));
    let show_clicks = Arc::new(AtomicBool::new(spec.show_mouse_clicks));
    let mut hud_hint: Option<String> = None;

    // Start global passive InputMonitor if either keystrokes or mouse clicks are enabled.
    let input_guard = if spec.show_keystrokes || spec.show_mouse_clicks {
        show_input_hud_window(app, &target, spec.show_keystrokes, spec.show_mouse_clicks);
        let app_ev = app.clone();
        let keys_flag = show_keys.clone();
        let clicks_flag = show_clicks.clone();
        match state
            .services
            .input
            .start(Arc::new(move |event: InputEvent| {
                let allow = match &event {
                    InputEvent::KeyDown { .. } => keys_flag.load(Ordering::Relaxed),
                    InputEvent::MouseClick { .. } => clicks_flag.load(Ordering::Relaxed),
                };
                if allow && let Some(win) = app_ev.get_webview_window("input-hud") {
                    let _ = win.emit("kaptu://input-event", &event);
                }
            })) {
            Ok(guard) => Some(guard),
            Err(err) => {
                warn!(error = %err, "input monitor unavailable; continuing recording without key/click HUD");
                hud_hint = Some(err.to_string());
                None
            }
        }
    } else {
        None
    };

    show_record_border(app, spec.selection);

    let phys_rect = spec
        .selection
        .to_physical_in_display(&target)
        .ok_or_else(|| "recording selection outside display".to_string())?;

    let (actual_format, output_path, out_w, out_h, encoder_name, backend_handle) =
        spawn_recorder_backend(
            app,
            &target,
            spec.selection,
            phys_rect.width,
            phys_rect.height,
            &spec,
            &config,
        )?;

    let stop_timer = Arc::new(AtomicBool::new(false));
    let started_at = Instant::now();

    let initial_progress = RecordingProgress {
        active: true,
        elapsed_ms: 0,
        width: out_w,
        height: out_h,
        format: actual_format,
        show_keystrokes: spec.show_keystrokes,
        show_mouse_clicks: spec.show_mouse_clicks,
        encoder: encoder_name.clone(),
        hint: hud_hint.clone(),
    };

    if let Ok(mut guard) = state.active_recording.write() {
        *guard = Some(ActiveRecording {
            started_at,
            output_path,
            format: actual_format,
            width: out_w,
            height: out_h,
            encoder_name: encoder_name.clone(),
            show_keystrokes: show_keys.clone(),
            show_mouse_clicks: show_clicks.clone(),
            stop_timer: stop_timer.clone(),
            input_guard,
            backend: Mutex::new(Some(backend_handle)),
        });
    }

    quick_access::set_recording_progress(app, Some(initial_progress.clone()));

    // Timer thread updating elapsed MM:SS in Quick Access every 250ms.
    let app_timer = app.clone();
    std::thread::Builder::new()
        .name("kaptu-record-timer".to_string())
        .spawn(move || {
            while !stop_timer.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(250));
                if stop_timer.load(Ordering::SeqCst) {
                    break;
                }
                let progress = RecordingProgress {
                    active: true,
                    elapsed_ms: started_at.elapsed().as_millis() as u64,
                    width: out_w,
                    height: out_h,
                    format: actual_format,
                    show_keystrokes: show_keys.load(Ordering::Relaxed),
                    show_mouse_clicks: show_clicks.load(Ordering::Relaxed),
                    encoder: encoder_name.clone(),
                    hint: hud_hint.clone(),
                };
                quick_access::set_recording_progress(&app_timer, Some(progress));
            }
        })
        .ok();

    info!(
        width = out_w,
        height = out_h,
        ?actual_format,
        "started screen recording"
    );
    Ok(initial_progress)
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
        // 1. Linux Wayland native hardware GPU recorders (`wl-screenrec` / `wf-recorder`)
        #[cfg(target_os = "linux")]
        {
            let geom = format!(
                "{},{} {}x{}",
                selection.x.round() as i32,
                selection.y.round() as i32,
                selection.width.round().max(2.0) as u32,
                selection.height.round().max(2.0) as u32
            );
            let out_path = config.next_output_path("mp4");

            if let Some(bin) = find_executable(&["wl-screenrec"])
                && let Ok(child) = Command::new(bin)
                    .args(["-g", &geom, "-f"])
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
                    "wl-screenrec (GPU)".to_string(),
                    RecorderBackendHandle::ExternalProcess { child },
                ));
            }

            if let Some(bin) = find_executable(&["wf-recorder"])
                && let Ok(child) = Command::new(bin)
                    .args(["-g", &geom, "-f"])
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
                    "wf-recorder".to_string(),
                    RecorderBackendHandle::ExternalProcess { child },
                ));
            }
        }

        // 2. External system `ffmpeg` CLI pipe (never statically linked — license-safe)
        let ffmpeg_candidates: &[&str] = &[
            "ffmpeg",
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
            "/usr/bin/ffmpeg",
        ];
        if let Some(ffmpeg_bin) = find_executable(ffmpeg_candidates) {
            let out_path = config.next_output_path("mp4");
            let fps = spec.fps.clamp(10, 30);
            let (enc_w, enc_h) = compute_scaled_dimensions(phys_w, phys_h, 1920);
            let stop_flag = Arc::new(AtomicBool::new(false));
            let stop_loop = stop_flag.clone();
            let app_loop = app.clone();
            let display_id = target.id.clone();
            let out_path_thread = out_path.clone();

            let join = std::thread::Builder::new()
                .name("kaptu-ffmpeg-pipe".to_string())
                .spawn(move || {
                    let size_arg = format!("{enc_w}x{enc_h}");
                    let fps_arg = fps.to_string();

                    #[cfg(target_os = "macos")]
                    let codec_args = ["-c:v", "h264_videotoolbox", "-b:v", "8M"];
                    #[cfg(not(target_os = "macos"))]
                    let codec_args = ["-c:v", "libx264", "-preset", "veryfast", "-crf", "22"];

                    let mut cmd = Command::new(&ffmpeg_bin);
                    cmd.args([
                        "-y",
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
                    ])
                    .args(codec_args)
                    .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
                    .arg(&out_path_thread)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());

                    let Ok(mut child) = cmd.spawn() else {
                        warn!("failed to spawn external ffmpeg process");
                        return;
                    };
                    let Some(mut stdin) = child.stdin.take() else {
                        let _ = child.kill();
                        return;
                    };

                    let frame_interval = Duration::from_millis((1000 / u64::from(fps)).max(16));
                    while !stop_loop.load(Ordering::SeqCst) {
                        let tick = Instant::now();
                        let state = app_loop.state::<AppState>();
                        if let Ok(frame) = state.services.capture.capture_display(&display_id)
                            && let Ok((rect, rgba)) = frame.crop_logical(selection)
                        {
                            let bytes = if rect.width == enc_w && rect.height == enc_h {
                                rgba
                            } else if let Some(img) =
                                RgbaImage::from_raw(rect.width, rect.height, rgba)
                            {
                                imageops::resize(&img, enc_w, enc_h, FilterType::Triangle)
                                    .into_raw()
                            } else {
                                continue;
                            };
                            if stdin.write_all(&bytes).is_err() {
                                break;
                            }
                        }
                        if let Some(rem) = frame_interval.checked_sub(tick.elapsed()) {
                            std::thread::sleep(rem);
                        }
                    }

                    drop(stdin);
                    let _ = child.wait();
                })
                .map_err(|err| err.to_string())?;

            return Ok((
                RecordingFormat::Mp4,
                out_path,
                enc_w,
                enc_h,
                "ffmpeg (MP4)".to_string(),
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
            if let Ok(child) = Command::new("/usr/sbin/screencapture")
                .args(["-v", "-x", "-R", &rect_arg])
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
                    RecorderBackendHandle::ExternalProcess { child },
                ));
            }
        }
    }

    // Pure-Rust MIT animated GIF encoder (works out-of-the-box on macOS, Linux, and Windows!).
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

/// Toggle live keystroke/mouse-click visibility while a recording is running.
pub fn toggle_recording_hud(
    app: &AppHandle,
    show_keystrokes: Option<bool>,
    show_mouse_clicks: Option<bool>,
) {
    let state = app.state::<AppState>();
    if let Ok(guard) = state.active_recording.read()
        && let Some(active) = guard.as_ref()
    {
        if let Some(k) = show_keystrokes {
            active.show_keystrokes.store(k, Ordering::Relaxed);
        }
        if let Some(m) = show_mouse_clicks {
            active.show_mouse_clicks.store(m, Ordering::Relaxed);
        }
        let payload = InputHudConfigPayload {
            show_keystrokes: active.show_keystrokes.load(Ordering::Relaxed),
            show_mouse_clicks: active.show_mouse_clicks.load(Ordering::Relaxed),
            display_x: 0.0,
            display_y: 0.0,
        };
        if let Some(win) = app.get_webview_window("input-hud") {
            let _ = win.emit("kaptu://input-hud-config", &payload);
        }
    }
}

/// Stop the active screen recording, finalize the MP4/MOV/GIF file cleanly,
/// hide the Input HUD, and copy the saved path to the clipboard.
pub fn stop_recording(app: &AppHandle) -> Result<RecordingCompleteResult, String> {
    close_record_border(app);
    hide_input_hud_window(app);
    quick_access::set_recording_progress(app, None);

    let state = app.state::<AppState>();
    let active = state
        .active_recording
        .write()
        .map_err(|_| "failed to lock active recording".to_string())?
        .take()
        .ok_or_else(|| "no active screen recording".to_string())?;

    active.stop_timer.store(true, Ordering::SeqCst);
    drop(active.input_guard);

    let duration_ms = active.started_at.elapsed().as_millis() as u64;

    if let Ok(mut backend_guard) = active.backend.lock()
        && let Some(backend) = backend_guard.take()
    {
        match backend {
            RecorderBackendHandle::ExternalProcess { mut child } => {
                // Send SIGINT on Unix so MP4/MOV moov atoms finalize cleanly before exit.
                #[cfg(unix)]
                {
                    let pid = child.id().to_string();
                    let _ = Command::new("kill").args(["-INT", &pid]).status();
                }
                #[cfg(not(unix))]
                {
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

    info!(
        path = %path_str,
        duration_ms,
        size_bytes,
        encoder = %active.encoder_name,
        "screen recording saved"
    );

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
