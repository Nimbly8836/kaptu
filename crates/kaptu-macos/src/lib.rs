//! macOS platform backend for Kaptu.
//!
//! Uses Apache-2.0 `xcap` (CoreGraphics / ScreenCaptureKit) for capture & window
//! enumeration, MIT/Apache-2.0 `arboard` (`NSPasteboard`) for clipboard, and
//! native AppKit `NSWindow` (`NSScreenSaverWindowLevel` + `setFrame:display:`)
//! so overlays cover the Menu Bar and Dock 1-to-1 with zero ghosting or offset.

mod input;
mod ocr;

use std::sync::Arc;

pub use input::{
    MacOsEventTapMonitor, MacOsPermissionStatus, check_macos_permissions, request_macos_permission,
};
pub use ocr::MacOsOcrBackend;

use kaptu_core::{
    CaptureBackend, CapturedFrame, ClipboardBackend, DisplayFrameMeta, KaptuError, OverlayHandle,
    OverlaySurface, PlatformServices, Result, WindowInfo, WindowLocator,
};
#[cfg(target_os = "macos")]
use kaptu_core::{LogicalPoint, NormalizedRect, PhysicalRect, ScreenCorner};

#[derive(Debug, Default)]
pub struct MacOsCaptureBackend;

#[cfg(target_os = "macos")]
impl MacOsCaptureBackend {
    fn monitor_to_meta(
        monitor: &xcap::Monitor,
        override_physical: Option<(u32, u32)>,
    ) -> Result<DisplayFrameMeta> {
        let id = monitor
            .id()
            .map_err(|e| KaptuError::Capture(e.to_string()))?
            .to_string();
        let name = monitor.name().unwrap_or_else(|_| format!("Display {id}"));
        let x = monitor.x().unwrap_or(0) as f64;
        let y = monitor.y().unwrap_or(0) as f64;
        let scale = f64::from(monitor.scale_factor().unwrap_or(1.0)).max(0.1);
        let is_primary = monitor.is_primary().unwrap_or(false);
        let logical_w = monitor.width().unwrap_or(0) as f64;
        let logical_h = monitor.height().unwrap_or(0) as f64;

        let (physical_width, physical_height) = override_physical.unwrap_or_else(|| {
            (
                (logical_w * scale).round() as u32,
                (logical_h * scale).round() as u32,
            )
        });

        let final_logical_w = if logical_w > 0.0 {
            logical_w
        } else {
            (physical_width as f64) / scale
        };
        let final_logical_h = if logical_h > 0.0 {
            logical_h
        } else {
            (physical_height as f64) / scale
        };

        Ok(DisplayFrameMeta {
            id,
            name,
            logical_x: x,
            logical_y: y,
            logical_width: final_logical_w,
            logical_height: final_logical_h,
            physical_width,
            physical_height,
            scale_factor: (physical_width as f64 / final_logical_w.max(1.0)).max(0.1),
            is_primary,
        })
    }
}

