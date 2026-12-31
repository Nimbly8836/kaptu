#[cfg(target_os = "linux")]
use std::collections::HashSet;
#[cfg(target_os = "linux")]
use std::sync::{Mutex, OnceLock};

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

    pub const GTK_WINDOW_TOPLEVEL: c_int = 0;
    pub const CAIRO_OPERATOR_SOURCE: c_int = 1;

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
        pub fn gtk_widget_get_visible(widget: *mut c_void) -> GBoolean;
        pub fn gtk_widget_get_window(widget: *mut c_void) -> *mut c_void;
        pub fn gtk_widget_hide(widget: *mut c_void);
        pub fn gtk_widget_unrealize(widget: *mut c_void);
        pub fn gtk_widget_show_all(widget: *mut c_void);
        pub fn gtk_widget_set_size_request(widget: *mut c_void, width: c_int, height: c_int);
        pub fn gtk_window_set_default_size(window: *mut c_void, width: c_int, height: c_int);
        pub fn gtk_window_resize(window: *mut c_void, width: c_int, height: c_int);
        pub fn gtk_window_new(window_type: c_int) -> *mut c_void;
        pub fn gtk_window_set_decorated(window: *mut c_void, setting: GBoolean);
        pub fn gtk_widget_set_app_paintable(widget: *mut c_void, app_paintable: GBoolean);
        pub fn gtk_widget_get_screen(widget: *mut c_void) -> *mut c_void;
        pub fn gtk_widget_set_visual(widget: *mut c_void, visual: *mut c_void);
        pub fn gtk_widget_queue_draw(widget: *mut c_void);
        pub fn gtk_widget_input_shape_combine_region(widget: *mut c_void, region: *mut c_void);

        pub fn gdk_screen_get_rgba_visual(screen: *mut c_void) -> *mut c_void;
        pub fn gdk_cursor_new_from_name(display: *mut c_void, name: *const c_char) -> *mut c_void;
        pub fn gdk_window_set_cursor(window: *mut c_void, cursor: *mut c_void);
        pub fn g_object_unref(object: *mut c_void);
        pub fn g_signal_connect_data(
            instance: *mut c_void,
            detailed_signal: *const c_char,
            c_handler: *const c_void,
            data: *mut c_void,
            destroy_data: *const c_void,
            connect_flags: c_int,
        ) -> usize;
        pub fn g_timeout_add(
            interval_ms: u32,
            function: unsafe extern "C" fn(*mut c_void) -> GBoolean,
            data: *mut c_void,
        ) -> u32;
        pub fn g_source_remove(tag: u32) -> GBoolean;

        pub fn gdk_window_input_shape_combine_region(
            window: *mut c_void,
            shape_region: *const c_void,
            offset_x: c_int,
            offset_y: c_int,
        );
        pub fn cairo_set_operator(cr: *mut c_void, op: c_int);
        pub fn cairo_set_source_rgba(cr: *mut c_void, red: f64, green: f64, blue: f64, alpha: f64);
        pub fn cairo_paint(cr: *mut c_void);
        pub fn cairo_region_create() -> *mut c_void;
        pub fn cairo_region_destroy(region: *mut c_void);

        pub fn gdk_display_get_default() -> *mut c_void;
        pub fn gdk_display_get_n_monitors(display: *mut c_void) -> c_int;
        pub fn gdk_display_get_monitor(display: *mut c_void, monitor_num: c_int) -> *mut c_void;
        pub fn gdk_monitor_get_geometry(monitor: *mut c_void, geometry: *mut GdkRectangle);
    }
}

#[cfg(any(target_os = "linux", test))]
const CURTAIN_FADE_MS: f64 = 160.0;
#[cfg(any(target_os = "linux", test))]
const CURTAIN_TARGET_ALPHA: f64 = 0.44;
#[cfg(target_os = "linux")]
const CURTAIN_WATCHDOG_MS: u128 = 2500;

/// Compute the smooth cubic ease-out scrim alpha (`0.0 -> 0.44` over 160ms) so the
/// native GTK3 launch curtain seamlessly matches `CanvasEngine.renderScrim` (`rgba(8, 10, 16, 0.44)`).
#[cfg(any(target_os = "linux", test))]
fn curtain_alpha_for_elapsed_ms(elapsed_ms: f64) -> f64 {
    let t = (elapsed_ms / CURTAIN_FADE_MS).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t).powi(3);
    CURTAIN_TARGET_ALPHA * eased
}

