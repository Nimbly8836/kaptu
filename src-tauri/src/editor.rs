use std::fs;

use kaptu_core::render::export_png_bytes;
use kaptu_core::{CaptureMode, ExportFormat, ExportSpec};
use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tracing::info;
use uuid::Uuid;

use crate::commands::AppState;
use crate::gallery;
use crate::platform::configure_frameless_closable_window;

#[derive(Debug, Clone, Serialize)]
pub struct EditorExportResult {
    pub width: u32,
    pub height: u32,
    pub copied: bool,
    pub saved_path: Option<String>,
}

fn resolve_source_bytes(state: &AppState, frame_key: &str) -> Result<Vec<u8>, String> {
    if let Some(bytes) = state.frames.get_bytes(frame_key) {
        return Ok(bytes);
    }
    if let Some(bytes) = state
        .history
        .read_png_by_frame_key(frame_key)
        .map_err(|err| err.to_string())?
    {
        return Ok(bytes);
    }
    Err(format!("source capture '{frame_key}' not found"))
}

/// Deterministically render the annotation scene & background beautifier in Rust and copy PNG to clipboard.
pub fn export_copy(
    app: &AppHandle,
    frame_key: &str,
    mut spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;
    // Clipboard always receives lossless PNG.
    spec.format = ExportFormat::Png;

    let (w, h, png_bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    state
        .services
        .clipboard
        .write_png(&png_bytes)
        .map_err(|err| err.to_string())?;

    info!(frame_key, w, h, "exported annotated capture to clipboard");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: true,
        saved_path: None,
    })
}

/// Deterministically render in Rust, save PNG/JPEG to `config.general.save_dir`, and record in history.
pub fn export_save(
    app: &AppHandle,
    frame_key: &str,
    spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;

    let (w, h, bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let ext = match spec.format {
        ExportFormat::Png => "png",
        ExportFormat::Jpeg => "jpg",
    };

    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;
    let out_path = config.next_output_path(ext);
    fs::write(&out_path, &bytes).map_err(|err| err.to_string())?;
    let path_str = out_path.to_string_lossy().into_owned();

    // Persist PNG copy in history when PNG exported so edited version shows up in 3×3 Gallery too.
    if spec.format == ExportFormat::Png && config.history.enabled {
        let _ = state.history.push_png(
            w,
            h,
            CaptureMode::Area,
            &bytes,
            false,
            Some(path_str.clone()),
            config.history.max_entries,
        );
        gallery::emit_gallery_update(app);
    }

    info!(frame_key, w, h, path = %path_str, "saved annotated capture");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: false,
        saved_path: Some(path_str),
    })
}

/// Deterministically render in Rust and float the result in a frameless Pin window.
pub fn export_pin(
    app: &AppHandle,
    frame_key: &str,
    mut spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;
    spec.format = ExportFormat::Png;

    let (w, h, png_bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    let pin_id = Uuid::new_v4();
    let pin_frame_key = format!("pin-{}", pin_id.simple());
    state.frames.insert_png(pin_frame_key.clone(), png_bytes);

    let label = format!("pin-{}", pin_id.simple());
    let scale = (520.0 / (w.max(1) as f64)).min(1.0);
    let win_w = ((w as f64) * scale).clamp(180.0, 760.0);
    let win_h = ((h as f64) * scale).clamp(120.0, 560.0);

    let url = format!("index.html?view=pin&frame={pin_frame_key}");
    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
        .title("Kaptu Pin")
        .inner_size(win_w, win_h)
        .always_on_top(true)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .visible(false)
        .build()
        .map_err(|err| err.to_string())?;
    configure_frameless_closable_window(&win);
    let _ = win.show();

    info!(frame_key, w, h, "pinned annotated capture");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: false,
        saved_path: None,
    })
}
