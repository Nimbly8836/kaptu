use std::fs;
use std::sync::RwLock;

use chrono::Utc;
use kaptu_core::{QuickAccessItem, RecordingProgress};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, Size, WebviewUrl, WebviewWindowBuilder};
use tracing::{info, warn};
use uuid::Uuid;

use crate::commands::AppState;
use crate::platform::{overlay_handle_for_window, position_corner_window};
use crate::scroll_flow::ScrollProgress;

const QUICK_ACCESS_WIDTH: f64 = 248.0;
const QUICK_ACCESS_CARD_HEIGHT: f64 = 156.0;

#[derive(Debug, Clone, Copy)]
struct QuickAccessPlacement {
    corner: kaptu_core::ScreenCorner,
    margin_x: i32,
    margin_y: i32,
    always_on_top: bool,
}

fn placement_from_state(state: &AppState) -> QuickAccessPlacement {
    state
        .config
        .read()
        .map(|cfg| QuickAccessPlacement {
            corner: cfg.general.quick_access_corner,
            margin_x: cfg.general.quick_access_margin_x.clamp(0, 400),
            margin_y: cfg.general.quick_access_margin_y.clamp(0, 400),
            always_on_top: cfg.general.quick_access_always_on_top,
        })
        .unwrap_or(QuickAccessPlacement {
            corner: kaptu_core::ScreenCorner::BottomLeft,
            margin_x: 36,
            margin_y: 52,
            always_on_top: true,
        })
}

pub struct QuickAccessEntry {
    pub item: QuickAccessItem,
    pub png_bytes: Vec<u8>,
}

/// Holds the latest capture shown in the compact corner Quick Access toast.
/// Older captures live in `HistoryStore` and are browsed/selected in the 3×3 Capture Gallery.
#[derive(Default)]
pub struct QuickAccessStore {
    latest: RwLock<Option<QuickAccessEntry>>,
}

impl QuickAccessStore {
    pub fn list_items(&self) -> Vec<QuickAccessItem> {
        self.latest
            .read()
            .ok()
            .and_then(|guard| guard.as_ref().map(|e| vec![e.item.clone()]))
            .unwrap_or_default()
    }

    pub fn set_latest(&self, entry: QuickAccessEntry) -> Option<QuickAccessEntry> {
        let mut guard = self.latest.write().ok()?;
        guard.replace(entry)
    }

    pub fn get_png(&self, id: Uuid) -> Option<Vec<u8>> {
        self.latest.read().ok().and_then(|guard| {
            guard
                .as_ref()
                .filter(|entry| entry.item.id == id)
                .map(|entry| entry.png_bytes.clone())
        })
    }

    pub fn get_item(&self, id: Uuid) -> Option<QuickAccessItem> {
        self.latest.read().ok().and_then(|guard| {
            guard
                .as_ref()
                .filter(|entry| entry.item.id == id)
                .map(|entry| entry.item.clone())
        })
    }

    pub fn mark_copied(&self, id: Uuid) {
        if let Ok(mut guard) = self.latest.write()
            && let Some(entry) = guard.as_mut()
            && entry.item.id == id
        {
            entry.item.copied = true;
        }
    }

    pub fn set_saved_path(&self, id: Uuid, path: String) {
        if let Ok(mut guard) = self.latest.write()
            && let Some(entry) = guard.as_mut()
            && entry.item.id == id
        {
            entry.item.saved_path = Some(path);
        }
    }

    pub fn clear_if_matches(&self, id: Uuid) -> Option<QuickAccessEntry> {
        let mut guard = self.latest.write().ok()?;
        if guard.as_ref().is_some_and(|e| e.item.id == id) {
            guard.take()
        } else {
            None
        }
    }

    pub fn has_item(&self) -> bool {
        self.latest.read().map(|g| g.is_some()).unwrap_or(false)
    }
}