#[cfg(target_os = "macos")]
impl CaptureBackend for MacOsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        monitors
            .iter()
            .map(|m| Self::monitor_to_meta(m, None))
            .collect()
    }

    fn capture_display(&self, display_id: &str) -> Result<CapturedFrame> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        let monitor = monitors
            .into_iter()
            .find(|m| m.id().map(|id| id.to_string()).ok().as_deref() == Some(display_id))
            .ok_or_else(|| {
                KaptuError::Capture(format!("macOS display '{display_id}' not found"))
            })?;
        let img = monitor
            .capture_image()
            .map_err(|e| KaptuError::Capture(e.to_string()))?;
        let (w, h) = img.dimensions();
        let meta = Self::monitor_to_meta(&monitor, Some((w, h)))?;
        CapturedFrame::new(meta, img.into_raw())
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        let mut frames = Vec::with_capacity(monitors.len());
        for monitor in monitors {
            let img = monitor
                .capture_image()
                .map_err(|e| KaptuError::Capture(e.to_string()))?;
            let (w, h) = img.dimensions();
            let meta = Self::monitor_to_meta(&monitor, Some((w, h)))?;
            frames.push(CapturedFrame::new(meta, img.into_raw())?);
        }
        Ok(frames)
    }

    fn capture_region(
        &self,
        display_id: &str,
        selection: NormalizedRect,
    ) -> Result<(PhysicalRect, Vec<u8>)> {
        let monitors = xcap::Monitor::all().map_err(|e| KaptuError::Capture(e.to_string()))?;
        let monitor = monitors
            .into_iter()
            .find(|m| m.id().map(|id| id.to_string()).ok().as_deref() == Some(display_id))
            .ok_or_else(|| {
                KaptuError::Capture(format!("macOS display '{display_id}' not found"))
            })?;

        let mon_x = monitor.x().unwrap_or(0) as f64;
        let mon_y = monitor.y().unwrap_or(0) as f64;
        let mon_w = monitor.width().unwrap_or(0);
        let mon_h = monitor.height().unwrap_or(0);
        if mon_w == 0 || mon_h == 0 {
            let frame = self.capture_display(display_id)?;
            return frame.crop_logical(selection);
        }

        let bounds = NormalizedRect {
            x: mon_x,
            y: mon_y,
            width: f64::from(mon_w),
            height: f64::from(mon_h),
        };
        let clipped = selection.intersect(bounds).ok_or_else(|| {
            KaptuError::InvalidGeometry("selection does not intersect macOS display".to_string())
        })?;

        let rel_x = (clipped.x - mon_x)
            .floor()
            .clamp(0.0, f64::from(mon_w.saturating_sub(1))) as u32;
        let rel_y = (clipped.y - mon_y)
            .floor()
            .clamp(0.0, f64::from(mon_h.saturating_sub(1))) as u32;
        let rel_w = (clipped.width.round() as u32).clamp(1, mon_w.saturating_sub(rel_x).max(1));
        let rel_h = (clipped.height.round() as u32).clamp(1, mon_h.saturating_sub(rel_y).max(1));

        if let Ok(img) = monitor.capture_region(rel_x, rel_y, rel_w, rel_h) {
            let (pw, ph) = img.dimensions();
            if pw > 0 && ph > 0 {
                let scale = f64::from(monitor.scale_factor().unwrap_or(1.0)).max(0.1);
                return Ok((
                    PhysicalRect {
                        x: (f64::from(rel_x) * scale).round() as u32,
                        y: (f64::from(rel_y) * scale).round() as u32,
                        width: pw,
                        height: ph,
                    },
                    img.into_raw(),
                ));
            }
        }

        let frame = self.capture_display(display_id)?;
        frame.crop_logical(selection)
    }
}

#[cfg(not(target_os = "macos"))]
impl CaptureBackend for MacOsCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "MacOsCaptureBackend is macOS-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsWindowLocator;

/// System/shell processes whose full-screen or status-bar windows should never
/// be snapped as user windows during hover detection.
#[cfg(target_os = "macos")]
fn is_ignored_macos_window(app_name: &str, title: &str) -> bool {
    const IGNORED_APPS: &[&str] = &[
        "Dock",
        "Dock Extra",
        "Window Server",
        "WindowManager",
        "Wallpaper",
        "Control Center",
        "SystemUIServer",
        "Notification Center",
        "NotificationCenter",
        "Spotlight",
        "TextInputMenuAgent",
        "CursorUIViewService",
        "AutoFill",
        "ScreenCapture",
        "loginwindow",
        "Kaptu",
        "kaptu",
    ];
    if IGNORED_APPS
        .iter()
        .any(|ignored| app_name.eq_ignore_ascii_case(ignored))
    {
        return true;
    }
    matches!(
        title,
        "Kaptu"
            | "Kaptu Overlay"
            | "Kaptu Quick Access"
            | "Kaptu Gallery"
            | "Kaptu Input HUD"
            | "Kaptu Recording"
            | "Kaptu Scrolling"
            | "Kaptu Editor"
            | "Kaptu Pin"
    )
}

#[cfg(target_os = "macos")]
fn macos_cursor_position() -> Option<LogicalPoint> {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventCreate(source: *const c_void) -> *mut c_void;
        fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *mut c_void);
    }

    // SAFETY: Creating a null-source CoreGraphics event queries the current global pointer
    // location in top-left logical display coordinates, matching `xcap::Monitor`.
    unsafe {
        let ev = CGEventCreate(std::ptr::null());
        if ev.is_null() {
            return None;
        }
        let pt = CGEventGetLocation(ev);
        CFRelease(ev);
        if pt.x.is_finite() && pt.y.is_finite() {
            Some(LogicalPoint { x: pt.x, y: pt.y })
        } else {
            None
        }
    }
}

