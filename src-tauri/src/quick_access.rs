use std::fs;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use chrono::Utc;
use kaptu_core::{DisplayFrameMeta, HistoryMediaType, NormalizedRect, QuickAccessItem};
use serde::Serialize;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, Size, WebviewUrl, WebviewWindowBuilder};
#[cfg(not(target_os = "linux"))]
use tauri::{LogicalPosition, Position};
use tracing::{info, warn};
use uuid::Uuid;

use crate::commands::AppState;
use crate::platform::{overlay_handle_for_window, position_corner_window};
#[cfg(not(target_os = "linux"))]
use crate::record_flow::compute_floating_bar_position;

const QUICK_ACCESS_WIDTH: f64 = 240.0;
const QUICK_ACCESS_CARD_HEIGHT: f64 = 152.0;
const COUNTDOWN_WIDTH: f64 = 200.0;
const COUNTDOWN_HEIGHT: f64 = 52.0;
const OCR_TOAST_WIDTH: f64 = 340.0;
const OCR_TOAST_HEIGHT: f64 = 74.0;
const MAX_QUICK_ACCESS_ITEMS: usize = 6;

static OCR_TOAST_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
pub struct OcrToastPayload {
    pub ok: bool,
    pub title: String,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuickAccessTransientState {
    pub countdown: Option<u32>,
    pub ocr_toast: Option<OcrToastPayload>,
}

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
            corner: kaptu_core::ScreenCorner::TopRight,
            margin_x: 36,
            margin_y: 52,
            always_on_top: true,
        })
}

/// Snapshot of the clipboard captured right before Kaptu overwrites it with a new screenshot,
/// so deleting the capture from Quick Access can seamlessly restore the user's previous clipboard.
#[derive(Clone)]
pub enum ClipboardSnapshot {
    Text(String),
    Png(Vec<u8>),
}

pub struct QuickAccessEntry {
    pub item: QuickAccessItem,
    pub history_id: Option<Uuid>,
}

/// Holds recent captures shown in the corner Quick Access carousel.
/// Automatically suspends/hides while a capture overlay, scrolling capture, or
/// screen recording is active so it never clutters the user's workspace.
#[derive(Default)]
pub struct QuickAccessStore {
    entries: RwLock<Vec<QuickAccessEntry>>,
    visible: AtomicBool,
    suspended: AtomicBool,
    countdown: RwLock<Option<u32>>,
    ocr_toast: RwLock<Option<OcrToastPayload>>,
    prev_clipboard: RwLock<Option<(Uuid, ClipboardSnapshot)>>,
}

impl QuickAccessStore {
    pub fn transient_state(&self) -> QuickAccessTransientState {
        QuickAccessTransientState {
            countdown: self.countdown.read().ok().and_then(|g| *g),
            ocr_toast: self.ocr_toast.read().ok().and_then(|g| g.clone()),
        }
    }

    pub fn set_countdown_state(&self, value: Option<u32>) {
        if let Ok(mut guard) = self.countdown.write() {
            *guard = value;
        }
    }

    pub fn set_ocr_toast_state(&self, value: Option<OcrToastPayload>) {
        if let Ok(mut guard) = self.ocr_toast.write() {
            *guard = value;
        }
    }

    pub fn record_clipboard_backup(&self, id: Uuid, snap: ClipboardSnapshot) {
        if let Ok(mut guard) = self.prev_clipboard.write() {
            *guard = Some((id, snap));
        }
    }

    pub fn take_clipboard_backup(&self, id: Uuid) -> Option<ClipboardSnapshot> {
        let mut guard = self.prev_clipboard.write().ok()?;
        if guard.as_ref().map(|(k, _)| *k) == Some(id) {
            guard.take().map(|(_, snap)| snap)
        } else {
            None
        }
    }

    pub fn remove_entry(&self, id: Uuid) -> Option<QuickAccessEntry> {
        let mut guard = self.entries.write().ok()?;
        let pos = guard.iter().position(|e| e.item.id == id)?;
        Some(guard.remove(pos))
    }

    /// Clear all cached in-memory PNG bytes when Quick Access is dismissed (everything
    /// remains safely persisted in `HistoryStore` on disk) and return their frame keys.
    pub fn drain_frame_keys(&self) -> Vec<String> {
        if let Ok(mut guard) = self.entries.write() {
            guard.drain(..).map(|e| e.item.frame_key).collect()
        } else {
            Vec::new()
        }
    }
    pub fn list_items(&self) -> Vec<QuickAccessItem> {
        if !self.visible.load(Ordering::Relaxed) {
            return Vec::new();
        }
        self.entries
            .read()
            .map(|guard| guard.iter().map(|e| e.item.clone()).collect())
            .unwrap_or_default()
    }

