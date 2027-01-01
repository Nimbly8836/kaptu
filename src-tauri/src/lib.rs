mod capture_flow;
pub mod cli;
mod commands;
mod editor;
mod gallery;
pub mod ipc_server;
mod platform;
mod protocol;
mod quick_access;
mod record_flow;
mod scroll_flow;
mod shortcuts;
mod tray;
mod updater;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use kaptu_core::{Action, HistoryStore, KaptuConfig};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::capture_flow::{OverlayReaper, ensure_overlay_window, handle_action};
use crate::cli::LaunchMode;
use crate::commands::{
    AppState, cancel_capture, cancel_delayed_capture, cancel_scrolling_capture, capture_with_delay,
    check_for_updates, close_gallery, confirm_capture, confirm_ocr_capture, copy_text,
    dismiss_ocr_toast, dispatch_action, editor_export_copy, editor_export_pin, editor_export_save,
    editor_ocr_frame, finish_scrolling_capture, freeze_active_capture, gallery_copy,
    gallery_delete, gallery_list, gallery_open_editor, gallery_open_media, gallery_open_pin,
    gallery_pack_zip, gallery_refresh, gallery_save, gallery_stitch_collage, get_active_session,
    get_config, get_input_hud_config, get_recording_progress, get_scroll_progress,
    get_shortcut_statuses, get_system_permissions, get_ui_platform_info, install_app_update,
    open_external_url, open_gallery, overlay_ready, pin_copy_frame, probe_inline_video_support,
    quick_access_copy, quick_access_cursor_inside, quick_access_delete, quick_access_dismiss,
    quick_access_list, quick_access_open_editor, quick_access_open_media, quick_access_open_pin,
    quick_access_prepare_drag, quick_access_preview_placement, quick_access_save,
    quick_access_transient_state, request_system_permission, save_config,
    set_global_shortcuts_paused, set_pin_opacity, start_recording, start_scrolling_capture,
    stop_recording, toggle_recording_hud, toggle_recording_pause,
};
use crate::ipc_server::{
    IpcShotReply, query_status_from_running_instance, run_shot_on_running_instance,
    spawn_ipc_listener, stop_recording_on_running_instance, try_send_action_to_running_instance,
};
use crate::platform::{
    build_platform_services, configure_allocator_for_low_memory,
    configure_frameless_closable_window, ensure_display_env, flush_webview_cache,
    trim_process_memory,
};
use crate::protocol::{FrameStore, handle_kaptu_uri, spawn_media_http_server};
use crate::quick_access::QuickAccessStore;

/// Lazily create or focus the Settings (`main`) window so `kaptu daemon` keeps zero
/// idle WebKit processes allocated for Settings when it is closed.
///
/// NOTE: On Windows WebView2, `WebviewWindowBuilder::build()` MUST run off the main UI
/// thread or it deadlocks `CreateCoreWebView2Controller`. Always build on a worker thread.
pub fn open_settings_window(app: &AppHandle) {
    if app.get_webview_window("main").is_some() {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = app_handle.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        });
        return;
    }

    let app_handle = app.clone();
    std::thread::spawn(move || {
        if let Ok(win) = WebviewWindowBuilder::new(
            &app_handle,
            "main",
            WebviewUrl::App("index.html?view=settings".into()),
        )
        .title("Kaptu")
        .inner_size(860.0, 600.0)
        .min_inner_size(680.0, 480.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .accept_first_mouse(true)
        .center()
        .build()
        {
            configure_frameless_closable_window(&win);
            let _ = win.set_focus();
        }
    });
}

struct LogFileWriter {
    file: Option<Arc<std::sync::Mutex<std::fs::File>>>,
}

impl std::io::Write for LogFileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(file) = &self.file
            && let Ok(mut guard) = file.lock()
        {
            let _ = guard.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let _ = std::io::stderr().flush();
        if let Some(file) = &self.file
            && let Ok(mut guard) = file.lock()
        {
            let _ = guard.flush();
        }
        Ok(())
    }
}