#[cfg(target_os = "macos")]
impl WindowLocator for MacOsWindowLocator {
    fn cursor_position(&self) -> Option<LogicalPoint> {
        macos_cursor_position()
    }

    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        let raw_windows =
            xcap::Window::all().map_err(|e| KaptuError::WindowLocator(e.to_string()))?;
        let mut out = Vec::new();
        for (idx, win) in raw_windows.into_iter().enumerate() {
            if win.is_minimized().unwrap_or(false) {
                continue;
            }
            let width = win.width().unwrap_or(0) as f64;
            let height = win.height().unwrap_or(0) as f64;
            if width < 32.0 || height < 32.0 {
                continue;
            }
            let title = win.title().unwrap_or_default();
            let app_id = win.app_name().unwrap_or_default();
            if is_ignored_macos_window(&app_id, &title) {
                continue;
            }

            let monitor = win.current_monitor().ok();
            let display_id = monitor
                .as_ref()
                .and_then(|m| m.id().ok())
                .map(|id| id.to_string());

            // Skip desktop backdrop windows (untitled or Finder Desktop) covering an entire display.
            let is_desktop_backdrop = title.is_empty()
                || (app_id.eq_ignore_ascii_case("Finder")
                    && matches!(title.as_str(), "Desktop" | "桌面"));
            if is_desktop_backdrop && let Some(mon) = &monitor {
                let mw = mon.width().unwrap_or(0) as f64;
                let mh = mon.height().unwrap_or(0) as f64;
                if mw > 0.0 && mh > 0.0 && width >= mw * 0.96 && height >= mh * 0.96 {
                    continue;
                }
            }

            // Preserve CoreGraphics front-to-back stacking order within the same window layer.
            let layer = win.z().unwrap_or(0).clamp(-1000, 1000);
            let stack_tiebreak = 10_000i32.saturating_sub(idx as i32);
            let z_order = layer * 100_000 + stack_tiebreak;

            out.push(WindowInfo {
                id: win.id().unwrap_or(0).to_string(),
                title,
                app_id,
                rect: kaptu_core::NormalizedRect {
                    x: win.x().unwrap_or(0) as f64,
                    y: win.y().unwrap_or(0) as f64,
                    width,
                    height,
                },
                display_id,
                z_order,
                is_focused: win.is_focused().unwrap_or(false),
            });
        }
        out.sort_by_key(|w| std::cmp::Reverse(w.z_order));
        Ok(out)
    }
}

#[cfg(not(target_os = "macos"))]
impl WindowLocator for MacOsWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        Err(KaptuError::NotImplemented(
            "MacOsWindowLocator is macOS-only",
        ))
    }
}

#[derive(Debug, Default)]
pub struct MacOsOverlaySurface;

#[cfg(target_os = "macos")]
impl MacOsOverlaySurface {
    fn ns_window(handle: &OverlayHandle) -> Result<&objc2_app_kit::NSWindow> {
        let raw = handle.native_ptr.ok_or_else(|| {
            KaptuError::Overlay(format!(
                "missing native NSWindow pointer for '{}'",
                handle.window_label
            ))
        })?;
        if raw == 0 {
            return Err(KaptuError::Overlay(format!(
                "null NSWindow pointer for '{}'",
                handle.window_label
            )));
        }
        // SAFETY: Pointer comes from Tauri's `WebviewWindow::ns_window()` on the main thread.
        Ok(unsafe { &*(raw as *const objc2_app_kit::NSWindow) })
    }

    fn overlay_collection_behavior() -> objc2_app_kit::NSWindowCollectionBehavior {
        use objc2_app_kit::NSWindowCollectionBehavior;
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::IgnoresCycle
            | NSWindowCollectionBehavior::FullScreenAuxiliary
    }

    fn primary_screen_height() -> f64 {
        use objc2_app_kit::NSScreen;
        use objc2_foundation::MainThreadMarker;

        let Some(mtm) = MainThreadMarker::new() else {
            return 0.0;
        };
        let screens = NSScreen::screens(mtm);
        screens
            .firstObject()
            .map(|primary| primary.frame().size.height)
            .unwrap_or(0.0)
    }
}

