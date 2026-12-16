use std::sync::RwLock;

use kaptu_core::{Action, CaptureSession, KaptuConfig, NormalizedRect, PlatformServices};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::capture_flow::{
    ActiveCapture, CaptureCompleteResult, cancel_capture as flow_cancel_capture,
    confirm_capture as flow_confirm_capture, handle_action,
};
use crate::platform::{ModifierStyle, modifier_style};
use crate::protocol::FrameStore;

/// Shared application state managed by Tauri.
pub struct AppState {
    pub config: RwLock<KaptuConfig>,
    pub services: PlatformServices,
    pub frames: FrameStore,
    pub active_capture: RwLock<Option<ActiveCapture>>,
    pub last_selection: RwLock<Option<NormalizedRect>>,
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
}

#[tauri::command]
pub fn get_ui_platform_info() -> UiPlatformInfo {
    UiPlatformInfo {
        modifier_style: modifier_style(),
        config_path: KaptuConfig::default_path().to_string_lossy().into_owned(),
    }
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
pub fn save_config(state: State<'_, AppState>, config: KaptuConfig) -> Result<(), String> {
    config.save_default().map_err(|err| err.to_string())?;
    let mut guard = state
        .config
        .write()
        .map_err(|_| "failed to lock config for writing".to_string())?;
    *guard = config;
    Ok(())
}

#[tauri::command]
pub fn dispatch_action(app: AppHandle, action: Action) -> Result<ActionDispatchResponse, String> {
    handle_action(&app, action)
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
pub fn confirm_capture(
    app: AppHandle,
    selection: NormalizedRect,
    copy: Option<bool>,
    save: Option<bool>,
) -> Result<CaptureCompleteResult, String> {
    flow_confirm_capture(&app, selection, copy, save)
}

#[tauri::command]
pub fn cancel_capture(app: AppHandle) -> Result<(), String> {
    flow_cancel_capture(&app)
}
