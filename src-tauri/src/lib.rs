mod capture_flow;
pub mod cli;
mod commands;
pub mod ipc_server;
mod platform;
mod protocol;

use std::sync::RwLock;

use kaptu_core::{Action, KaptuConfig};
use tauri::{Manager, WindowEvent};
use tracing::{error, info, warn};
use tracing_subscriber::EnvFilter;

use crate::capture_flow::{handle_action, prewarm_overlay_window};
use crate::cli::LaunchMode;
use crate::commands::{
    AppState, cancel_capture, confirm_capture, dispatch_action, get_active_session, get_config,
    get_ui_platform_info, save_config,
};
use crate::ipc_server::{spawn_ipc_listener, try_send_action_to_running_instance};
use crate::platform::{build_platform_services, ensure_display_env};
use crate::protocol::{FrameStore, handle_kaptu_uri};

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("kaptu=info,kaptu_core=info,kaptu_linux=info"));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

pub fn run() {
    let mode = match cli::parse_args(std::env::args()) {
        Ok(LaunchMode::Help) => {
            println!("{}", cli::CLI_HELP);
            return;
        }
        Ok(mode) => mode,
        Err(err) => {
            eprintln!("error: {err}");
            std::process::exit(2);
        }
    };

    // Fast path (< 2ms): if a resident Kaptu instance is already alive, forward
    // the action over local Unix IPC without initializing GTK/WebKitGTK.
    let forward_action = match mode {
        LaunchMode::Action(action) => Some(action),
        LaunchMode::Gui => Some(Action::OpenSettings),
        LaunchMode::Daemon | LaunchMode::Help => None,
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

    let services = build_platform_services();
    let frames = FrameStore::default();
    let protocol_frames = frames.clone();

    info!(?mode, "starting Kaptu resident host");

    let builder = tauri::Builder::default()
        .manage(AppState {
            config: RwLock::new(config),
            services,
            frames,
            active_capture: RwLock::new(None),
            last_selection: RwLock::new(None),
        })
        .register_uri_scheme_protocol("kaptu", move |_ctx, request| {
            handle_kaptu_uri(&protocol_frames, request)
        })
        .on_window_event(|window, event| {
            // Keep Kaptu resident & overlay pre-warmed when windows are closed.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let label = window.label();
                if label == "main" || label == "overlay" || label == "quick-access" {
                    api.prevent_close();
                    if label == "overlay" {
                        let _ = capture_flow::cancel_capture(window.app_handle());
                    } else {
                        let _ = window.hide();
                    }
                }
            }
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();

            // Pre-warm the transparent overlay window (`gtk-layer-shell` on Linux).
            prewarm_overlay_window(&app_handle);

            // Start Unix socket listener for instant `kaptu capture` triggers.
            spawn_ipc_listener(app_handle.clone());

            match mode {
                LaunchMode::Gui => {
                    if let Some(main_win) = app.get_webview_window("main") {
                        let _ = main_win.show();
                        let _ = main_win.set_focus();
                    }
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
                LaunchMode::Help => {}
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_ui_platform_info,
            get_config,
            save_config,
            dispatch_action,
            get_active_session,
            confirm_capture,
            cancel_capture,
        ]);

    if let Err(err) = builder.run(tauri::generate_context!()) {
        error!(error = %err, "error while running Kaptu");
    }
}