    pub fn push_front(&self, entry: QuickAccessEntry) -> Vec<QuickAccessEntry> {
        self.visible.store(true, Ordering::SeqCst);
        self.suspended.store(false, Ordering::SeqCst);
        let mut evicted = Vec::new();
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(0, entry);
            while guard.len() > MAX_QUICK_ACCESS_ITEMS {
                if let Some(old) = guard.pop() {
                    evicted.push(old);
                }
            }
        }
        evicted
    }

    pub fn get_entry_history_id(&self, id: Uuid) -> Option<Uuid> {
        self.entries.read().ok().and_then(|guard| {
            guard
                .iter()
                .find(|entry| entry.item.id == id)
                .and_then(|entry| entry.history_id)
        })
    }

    pub fn get_item(&self, id: Uuid) -> Option<QuickAccessItem> {
        self.entries.read().ok().and_then(|guard| {
            guard
                .iter()
                .find(|entry| entry.item.id == id)
                .map(|entry| entry.item.clone())
        })
    }

    pub fn mark_copied(&self, id: Uuid) {
        if let Ok(mut guard) = self.entries.write()
            && let Some(entry) = guard.iter_mut().find(|e| e.item.id == id)
        {
            entry.item.copied = true;
        }
    }

    pub fn set_saved_path(&self, id: Uuid, path: String) {
        if let Ok(mut guard) = self.entries.write()
            && let Some(entry) = guard.iter_mut().find(|e| e.item.id == id)
        {
            entry.item.saved_path = Some(path);
        }
    }

    pub fn hide_panel(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.suspended.store(false, Ordering::SeqCst);
    }

    pub fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::SeqCst);
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::Relaxed)
    }

    pub fn has_visible_cards(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
            && !self.suspended.load(Ordering::Relaxed)
            && self.entries.read().map(|g| !g.is_empty()).unwrap_or(false)
    }
}

/// Collect the browsable Quick Access carousel items (in-memory session captures newest-first,
/// seamlessly extended with recent `HistoryStore` captures so up/down switching works immediately).
pub fn collect_carousel_items(state: &AppState) -> Vec<QuickAccessItem> {
    let mut items = state.quick_access.list_items();
    if items.is_empty() {
        return items;
    }

    let history_records = state.history.list();
    for rec in history_records {
        if items.len() >= MAX_QUICK_ACCESS_ITEMS {
            break;
        }
        let is_dup = items.iter().any(|existing| {
            existing.id == rec.id
                || existing.frame_key == rec.frame_key
                || (existing.width == rec.width
                    && existing.height == rec.height
                    && (existing.created_at_unix_ms - rec.created_at_unix_ms).abs() <= 2_000)
        });
        if is_dup {
            continue;
        }
        items.push(QuickAccessItem {
            id: rec.id,
            created_at_unix_ms: rec.created_at_unix_ms,
            width: rec.width,
            height: rec.height,
            copied: rec.copied,
            saved_path: rec.saved_path,
            frame_key: rec.frame_key,
            media_type: rec.media_type,
            duration_ms: rec.duration_ms,
            media_path: rec.media_path,
        });
    }

    items
}

/// Ensure the lazy `quick-access` window exists (ALWAYS building off the main UI thread so
/// Windows WebView2 never deadlocks), then run `on_main` on the main thread.
fn with_quick_access_window<F>(
    app: &AppHandle,
    place: QuickAccessPlacement,
    width: f64,
    height: f64,
    on_main: F,
) where
    F: FnOnce(&AppHandle, tauri::WebviewWindow) + Send + 'static,
{
    if app.get_webview_window("quick-access").is_some() {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = app_handle.get_webview_window("quick-access") {
                on_main(&app_handle, window);
            }
        });
        return;
    }

    let app_handle = app.clone();
    std::thread::spawn(move || {
        if app_handle.get_webview_window("quick-access").is_none() {
            let _ = WebviewWindowBuilder::new(
                &app_handle,
                "quick-access",
                WebviewUrl::App("index.html?view=quick-access".into()),
            )
            .title("Kaptu Quick Access")
            .inner_size(width, height)
            .always_on_top(place.always_on_top)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .resizable(false)
            .focused(false)
            .skip_taskbar(true)
            .accept_first_mouse(true)
            .visible(false)
            .build();
        }
        let app_main = app_handle.clone();
        let _ = app_handle.run_on_main_thread(move || {
            crate::platform::configure_low_memory_webview_cache();
            let Some(window) = app_main.get_webview_window("quick-access") else {
                return;
            };
            let state = app_main.state::<AppState>();
            let handle = overlay_handle_for_window(&window);
            let _ = state.services.overlay.set_capture_excluded(&handle, true);
            let _ = state.services.overlay.configure_floating_panel(
                &handle,
                place.corner,
                place.margin_x,
                place.margin_y,
            );
            on_main(&app_main, window);
        });
    });
}

