use std::fs;

use kaptu_core::pack::{pack_files_to_zip, stitch_pngs_to_collage};
use kaptu_core::{CaptureMode, HistoryMediaType, HistoryRecord};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
use tracing::info;
use uuid::Uuid;

use crate::commands::AppState;
use crate::platform::{configure_frameless_closable_window, overlay_handle_for_window};

const GALLERY_WIDTH: f64 = 1040.0;
const GALLERY_HEIGHT: f64 = 720.0;

#[derive(Debug, Clone, Serialize)]
pub struct PackZipResult {
    pub path: String,
    pub count: usize,
    pub size_bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct BatchSaveResult {
    pub paths: Vec<String>,
}

/// Toggle the 3×3 Capture Gallery (closes immediately if already open, like Omarchy's panel toggles).
pub fn toggle_gallery(app: &AppHandle) -> Result<Option<Vec<HistoryRecord>>, String> {
    if app.get_webview_window("gallery").is_some() {
        close_gallery(app);
        return Ok(None);
    }
    open_gallery(app).map(Some)
}

/// Open the centered 3×3 Capture Gallery as a floating overlay panel (layer-shell on Linux/Hyprland
/// so tiled workspaces are never disturbed, lazily created and destroyed on close to free WebKit RAM).
pub fn open_gallery(app: &AppHandle) -> Result<Vec<HistoryRecord>, String> {
    let state = app.state::<AppState>();
    let records = state.history.refresh().map_err(|err| err.to_string())?;
    let target_display = state
        .services
        .capture
        .list_displays()
        .ok()
        .and_then(|displays| {
            let cursor = state.services.windows.cursor_position();
            if let Some(pt) = cursor
                && let Some(found) = displays
                    .iter()
                    .find(|d| d.logical_rect().contains_point(pt))
            {
                return Some(found.clone());
            }
            displays
                .iter()
                .find(|d| d.is_primary)
                .or_else(|| displays.first())
                .cloned()
        });

    // IMPORTANT (Windows WebView2): `WebviewWindowBuilder::build()` MUST run off the main UI
    // thread or it permanently deadlocks WebView2. `open_gallery` is always called from a worker
    // thread (`async` command / `spawn_blocking` / IPC / hotkey thread), so we build here first
    // and only use `run_on_main_thread` afterwards for native surface presentation.
    let created_new = if app.get_webview_window("gallery").is_none() {
        WebviewWindowBuilder::new(
            app,
            "gallery",
            WebviewUrl::App("index.html?view=gallery".into()),
        )
        .title("Kaptu Gallery")
        .inner_size(GALLERY_WIDTH, GALLERY_HEIGHT)
        .min_inner_size(720.0, 520.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(true)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .visible(false)
        .build()
        .map_err(|err| err.to_string())?;
        true
    } else {
        false
    };

    let app_handle = app.clone();
    let records_for_event = records.clone();
    app.run_on_main_thread(move || {
        crate::platform::configure_low_memory_webview_cache();
        let Some(window) = app_handle.get_webview_window("gallery") else {
            return;
        };
        let state = app_handle.state::<AppState>();
        let handle = overlay_handle_for_window(&window);
        let _ = window.emit("kaptu://gallery-updated", &records_for_event);
        let handled = state
            .services
            .overlay
            .show_centered_overlay(
                &handle,
                target_display.as_ref(),
                GALLERY_WIDTH,
                GALLERY_HEIGHT,
            )
            .unwrap_or(false);
        if !handled {
            if created_new {
                configure_frameless_closable_window(&window);
            }
            let _ = window.unminimize();
            let _ = window.center();
            let _ = window.show();
            let _ = window.set_focus();
        }
    })
    .map_err(|err| err.to_string())?;

    info!(count = records.len(), "opened 3x3 Capture Gallery");
    Ok(records)
}

/// Close and destroy the 3×3 Capture Gallery overlay so keyboard focus is released
/// and its WebKitWebProcess exits immediately.
pub fn close_gallery(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("gallery") {
            let state = app_handle.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.hide_overlay(&handle);
            let _ = window.destroy();
        }
    });
}

pub(crate) fn emit_gallery_update(app: &AppHandle) {
    let state = app.state::<AppState>();
    let records = state.history.list();
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(window) = app_handle.get_webview_window("gallery") {
            let _ = window.emit("kaptu://gallery-updated", &records);
        }
    });
}