#[cfg(target_os = "linux")]
struct NativeCurtainState {
    window: usize,
    visible: bool,
    started_at: std::time::Instant,
    timer_id: u32,
}

#[cfg(target_os = "linux")]
fn native_curtain_state() -> &'static Mutex<NativeCurtainState> {
    static STATE: OnceLock<Mutex<NativeCurtainState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(NativeCurtainState {
            window: 0,
            visible: false,
            started_at: std::time::Instant::now(),
            timer_id: 0,
        })
    })
}

#[cfg(target_os = "linux")]
unsafe extern "C" fn curtain_draw_cb(
    _widget: *mut std::ffi::c_void,
    cr: *mut std::ffi::c_void,
    _data: *mut std::ffi::c_void,
) -> ffi::GBoolean {
    let alpha = native_curtain_state()
        .lock()
        .ok()
        .filter(|s| s.visible)
        .map(|s| curtain_alpha_for_elapsed_ms(s.started_at.elapsed().as_secs_f64() * 1000.0))
        .unwrap_or(0.0);
    unsafe {
        ffi::cairo_set_operator(cr, ffi::CAIRO_OPERATOR_SOURCE);
        ffi::cairo_set_source_rgba(cr, 8.0 / 255.0, 10.0 / 255.0, 16.0 / 255.0, alpha);
        ffi::cairo_paint(cr);
    }
    1
}

#[cfg(target_os = "linux")]
unsafe extern "C" fn curtain_tick_cb(_data: *mut std::ffi::c_void) -> ffi::GBoolean {
    let Ok(mut state) = native_curtain_state().lock() else {
        return 0;
    };
    if !state.visible || state.window == 0 {
        state.timer_id = 0;
        return 0;
    }
    let win = state.window as *mut std::ffi::c_void;
    if state.started_at.elapsed().as_millis() >= CURTAIN_WATCHDOG_MS {
        state.visible = false;
        state.timer_id = 0;
        drop(state);
        unsafe {
            ffi::gtk_widget_hide(win);
        }
        return 0;
    }
    drop(state);
    unsafe {
        ffi::gtk_widget_queue_draw(win);
    }
    1
}

#[cfg(target_os = "linux")]
impl LayerShellOverlaySurface {
    /// Safely initialize a `GtkWindow` as a `gtk-layer-shell` surface.
    /// If the window was already realized/shown by GTK (e.g. Tauri's default `visible(true)`),
    /// we MUST hide it before unrealizing; otherwise GTK still considers `visible == TRUE`
    /// and a subsequent `window.show()` becomes a silent no-op!
    unsafe fn ensure_layer_window(win: *mut std::ffi::c_void) {
        if unsafe { ffi::gtk_layer_is_layer_window(win) } == 0 {
            if unsafe { ffi::gtk_widget_get_visible(win) } != 0 {
                unsafe { ffi::gtk_widget_hide(win) };
            }
            if unsafe { ffi::gtk_widget_get_realized(win) } != 0 {
                unsafe { ffi::gtk_widget_unrealize(win) };
            }
            unsafe { ffi::gtk_layer_init_for_window(win) };
        }
    }

    fn try_hyprland_ipc(command: &str) -> Option<String> {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        let socket = crate::window::resolve_hyprland_socket().ok()?;
        let mut stream = UnixStream::connect(socket).ok()?;
        let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
        stream.write_all(command.as_bytes()).ok()?;
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        Some(resp)
    }

    fn register_hyprland_class_frameless() {
        let _ = Self::try_hyprland_ipc(
            "eval hl.window_rule({ name = \"kaptu-no-bar\", match = { class = \"^kaptu$\" }, no_blur = true, no_shadow = true, [\"hyprbars:no_bar\"] = true })",
        );
    }