fn destroy_quick_access_window(window: &tauri::WebviewWindow, state: &AppState) {
    let handle = overlay_handle_for_window(window);
    let _ = state.services.overlay.hide_overlay(&handle);
    let _ = window.destroy();
}

fn show_quick_access_non_activating(
    window: &tauri::WebviewWindow,
    state: &AppState,
    always_on_top: bool,
    width: f64,
    height: f64,
) {
    let _ = window.set_always_on_top(always_on_top);
    let handle = overlay_handle_for_window(window);
    let _ = state.services.overlay.set_capture_excluded(&handle, true);
    #[cfg(target_os = "linux")]
    let _ = state
        .services
        .overlay
        .position_floating_window(&handle, 0.0, 0.0, width, height);
    #[cfg(not(target_os = "linux"))]
    let _ = (width, height);
    let handled_natively = state
        .services
        .overlay
        .show_passive_overlay(&handle, None, false)
        .unwrap_or(false);
    if !handled_natively {
        let _ = window.show();
    }
}

/// Update placement/layer config on the `quick-access` window if it is currently open.
pub fn refresh_quick_access_placement(app: &AppHandle) {
    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let state = app_handle.state::<AppState>();
        let place = placement_from_state(&state);
        let handle = overlay_handle_for_window(&window);
        let _ = state.services.overlay.set_capture_excluded(&handle, true);
        if let Err(err) = state.services.overlay.configure_floating_panel(
            &handle,
            place.corner,
            place.margin_x,
            place.margin_y,
        ) {
            warn!(error = %err, "quick-access floating panel configuration warning");
        }
        let _ = window.set_always_on_top(place.always_on_top);
        #[cfg(target_os = "linux")]
        let _ = state.services.overlay.position_floating_window(
            &handle,
            0.0,
            0.0,
            QUICK_ACCESS_WIDTH,
            QUICK_ACCESS_CARD_HEIGHT,
        );
        position_corner_window(
            &window,
            place.corner,
            QUICK_ACCESS_WIDTH,
            QUICK_ACCESS_CARD_HEIGHT,
            f64::from(place.margin_x),
            f64::from(place.margin_y),
        );
    });
}