pub fn refresh_gallery(app: &AppHandle) -> Result<Vec<HistoryRecord>, String> {
    let state = app.state::<AppState>();
    let records = state.history.refresh().map_err(|err| err.to_string())?;
    emit_gallery_update(app);
    Ok(records)
}

pub fn copy_record(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let rec = state
        .history
        .get(id)
        .ok_or_else(|| "capture not found in history".to_string())?;
    if rec.media_type != HistoryMediaType::Image {
        let media_path = rec
            .media_path
            .as_deref()
            .or(rec.saved_path.as_deref())
            .ok_or_else(|| "recording file path unavailable".to_string())?;
        state
            .services
            .clipboard
            .write_text(media_path)
            .map_err(|err| err.to_string())?;
        let _ = state.history.mark_copied(id);
        emit_gallery_update(app);
        return Ok(());
    }
    let png = state
        .history
        .read_png(id)
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "capture not found in history".to_string())?;
    state
        .services
        .clipboard
        .write_png(&png)
        .map_err(|err| err.to_string())?;
    let _ = state.history.mark_copied(id);
    emit_gallery_update(app);
    Ok(())
}

/// Open a saved video/GIF recording in the system default media player.
pub fn open_media_record(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let rec = state
        .history
        .get(id)
        .ok_or_else(|| "recording not found in history".to_string())?;
    let media_path = rec
        .media_path
        .as_deref()
        .or(rec.saved_path.as_deref())
        .ok_or_else(|| "recording file not found on disk".to_string())?;

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(media_path)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .creation_flags(0x0800_0000)
            .args(["/C", "start", "", media_path])
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(media_path)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

pub fn save_records(app: &AppHandle, ids: &[Uuid]) -> Result<BatchSaveResult, String> {
    if ids.is_empty() {
        return Err("no captures selected".to_string());
    }
    let state = app.state::<AppState>();
    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;

    let mut saved_paths = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(rec) = state.history.get(id)
            && rec.media_type != HistoryMediaType::Image
            && let Some(src_str) = rec.media_path.as_deref().or(rec.saved_path.as_deref())
        {
            let src = std::path::Path::new(src_str);
            if src.is_file() {
                let ext = src.extension().and_then(|e| e.to_str()).unwrap_or(
                    if rec.media_type == HistoryMediaType::Gif {
                        "gif"
                    } else {
                        "mp4"
                    },
                );
                let out_path = config.next_output_path(ext);
                fs::copy(src, &out_path).map_err(|err| err.to_string())?;
                saved_paths.push(out_path.to_string_lossy().into_owned());
                continue;
            }
        }
        let Some(png) = state.history.read_png(id).map_err(|err| err.to_string())? else {
            continue;
        };
        let out_path = config.next_output_path("png");
        fs::write(&out_path, &png).map_err(|err| err.to_string())?;
        let path_str = out_path.to_string_lossy().into_owned();
        let _ = state.history.set_saved_path(id, path_str.clone());
        saved_paths.push(path_str);
    }

    emit_gallery_update(app);
    Ok(BatchSaveResult { paths: saved_paths })
}

pub fn delete_records(app: &AppHandle, ids: &[Uuid]) -> Result<Vec<HistoryRecord>, String> {
    let state = app.state::<AppState>();
    let _ = state.history.delete(ids).map_err(|err| err.to_string())?;
    let remaining = state.history.list();
    emit_gallery_update(app);
    Ok(remaining)
}