#[cfg(target_os = "macos")]
impl OverlaySurface for MacOsOverlaySurface {
    fn configure_overlay(&self, handle: &OverlayHandle) -> Result<()> {
        let win = Self::ns_window(handle)?;
        // Above both Menu Bar (24) and Dock (20), locked immovable so neither macOS
        // Mission Control nor yabai can ever move or tile the overlay scrim.
        win.setLevel(objc2_app_kit::NSScreenSaverWindowLevel);
        win.setCollectionBehavior(Self::overlay_collection_behavior());
        win.setHasShadow(false);
        win.setMovable(false);
        win.setMovableByWindowBackground(false);
        Ok(())
    }

    fn show_overlay(&self, handle: &OverlayHandle, display: &DisplayFrameMeta) -> Result<()> {
        use objc2_app_kit::NSApplication;
        use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

        let win = Self::ns_window(handle)?;
        win.setLevel(objc2_app_kit::NSScreenSaverWindowLevel);
        win.setCollectionBehavior(Self::overlay_collection_behavior());
        win.setHasShadow(false);
        win.setMovable(false);
        win.setMovableByWindowBackground(false);

        // Convert top-left CoreGraphics display origin to bottom-left AppKit screen frame.
        let primary_h = Self::primary_screen_height();
        let origin_y = if primary_h > 0.0 {
            primary_h - (display.logical_y + display.logical_height)
        } else {
            0.0
        };
        let frame = NSRect::new(
            NSPoint::new(display.logical_x, origin_y),
            NSSize::new(display.logical_width, display.logical_height),
        );
        win.setAlphaValue(1.0);
        win.setFrame_display(frame, true);
        // Activate Kaptu and make the overlay key immediately so the very first click
        // and keyboard shortcut (`Esc`, `Enter`, `O`, etc.) work with zero double-clicking.
        if let Some(mtm) = MainThreadMarker::new() {
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        }
        win.makeKeyAndOrderFront(None);
        Ok(())
    }

    fn hide_overlay(&self, handle: &OverlayHandle) -> Result<()> {
        let win = Self::ns_window(handle)?;
        // Instant zero-animation hide so WindowServer never leaves a fading overlay tint
        // in the immediately captured screenshot.
        win.setAlphaValue(0.0);
        win.orderOut(None);
        Ok(())
    }

    fn configure_floating_panel(
        &self,
        handle: &OverlayHandle,
        _corner: ScreenCorner,
        _margin_x: i32,
        _margin_y: i32,
    ) -> Result<()> {
        let win = Self::ns_window(handle)?;
        win.setLevel(objc2_app_kit::NSStatusWindowLevel);
        win.setCollectionBehavior(Self::overlay_collection_behavior());
        win.setHasShadow(false);
        win.setHidesOnDeactivate(false);
        Ok(())
    }

    fn show_passive_overlay(
        &self,
        handle: &OverlayHandle,
        display: Option<&DisplayFrameMeta>,
        click_through: bool,
    ) -> Result<bool> {
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let win = Self::ns_window(handle)?;
        win.setCollectionBehavior(Self::overlay_collection_behavior());
        win.setHasShadow(false);
        win.setHidesOnDeactivate(false);
        win.setIgnoresMouseEvents(click_through);

        if click_through && let Some(d) = display {
            win.setLevel(objc2_app_kit::NSScreenSaverWindowLevel);
            win.setMovable(false);
            win.setMovableByWindowBackground(false);
            let primary_h = Self::primary_screen_height();
            let origin_y = if primary_h > 0.0 {
                primary_h - (d.logical_y + d.logical_height)
            } else {
                0.0
            };
            let frame = NSRect::new(
                NSPoint::new(d.logical_x, origin_y),
                NSSize::new(d.logical_width, d.logical_height),
            );
            win.setFrame_display(frame, true);
        } else {
            win.setLevel(objc2_app_kit::NSStatusWindowLevel);
        }

        win.setAlphaValue(1.0);
        // `orderFrontRegardless` presents the floating panel/HUD above all windows
        // WITHOUT activating Kaptu or stealing keyboard/trackpad-scroll focus!
        win.orderFrontRegardless();
        Ok(true)
    }

    fn set_capture_excluded(&self, handle: &OverlayHandle, excluded: bool) -> Result<()> {
        use objc2_app_kit::NSWindowSharingType;

        let win = Self::ns_window(handle)?;
        win.setSharingType(if excluded {
            NSWindowSharingType::None
        } else {
            NSWindowSharingType::ReadOnly
        });
        Ok(())
    }