/// Configure the pre-warmed `quick-access` window as a corner-anchored floating panel.
pub fn prewarm_quick_access_window(app: &AppHandle) {
    let Some(window) = app.get_webview_window("quick-access") else {
        warn!("quick-access window not found in Tauri config");
        return;
    };
    let state = app.state::<AppState>();
    let place = placement_from_state(&state);
    let handle = overlay_handle_for_window(&window);
    if let Err(err) = state.services.overlay.configure_floating_panel(
        &handle,
        place.corner,
        place.margin_x,
        place.margin_y,
    ) {
        warn!(error = %err, "quick-access floating panel configuration warning");
    }
    let _ = window.set_always_on_top(place.always_on_top);
    position_corner_window(
        &window,
        place.corner,
        QUICK_ACCESS_WIDTH,
        QUICK_ACCESS_CARD_HEIGHT,
        f64::from(place.margin_x),
        f64::from(place.margin_y),
    );
}

/// Show or hide a compact non-focus-stealing countdown badge inside the corner panel.
pub fn set_countdown(app: &AppHandle, remaining: Option<u32>) {
    let state = app.state::<AppState>();
    let has_card = state.quick_access.has_item();
    let place = placement_from_state(&state);
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let _ = window.emit("kaptu://countdown", remaining);
        let _ = window.set_always_on_top(place.always_on_top);

        if remaining.is_some() {
            let height = if has_card {
                QUICK_ACCESS_CARD_HEIGHT + 58.0
            } else {
                72.0
            };
            let _ = window.set_size(Size::Logical(LogicalSize::new(QUICK_ACCESS_WIDTH, height)));
            position_corner_window(
                &window,
                place.corner,
                QUICK_ACCESS_WIDTH,
                height,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
            let _ = window.show();
        } else if !has_card {
            let _ = window.hide();
        } else {
            let _ = window.set_size(Size::Logical(LogicalSize::new(
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
            )));
            position_corner_window(
                &window,
                place.corner,
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
        }
    });
}

/// Show or hide the live Scrolling Capture control bar inside the corner floating panel.
pub fn set_scroll_progress(app: &AppHandle, progress: Option<ScrollProgress>) {
    let state = app.state::<AppState>();
    let has_card = state.quick_access.has_item();
    let place = placement_from_state(&state);
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let _ = window.emit("kaptu://scroll-progress", &progress);
        let _ = window.set_always_on_top(place.always_on_top);

        if progress.is_some() {
            let width = 280.0;
            let height = if has_card {
                QUICK_ACCESS_CARD_HEIGHT + 92.0
            } else {
                92.0
            };
            let _ = window.set_size(Size::Logical(LogicalSize::new(width, height)));
            position_corner_window(
                &window,
                place.corner,
                width,
                height,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
            let _ = window.show();
        } else if !has_card {
            let _ = window.hide();
        } else {
            let _ = window.set_size(Size::Logical(LogicalSize::new(
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
            )));
            position_corner_window(
                &window,
                place.corner,
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
        }
    });
}

/// Show or hide the live Screen Recording control bar inside the corner floating panel.
pub fn set_recording_progress(app: &AppHandle, progress: Option<RecordingProgress>) {
    let state = app.state::<AppState>();
    let has_card = state.quick_access.has_item();
    let place = placement_from_state(&state);
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let _ = window.emit("kaptu://recording-progress", &progress);
        let _ = window.set_always_on_top(place.always_on_top);

        if progress.is_some() {
            let width = 296.0;
            let height = if has_card {
                QUICK_ACCESS_CARD_HEIGHT + 96.0
            } else {
                96.0
            };
            let _ = window.set_size(Size::Logical(LogicalSize::new(width, height)));
            position_corner_window(
                &window,
                place.corner,
                width,
                height,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
            let _ = window.show();
        } else if !has_card {
            let _ = window.hide();
        } else {
            let _ = window.set_size(Size::Logical(LogicalSize::new(
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
            )));
            position_corner_window(
                &window,
                place.corner,
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
                f64::from(place.margin_x),
                f64::from(place.margin_y),
            );
        }
    });
}