fn open_log_file() -> Option<Arc<std::sync::Mutex<std::fs::File>>> {
    let dir = KaptuConfig::default_path().parent()?.to_path_buf();
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("kaptu.log");
    let truncate = std::fs::metadata(&path)
        .map(|m| m.len() > 2 * 1024 * 1024)
        .unwrap_or(false);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(truncate)
        .append(!truncate)
        .open(path)
        .ok()?;
    Some(Arc::new(std::sync::Mutex::new(file)))
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(
            "kaptu=info,kaptu_core=info,kaptu_linux=info,kaptu_macos=info,kaptu_windows=info",
        )
    });
    let log_file = open_log_file();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(move || LogFileWriter {
            file: log_file.clone(),
        })
        .try_init();
}

pub fn run() {
    configure_allocator_for_low_memory();

    let mode = match cli::parse_args(std::env::args()) {
        Ok(LaunchMode::Help) => {
            println!("{}", cli::CLI_HELP);
            return;
        }
        Ok(LaunchMode::Version) => {
            println!("kaptu {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Ok(LaunchMode::Update { source }) => {
            let code = updater::run_self_update(source);
            if code != std::process::ExitCode::SUCCESS {
                std::process::exit(1);
            }
            return;
        }
        Ok(LaunchMode::Status) => {
            println!("{}", query_status_from_running_instance());
            return;
        }
        Ok(LaunchMode::Stop) => match stop_recording_on_running_instance() {
            Ok(true) => return,
            Ok(false) => {
                eprintln!("no active screen recording");
                std::process::exit(1);
            }
            Err(err) => {
                eprintln!("error: {err}");
                std::process::exit(2);
            }
        },
        Ok(LaunchMode::Shot {
            mode,
            output,
            timeout_secs,
        }) => {
            use std::io::{IsTerminal, Write};
            let to_stdout = output.as_deref().is_none_or(|p| p == "-");
            if to_stdout && std::io::stdout().is_terminal() {
                eprintln!(
                    "error: refusing to write binary PNG to a terminal — redirect stdout (`kaptu shot > shot.png`) or pass `-o PATH`"
                );
                std::process::exit(64);
            }
            match run_shot_on_running_instance(mode, timeout_secs) {
                IpcShotReply::PngBytes(png) => {
                    if to_stdout {
                        if let Err(err) = std::io::stdout().write_all(&png) {
                            eprintln!("error: failed to write PNG to stdout: {err}");
                            std::process::exit(2);
                        }
                    } else if let Some(out_str) = output {
                        let out_path = std::path::PathBuf::from(&out_str);
                        if let Some(parent) = out_path.parent()
                            && !parent.as_os_str().is_empty()
                            && let Err(err) = std::fs::create_dir_all(parent)
                        {
                            eprintln!("error: failed creating output directory: {err}");
                            std::process::exit(2);
                        }
                        let tmp = out_path
                            .with_extension(format!("kaptu-tmp-{}", uuid::Uuid::new_v4().simple()));
                        if let Err(err) = std::fs::write(&tmp, &png)
                            .and_then(|_| std::fs::rename(&tmp, &out_path))
                        {
                            let _ = std::fs::remove_file(&tmp);
                            eprintln!("error: failed saving PNG to {}: {err}", out_path.display());
                            std::process::exit(2);
                        }
                    }
                    return;
                }
                IpcShotReply::Cancelled => {
                    std::process::exit(1);
                }
                IpcShotReply::DaemonUnavailable => {
                    eprintln!("error: Kaptu daemon is not running — start it with `kaptu daemon`");
                    std::process::exit(2);
                }
                IpcShotReply::Failed(msg) => {
                    eprintln!("error: {msg}");
                    std::process::exit(2);
                }
            }
        }
        Ok(mode) => mode,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(64);
        }
    };

    // Fast path (< 2ms): if a resident Kaptu instance is already alive, forward
    // the action over local Unix IPC without initializing GTK/WebKitGTK.
    let forward_action = match mode {
        LaunchMode::Action(action) => Some(action),
        LaunchMode::Gui => Some(Action::OpenSettings),
        LaunchMode::Daemon
        | LaunchMode::Help
        | LaunchMode::Version
        | LaunchMode::Status
        | LaunchMode::Stop
        | LaunchMode::Shot { .. }
        | LaunchMode::Update { .. } => None,
    };

    if let Some(action) = forward_action {
        match try_send_action_to_running_instance(action) {
            Ok(true) => return,
            Ok(false) => {}
            Err(err) => {
                eprintln!("warning: {err}");
            }
        }
    }

    run_with_launch_mode(mode);
}