    /// Register an idempotent named Hyprland floating+centered window rule over IPC so windows
    /// like `Kaptu Gallery` float centered over tiled workspaces WITHOUT disturbing the tiling
    /// layout while remaining full Hyprland clients (supporting native `Super+F` fullscreen,
    /// `Super+W` close, move, and resize).
    ///
    /// Uses a named `hl.window_rule` (`name = "kaptu-gallery"`) on every open (no stale process
    /// cache) so rules survive `hyprctl reload` and Omarchy theme reloads seamlessly.
    fn register_hyprland_floating_centered(title: &str, width: i32, height: i32) -> bool {
        // Hyprland 0.57+ Lua runtime eval (`hl.window_rule` with stable `name` for idempotent upsert)
        let lua_cmd = format!(
            "eval hl.window_rule({{ name = \"kaptu-gallery\", match = {{ title = \"^{title}$\" }}, float = true, center = true, size = {{ {width}, {height} }}, border_size = 0, no_blur = true, no_shadow = true, [\"hyprbars:no_bar\"] = true }})"
        );
        if Self::try_hyprland_ipc(&lua_cmd)
            .is_some_and(|resp| resp.trim().eq_ignore_ascii_case("ok"))
        {
            Self::register_hyprland_class_frameless();
            // Keep Omarchy's floating-workspace tracker aware of self-sized Kaptu windows.
            let _ = Self::try_hyprland_ipc(
                "eval if o and o.floating_apps and o.floating_apps.title then local exists=false; for _,v in ipairs(o.floating_apps.title) do if v==\"^Kaptu Gallery$\" then exists=true break end end; if not exists then table.insert(o.floating_apps.title, \"^Kaptu Gallery$\"); if o.floating_apps_changed then o.floating_apps_changed() end end end",
            );
            tracing::info!(
                title,
                width,
                height,
                "registered Hyprland Lua floating+centered+frameless rule"
            );
            return true;
        }

        // Legacy Hyprland (< 0.57) `keyword windowrulev2` fallback
        static LEGACY_REGISTERED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        let key = format!("{title}:{width}x{height}");
        let set = LEGACY_REGISTERED.get_or_init(|| Mutex::new(HashSet::new()));
        if set.lock().is_ok_and(|g| g.contains(&key)) {
            return true;
        }
        let r1 = Self::try_hyprland_ipc(&format!("keyword windowrulev2 float,title:^{title}$"));
        let r2 = Self::try_hyprland_ipc(&format!("keyword windowrulev2 center,title:^{title}$"));
        let r3 = Self::try_hyprland_ipc(&format!(
            "keyword windowrulev2 size {width} {height},title:^{title}$"
        ));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noborder,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noblur,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noshadow,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!(
            "keyword windowrulev2 plugin:hyprbars:nobar,title:^{title}$"
        ));
        if r1.is_some_and(|r| r.trim().eq_ignore_ascii_case("ok"))
            && r2.is_some_and(|r| r.trim().eq_ignore_ascii_case("ok"))
            && r3.is_some_and(|r| r.trim().eq_ignore_ascii_case("ok"))
        {
            if let Ok(mut g) = set.lock() {
                g.insert(key);
            }
            tracing::info!(
                title,
                width,
                height,
                "registered legacy Hyprland floating+centered rule"
            );
            return true;
        }