/// Temporarily hide Quick Access while a capture overlay, scrolling capture, or
/// screen recording is active so it never distracts or lingers on screen.
pub fn suspend_for_activity(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.quick_access.set_suspended(true);

    let (tx, rx) = std::sync::mpsc::sync_channel::<()>(1);
    let app_handle = app.clone();
    if app
        .run_on_main_thread(move || {
            if let Some(window) = app_handle.get_webview_window("quick-access") {
                let state = app_handle.state::<AppState>();
                let handle = overlay_handle_for_window(&window);
                let _ = state.services.overlay.hide_overlay(&handle);
                let _ = window.hide();
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.recv_timeout(Duration::from_millis(120));
    }
}

/// Restore Quick Access after an aborted capture/scroll or completed recording
/// (only if the user previously had an open Quick Access card).
pub fn resume_after_activity(app: &AppHandle) {
    let state = app.state::<AppState>();
    state.quick_access.set_suspended(false);
    if state.quick_access.has_visible_cards() {
        sync_quick_access_window(app);
    }
}

/// Show or hide a compact non-focus-stealing countdown badge anchored to the
/// target capture selection (or top-center of the target display for fullscreen).
pub fn set_countdown(
    app: &AppHandle,
    remaining: Option<u32>,
    anchor: Option<(DisplayFrameMeta, Option<NormalizedRect>)>,
) {
    let state = app.state::<AppState>();
    state.quick_access.set_countdown_state(remaining);
    let place = placement_from_state(&state);

    if remaining.is_some() {
        with_quick_access_window(
            app,
            place,
            COUNTDOWN_WIDTH,
            COUNTDOWN_HEIGHT,
            move |app_handle, window| {
                let state = app_handle.state::<AppState>();
                let _ = window.emit("kaptu://countdown", remaining);
                let _ = window.set_size(Size::Logical(LogicalSize::new(
                    COUNTDOWN_WIDTH,
                    COUNTDOWN_HEIGHT,
                )));
                #[cfg(not(target_os = "linux"))]
                {
                    if let Some((display, maybe_sel)) = &anchor {
                        let (cx, cy) = if let Some(sel) = *maybe_sel {
                            compute_floating_bar_position(
                                display,
                                sel,
                                COUNTDOWN_WIDTH,
                                COUNTDOWN_HEIGHT,
                            )
                        } else {
                            (
                                display.logical_x + (display.logical_width - COUNTDOWN_WIDTH) * 0.5,
                                display.logical_y + 42.0,
                            )
                        };
                        let handle = overlay_handle_for_window(&window);
                        let positioned = state
                            .services
                            .overlay
                            .position_floating_window(
                                &handle,
                                cx,
                                cy,
                                COUNTDOWN_WIDTH,
                                COUNTDOWN_HEIGHT,
                            )
                            .unwrap_or(false);
                        if !positioned {
                            let _ = window
                                .set_position(Position::Logical(LogicalPosition::new(cx, cy)));
                        }
                    } else {
                        position_corner_window(
                            &window,
                            place.corner,
                            COUNTDOWN_WIDTH,
                            COUNTDOWN_HEIGHT,
                            f64::from(place.margin_x),
                            f64::from(place.margin_y),
                        );
                    }
                }
                #[cfg(target_os = "linux")]
                {
                    let _ = &anchor;
                }
                show_quick_access_non_activating(
                    &window,
                    &state,
                    true,
                    COUNTDOWN_WIDTH,
                    COUNTDOWN_HEIGHT,
                );
            },
        );
    } else {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let state = app_handle.state::<AppState>();
            if let Some(window) = app_handle.get_webview_window("quick-access") {
                let _ = window.emit("kaptu://countdown", remaining);
                if !state.quick_access.has_visible_cards() {
                    destroy_quick_access_window(&window, &state);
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
                    show_quick_access_non_activating(
                        &window,
                        &state,
                        place.always_on_top,
                        QUICK_ACCESS_WIDTH,
                        QUICK_ACCESS_CARD_HEIGHT,
                    );
                }
            }
        });
    }
}

/// Show a compact, selection-anchored non-focus-stealing OCR result toast that auto-dismisses
/// after ~3.2s (or immediately when clicked) and restores Quick Access if it was visible.
pub fn show_ocr_toast(
    app: &AppHandle,
    payload: OcrToastPayload,
    anchor: Option<(DisplayFrameMeta, NormalizedRect)>,
) {
    let seq = OCR_TOAST_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let state = app.state::<AppState>();
    state.quick_access.set_countdown_state(None);
    state
        .quick_access
        .set_ocr_toast_state(Some(payload.clone()));
    let place = placement_from_state(&state);

    with_quick_access_window(
        app,
        place,
        OCR_TOAST_WIDTH,
        OCR_TOAST_HEIGHT,
        move |app_handle, window| {
            let state = app_handle.state::<AppState>();
            let _ = window.emit("kaptu://countdown", None::<u32>);
            let _ = window.emit("kaptu://ocr-toast", Some(&payload));
            let _ = window.set_size(Size::Logical(LogicalSize::new(
                OCR_TOAST_WIDTH,
                OCR_TOAST_HEIGHT,
            )));

            #[cfg(not(target_os = "linux"))]
            {
                if let Some((display, sel)) = &anchor {
                    let (tx, ty) = compute_floating_bar_position(
                        display,
                        *sel,
                        OCR_TOAST_WIDTH,
                        OCR_TOAST_HEIGHT,
                    );
                    let handle = overlay_handle_for_window(&window);
                    let positioned = state
                        .services
                        .overlay
                        .position_floating_window(
                            &handle,
                            tx,
                            ty,
                            OCR_TOAST_WIDTH,
                            OCR_TOAST_HEIGHT,
                        )
                        .unwrap_or(false);
                    if !positioned {
                        let _ =
                            window.set_position(Position::Logical(LogicalPosition::new(tx, ty)));
                    }
                } else {
                    position_corner_window(
                        &window,
                        place.corner,
                        OCR_TOAST_WIDTH,
                        OCR_TOAST_HEIGHT,
                        f64::from(place.margin_x),
                        f64::from(place.margin_y),
                    );
                }
            }
            #[cfg(target_os = "linux")]
            {
                let _ = (&anchor, &place);
            }
            show_quick_access_non_activating(
                &window,
                &state,
                true,
                OCR_TOAST_WIDTH,
                OCR_TOAST_HEIGHT,
            );
        },
    );

    let app_for_timer = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(3200));
        if OCR_TOAST_SEQ.load(Ordering::SeqCst) == seq {
            dismiss_ocr_toast(&app_for_timer);
        }
    });
}

