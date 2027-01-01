use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use kaptu_core::{
    Action, CaptureMode, CaptureSession, ExportSpec, HistoryRecord, HistoryStore, KaptuConfig,
    NormalizedRect, PlatformServices, QuickAccessItem, RecordingCompleteResult, RecordingProgress,
    RecordingSpec,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use uuid::Uuid;

use crate::capture_flow::{
    ActiveCapture, CaptureCompleteResult, OcrCompleteResult, OverlayReaper, PendingShot,
    cancel_capture as flow_cancel_capture, cancel_delayed_capture as flow_cancel_delayed_capture,
    confirm_capture as flow_confirm_capture, confirm_ocr_capture as flow_confirm_ocr_capture,
    freeze_active_capture as flow_freeze_active_capture, handle_action, reveal_overlay_for_session,
    schedule_delayed_capture, sync_overlay_idle_policy,
};
use crate::editor::{self, EditorExportResult};
use crate::gallery::{self, BatchSaveResult, PackZipResult};
use crate::platform::{InlineVideoSupport, ModifierStyle, SystemPermissions, modifier_style};
use crate::protocol::FrameStore;
use crate::quick_access::{self, QuickAccessStore};
use crate::record_flow::{self, ActiveRecording, InputHudConfigPayload};
use crate::scroll_flow::{self, ActiveScroll, ScrollProgress};
use crate::shortcuts::{self, GlobalShortcutManager, ShortcutBindingStatus};
use crate::updater::{self, UpdateActionResult, UpdateCheckResult};

/// Shared application state managed by Tauri.
pub struct AppState {
    pub config: RwLock<KaptuConfig>,
    pub services: PlatformServices,
    pub frames: FrameStore,
    pub history: Arc<HistoryStore>,
    pub media_base_url: Option<String>,
    pub active_capture: RwLock<Option<ActiveCapture>>,
    pub pending_shot: RwLock<Option<PendingShot>>,
    pub active_scroll: RwLock<Option<ActiveScroll>>,
    pub active_recording: RwLock<Option<ActiveRecording>>,
    pub input_hud_config: RwLock<Option<InputHudConfigPayload>>,
    pub last_selection: RwLock<Option<NormalizedRect>>,
    pub quick_access: QuickAccessStore,
    pub countdown_cancel: Arc<AtomicBool>,
    pub overlay_reaper: OverlayReaper,
    pub shortcuts: GlobalShortcutManager,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionDispatchResponse {
    pub accepted: bool,
    pub action: Action,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UiPlatformInfo {
    pub modifier_style: ModifierStyle,
    pub config_path: String,
    pub supports_global_shortcuts: bool,
    pub app_version: String,
    pub media_base_url: Option<String>,
}

#[tauri::command]
pub fn get_ui_platform_info(state: State<'_, AppState>) -> UiPlatformInfo {
    UiPlatformInfo {
        modifier_style: modifier_style(),
        config_path: KaptuConfig::default_path().to_string_lossy().into_owned(),
        supports_global_shortcuts: shortcuts::supports_global_shortcuts(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        media_base_url: state.media_base_url.clone(),
    }
}

#[tauri::command]
pub async fn probe_inline_video_support() -> InlineVideoSupport {
    tauri::async_runtime::spawn_blocking(crate::platform::probe_inline_video_support)
        .await
        .unwrap_or_else(|_| InlineVideoSupport {
            supported: false,
            missing_elements: vec!["probe".to_string()],
            hint: Some(
                "Install GStreamer plugins (gst-plugins-good, gst-libav) for inline MP4 playback"
                    .to_string(),
            ),
        })
}

#[tauri::command]
pub fn get_shortcut_statuses(state: State<'_, AppState>) -> Vec<ShortcutBindingStatus> {
    state.shortcuts.statuses()
}

#[tauri::command]
pub fn set_global_shortcuts_paused(app: AppHandle, paused: bool) {
    shortcuts::set_paused(&app, paused);
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<KaptuConfig, String> {
    state
        .config
        .read()
        .map(|cfg| cfg.clone())
        .map_err(|_| "failed to lock config for reading".to_string())
}

#[tauri::command]
pub fn save_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: KaptuConfig,
) -> Result<(), String> {
    config.save_default().map_err(|err| err.to_string())?;
    let shortcuts_cfg = config.shortcuts.clone();
    let updated_cfg = config.clone();
    {
        let mut guard = state
            .config
            .write()
            .map_err(|_| "failed to lock config for writing".to_string())?;
        *guard = config;
    }
    let _ = app.emit("kaptu://config-updated", &updated_cfg);
    quick_access::refresh_quick_access_placement(&app);
    sync_overlay_idle_policy(&app);
    let _ = shortcuts::sync_from_config(&app, &shortcuts_cfg);
    Ok(())
}

#[tauri::command]
pub async fn dispatch_action(
    app: AppHandle,
    action: Action,
) -> Result<ActionDispatchResponse, String> {
    tauri::async_runtime::spawn_blocking(move || handle_action(&app, action))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn get_active_session(state: State<'_, AppState>) -> Result<Option<CaptureSession>, String> {
    state
        .active_capture
        .read()
        .map(|guard| guard.as_ref().map(|active| active.session.clone()))
        .map_err(|_| "failed to lock active capture".to_string())
}

#[tauri::command]
pub fn overlay_ready(app: AppHandle, session_id: Uuid) {
    reveal_overlay_for_session(&app, session_id);
}

#[tauri::command]
pub async fn confirm_capture(
    app: AppHandle,
    selection: NormalizedRect,
    copy: Option<bool>,
    save: Option<bool>,
    open_editor: Option<bool>,
    open_pin: Option<bool>,
) -> Result<CaptureCompleteResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        flow_confirm_capture(
            &app,
            selection,
            copy,
            save,
            open_editor.unwrap_or(false),
            open_pin.unwrap_or(false),
        )
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn confirm_ocr_capture(
    app: AppHandle,
    selection: NormalizedRect,
) -> Result<OcrCompleteResult, String> {
    tauri::async_runtime::spawn_blocking(move || flow_confirm_ocr_capture(&app, selection))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn dismiss_ocr_toast(app: AppHandle) {
    quick_access::dismiss_ocr_toast(&app);
}

#[tauri::command]
pub fn cancel_capture(app: AppHandle) -> Result<(), String> {
    flow_cancel_capture(&app)
}

#[tauri::command]
pub async fn freeze_active_capture(app: AppHandle) -> Result<CaptureSession, String> {
    tauri::async_runtime::spawn_blocking(move || flow_freeze_active_capture(&app))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn capture_with_delay(
    app: AppHandle,
    delay_secs: u32,
    mode: CaptureMode,
    selection: Option<NormalizedRect>,
    copy: Option<bool>,
    save: Option<bool>,
    open_editor: Option<bool>,
    open_pin: Option<bool>,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        schedule_delayed_capture(
            &app,
            delay_secs,
            mode,
            selection,
            copy,
            save,
            open_editor.unwrap_or(false),
            open_pin.unwrap_or(false),
        )
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn cancel_delayed_capture(app: AppHandle) {
    flow_cancel_delayed_capture(&app);
}

#[tauri::command]
pub fn copy_text(state: State<'_, AppState>, text: String) -> Result<(), String> {
    state
        .services
        .clipboard
        .write_text(&text)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub fn quick_access_list(state: State<'_, AppState>) -> Vec<QuickAccessItem> {
    quick_access::collect_carousel_items(&state)
}

#[tauri::command]
pub fn quick_access_transient_state(
    state: State<'_, AppState>,
) -> quick_access::QuickAccessTransientState {
    state.quick_access.transient_state()
}

#[tauri::command]
pub async fn quick_access_cursor_inside(app: AppHandle) -> bool {
    tauri::async_runtime::spawn_blocking(move || quick_access::is_cursor_inside_window(&app))
        .await
        .unwrap_or(true)
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    tauri::async_runtime::spawn_blocking(updater::check_for_updates)
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn install_app_update(
    download_url: Option<String>,
    asset_name: Option<String>,
    release_url: Option<String>,
) -> Result<UpdateActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        updater::install_update(
            download_url.as_deref(),
            asset_name.as_deref(),
            release_url.as_deref(),
        )
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    updater::open_external_url(&url)
}

#[tauri::command]
pub async fn quick_access_copy(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::copy_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_save(app: AppHandle, id: Uuid) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::save_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_dismiss(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::dismiss_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_delete(app: AppHandle, id: Uuid) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::delete_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_prepare_drag(app: AppHandle, id: Uuid) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::prepare_drag_file(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_open_editor(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::open_editor_for_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_open_pin(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::open_pin_for_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_open_media(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || quick_access::open_media_for_item(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn quick_access_preview_placement(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        quick_access::preview_placement(&app);
    })
    .await
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub async fn open_gallery(app: AppHandle) -> Result<Vec<HistoryRecord>, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::open_gallery(&app))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn close_gallery(app: AppHandle) {
    let _ = tauri::async_runtime::spawn_blocking(move || gallery::close_gallery(&app)).await;
}

#[tauri::command]
pub fn gallery_list(state: State<'_, AppState>) -> Vec<HistoryRecord> {
    state.history.list()
}

#[tauri::command]
pub async fn gallery_refresh(app: AppHandle) -> Result<Vec<HistoryRecord>, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::refresh_gallery(&app))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_copy(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || gallery::copy_record(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_save(app: AppHandle, ids: Vec<Uuid>) -> Result<BatchSaveResult, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::save_records(&app, &ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_delete(app: AppHandle, ids: Vec<Uuid>) -> Result<Vec<HistoryRecord>, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::delete_records(&app, &ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_pack_zip(app: AppHandle, ids: Vec<Uuid>) -> Result<PackZipResult, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::pack_records_to_zip(&app, &ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_stitch_collage(
    app: AppHandle,
    ids: Vec<Uuid>,
) -> Result<HistoryRecord, String> {
    tauri::async_runtime::spawn_blocking(move || gallery::stitch_records_to_collage(&app, &ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_open_editor(app: AppHandle, ids: Vec<Uuid>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || gallery::open_editor_for_records(&app, &ids))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_open_pin(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || gallery::open_pin_for_record(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn gallery_open_media(app: AppHandle, id: Uuid) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || gallery::open_media_record(&app, id))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn editor_ocr_frame(
    app: AppHandle,
    frame_key: String,
) -> Result<kaptu_core::OcrResult, String> {
    tauri::async_runtime::spawn_blocking(move || editor::ocr_frame(&app, &frame_key))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn editor_export_copy(
    app: AppHandle,
    frame_key: String,
    spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || editor::export_copy(&app, &frame_key, spec))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn editor_export_save(
    app: AppHandle,
    frame_key: String,
    spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || editor::export_save(&app, &frame_key, spec))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn editor_export_pin(
    app: AppHandle,
    frame_key: String,
    spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    tauri::async_runtime::spawn_blocking(move || editor::export_pin(&app, &frame_key, spec))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn start_scrolling_capture(
    app: AppHandle,
    selection: NormalizedRect,
) -> Result<ScrollProgress, String> {
    tauri::async_runtime::spawn_blocking(move || {
        scroll_flow::start_scrolling_capture(&app, selection)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn finish_scrolling_capture(app: AppHandle) -> Result<CaptureCompleteResult, String> {
    tauri::async_runtime::spawn_blocking(move || scroll_flow::finish_scrolling_capture(&app))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn cancel_scrolling_capture(app: AppHandle) {
    scroll_flow::cancel_scrolling_capture(&app);
}

#[tauri::command]
pub fn get_scroll_progress(state: State<'_, AppState>) -> Option<ScrollProgress> {
    scroll_flow::current_scroll_progress(&state)
}

#[tauri::command]
pub async fn start_recording(
    app: AppHandle,
    spec: RecordingSpec,
) -> Result<RecordingProgress, String> {
    tauri::async_runtime::spawn_blocking(move || record_flow::start_recording(&app, spec))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn get_input_hud_config(state: State<'_, AppState>) -> Option<InputHudConfigPayload> {
    record_flow::current_input_hud_config(&state)
}

#[tauri::command]
pub async fn stop_recording(app: AppHandle) -> Result<RecordingCompleteResult, String> {
    tauri::async_runtime::spawn_blocking(move || record_flow::stop_recording(&app))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn toggle_recording_pause(app: AppHandle) -> Result<bool, String> {
    record_flow::toggle_recording_pause(&app)
}

#[tauri::command]
pub fn get_recording_progress(state: State<'_, AppState>) -> Option<RecordingProgress> {
    record_flow::current_recording_progress(&state)
}

#[tauri::command]
pub fn get_system_permissions() -> SystemPermissions {
    crate::platform::get_system_permissions()
}

#[tauri::command]
pub fn request_system_permission(kind: String) -> SystemPermissions {
    crate::platform::request_system_permission(&kind)
}

#[tauri::command]
pub fn set_pin_opacity(window: tauri::WebviewWindow, opacity: f64) -> bool {
    crate::platform::set_pin_window_opacity(&window, opacity)
}

#[tauri::command]
pub async fn pin_copy_frame(app: AppHandle, frame_key: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let state = app.state::<AppState>();
        let bytes = state
            .frames
            .get_bytes(&frame_key)
            .or_else(|| {
                state
                    .history
                    .read_png_by_frame_key(&frame_key)
                    .ok()
                    .flatten()
            })
            .ok_or_else(|| "pinned image is no longer available".to_string())?;
        state
            .services
            .clipboard
            .write_png(&bytes)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub fn toggle_recording_hud(
    app: AppHandle,
    show_keystrokes: Option<bool>,
    show_mouse_clicks: Option<bool>,
    keystroke_mode: Option<kaptu_core::KeystrokeDisplayMode>,
) {
    record_flow::toggle_recording_hud(&app, show_keystrokes, show_mouse_clicks, keystroke_mode);
}