        false
    }

    /// Register an idempotent named Hyprland `float + pin` rule so `Kaptu Pin` windows always
    /// open floating above tiled workspaces, stay pinned across workspace switches, and keep
    /// their exact pinned dimensions.
    ///
    /// Called synchronously BEFORE creating/showing every Pin window (no stale cache) so rules
    /// survive Hyprland reloads and Omarchy theme switches cleanly.
    fn register_hyprland_floating_pin(
        title: &str,
        width: Option<i32>,
        height: Option<i32>,
    ) -> bool {
        let size_clause = match (width, height) {
            (Some(w), Some(h)) if w > 0 && h > 0 => format!(", size = {{ {w}, {h} }}"),
            _ => String::new(),
        };

        // Hyprland 0.57+ Lua runtime eval (`hl.window_rule` with stable `name` for idempotent upsert)
        let lua_cmd = format!(
            "eval hl.window_rule({{ name = \"kaptu-pin\", match = {{ title = \"^{title}$\" }}, float = true, pin = true{size_clause}, border_size = 0, no_blur = true, no_shadow = true, [\"hyprbars:no_bar\"] = true }})"
        );
        if Self::try_hyprland_ipc(&lua_cmd)
            .is_some_and(|resp| resp.trim().eq_ignore_ascii_case("ok"))
        {
            // Also register initial_title match & self-framed opt-out for all Kaptu windows.
            let _ = Self::try_hyprland_ipc(&format!(
                "eval hl.window_rule({{ name = \"kaptu-pin-init\", match = {{ initial_title = \"^{title}$\" }}, float = true, pin = true{size_clause}, border_size = 0, no_blur = true, no_shadow = true, [\"hyprbars:no_bar\"] = true }})"
            ));
            Self::register_hyprland_class_frameless();
            let _ = Self::try_hyprland_ipc(&format!(
                "eval if o and o.floating_apps and o.floating_apps.title then local exists=false; for _,v in ipairs(o.floating_apps.title) do if v==\"^{title}$\" then exists=true break end end; if not exists then table.insert(o.floating_apps.title, \"^{title}$\") ; if o.floating_apps_changed then o.floating_apps_changed() end end end"
            ));
            tracing::info!(
                title,
                ?width,
                ?height,
                "registered Hyprland Lua float+pin+frameless rule"
            );
            return true;
        }

        // Legacy Hyprland (< 0.57) `keyword windowrulev2` fallback
        static LEGACY_PIN_REGISTERED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
        let set = LEGACY_PIN_REGISTERED.get_or_init(|| Mutex::new(HashSet::new()));
        if set.lock().is_ok_and(|g| g.contains(title)) {
            return true;
        }
        let r1 = Self::try_hyprland_ipc(&format!("keyword windowrulev2 float,title:^{title}$"));
        let r2 = Self::try_hyprland_ipc(&format!("keyword windowrulev2 pin,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noborder,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noblur,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!("keyword windowrulev2 noshadow,title:^{title}$"));
        let _ = Self::try_hyprland_ipc(&format!(
            "keyword windowrulev2 plugin:hyprbars:nobar,title:^{title}$"
        ));
        if r1.is_some_and(|r| r.trim().eq_ignore_ascii_case("ok"))
            && r2.is_some_and(|r| r.trim().eq_ignore_ascii_case("ok"))
        {
            if let Ok(mut g) = set.lock() {
                g.insert(title.to_string());
            }
            tracing::info!(title, "registered legacy Hyprland float+pin rule");
            return true;
        }

        false
    }

    /// Post-map safeguard: inspect live Hyprland clients and explicitly float + pin + size
    /// any `Kaptu Pin` client that mapped tiled (e.g. due to delayed title commit).
    fn enforce_hyprland_pin_clients(title: &str, width: i32, height: i32) {
        #[derive(serde::Deserialize)]
        struct PinClient {
            address: String,
            #[serde(default)]
            title: String,
            #[serde(rename = "initialTitle", default)]
            initial_title: String,
            #[serde(default)]
            floating: bool,
            #[serde(default)]
            pinned: bool,
        }

        let Some(raw) = Self::try_hyprland_ipc("j/clients") else {
            return;
        };
        let Ok(clients) = serde_json::from_str::<Vec<PinClient>>(&raw) else {
            return;
        };
        for client in clients {
            if client.title != title && client.initial_title != title {
                continue;
            }
            if !client.floating {
                let _ = Self::try_hyprland_ipc(&format!(
                    "dispatch setfloating address:{}",
                    client.address
                ));
                if width > 0 && height > 0 {
                    let _ = Self::try_hyprland_ipc(&format!(
                        "dispatch resizewindowpixel exact {width} {height},address:{}",
                        client.address
                    ));
                }
                tracing::info!(
                    address = %client.address,
                    width,
                    height,
                    "enforced floating state on Kaptu Pin window via Hyprland dispatch"
                );
            }
            if !client.pinned {
                let _ = Self::try_hyprland_ipc(&format!("dispatch pin address:{}", client.address));
            }
        }
    }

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
            Self::ensure_layer_window(win);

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
        // Pre-register Hyprland runtime float+pin rule for `Kaptu Pin` windows at daemon boot.
        let _ = Self::register_hyprland_floating_pin("Kaptu Pin", None, None);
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

    fn show_launch_curtain(&self, display: &DisplayFrameMeta) -> Result<()> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(());
        }

        let Ok(mut state) = native_curtain_state().lock() else {
            return Ok(());
        };

        // SAFETY: Must be invoked on the GTK main thread.
        unsafe {
            let win = if state.window == 0 {
                let w = ffi::gtk_window_new(ffi::GTK_WINDOW_TOPLEVEL);
                if w.is_null() {
                    return Ok(());
                }
                ffi::gtk_window_set_decorated(w, 0);
                ffi::gtk_widget_set_app_paintable(w, 1);
                let screen = ffi::gtk_widget_get_screen(w);
                if !screen.is_null() {
                    let visual = ffi::gdk_screen_get_rgba_visual(screen);
                    if !visual.is_null() {
                        ffi::gtk_widget_set_visual(w, visual);
                    }
                }
                ffi::gtk_layer_init_for_window(w);
                ffi::gtk_layer_set_namespace(w, c"kaptu-curtain".as_ptr());
                ffi::gtk_layer_set_layer(w, ffi::GTK_LAYER_SHELL_LAYER_OVERLAY);
                ffi::gtk_layer_set_exclusive_zone(w, -1);
                ffi::gtk_layer_set_anchor(w, ffi::GTK_LAYER_SHELL_EDGE_LEFT, 1);
                ffi::gtk_layer_set_anchor(w, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 1);
                ffi::gtk_layer_set_anchor(w, ffi::GTK_LAYER_SHELL_EDGE_TOP, 1);
                ffi::gtk_layer_set_anchor(w, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 1);
                ffi::gtk_layer_set_keyboard_mode(w, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
                ffi::g_signal_connect_data(
                    w,
                    c"draw".as_ptr(),
                    curtain_draw_cb as *const std::ffi::c_void,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                );
                state.window = w as usize;
                w
            } else {
                state.window as *mut std::ffi::c_void
            };

            if state.timer_id != 0 {
                let _ = ffi::g_source_remove(state.timer_id);
                state.timer_id = 0;
            }

            let monitor = Self::find_gdk_monitor(display);
            ffi::gtk_layer_set_monitor(win, monitor);
            state.started_at = std::time::Instant::now();
            state.visible = true;
            state.timer_id = ffi::g_timeout_add(16, curtain_tick_cb, std::ptr::null_mut());
            drop(state);

            ffi::gtk_widget_show_all(win);
            let gdk_win = ffi::gtk_widget_get_window(win);
            let gdk_display = ffi::gdk_display_get_default();
            if !gdk_win.is_null() && !gdk_display.is_null() {
                let cursor = ffi::gdk_cursor_new_from_name(gdk_display, c"crosshair".as_ptr());
                if !cursor.is_null() {
                    ffi::gdk_window_set_cursor(gdk_win, cursor);
                    ffi::g_object_unref(cursor);
                }
            }
            ffi::gtk_widget_queue_draw(win);
        }

        let display_id = display.id.as_str();
        tracing::debug!(%display_id, "showed 0ms native GTK launch curtain");
        Ok(())
    }

    fn hide_launch_curtain(&self) -> Result<()> {
        let Ok(mut state) = native_curtain_state().lock() else {
            return Ok(());
        };
        let timer = std::mem::take(&mut state.timer_id);
        let win = if state.visible && state.window != 0 {
            state.visible = false;
            Some(state.window as *mut std::ffi::c_void)
        } else {
            None
        };
        drop(state);

        // SAFETY: Must be invoked on the GTK main thread.
        unsafe {
            if timer != 0 {
                let _ = ffi::g_source_remove(timer);
            }
            if let Some(w) = win {
                ffi::gtk_widget_hide(w);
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
            Self::ensure_layer_window(win);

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

    fn position_floating_window(
        &self,
        handle: &OverlayHandle,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> Result<bool> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(false);
        }

        let win = Self::window_ptr(handle)?;
        let w = width.round().max(1.0) as std::ffi::c_int;
        let h = height.round().max(1.0) as std::ffi::c_int;
        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        // `gtk-layer-shell` sizes 2-edge-anchored floating surfaces from the widget's
        // preferred size (`size_request`), NOT `default_size` — without `set_size_request`,
        // an empty/loading WebKitWebView reports 0x0 and Wayland refuses to map it!
        unsafe {
            // For `record-bar` and `scroll-bar`, anchor strictly at TOP|LEFT with exact
            // display-local margins computed OUTSIDE the capture/recording selection so the
            // floating control bar NEVER sits inside the recorded area!
            if handle.window_label == "record-bar" || handle.window_label == "scroll-bar" {
                Self::ensure_layer_window(win);
                let mx = x.round().max(0.0) as std::ffi::c_int;
                let my = y.round().max(0.0) as std::ffi::c_int;
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, 1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, 1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 0);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 0);
                ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, mx);
                ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, my);
                ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 0);
                ffi::gtk_layer_set_margin(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 0);
            }
            ffi::gtk_widget_set_size_request(win, w, h);
            ffi::gtk_window_set_default_size(win, w, h);
            ffi::gtk_window_resize(win, w, h);
        }
        tracing::info!(
            window = %handle.window_label,
            x = x.round() as i32,
            y = y.round() as i32,
            width = w,
            height = h,
            "sized gtk-layer-shell floating window"
        );
        Ok(true)
    }

    fn show_passive_overlay(
        &self,
        handle: &OverlayHandle,
        display: Option<&DisplayFrameMeta>,
        click_through: bool,
    ) -> Result<bool> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(false);
        }

        let win = Self::window_ptr(handle)?;
        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        unsafe {
            Self::ensure_layer_window(win);

            if click_through {
                // Full-screen passive HUD (dashed recording/scroll border + keystrokes + clicks):
                // stays on Layer::Top so interactive control pills (record-bar / scroll-bar)
                // on Layer::Overlay always render above it and remain 100% clickable.
                ffi::gtk_layer_set_namespace(win, c"kaptu-hud".as_ptr());
                ffi::gtk_layer_set_layer(win, ffi::GTK_LAYER_SHELL_LAYER_TOP);
                ffi::gtk_layer_set_exclusive_zone(win, -1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, 1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, 1);
                ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 1);
                ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
                if let Some(disp) = display {
                    let monitor = Self::find_gdk_monitor(disp);
                    ffi::gtk_layer_set_monitor(win, monitor);
                }
            } else {
                // Interactive floating control pill (record-bar / scroll-bar / quick-access):
                // place record-bar & scroll-bar on Layer::Overlay above the passive HUD, and
                // register Hyprland `no_screen_share = true` so the floating bar is NEVER
                // recorded into screen recordings (even during fullscreen captures!).
                if handle.window_label == "record-bar" || handle.window_label == "scroll-bar" {
                    ffi::gtk_layer_set_namespace(win, c"kaptu-controls".as_ptr());
                    ffi::gtk_layer_set_layer(win, ffi::GTK_LAYER_SHELL_LAYER_OVERLAY);
                    let _ = Self::try_hyprland_ipc(
                        "eval hl.layer_rule({ name = \"kaptu-controls-noshare\", match = { namespace = \"^kaptu-controls$\" }, no_screen_share = true })",
                    );
                }
                if let Some(disp) = display {
                    let monitor = Self::find_gdk_monitor(disp);
                    ffi::gtk_layer_set_monitor(win, monitor);
                }
                ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
            }

            // Must call `gtk_widget_show_all` (not `gtk_widget_show`) so child GtkBox +
            // WebKitWebView widgets inside a `.visible(false)` Tauri window are also shown;
            // otherwise 2-edge-anchored floating bars (record-bar / scroll-bar) have 0x0 size
            // and Wayland refuses to map them!
            ffi::gtk_widget_show_all(win);

            if click_through {
                // Apply a truly empty (0x0) Cairo input region directly on the realized GtkWidget
                // and GdkWindow. Avoids tao's async `CursorIgnoreEvents` (which panics on `.unwrap()`
                // if queued across an unrealize, and still leaves a 1x1 clickable pixel).
                let empty_region = ffi::cairo_region_create();
                if !empty_region.is_null() {
                    ffi::gtk_widget_input_shape_combine_region(win, empty_region);
                    let gdk_win = ffi::gtk_widget_get_window(win);
                    if !gdk_win.is_null() {
                        ffi::gdk_window_input_shape_combine_region(gdk_win, empty_region, 0, 0);
                    }
                    ffi::cairo_region_destroy(empty_region);
                }
            }
        }

        Ok(true)
    }

    fn show_centered_overlay(
        &self,
        handle: &OverlayHandle,
        display: Option<&DisplayFrameMeta>,
        width: f64,
        height: f64,
    ) -> Result<bool> {
        if unsafe { ffi::gtk_layer_is_supported() } == 0 {
            return Ok(false);
        }

        let win = Self::window_ptr(handle)?;
        let (clamped_w, clamped_h) = if let Some(disp) = display {
            let max_w = (disp.logical_width - 64.0).max(480.0);
            let max_h = (disp.logical_height - 64.0).max(360.0);
            (width.min(max_w), height.min(max_h))
        } else {
            (width, height)
        };
        let w = clamped_w.round().max(320.0) as std::ffi::c_int;
        let h = clamped_h.round().max(240.0) as std::ffi::c_int;

        // On Hyprland, prefer a native floating+centered `xdg_toplevel` window via runtime
        // window rule so Gallery floats cleanly over tiled workspaces AND supports native
        // compositor actions like `Super+F` fullscreen, `Super+W` close, move & resize!
        if handle.window_label == "gallery"
            && Self::register_hyprland_floating_centered("Kaptu Gallery", w, h)
        {
            return Ok(false);
        }

        // Non-Hyprland Wayland compositors (Sway, River, etc.): use centered `gtk-layer-shell`.
        // SAFETY: Called on GTK main thread with valid Tauri GtkWindow*.
        unsafe {
            Self::ensure_layer_window(win);

            ffi::gtk_layer_set_namespace(win, c"kaptu-gallery".as_ptr());
            ffi::gtk_layer_set_layer(win, ffi::GTK_LAYER_SHELL_LAYER_OVERLAY);
            ffi::gtk_layer_set_exclusive_zone(win, 0);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_LEFT, 0);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_RIGHT, 0);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_TOP, 0);
            ffi::gtk_layer_set_anchor(win, ffi::GTK_LAYER_SHELL_EDGE_BOTTOM, 0);

            if let Some(disp) = display {
                let monitor = Self::find_gdk_monitor(disp);
                ffi::gtk_layer_set_monitor(win, monitor);
            }

            ffi::gtk_widget_set_size_request(win, w, h);
            ffi::gtk_window_set_default_size(win, w, h);
            ffi::gtk_window_resize(win, w, h);
            ffi::gtk_layer_set_keyboard_mode(win, ffi::GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
            ffi::gtk_widget_show_all(win);
        }

        tracing::info!(
            window = %handle.window_label,
            width = w,
            height = h,
            "opened centered gtk-layer-shell overlay panel"
        );
        Ok(true)
    }

    fn configure_frameless_closable(&self, handle: &OverlayHandle) -> Result<()> {
        Self::register_hyprland_class_frameless();
        if handle.window_label.starts_with("pin-") {
            let _ = Self::register_hyprland_floating_pin("Kaptu Pin", None, None);
        }
        Ok(())
    }

    fn prepare_floating_pin(&self, width: f64, height: f64) -> Result<()> {
        let w = width.round().max(120.0) as i32;
        let h = height.round().max(80.0) as i32;
        let _ = Self::register_hyprland_floating_pin("Kaptu Pin", Some(w), Some(h));
        Ok(())
    }

    fn ensure_floating_pin(&self, width: f64, height: f64) -> Result<()> {
        let w = width.round().max(120.0) as i32;
        let h = height.round().max(80.0) as i32;
        std::thread::spawn(move || {
            for delay_ms in [45u64, 150u64] {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                Self::enforce_hyprland_pin_clients("Kaptu Pin", w, h);
            }
        });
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

#[cfg(test)]
mod tests {
    use super::{CURTAIN_FADE_MS, CURTAIN_TARGET_ALPHA, curtain_alpha_for_elapsed_ms};

    #[test]
    fn curtain_alpha_eases_out_from_zero_to_scrim_target() {
        assert_eq!(curtain_alpha_for_elapsed_ms(0.0), 0.0);
        let mid = curtain_alpha_for_elapsed_ms(CURTAIN_FADE_MS * 0.5);
        assert!(mid > CURTAIN_TARGET_ALPHA * 0.7 && mid < CURTAIN_TARGET_ALPHA);
        assert!(
            (curtain_alpha_for_elapsed_ms(CURTAIN_FADE_MS) - CURTAIN_TARGET_ALPHA).abs() < 1e-9
        );
        assert!(
            (curtain_alpha_for_elapsed_ms(CURTAIN_FADE_MS * 4.0) - CURTAIN_TARGET_ALPHA).abs()
                < 1e-9
        );
    }
}