/// Dismiss any active OCR result toast and cleanly restore Quick Access (or destroy the window).
pub fn dismiss_ocr_toast(app: &AppHandle) {
    OCR_TOAST_SEQ.fetch_add(1, Ordering::SeqCst);
    let state = app.state::<AppState>();
    state.quick_access.set_ocr_toast_state(None);
    state.quick_access.set_suspended(false);
    let place = placement_from_state(&state);
    let app_handle = app.clone();

    let _ = app.run_on_main_thread(move || {
        let Some(window) = app_handle.get_webview_window("quick-access") else {
            return;
        };
        let state = app_handle.state::<AppState>();
        let _ = window.emit("kaptu://ocr-toast", None::<OcrToastPayload>);

        if !state.quick_access.has_visible_cards() {
            destroy_quick_access_window(&window, &state);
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
            show_quick_access_non_activating(
                &window,
                &state,
                place.always_on_top,
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
            );
        }
    });
}

fn sync_quick_access_window(app: &AppHandle) {
    let state = app.state::<AppState>();
    let items = collect_carousel_items(&state);
    let has_card = !items.is_empty() && !state.quick_access.is_suspended();
    let place = placement_from_state(&state);

    if !has_card {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let state = app_handle.state::<AppState>();
            if let Some(window) = app_handle.get_webview_window("quick-access") {
                let _ = window.emit("kaptu://quick-access-updated", &items);
                destroy_quick_access_window(&window, &state);
            }
        });
        return;
    }

    with_quick_access_window(
        app,
        place,
        QUICK_ACCESS_WIDTH,
        QUICK_ACCESS_CARD_HEIGHT,
        move |app_handle, window| {
            let state = app_handle.state::<AppState>();
            let _ = window.emit("kaptu://quick-access-updated", &items);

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
            show_quick_access_non_activating(
                &window,
                &state,
                place.always_on_top,
                QUICK_ACCESS_WIDTH,
                QUICK_ACCESS_CARD_HEIGHT,
            );
        },
    );
}

/// Snapshot the current OS clipboard before a capture overwrites it (fast: prefers UTF-8 text,
/// falls back to PNG capped at 16 MiB).
pub fn snapshot_clipboard(state: &AppState) -> Option<ClipboardSnapshot> {
    if let Ok(Some(text)) = state.services.clipboard.read_text()
        && !text.is_empty()
    {
        return Some(ClipboardSnapshot::Text(text));
    }
    if let Ok(Some(png)) = state.services.clipboard.read_png()
        && !png.is_empty()
        && png.len() <= 16 * 1024 * 1024
    {
        return Some(ClipboardSnapshot::Png(png));
    }
    None
}

/// Push a new captured screenshot onto the Quick Access corner carousel.
pub fn push_capture(
    app: &AppHandle,
    width: u32,
    height: u32,
    png_bytes: Vec<u8>,
    copied: bool,
    saved_path: Option<String>,
) -> QuickAccessItem {
    push_capture_with_meta(
        app, width, height, png_bytes, copied, saved_path, None, None,
    )
}

/// Push a new capture onto Quick Access while associating its `HistoryStore` ID and pre-capture
/// clipboard backup so deleting the card can remove the history entry and restore the clipboard.
#[allow(clippy::too_many_arguments)]
pub fn push_capture_with_meta(
    app: &AppHandle,
    width: u32,
    height: u32,
    png_bytes: Vec<u8>,
    copied: bool,
    saved_path: Option<String>,
    history_id: Option<Uuid>,
    prev_clipboard: Option<ClipboardSnapshot>,
) -> QuickAccessItem {
    let id = Uuid::new_v4();
    // When History is enabled, reuse its disk-backed `hist-{hid}` frame key so Quick Access
    // keeps ZERO full-resolution 4K PNG copies in RAM! Only store in `FrameStore` when History is off.
    let frame_key = match history_id {
        Some(hid) => format!("hist-{}", hid.simple()),
        None => format!("qa-{id}"),
    };
    let item = QuickAccessItem {
        id,
        created_at_unix_ms: Utc::now().timestamp_millis(),
        width,
        height,
        copied,
        saved_path,
        frame_key: frame_key.clone(),
        media_type: HistoryMediaType::Image,
        duration_ms: None,
        media_path: None,
    };

    let state = app.state::<AppState>();
    if history_id.is_none() {
        state.frames.insert_png(frame_key, png_bytes);
    }

    let evicted = state.quick_access.push_front(QuickAccessEntry {
        item: item.clone(),
        history_id,
    });
    if let Some(snap) = prev_clipboard {
        state.quick_access.record_clipboard_backup(id, snap);
    }
    for old in evicted {
        if old.history_id.is_none() {
            state.frames.remove(&old.item.frame_key);
        }
    }

    sync_quick_access_window(app);
    info!(%id, width, height, "updated Quick Access corner carousel");
    item
}

