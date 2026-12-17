#[cfg(target_os = "linux")]
use kaptu_core::ScreenCorner;
use kaptu_core::{DisplayFrameMeta, KaptuError, OverlayHandle, OverlaySurface, Result};

/// `gtk-layer-shell` (`Layer::Overlay`) full-screen overlay controller.
///
/// Uses direct C ABI bindings to system `gtk-layer-shell-0` (MIT) so it stays
/// 100% compatible with Tauri 2's `gtk` version without crate version conflicts.
#[derive(Debug, Default)]
pub struct LayerShellOverlaySurface;

#[cfg(target_os = "linux")]
mod ffi {
    use std::ffi::{c_char, c_int, c_void};

    pub type GBoolean = c_int;

    pub const GTK_LAYER_SHELL_LAYER_TOP: c_int = 2;
    pub const GTK_LAYER_SHELL_LAYER_OVERLAY: c_int = 3;

    pub const GTK_LAYER_SHELL_EDGE_LEFT: c_int = 0;
    pub const GTK_LAYER_SHELL_EDGE_RIGHT: c_int = 1;
    pub const GTK_LAYER_SHELL_EDGE_TOP: c_int = 2;
    pub const GTK_LAYER_SHELL_EDGE_BOTTOM: c_int = 3;

    pub const GTK_LAYER_SHELL_KEYBOARD_MODE_NONE: c_int = 0;
    pub const GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE: c_int = 1;

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy)]
    pub struct GdkRectangle {
        pub x: c_int,
        pub y: c_int,
        pub width: c_int,
        pub height: c_int,
    }

    unsafe extern "C" {
        pub fn gtk_layer_is_supported() -> GBoolean;
        pub fn gtk_layer_init_for_window(window: *mut c_void);
        pub fn gtk_layer_is_layer_window(window: *mut c_void) -> GBoolean;
        pub fn gtk_layer_set_namespace(window: *mut c_void, name_space: *const c_char);
        pub fn gtk_layer_set_layer(window: *mut c_void, layer: c_int);
        pub fn gtk_layer_set_monitor(window: *mut c_void, monitor: *mut c_void);
        pub fn gtk_layer_set_anchor(window: *mut c_void, edge: c_int, anchor_to_edge: GBoolean);
        pub fn gtk_layer_set_margin(window: *mut c_void, edge: c_int, margin_size: c_int);
        pub fn gtk_layer_set_exclusive_zone(window: *mut c_void, exclusive_zone: c_int);
        pub fn gtk_layer_set_keyboard_mode(window: *mut c_void, mode: c_int);

        pub fn gtk_widget_get_realized(widget: *mut c_void) -> GBoolean;
        pub fn gtk_widget_unrealize(widget: *mut c_void);

        pub fn gdk_display_get_default() -> *mut c_void;
        pub fn gdk_display_get_n_monitors(display: *mut c_void) -> c_int;
        pub fn gdk_display_get_monitor(display: *mut c_void, monitor_num: c_int) -> *mut c_void;
        pub fn gdk_monitor_get_geometry(monitor: *mut c_void, geometry: *mut GdkRectangle);
    }
}

#[cfg(target_os = "linux")]
impl LayerShellOverlaySurface {
    fn window_ptr(handle: &OverlayHandle) -> Result<*mut std::ffi::c_void> {
        let raw = handle.native_ptr.ok_or_else(|| {
            KaptuError::Overlay(format!(
                "missing native GtkWindow pointer for overlay '{}'",
                handle.window_label
            ))
        })?;
        if raw == 0 {
            return Err(KaptuError::Overlay(format!(
                "null native GtkWindow pointer for overlay '{}'",
                handle.window_label
            )));
        }
        Ok(raw as *mut std::ffi::c_void)
    }

    unsafe fn find_gdk_monitor(display: &DisplayFrameMeta) -> *mut std::ffi::c_void {
        let gdk_display = unsafe { ffi::gdk_display_get_default() };
        if gdk_display.is_null() {
            return std::ptr::null_mut();
        }
        let count = unsafe { ffi::gdk_display_get_n_monitors(gdk_display) };
        let target_x = display.logical_x.round() as i32;
        let target_y = display.logical_y.round() as i32;

        for idx in 0..count {
            let monitor = unsafe { ffi::gdk_display_get_monitor(gdk_display, idx) };
            if monitor.is_null() {
                continue;
            }
            let mut geom = ffi::GdkRectangle::default();
            unsafe { ffi::gdk_monitor_get_geometry(monitor, &mut geom) };
            if (geom.x - target_x).abs() <= 2 && (geom.y - target_y).abs() <= 2 {
                return monitor;
            }
        }
        std::ptr::null_mut()
    }
}