pub fn run_with_launch_mode(mode: LaunchMode) {
    init_tracing();
    ensure_display_env();

    let config = match KaptuConfig::load_default() {
        Ok(cfg) => cfg,
        Err(err) => {
            warn!(error = %err, "failed to load config.toml, falling back to defaults");
            KaptuConfig::default()
        }
    };

    let history = match HistoryStore::open_default() {
        Ok(store) => Arc::new(store),
        Err(err) => {
            warn!(error = %err, "failed to open default history dir; falling back to temp dir");
            Arc::new(
                HistoryStore::open_at(std::env::temp_dir().join("kaptu-history"))
                    .expect("fallback temp history directory"),
            )
        }
    };

    let services = build_platform_services();
    let frames = FrameStore::default();
    let protocol_frames = frames.clone();
    let protocol_history = history.clone();
    let media_base_url = spawn_media_http_server(history.clone());

    info!(
        ?mode,
        media_http = media_base_url.is_some(),
        "starting Kaptu resident host"
    );

    let initial_shortcuts = config.shortcuts.clone();
    let initial_overlay_idle_reap_secs = config.general.overlay_idle_reap_secs;

    let builder = shortcuts::attach_plugin(tauri::Builder::default())
        .manage(AppState {
            config: RwLock::new(config),
            services,
            frames,
            history,
            media_base_url,
            active_capture: RwLock::new(None),
            pending_shot: RwLock::new(None),
            active_scroll: RwLock::new(None),
            active_recording: RwLock::new(None),
            input_hud_config: RwLock::new(None),
            last_selection: RwLock::new(None),
            quick_access: QuickAccessStore::default(),
            countdown_cancel: Arc::new(AtomicBool::new(false)),
            overlay_reaper: OverlayReaper::default(),
            shortcuts: shortcuts::GlobalShortcutManager::default(),
        })
        .register_uri_scheme_protocol("kaptu", move |_ctx, request| {
            handle_kaptu_uri(&protocol_frames, Some(&protocol_history), request)
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                // Only keep `overlay` pre-warmed for <100ms capture triggers; allow all other
                // windows (`main`, `gallery`, `quick-access`, `editor-*`, `pin-*`, etc.) to
                // close and terminate their WebKitWebProcess immediately when not in use!
                if window.label() == "overlay" {
                    api.prevent_close();
                    let _ = capture_flow::cancel_capture(window.app_handle());
                }
            }
            WindowEvent::Destroyed => {
                let label = window.label();
                if label.starts_with("pin-") {
                    let state = window.app_handle().state::<AppState>();
                    state.frames.remove(label);
                }
                if matches!(label, "main" | "gallery" | "quick-access" | "overlay")
                    || label.starts_with("editor-")
                    || label.starts_with("pin-")
                {
                    let app_for_flush = window.app_handle().clone();
                    let _ = app_for_flush.run_on_main_thread(flush_webview_cache);
                    trim_process_memory();
                }
            }
            WindowEvent::Resized(_) => {
                let label = window.label();
                let is_app_window =
                    matches!(label, "main" | "gallery") || label.starts_with("editor-");
                if is_app_window
                    && let Some(webview_win) = window.app_handle().get_webview_window(label)
                {
                    configure_frameless_closable_window(&webview_win);
                }
            }
            _ => {}
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // Start the idle overlay reaper. When `overlay_idle_reap_secs > 0` (default 300s),
            // do NOT spawn `overlay` WebView at daemon boot — resident idle RAM stays ~25–45 MiB
            // with zero WebKitWebProcess until first capture (which shows a 0ms native curtain).
            app_handle
                .state::<AppState>()
                .overlay_reaper
                .start(app_handle.clone());
            if initial_overlay_idle_reap_secs == 0 {
                let warm_app = app_handle.clone();
                std::thread::spawn(move || {
                    if let Err(err) = ensure_overlay_window(&warm_app, None) {
                        warn!(error = %err, "initial overlay pre-warm failed");
                    }
                });
            }
            record_flow::clear_recording_state_file();
            tray::setup_tray(&app_handle);
            spawn_ipc_listener(app_handle.clone());
            let _ = shortcuts::sync_from_config(&app_handle, &initial_shortcuts);

            match mode {
                LaunchMode::Gui => {
                    open_settings_window(&app_handle);
                }
                LaunchMode::Daemon => {
                    info!("Kaptu daemon ready in background");
                }
                LaunchMode::Action(action) => {
                    std::thread::spawn(move || {
                        if let Err(err) = handle_action(&app_handle, action) {
                            error!(?action, error = %err, "initial CLI action failed");
                        }
                    });
                }
                LaunchMode::Help
                | LaunchMode::Version
                | LaunchMode::Status
                | LaunchMode::Stop
                | LaunchMode::Shot { .. }
                | LaunchMode::Update { .. } => {}
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_ui_platform_info,
            get_system_permissions,
            request_system_permission,
            probe_inline_video_support,
            set_pin_opacity,
            pin_copy_frame,
            get_config,
            save_config,
            get_shortcut_statuses,
            set_global_shortcuts_paused,
            dispatch_action,
            get_active_session,
            overlay_ready,
            confirm_capture,
            confirm_ocr_capture,
            dismiss_ocr_toast,
            cancel_capture,
            freeze_active_capture,
            capture_with_delay,
            cancel_delayed_capture,
            copy_text,
            quick_access_list,
            quick_access_transient_state,
            quick_access_cursor_inside,
            quick_access_copy,
            quick_access_save,
            quick_access_dismiss,
            quick_access_delete,
            quick_access_prepare_drag,
            quick_access_open_editor,
            quick_access_open_media,
            quick_access_open_pin,
            quick_access_preview_placement,
            check_for_updates,
            install_app_update,
            open_external_url,
            open_gallery,
            close_gallery,
            gallery_list,
            gallery_refresh,
            gallery_copy,
            gallery_save,
            gallery_delete,
            gallery_pack_zip,
            gallery_stitch_collage,
            gallery_open_editor,
            gallery_open_media,
            gallery_open_pin,
            editor_export_copy,
            editor_export_save,
            editor_export_pin,
            editor_ocr_frame,
            start_scrolling_capture,
            finish_scrolling_capture,
            cancel_scrolling_capture,
            get_scroll_progress,
            start_recording,
            stop_recording,
            toggle_recording_pause,
            get_recording_progress,
            get_input_hud_config,
            toggle_recording_hud,
        ]);

    match builder.build(tauri::generate_context!()) {
        Ok(app) => {
            // Keep the resident background daemon alive even when all WebViews (including an
            // idle-reaped `overlay`) are closed (`code.is_none()`), while still honoring explicit
            // `app.exit(...)` and OS signals.
            app.run(|app_handle, event| match event {
                tauri::RunEvent::ExitRequested { api, code, .. } if code.is_none() => {
                    api.prevent_exit();
                }
                #[cfg(target_os = "macos")]
                tauri::RunEvent::Reopen {
                    has_visible_windows,
                    ..
                } if !has_visible_windows => {
                    open_settings_window(app_handle);
                }
                _ => {
                    let _ = app_handle;
                }
            });
        }
        Err(err) => {
            error!(error = %err, "error while building Kaptu");
        }
    }
}