fn sync_quick_access_window(app: &AppHandle) {
    let state = app.state::<AppState>();
    let items = state.quick_access.list_items();
    let has_card = !items.is_empty();
    let place = placement_from_state(&state);
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let _ = window.emit("kaptu://quick-access-updated", &items);

        if !has_card {
            let _ = window.hide();
            return;
        }

        let _ = window.set_always_on_top(place.always_on_top);
        let _ = window.set_size(Size::Logical(LogicalSize::new(
            QUICK_ACCESS_WIDTH,
            QUICK_ACCESS_CARD_HEIGHT,
        )));
        position_corner_window(
            &window,
            place.corner,
            QUICK_ACCESS_WIDTH,
            QUICK_ACCESS_CARD_HEIGHT,
            f64::from(place.margin_x),
            f64::from(place.margin_y),
        );
        let _ = window.show();
    });
}

/// Show the latest captured screenshot in the compact Quick Access corner toast.
pub fn push_capture(
    app: &AppHandle,
    width: u32,
    height: u32,
    png_bytes: Vec<u8>,
    copied: bool,
    saved_path: Option<String>,
) -> QuickAccessItem {
    let id = Uuid::new_v4();
    let frame_key = format!("qa-{id}");
    let item = QuickAccessItem {
        id,
        created_at_unix_ms: Utc::now().timestamp_millis(),
        width,
        height,
        copied,
        saved_path,
        frame_key: frame_key.clone(),
    };

    let state = app.state::<AppState>();
    state.frames.insert_png(frame_key, png_bytes.clone());

    if let Some(evicted) = state.quick_access.set_latest(QuickAccessEntry {
        item: item.clone(),
        png_bytes,
    }) {
        state.frames.remove(&evicted.item.frame_key);
    }

    sync_quick_access_window(app);
    info!(%id, width, height, "updated Quick Access corner card");
    item
}

pub fn copy_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let png = state
        .quick_access
        .get_png(id)
        .ok_or_else(|| "Quick Access capture not found".to_string())?;
    state
        .services
        .clipboard
        .write_png(&png)
        .map_err(|err| err.to_string())?;
    state.quick_access.mark_copied(id);
    sync_quick_access_window(app);
    Ok(())
}

pub fn save_item(app: &AppHandle, id: Uuid) -> Result<String, String> {
    let state = app.state::<AppState>();
    let png = state
        .quick_access
        .get_png(id)
        .ok_or_else(|| "Quick Access capture not found".to_string())?;
    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let out_path = config.next_output_path("png");
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    fs::write(&out_path, &png).map_err(|err| err.to_string())?;
    let path_str = out_path.to_string_lossy().into_owned();
    state.quick_access.set_saved_path(id, path_str.clone());
    sync_quick_access_window(app);
    Ok(path_str)
}

pub fn dismiss_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    if let Some(removed) = state.quick_access.clear_if_matches(id) {
        state.frames.remove(&removed.item.frame_key);
    }
    sync_quick_access_window(app);
    Ok(())
}

pub fn open_editor_for_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let item = state
        .quick_access
        .get_item(id)
        .ok_or_else(|| "capture not found".to_string())?;

    let label = format!("editor-{}", item.id.simple());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let url = format!("index.html?view=editor&frames={}", item.frame_key);
    WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
        .title("Kaptu Editor")
        .inner_size(1120.0, 740.0)
        .min_inner_size(760.0, 520.0)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .build()
        .map_err(|err| err.to_string())?;
    Ok(())
}

pub fn open_pin_for_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let item = state
        .quick_access
        .get_item(id)
        .ok_or_else(|| "capture not found".to_string())?;

    let label = format!("pin-{}", item.id.simple());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let scale = (480.0 / (item.width.max(1) as f64)).min(1.0);
    let win_w = ((item.width as f64) * scale).clamp(180.0, 720.0);
    let win_h = ((item.height as f64) * scale).clamp(120.0, 540.0);

    let url = format!("index.html?view=pin&frame={}", item.frame_key);
    WebviewWindowBuilder::new(app, &label, WebviewUrl::App(url.into()))
        .title("Kaptu Pin")
        .inner_size(win_w, win_h)
        .always_on_top(true)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .skip_taskbar(true)
        .build()
        .map_err(|err| err.to_string())?;
    Ok(())
}