    fn position_floating_window(
        &self,
        handle: &OverlayHandle,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<bool> {
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let win = Self::ns_window(handle)?;
        let primary_h = Self::primary_screen_height();
        let origin_y = if primary_h > 0.0 {
            primary_h - (y + height)
        } else {
            0.0
        };
        let frame = NSRect::new(NSPoint::new(x, origin_y), NSSize::new(width, height));
        win.setFrame_display(frame, true);
        Ok(true)
    }

    fn configure_frameless_closable(&self, handle: &OverlayHandle) -> Result<()> {
        use objc2_app_kit::{
            NSResponder, NSWindowButton, NSWindowStyleMask, NSWindowTitleVisibility,
        };
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let win = Self::ns_window(handle)?;
        let was_opaque = win.isOpaque();
        let current = win.styleMask();
        let desired = current
            | NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::FullSizeContentView;
        let style_changed = desired != current;
        if style_changed {
            win.setStyleMask(desired);
            win.setOpaque(was_opaque);
            if !was_opaque {
                win.setHasShadow(false);
            }
        }
        win.setIgnoresMouseEvents(false);
        win.setTitlebarAppearsTransparent(true);
        win.setTitleVisibility(NSWindowTitleVisibility::Hidden);

        // Keep the native CloseButton enabled & unhidden in the Accessibility tree so
        // `yabai -m window --close` (`AXCloseButton` -> `AXPress`) works cleanly, while
        // making it visually invisible and parked off-canvas so it never steals header clicks.
        if let Some(close_btn) = win.standardWindowButton(NSWindowButton::CloseButton) {
            close_btn.setHidden(false);
            close_btn.setEnabled(true);
            close_btn.setAlphaValue(0.0);
            close_btn.setFrame(NSRect::new(
                NSPoint::new(-200.0, 0.0),
                NSSize::new(1.0, 1.0),
            ));
        }
        for kind in [
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(btn) = win.standardWindowButton(kind) {
                btn.setHidden(true);
            }
        }

        if style_changed && let Some(content) = win.contentView() {
            let responder: &NSResponder = &content;
            let _ = win.makeFirstResponder(Some(responder));
        }
        Ok(())
    }

    fn configure_pin_window(&self, handle: &OverlayHandle) -> Result<()> {
        use std::sync::Once;

        use block2::RcBlock;
        use core::ptr::NonNull;
        use objc2_app_kit::{
            NSColor, NSEvent, NSEventMask, NSFloatingWindowLevel, NSResponder, NSWindowButton,
            NSWindowCollectionBehavior, NSWindowStyleMask, NSWindowTitleVisibility,
        };
        use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize};

        static PIN_DRAG_MONITOR: Once = Once::new();

        let win = Self::ns_window(handle)?;
        let current = win.styleMask();
        let desired = current
            | NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Resizable
            | NSWindowStyleMask::FullSizeContentView;
        let style_changed = desired != current;
        if style_changed {
            win.setStyleMask(desired);
        }

        // Solid opaque NSWindow eliminates WindowServer per-pixel alpha recompositing
        // (~8x GPU overhead on ProMotion 120Hz Apple Silicon) while getting crisp native
        // hardware rounded corners and cached drop shadow for free.
        let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
            18.0 / 255.0,
            20.0 / 255.0,
            28.0 / 255.0,
            1.0,
        );
        win.setOpaque(true);
        win.setBackgroundColor(Some(&bg));
        win.setHasShadow(true);
        win.setIgnoresMouseEvents(false);
        win.setMovable(true);
        win.setLevel(NSFloatingWindowLevel);
        win.setHidesOnDeactivate(false);
        win.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        win.setTitlebarAppearsTransparent(true);
        win.setTitleVisibility(NSWindowTitleVisibility::Hidden);

        if let Some(close_btn) = win.standardWindowButton(NSWindowButton::CloseButton) {
            close_btn.setHidden(false);
            close_btn.setEnabled(true);
            close_btn.setAlphaValue(0.0);
            close_btn.setFrame(NSRect::new(
                NSPoint::new(-200.0, 0.0),
                NSSize::new(1.0, 1.0),
            ));
        }
        for kind in [
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(btn) = win.standardWindowButton(kind) {
                btn.setHidden(true);
            }
        }

        if style_changed && let Some(content) = win.contentView() {
            let responder: &NSResponder = &content;
            let _ = win.makeFirstResponder(Some(responder));
        }