/// Push a finished screen recording (MP4 / GIF) onto the Quick Access corner carousel
/// so recordings enjoy the exact same floating corner preview & drag-out workflow as screenshots.
#[allow(clippy::too_many_arguments)]
pub fn push_recording_with_meta(
    app: &AppHandle,
    width: u32,
    height: u32,
    media_type: HistoryMediaType,
    duration_ms: u64,
    media_path: String,
    poster_png: Vec<u8>,
    copied: bool,
    history_id: Option<Uuid>,
) -> QuickAccessItem {
    let id = Uuid::new_v4();
    let frame_key = match history_id {
        Some(hid) => format!("hist-{}", hid.simple()),
        None => format!("qa-{id}"),
    };
    let item = QuickAccessItem {
        id,
        created_at_unix_ms: Utc::now().timestamp_millis(),
        width,
        height,
        copied,
        saved_path: Some(media_path.clone()),
        frame_key: frame_key.clone(),
        media_type,
        duration_ms: Some(duration_ms),
        media_path: Some(media_path),
    };

    let state = app.state::<AppState>();
    if history_id.is_none() && !poster_png.is_empty() {
        state.frames.insert_png(frame_key, poster_png);
    }

    let evicted = state.quick_access.push_front(QuickAccessEntry {
        item: item.clone(),
        history_id,
    });
    for old in evicted {
        if old.history_id.is_none() {
            state.frames.remove(&old.item.frame_key);
        }
    }

    sync_quick_access_window(app);
    info!(%id, width, height, ?media_type, duration_ms, "pushed recording to Quick Access corner carousel");
    item
}

/// Show (or reposition live) the Quick Access corner card so users adjusting Corner / Edge Margin
/// in Settings can watch the card glide to the exact desired screen offset in real time.
pub fn preview_placement(app: &AppHandle) {
    let state = app.state::<AppState>();
    if app.get_webview_window("quick-access").is_some() {
        refresh_quick_access_placement(app);
        return;
    }
    let has_items = !state.quick_access.list_items().is_empty();
    if !has_items && let Some(rec) = state.history.list().into_iter().next() {
        let item = QuickAccessItem {
            id: rec.id,
            created_at_unix_ms: rec.created_at_unix_ms,
            width: rec.width,
            height: rec.height,
            copied: rec.copied,
            saved_path: rec.saved_path,
            frame_key: rec.frame_key,
            media_type: rec.media_type,
            duration_ms: rec.duration_ms,
            media_path: rec.media_path,
        };
        let _ = state.quick_access.push_front(QuickAccessEntry {
            item,
            history_id: Some(rec.id),
        });
    }
    if state.quick_access.has_visible_cards() {
        sync_quick_access_window(app);
    }
}

fn resolve_png(state: &AppState, id: Uuid) -> Result<Vec<u8>, String> {
    if let Some(item) = state.quick_access.get_item(id)
        && let Some(png) = state.frames.get_bytes(&item.frame_key)
    {
        return Ok(png);
    }
    if let Some(hid) = state.quick_access.get_entry_history_id(id)
        && let Some(png) = state.history.read_png(hid).map_err(|err| err.to_string())?
    {
        return Ok(png);
    }
    if let Some(png) = state.history.read_png(id).map_err(|err| err.to_string())? {
        return Ok(png);
    }
    Err("Quick Access capture not found".to_string())
}

fn resolve_item(state: &AppState, id: Uuid) -> Option<QuickAccessItem> {
    if let Some(item) = state.quick_access.get_item(id) {
        return Some(item);
    }
    state.history.get(id).map(|rec| QuickAccessItem {
        id: rec.id,
        created_at_unix_ms: rec.created_at_unix_ms,
        width: rec.width,
        height: rec.height,
        copied: rec.copied,
        saved_path: rec.saved_path,
        frame_key: rec.frame_key,
        media_type: rec.media_type,
        duration_ms: rec.duration_ms,
        media_path: rec.media_path,
    })
}

