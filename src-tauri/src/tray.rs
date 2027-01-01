//! Native menu bar (macOS `NSStatusItem`) & system tray (Windows `Shell_NotifyIconW`)
//! host wired into the unified `kaptu_core::Action` bus.
//!
//! Intentionally omitted on Linux so Omarchy/Arch keeps its minimal 2-dependency runtime
//! (`webkit2gtk-4.1` + `gtk-layer-shell`) without pulling in `libayatana-appindicator`;
//! Omarchy uses its native Quickshell top-bar plugin instead.

use tauri::AppHandle;

#[cfg(any(target_os = "macos", target_os = "windows"))]
const TRAY_ID: &str = "kaptu-tray";

/// Render Kaptu's iconic 4-corner viewfinder + center aperture dot as a 4×4 supersampled
/// anti-aliased RGBA bitmap (`36×36` px = `18×18pt` `@2x` Retina macOS menu bar template).
///
/// Pure black (`0, 0, 0, alpha`) so macOS `icon_as_template(true)` automatically adapts
/// cleanly to both Dark and Light menu bars.
#[cfg(any(target_os = "macos", target_os = "windows", test))]
pub fn render_template_tray_icon_rgba() -> (Vec<u8>, u32, u32) {
    const SIZE: usize = 36;
    const SUB: usize = 4;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    // Viewfinder outer box [5.0 .. 31.0], leg length 8.5px, stroke 3.0px, outer corner radius 3.2px.
    let min = 5.0_f64;
    let max = 31.0_f64;
    let leg = 8.5_f64;
    let stroke = 3.0_f64;
    let outer_r = 3.2_f64;
    let inner_r = (outer_r - stroke).max(0.8);
    let cx = 18.0_f64;
    let cy = 18.0_f64;
    let dot_r2 = 4.0_f64 * 4.0_f64;

    let inside_rounded_rect = |x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64, r: f64| {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        let rx0 = x0 + r;
        let rx1 = x1 - r;
        let ry0 = y0 + r;
        let ry1 = y1 - r;
        let dx = if x < rx0 {
            rx0 - x
        } else if x > rx1 {
            x - rx1
        } else {
            0.0
        };
        let dy = if y < ry0 {
            ry0 - y
        } else if y > ry1 {
            y - ry1
        } else {
            0.0
        };
        dx * dx + dy * dy <= r * r
    };

    let sample_hit = |x: f64, y: f64| -> bool {
        // Center aperture dot
        let ddx = x - cx;
        let ddy = y - cy;
        if ddx * ddx + ddy * ddy <= dot_r2 {
            return true;
        }

        // Four corner viewfinder brackets carved out of a rounded frame
        let in_outer = inside_rounded_rect(x, y, min, min, max, max, outer_r);
        if !in_outer {
            return false;
        }
        let in_inner = inside_rounded_rect(
            x,
            y,
            min + stroke,
            min + stroke,
            max - stroke,
            max - stroke,
            inner_r,
        );
        if in_inner {
            return false;
        }
        let in_x_corner = x <= min + leg || x >= max - leg;
        let in_y_corner = y <= min + leg || y >= max - leg;
        in_x_corner && in_y_corner
    };

    let inv_total = 1.0 / ((SUB * SUB) as f64);
    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut hits = 0usize;
            for sy in 0..SUB {
                let fy = (py as f64) + ((sy as f64) + 0.5) / (SUB as f64);
                for sx in 0..SUB {
                    let fx = (px as f64) + ((sx as f64) + 0.5) / (SUB as f64);
                    if sample_hit(fx, fy) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let alpha = ((hits as f64) * inv_total * 255.0)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let idx = (py * SIZE + px) * 4;
                rgba[idx] = 0;
                rgba[idx + 1] = 0;
                rgba[idx + 2] = 0;
                rgba[idx + 3] = alpha;
            }
        }
    }

    (rgba, SIZE as u32, SIZE as u32)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn build_tray_menu(
    app: &AppHandle,
    recording: bool,
) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::MenuBuilder;

    let mut builder = MenuBuilder::new(app);
    if recording {
        builder = builder.text("stop_recording", "Stop Recording").separator();
    }

    builder
        .text("capture_all_in_one", "All-in-One Capture")
        .text("capture_area", "Capture Area")
        .text("capture_window", "Capture Window")
        .text("capture_fullscreen", "Capture Fullscreen")
        .text("capture_scrolling", "Scrolling Capture")
        .text("capture_record", "Screen Recording")
        .text("capture_ocr", "Capture Text (OCR)")
        .separator()
        .text("open_history", "3×3 Capture Gallery")
        .text("pin_clipboard", "Pin Clipboard")
        .separator()
        .text("open_settings", "Settings…")
        .text("quit", "Quit Kaptu")
        .build()
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn dispatch_menu_action(app: &AppHandle, id: &str) {
    use kaptu_core::Action;

    match id {
        "stop_recording" => {
            let app_handle = app.clone();
            std::thread::spawn(move || {
                let _ = crate::record_flow::stop_recording(&app_handle);
            });
            return;
        }
        "quit" => {
            app.exit(0);
            return;
        }
        _ => {}
    }

    let action = match id {
        "capture_all_in_one" => Action::CaptureAllInOne,
        "capture_area" => Action::CaptureArea,
        "capture_window" => Action::CaptureWindow,
        "capture_fullscreen" => Action::CaptureFullscreen,
        "capture_scrolling" => Action::CaptureScrolling,
        "capture_record" => Action::CaptureRecord,
        "capture_ocr" => Action::CaptureOcr,
        "open_history" => Action::OpenHistory,
        "pin_clipboard" => Action::PinClipboard,
        "open_settings" => Action::OpenSettings,
        _ => return,
    };

    let app_handle = app.clone();
    std::thread::spawn(move || {
        if let Err(err) = crate::capture_flow::handle_action(&app_handle, action) {
            tracing::warn!(error = %err, ?action, "tray menu action failed");
        }
    });
}