        // Install one process-wide native AppKit local LeftMouseDown monitor so dragging
        // any `Kaptu Pin` window starts synchronously on Frame 0 via `performWindowDragWithEvent`
        // with ZERO WKWebView IPC roundtrip or stale `currentEvent` stutter.
        PIN_DRAG_MONITOR.call_once(|| {
            let handler = RcBlock::new(|event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
                // SAFETY: AppKit invokes local monitors synchronously on the main thread with a valid NSEvent.
                let ev: &NSEvent = unsafe { event_ptr.as_ref() };
                if ev.clickCount() != 1 {
                    return event_ptr.as_ptr();
                }
                let Some(mtm) = MainThreadMarker::new() else {
                    return event_ptr.as_ptr();
                };
                let Some(target_win) = ev.window(mtm) else {
                    return event_ptr.as_ptr();
                };
                if target_win.title().to_string() != "Kaptu Pin" {
                    return event_ptr.as_ptr();
                }

                let size = target_win
                    .contentView()
                    .map(|view| view.bounds().size)
                    .unwrap_or_else(|| target_win.frame().size);
                let loc = ev.locationInWindow();
                let edge = 6.0;
                let in_resize_border = loc.x < edge
                    || loc.x > size.width - edge
                    || loc.y < edge
                    || loc.y > size.height - edge;
                // Reserve top-right floating action controls (Copy / Opacity / Close) in AppKit
                // bottom-left coordinates so 1st-click buttons pass through cleanly to WKWebView.
                let in_controls = loc.x >= (size.width - 116.0) && loc.y >= (size.height - 44.0);
                if in_resize_border || in_controls {
                    return event_ptr.as_ptr();
                }

                target_win.performWindowDragWithEvent(ev);
                std::ptr::null_mut()
            });

            if let Some(monitor) = unsafe {
                NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                    NSEventMask::LeftMouseDown,
                    &handler,
                )
            } {
                std::mem::forget(monitor);
            }
            std::mem::forget(handler);
        });

        Ok(())
    }

    fn set_window_opacity(&self, handle: &OverlayHandle, opacity: f64) -> Result<bool> {
        let win = Self::ns_window(handle)?;
        win.setAlphaValue(opacity.clamp(0.2, 1.0));
        Ok(true)
    }
}

#[cfg(not(target_os = "macos"))]
impl OverlaySurface for MacOsOverlaySurface {
    fn configure_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }

    fn show_overlay(&self, _handle: &OverlayHandle, _display: &DisplayFrameMeta) -> Result<()> {
        Ok(())
    }

    fn hide_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct MacOsClipboardBackend;

#[cfg(target_os = "macos")]
impl ClipboardBackend for MacOsClipboardBackend {
    fn write_png(&self, png_bytes: &[u8]) -> Result<()> {
        let img = image::load_from_memory(png_bytes)
            .map_err(|e| KaptuError::Clipboard(e.to_string()))?
            .to_rgba8();
        let (w, h) = img.dimensions();
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        clipboard
            .set_image(arboard::ImageData {
                width: w as usize,
                height: h as usize,
                bytes: std::borrow::Cow::Owned(img.into_raw()),
            })
            .map_err(|e| KaptuError::Clipboard(e.to_string()))
    }

    fn write_text(&self, text: &str) -> Result<()> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        clipboard
            .set_text(text.to_string())
            .map_err(|e| KaptuError::Clipboard(e.to_string()))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        match clipboard.get_image() {
            Ok(data) => {
                let png = kaptu_core::render::encode_rgba_to_png(
                    data.width as u32,
                    data.height as u32,
                    data.bytes.as_ref(),
                )?;
                Ok(Some(png))
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(err.to_string())),
        }
    }

    fn read_text(&self) -> Result<Option<String>> {
        let mut clipboard =
            arboard::Clipboard::new().map_err(|e| KaptuError::Clipboard(e.to_string()))?;
        match clipboard.get_text() {
            Ok(text) => Ok(Some(text)),
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(err.to_string())),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl ClipboardBackend for MacOsClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "MacOsClipboardBackend is macOS-only",
        ))
    }
}

/// Assemble the macOS platform services.
pub fn create_platform_services() -> PlatformServices {
    PlatformServices {
        capture: Arc::new(MacOsCaptureBackend),
        windows: Arc::new(MacOsWindowLocator),
        overlay: Arc::new(MacOsOverlaySurface),
        clipboard: Arc::new(MacOsClipboardBackend),
        ocr: Arc::new(MacOsOcrBackend),
        input: Arc::new(MacOsEventTapMonitor),
    }
}