pub fn copy_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    if let Some(item) = resolve_item(&state, id)
        && item.media_type != HistoryMediaType::Image
        && let Some(path) = item.media_path.or(item.saved_path)
    {
        state
            .services
            .clipboard
            .write_text(&path)
            .map_err(|err| err.to_string())?;
        state.quick_access.mark_copied(id);
        let _ = state.history.mark_copied(id);
        sync_quick_access_window(app);
        return Ok(());
    }
    let png = resolve_png(&state, id)?;
    state
        .services
        .clipboard
        .write_png(&png)
        .map_err(|err| err.to_string())?;
    state.quick_access.mark_copied(id);
    let _ = state.history.mark_copied(id);
    sync_quick_access_window(app);
    crate::platform::trim_process_memory();
    Ok(())
}

pub fn save_item(app: &AppHandle, id: Uuid) -> Result<String, String> {
    let state = app.state::<AppState>();
    if let Some(item) = resolve_item(&state, id)
        && item.media_type != HistoryMediaType::Image
        && let Some(path) = item.media_path.or(item.saved_path)
        && std::path::Path::new(&path).exists()
    {
        return Ok(path);
    }
    let png = resolve_png(&state, id)?;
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
    let _ = state.history.set_saved_path(id, path_str.clone());
    sync_quick_access_window(app);
    Ok(path_str)
}

/// Return whether the OS pointer is currently inside the `quick-access` window bounds.
///
/// Used as a lightweight hover-exit safety check ONLY while `hovered === true` so dropped
/// DOM `mouseleave` / `pointerleave` events on non-focused floating windows (WebKitGTK on
/// Wayland `gtk-layer-shell`, Windows WebView2, macOS floating panels) NEVER leave hover
/// action icons stuck visible after the pointer leaves.
pub fn is_cursor_inside_window(app: &AppHandle) -> bool {
    let Some(window) = app.get_webview_window("quick-access") else {
        return false;
    };
    let state = app.state::<AppState>();

    // Path 1: Wayland/Hyprland layer-shell ground truth via Hyprland IPC (`j/layers` + `j/cursorpos`),
    // bypassing `tao`'s hardcoded `(0, 0)` Wayland cursor stub and `(0, 0)` layer `outer_position`.
    if let Some(layer_rect) = state
        .services
        .windows
        .layer_surface_rect("kaptu-quick-access")
        && let Some(cursor) = state.services.windows.cursor_position()
    {
        return cursor.x >= layer_rect.x
            && cursor.x <= layer_rect.x + layer_rect.width
            && cursor.y >= layer_rect.y
            && cursor.y <= layer_rect.y + layer_rect.height;
    }

    // On non-Hyprland Wayland compositors, `tao::AppHandle::cursor_position()` returns a dummy
    // `(0, 0)` inside `(0, 0)..(w, h)`; avoid treating that dummy point as real hit-testing.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return true;
    }

    // Path 2: macOS logical top-left coordinates via `CGEventGetLocation` (avoids `tao`'s Retina
    // `CGDisplay::main().pixels_high() - NSEvent::mouseLocation().y` physical/logical mismatch).
    #[cfg(target_os = "macos")]
    {
        if let Some(cursor) = state.services.windows.cursor_position()
            && let Ok(pos) = window.outer_position()
            && let Ok(size) = window.outer_size()
        {
            let scale = window.scale_factor().unwrap_or(1.0).max(0.1);
            let min_x = f64::from(pos.x) / scale;
            let min_y = f64::from(pos.y) / scale;
            let max_x = min_x + f64::from(size.width) / scale;
            let max_y = min_y + f64::from(size.height) / scale;
            return cursor.x >= min_x
                && cursor.x <= max_x
                && cursor.y >= min_y
                && cursor.y <= max_y;
        }
        return true;
    }

    // Path 3: Windows & X11 physical screen coordinates.
    #[cfg(not(target_os = "macos"))]
    {
        let Ok(cursor) = app.cursor_position() else {
            return true;
        };
        let Ok(pos) = window.outer_position() else {
            return true;
        };
        let Ok(size) = window.outer_size() else {
            return true;
        };

        let min_x = f64::from(pos.x);
        let min_y = f64::from(pos.y);
        let max_x = min_x + f64::from(size.width);
        let max_y = min_y + f64::from(size.height);

        cursor.x >= min_x && cursor.x <= max_x && cursor.y >= min_y && cursor.y <= max_y
    }
}