/// Initialize the OS menu bar / system tray icon on macOS and Windows.
pub fn setup_tray(app: &AppHandle) {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        use tauri::image::Image;
        use tauri::tray::TrayIconBuilder;
        use tracing::{info, warn};

        let menu = match build_tray_menu(app, false) {
            Ok(m) => m,
            Err(err) => {
                warn!(error = %err, "failed to build tray menu");
                return;
            }
        };

        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .menu(&menu)
            .tooltip("Kaptu — All-in-One Capture");

        #[cfg(target_os = "macos")]
        {
            let (rgba, w, h) = render_template_tray_icon_rgba();
            builder = builder
                .icon(Image::new_owned(rgba, w, h))
                .icon_as_template(true)
                .show_menu_on_left_click(true);
        }

        #[cfg(target_os = "windows")]
        {
            use kaptu_core::Action;
            use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};

            let icon = app.default_window_icon().cloned().unwrap_or_else(|| {
                let (rgba, w, h) = render_template_tray_icon_rgba();
                Image::new_owned(rgba, w, h)
            });
            builder = builder
                .icon(icon)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    // On Windows, left-clicking the tray icon triggers All-in-One Capture immediately;
                    // right-click opens the context menu.
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app_handle = tray.app_handle().clone();
                        std::thread::spawn(move || {
                            let _ = crate::capture_flow::handle_action(
                                &app_handle,
                                Action::CaptureAllInOne,
                            );
                        });
                    }
                });
        }

        let res = builder
            .on_menu_event(|app_handle, event| {
                dispatch_menu_action(app_handle, event.id().as_ref());
            })
            .build(app);

        match res {
            Ok(_) => info!("initialized system tray icon"),
            Err(err) => warn!(error = %err, "failed to create system tray icon"),
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = app;
    }
}

/// Update the menu bar / tray recording indicator (shows `REC` + top `Stop Recording` item on macOS).
pub fn set_recording_indicator(app: &AppHandle, recording: bool) {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let app_handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(tray) = app_handle.tray_by_id(TRAY_ID) else {
                return;
            };
            if let Ok(menu) = build_tray_menu(&app_handle, recording) {
                let _ = tray.set_menu(Some(menu));
            }
            let tooltip = if recording {
                "Kaptu — Recording in progress"
            } else {
                "Kaptu — All-in-One Capture"
            };
            let _ = tray.set_tooltip(Some(tooltip));
            #[cfg(target_os = "macos")]
            {
                let _ = tray.set_title(if recording { Some(" REC") } else { None });
            }
        });
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (app, recording);
    }
}

#[cfg(test)]
mod tests {
    use super::render_template_tray_icon_rgba;

    #[test]
    fn template_tray_icon_renders_centered_dot_and_corner_brackets() {
        let (rgba, w, h) = render_template_tray_icon_rgba();
        assert_eq!((w, h), (36, 36));
        assert_eq!(rgba.len(), 36 * 36 * 4);

        let alpha_at = |x: usize, y: usize| rgba[(y * 36 + x) * 4 + 3];
        // Center aperture dot is opaque
        assert!(alpha_at(18, 18) > 240);
        // Outer padding margin is transparent
        assert_eq!(alpha_at(1, 1), 0);
        // Gap between center dot and brackets is transparent
        assert_eq!(alpha_at(18, 6), 0);
        // Top-left corner bracket stroke is opaque
        assert!(alpha_at(8, 6) > 240);
        // Bottom-right corner bracket stroke is opaque
        assert!(alpha_at(27, 29) > 240);
    }
}