/// Bundle selected screenshots into a single `.zip` archive in `config.general.save_dir`.
pub fn pack_records_to_zip(app: &AppHandle, ids: &[Uuid]) -> Result<PackZipResult, String> {
    if ids.is_empty() {
        return Err("no captures selected to pack".to_string());
    }

    let state = app.state::<AppState>();
    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let mut owned_entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(ids.len());
    for (idx, &id) in ids.iter().enumerate() {
        if let Some(rec) = state.history.get(id)
            && rec.media_type != HistoryMediaType::Image
            && let Some(src_str) = rec.media_path.as_deref().or(rec.saved_path.as_deref())
            && let Ok(bytes) = fs::read(src_str)
        {
            let ext = std::path::Path::new(src_str)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("mp4");
            let name = format!(
                "kaptu_{:02}_{}.{ext}",
                idx + 1,
                &id.simple().to_string()[..8]
            );
            owned_entries.push((name, bytes));
            continue;
        }
        let Some(png) = state.history.read_png(id).map_err(|err| err.to_string())? else {
            continue;
        };
        let name = format!("kaptu_{:02}_{}.png", idx + 1, &id.simple().to_string()[..8]);
        owned_entries.push((name, png));
    }

    if owned_entries.is_empty() {
        return Err("selected captures could not be read from history".to_string());
    }

    let refs: Vec<(&str, &[u8])> = owned_entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let zip_bytes = pack_files_to_zip(&refs);

    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;
    let out_path = config.next_output_path("zip");
    fs::write(&out_path, &zip_bytes).map_err(|err| err.to_string())?;
    let path_str = out_path.to_string_lossy().into_owned();

    // Copy archive path to clipboard for instant pasting into chat/terminal/file dialog.
    let _ = state.services.clipboard.write_text(&path_str);

    info!(
        path = %path_str,
        count = owned_entries.len(),
        bytes = zip_bytes.len(),
        "packed selected captures to ZIP"
    );

    Ok(PackZipResult {
        path: path_str,
        count: owned_entries.len(),
        size_bytes: zip_bytes.len(),
    })
}

/// Stitch selected screenshots into one grid collage PNG, copy to clipboard, and record in history.
pub fn stitch_records_to_collage(app: &AppHandle, ids: &[Uuid]) -> Result<HistoryRecord, String> {
    if ids.is_empty() {
        return Err("no captures selected to stitch".to_string());
    }

    let state = app.state::<AppState>();
    let mut blobs = Vec::with_capacity(ids.len());
    for &id in ids {
        if let Some(png) = state.history.read_png(id).map_err(|err| err.to_string())? {
            blobs.push(png);
        }
    }

    let (w, h, collage_png) =
        stitch_pngs_to_collage(&blobs, 16, 24).map_err(|err| err.to_string())?;

    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    state
        .services
        .clipboard
        .write_png(&collage_png)
        .map_err(|err| err.to_string())?;

    let mut saved_path = None;
    if config.general.auto_save {
        fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;
        let out_path = config.next_output_path("png");
        fs::write(&out_path, &collage_png).map_err(|err| err.to_string())?;
        saved_path = Some(out_path.to_string_lossy().into_owned());
    }

    let record = state
        .history
        .push_png(
            w,
            h,
            CaptureMode::Area,
            &collage_png,
            true,
            saved_path,
            config.history.max_entries,
        )
        .map_err(|err| err.to_string())?;

    emit_gallery_update(app);
    info!(id = %record.id, w, h, count = blobs.len(), "stitched collage PNG");
    Ok(record)
}

/// Open one or multiple selected history screenshots together inside the Editor window.
pub fn open_editor_for_records(app: &AppHandle, ids: &[Uuid]) -> Result<(), String> {
    if ids.is_empty() {
        return Err("no captures selected to edit".to_string());
    }

    let state = app.state::<AppState>();
    let frame_keys: Vec<String> = ids
        .iter()
        .filter_map(|id| state.history.get(*id).map(|rec| rec.frame_key))
        .collect();

    if frame_keys.is_empty() {
        return Err("selected captures not found in history".to_string());
    }

    close_gallery(app);

    let label = format!("editor-{}", Uuid::new_v4().simple());
    let query = frame_keys.join(",");
    let url = format!("index.html?view=editor&frames={query}");

    let win = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
        .title("Kaptu Editor")
        .inner_size(1120.0, 740.0)
        .min_inner_size(760.0, 520.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .accept_first_mouse(true)
        .build()
        .map_err(|err| err.to_string())?;
    configure_frameless_closable_window(&win);
    Ok(())
}

/// Open a Pin window for a history screenshot and close the Gallery overlay.
pub fn open_pin_for_record(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let rec = state
        .history
        .get(id)
        .ok_or_else(|| "capture not found in history".to_string())?;

    close_gallery(app);

    let label = format!("pin-{}", rec.id.simple());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let scale = (480.0 / (rec.width.max(1) as f64)).min(1.0);
    let win_w = ((rec.width as f64) * scale).clamp(180.0, 720.0);
    let win_h = ((rec.height as f64) * scale).clamp(120.0, 540.0);

    crate::platform::create_and_show_pin_window(app, &label, &rec.frame_key, win_w, win_h)?;
    Ok(())
}