pub fn dismiss_item(app: &AppHandle, _id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    state.quick_access.hide_panel();
    // Release cached in-memory PNGs when no Editor/Pin window is referencing `qa-*` frames.
    let has_dependent_window = app
        .webview_windows()
        .keys()
        .any(|label| label.starts_with("editor-") || label.starts_with("pin-"));
    if !has_dependent_window {
        for key in state.quick_access.drain_frame_keys() {
            state.frames.remove(&key);
        }
    }
    sync_quick_access_window(app);
    crate::platform::trim_process_memory();
    Ok(())
}

/// Delete a Quick Access capture (removing it from Quick Access and History) and restore the
/// user's previous clipboard snapshot when this capture was the one that overwrote the clipboard.
/// Returns `true` if a previous clipboard snapshot was restored.
pub fn delete_item(app: &AppHandle, id: Uuid) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let removed = state.quick_access.remove_entry(id);
    let mut history_ids = vec![id];
    if let Some(entry) = removed {
        state.frames.remove(&entry.item.frame_key);
        if let Some(hid) = entry.history_id
            && !history_ids.contains(&hid)
        {
            history_ids.push(hid);
        }
    }

    let _ = state.history.delete(&history_ids);
    crate::gallery::emit_gallery_update(app);

    let mut restored = false;
    if let Some(prev) = state.quick_access.take_clipboard_backup(id) {
        let res = match prev {
            ClipboardSnapshot::Text(text) => state.services.clipboard.write_text(&text),
            ClipboardSnapshot::Png(png) => state.services.clipboard.write_png(&png),
        };
        if res.is_ok() {
            restored = true;
            info!(%id, "restored previous clipboard snapshot after deleting Quick Access capture");
        }
    }

    if collect_carousel_items(&state).is_empty() {
        state.quick_access.hide_panel();
    }
    sync_quick_access_window(app);
    crate::platform::trim_process_memory();
    Ok(restored)
}

/// Materialize a named PNG file on disk for native HTML5/OS drag-and-drop out of Quick Access.
/// Reuses `saved_path` when the capture is already saved, otherwise writes into a private cache dir.
pub fn prepare_drag_file(app: &AppHandle, id: Uuid) -> Result<String, String> {
    let state = app.state::<AppState>();
    if let Some(item) = resolve_item(&state, id) {
        if let Some(media) = item.media_path
            && std::path::Path::new(&media).exists()
        {
            return Ok(media);
        }
        if let Some(saved) = item.saved_path
            && std::path::Path::new(&saved).exists()
        {
            return Ok(saved);
        }
    }

    let png = resolve_png(&state, id)?;
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("kaptu-drag");
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }

    let filename = format!("Kaptu_{}.png", &id.simple().to_string()[..12]);
    let file_path = dir.join(filename);
    if !file_path.exists() {
        fs::write(&file_path, &png).map_err(|err| err.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&file_path, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(file_path.to_string_lossy().into_owned())
}

pub fn open_editor_for_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let item = resolve_item(&state, id).ok_or_else(|| "capture not found".to_string())?;

    let label = format!("editor-{}", item.id.simple());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let url = format!("index.html?view=editor&frames={}", item.frame_key);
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
    crate::platform::configure_frameless_closable_window(&win);
    Ok(())
}

pub fn open_pin_for_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let item = resolve_item(&state, id).ok_or_else(|| "capture not found".to_string())?;

    let label = format!("pin-{}", item.id.simple());
    if let Some(existing) = app.get_webview_window(&label) {
        let _ = existing.show();
        let _ = existing.set_focus();
        return Ok(());
    }

    let scale = (480.0 / (item.width.max(1) as f64)).min(1.0);
    let win_w = ((item.width as f64) * scale).clamp(180.0, 720.0);
    let win_h = ((item.height as f64) * scale).clamp(120.0, 540.0);

    crate::platform::create_and_show_pin_window(app, &label, &item.frame_key, win_w, win_h)?;
    Ok(())
}

pub fn open_media_for_item(app: &AppHandle, id: Uuid) -> Result<(), String> {
    let state = app.state::<AppState>();
    let item = resolve_item(&state, id).ok_or_else(|| "recording not found".to_string())?;
    let path = item
        .media_path
        .or(item.saved_path)
        .ok_or_else(|| "recording file path unavailable".to_string())?;
    if !std::path::Path::new(&path).exists() {
        return Err(format!("recording file no longer exists: {path}"));
    }
    crate::updater::open_external_url(&path)
}