#[cfg(target_os = "linux")]
impl OverlaySurface for LayerShellOverlaySurface {
    fn configure_overlay(&self, handle: &OverlayHandle) -> Result<()> {
        // SAFETY: `gtk_layer_is_supported` is safe to invoke on the GTK main thread.
        let supported = unsafe { ffi::gtk_layer_is_supported() } != 0;
        if !supported {
            tracing::warn!(
                window = %handle.window_label,
                "zwlr_layer_shell_v1 not supported; falling back to standard transparent window"
            );
            return Ok(());
        }

        let win = Self::window_ptr(handle)?;
        // SAFETY: `win` is a valid GtkWindow* owned by Tauri on the GTK main thread.
        unsafe {
            if ffi::gtk_layer_is_layer_window(win) == 0 {
                if ffi::gtk_widget_get_realized(win) != 0 {
                    ffi::gtk_widget_unrealize(win);
                }
                ffi::gtk_layer_init_for_window(win);
            }

            ffi::gtk_layer_set_namespace(win, c"kaptu-overlay".as_ptr());
            ffi::gtk_layer_set_layer(win, ffi::GTK_LAYER_SHELL_LAYER_OVERLAY);
            // Exclusive zone -1 covers bars/docks (Waybar, Omarchy bar) cleanly.
            ffi::gtk_layer_set_exclusive_zone(win, -1);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, 1);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 1);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, 1);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 1);
            ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
        }

        tracing::info!(window = %handle.window_label, "configured gtk-layer-shell Overlay surface");
        Ok(())
    }

    fn show_overlay(&self, handle: &OverlayHandle, display: &DisplayFrameMeta) -> Result<()> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(());
        }

        let win = Self::window_ptr(handle)?;
        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        unsafe {
            if ffi::gtk_layer_is_layer_window(win) == 0 {
                drop(self.configure_overlay(handle));
            }
            let monitor = Self::find_gdk_monitor(display);
            ffi::gtk_layer_set_monitor(win, monitor);
            ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
        }
        Ok(())
    }

    fn hide_overlay(&self, handle: &OverlayHandle) -> Result<()> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(());
        }

        let win = Self::window_ptr(handle)?;
        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        unsafe {
            if ffi::gtk_layer_is_layer_window(win) != 0 {
                ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
            }
        }
        Ok(())
    }

    fn configure_floating_panel(
        &self,
        handle: &OverlayHandle,
        corner: ScreenCorner,
        margin_x: i32,
        margin_y: i32,
    ) -> Result<()> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(());
        }

        let win = Self::window_ptr(handle)?;
        let anchor_left = matches!(corner, ScreenCorner::TopLeft | ScreenCorner::BottomLeft);
        let anchor_top = matches!(corner, ScreenCorner::TopLeft | ScreenCorner::TopRight);

        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        unsafe {
            if ffi::gtk_layer_is_layer_window(win) == 0 {
                if ffi::gtk_widget_get_realized(win) != 0 {
                    ffi::gtk_widget_unrealize(win);
                }
                ffi::gtk_layer_init_for_window(win);
            }

            ffi::gtk_layer_set_namespace(win, c"kaptu-quick-access".as_ptr());
            ffi::gtk_layer_set_layer(win, ffi::GTK_LAYER_SHELL_LAYER_TOP);
            ffi::gtk_layer_set_exclusive_zone(win, 0);
            ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);

            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, i32::from(anchor_left));
            ffi::gtk_layer_set_anchor(
                win,
                ffi::GTK_LAYER_SHELL_EDGE_RIGHT,
                i32::from(!anchor_left),
            );
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, i32::from(anchor_top));
            ffi::gtk_layer_set_anchor(
                win,
                ffi::GTK_LAYER_SHELL_EDGE_BOTTOM,
                i32::from(!anchor_top),
            );

            ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, margin_x);
            ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, margin_x);
            ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, margin_y);
            ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, margin_y);
        }

        tracing::info!(
            window = %handle.window_label,
            ?corner,
            margin_x,
            margin_y,
            "configured gtk-layer-shell floating Quick Access panel"
        );
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
impl OverlaySurface for LayerShellOverlaySurface {
    fn configure_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "LayerShellOverlaySurface is Linux-only",
        ))
    }

    fn show_overlay(&self, _handle: &OverlayHandle, _display: &DisplayFrameMeta) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "LayerShellOverlaySurface is Linux-only",
        ))
    }

    fn hide_overlay(&self, _handle: &OverlayHandle) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "LayerShellOverlaySurface is Linux-only",
        ))
    }
}
