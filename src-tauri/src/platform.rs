use kaptu_core::{DisplayFrameMeta, OverlayHandle, PlatformServices, ScreenCorner};
use serde::Serialize;
use tauri::WebviewWindow;

/// Tune the OS C allocator right at process startup so large 4K screenshot buffers (≥ 256 KiB)
/// are served via `mmap()` and returned immediately to the Linux kernel via `munmap()` when Rust
/// drops `Vec<u8>`, while capping glibc per-thread malloc arenas to 2.
pub fn configure_allocator_for_low_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        unsafe extern "C" {
            fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        const M_ARENA_MAX: std::ffi::c_int = -8;
        let _ = mallopt(M_ARENA_MAX, 2);
        let _ = mallopt(M_MMAP_THRESHOLD, 256 * 1024);
    }
}

/// Ask glibc to release any remaining unused top-of-heap / fragmented arena pages back to Linux
/// after large transient capture, scrolling, recording, or export buffers are dropped.
pub fn trim_process_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        unsafe extern "C" {
            fn malloc_trim(pad: usize) -> std::ffi::c_int;
        }
        let _ = malloc_trim(0);
    }
}

#[cfg(target_os = "linux")]
static WEBKIT_CACHE_CONFIGURED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Configure WebKitGTK's default `WebContext` to `WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER` (0)
/// ONCE after the first WebView has been created.
///
/// MUST only be called after a WebView already exists (never during zero-WebKit daemon boot),
/// disabling WebKit's in-memory page/resource cache so `WebKitNetworkProcess` stops hoarding
/// decoded 4K `kaptu://` screenshots across long sessions.
pub fn configure_low_memory_webview_cache() {
    #[cfg(target_os = "linux")]
    {
        use std::sync::atomic::Ordering;
        if WEBKIT_CACHE_CONFIGURED.swap(true, Ordering::SeqCst) {
            return;
        }
        unsafe extern "C" {
            fn webkit_web_context_get_default() -> *mut std::ffi::c_void;
            fn webkit_web_context_set_cache_model(
                context: *mut std::ffi::c_void,
                cache_model: std::ffi::c_int,
            );
        }
        const WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER: std::ffi::c_int = 0;
        // SAFETY: Invoked on the GTK main thread after WebKitGTK is initialized.
        unsafe {
            let ctx = webkit_web_context_get_default();
            if !ctx.is_null() {
                webkit_web_context_set_cache_model(ctx, WEBKIT_CACHE_MODEL_DOCUMENT_VIEWER);
                tracing::debug!("configured WebKitGTK cache model to DOCUMENT_VIEWER (zero-cache)");
            }
        }
    }
}

/// Flush WebKitGTK's transient resource cache after heavy windows (Gallery, Editor, Overlay)
/// close — safe no-op if WebKit has not been initialized yet (preserving zero-WebKit idle RAM).
pub fn flush_webview_cache() {
    #[cfg(target_os = "linux")]
    {
        use std::sync::atomic::Ordering;
        if !WEBKIT_CACHE_CONFIGURED.load(Ordering::Relaxed) {
            return;
        }
        unsafe extern "C" {
            fn webkit_web_context_get_default() -> *mut std::ffi::c_void;
            fn webkit_web_context_clear_cache(context: *mut std::ffi::c_void);
        }
        // SAFETY: Invoked on the GTK main thread only after WebKitGTK was already initialized.
        unsafe {
            let ctx = webkit_web_context_get_default();
            if !ctx.is_null() {
                webkit_web_context_clear_cache(ctx);
            }
        }
    }
}

/// Display hint for modifier keycaps in the UI (`⌘` on macOS vs `Ctrl` elsewhere).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // Each OS target constructs its own variant via `modifier_style()`.
pub enum ModifierStyle {
    Meta,
    Ctrl,
}

/// OS privacy permission status snapshot (actively queried on macOS TCC; reported as
/// `supported: false` on Linux/Windows where no TCC preflight panel is required).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SystemPermissions {
    pub supported: bool,
    pub screen_recording: bool,
    pub input_monitoring: bool,
    pub accessibility: bool,
}

/// Query current OS privacy permissions without prompting.
pub fn get_system_permissions() -> SystemPermissions {
    #[cfg(target_os = "macos")]
    {
        let status = kaptu_macos::check_macos_permissions();
        SystemPermissions {
            supported: true,
            screen_recording: status.screen_recording,
            input_monitoring: status.input_monitoring,
            accessibility: status.accessibility,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        SystemPermissions {
            supported: false,
            screen_recording: true,
            input_monitoring: true,
            accessibility: true,
        }
    }
}

/// Request a specific OS privacy permission (`screen_recording`, `input_monitoring`,
/// or `accessibility`) and open the relevant System Settings pane on macOS.
pub fn request_system_permission(kind: &str) -> SystemPermissions {
    #[cfg(target_os = "macos")]
    {
        let status = kaptu_macos::request_macos_permission(kind);
        SystemPermissions {
            supported: true,
            screen_recording: status.screen_recording,
            input_monitoring: status.input_monitoring,
            accessibility: status.accessibility,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        get_system_permissions()
    }
}

/// Open a local file or media path in the user's default system application.
pub fn open_local_path(path: &str) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err("empty file path".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .creation_flags(0x0800_0000)
            .args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Runtime probe result determining whether the embedded WebView can safely mount
/// an HTML `<video>` element for inline MP4 (H.264/AAC) playback.
///
/// On Linux (`webkit2gtk-4.1`), `WebCore::MediaPlayerPrivateGStreamer` calls `abort()`
/// (`SIGABRT`) and terminates the entire `WebKitWebProcess` if GStreamer's `autoaudiosink`
/// (`gst-plugins-good`) is missing — JS `<video onerror>` cannot intercept it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InlineVideoSupport {
    pub supported: bool,
    pub missing_elements: Vec<String>,
    pub hint: Option<String>,
}

#[cfg(any(target_os = "linux", test))]
const H264_DECODER_ELEMENTS: &[&str] = &[
    "avdec_h264",
    "openh264dec",
    "vah264dec",
    "vaapih264dec",
    "v4l2h264dec",
    "nvh264dec",
];

#[cfg(any(target_os = "linux", test))]
fn parse_gst_inspect_elements(stdout: &str) -> std::collections::HashSet<String> {
    let mut elements = std::collections::HashSet::new();
    for line in stdout.lines() {
        if line.starts_with("Total count:") || line.starts_with("Blacklisted files:") {
            break;
        }
        let mut parts = line.splitn(3, ':');
        let Some(plugin) = parts.next() else {
            continue;
        };
        let Some(feature) = parts.next() else {
            continue;
        };
        if parts.next().is_none() {
            continue;
        }
        let plugin = plugin.trim();
        let feature = feature.trim();
        if !plugin.is_empty() && !feature.is_empty() && !feature.contains(' ') {
            elements.insert(feature.to_string());
        }
    }
    elements
}

#[cfg(any(target_os = "linux", test))]
fn evaluate_gstreamer_elements(
    elements: &std::collections::HashSet<String>,
    is_arch: bool,
) -> InlineVideoSupport {
    let has_audio_sink = elements.contains("autoaudiosink");
    let has_mp4_demux = elements.contains("qtdemux");
    let has_h264_dec = H264_DECODER_ELEMENTS
        .iter()
        .any(|el| elements.contains(*el));

    let mut missing_elements = Vec::new();
    if !has_audio_sink {
        missing_elements.push("autoaudiosink".to_string());
    }
    if !has_mp4_demux {
        missing_elements.push("qtdemux".to_string());
    }
    if !has_h264_dec {
        missing_elements.push("h264dec".to_string());
    }

    if missing_elements.is_empty() {
        return InlineVideoSupport {
            supported: true,
            missing_elements,
            hint: None,
        };
    }

    let mut missing_pkgs = Vec::new();
    if !has_audio_sink || !has_mp4_demux {
        missing_pkgs.push("gst-plugins-good");
    }
    if !has_h264_dec {
        missing_pkgs.push("gst-libav");
    }

    let hint = if is_arch {
        format!(
            "Install {} for inline MP4 playback (sudo pacman -Syu {})",
            missing_pkgs.join(" and "),
            missing_pkgs.join(" ")
        )
    } else {
        format!(
            "Install GStreamer plugins ({}) for inline MP4 playback",
            missing_pkgs.join(", ")
        )
    };

    InlineVideoSupport {
        supported: false,
        missing_elements,
        hint: Some(hint),
    }
}

#[cfg(target_os = "linux")]
fn probe_gstreamer_plugin_files() -> std::collections::HashSet<String> {
    use std::path::PathBuf;

    let mut dirs: Vec<PathBuf> = [
        "/usr/lib/gstreamer-1.0",
        "/usr/lib64/gstreamer-1.0",
        "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
        "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();

    for var in ["GST_PLUGIN_PATH", "GST_PLUGIN_SYSTEM_PATH"] {
        if let Ok(val) = std::env::var(var) {
            for entry in std::env::split_paths(&val) {
                if !entry.as_os_str().is_empty() {
                    dirs.push(entry);
                }
            }
        }
    }

    const FILE_TO_ELEMENT: &[(&str, &str)] = &[
        ("libgstautodetect.so", "autoaudiosink"),
        ("libgstisomp4.so", "qtdemux"),
        ("libgstlibav.so", "avdec_h264"),
        ("libgstopenh264.so", "openh264dec"),
        ("libgstva.so", "vah264dec"),
        ("libgstvaapi.so", "vaapih264dec"),
        ("libgstnvcodec.so", "nvh264dec"),
        ("libgstvideo4linux2.so", "v4l2h264dec"),
    ];

    let mut elements = std::collections::HashSet::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        for (file, element) in FILE_TO_ELEMENT {
            if dir.join(file).is_file() {
                elements.insert((*element).to_string());
            }
        }
    }
    elements
}

/// Probe whether the current runtime can safely play MP4 videos inline inside `<video>`.
pub fn probe_inline_video_support() -> InlineVideoSupport {
    #[cfg(target_os = "linux")]
    {
        use std::process::{Command, Stdio};

        let is_arch = std::path::Path::new("/etc/arch-release").exists();
        let elements = match Command::new("gst-inspect-1.0")
            .arg("--no-colors")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            Ok(out) if out.status.success() => {
                parse_gst_inspect_elements(&String::from_utf8_lossy(&out.stdout))
            }
            _ => probe_gstreamer_plugin_files(),
        };

        let result = evaluate_gstreamer_elements(&elements, is_arch);
        if !result.supported {
            tracing::warn!(
                missing = ?result.missing_elements,
                "disabling inline WebKitGTK <video> playback to avoid GStreamer crash/failure"
            );
        }
        result
    }

    #[cfg(not(target_os = "linux"))]
    {
        InlineVideoSupport {
            supported: true,
            missing_elements: Vec::new(),
            hint: None,
        }
    }
}

/// Position and size a full-screen overlay/gallery window on Windows.
/// On Linux `gtk-layer-shell` 4-edge anchoring handles sizing; on macOS
/// `MacOsOverlaySurface::show_overlay` sizes directly via `NSWindow::setFrame_display`
/// above the Menu Bar and Dock.
pub fn span_window_to_display(window: &WebviewWindow, display: &DisplayFrameMeta) {
    #[cfg(target_os = "windows")]
    {
        use tauri::{LogicalPosition, LogicalSize, Position, Size};
        let _ = window.set_position(Position::Logical(LogicalPosition::new(
            display.logical_x,
            display.logical_y,
        )));
        let _ = window.set_size(Size::Logical(LogicalSize::new(
            display.logical_width,
            display.logical_height,
        )));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (window, display);
    }
}

/// Position a floating corner panel (Quick Access / Countdown) into the requested
/// screen corner on non-layer-shell platforms (macOS / Windows), automatically
/// respecting the macOS Menu Bar, Dock, and Windows Taskbar via `work_area()`.
pub fn position_corner_window(
    window: &WebviewWindow,
    corner: ScreenCorner,
    width: f64,
    height: f64,
    margin_x: f64,
    margin_y: f64,
) {
    #[cfg(not(target_os = "linux"))]
    {
        use tauri::{LogicalPosition, Manager, Position};

        let monitor = window
            .primary_monitor()
            .ok()
            .flatten()
            .or_else(|| window.current_monitor().ok().flatten());

        let Some(monitor) = monitor else {
            return;
        };

        let scale = monitor.scale_factor().max(0.1);
        let work = monitor.work_area();
        let area_x = f64::from(work.position.x) / scale;
        let area_y = f64::from(work.position.y) / scale;
        let area_w = f64::from(work.size.width) / scale;
        let area_h = f64::from(work.size.height) / scale;

        let x = match corner {
            ScreenCorner::TopLeft | ScreenCorner::BottomLeft => area_x + margin_x,
            ScreenCorner::TopRight | ScreenCorner::BottomRight => {
                (area_x + area_w - width - margin_x).max(area_x + margin_x)
            }
        };
        let y = match corner {
            ScreenCorner::TopLeft | ScreenCorner::TopRight => area_y + margin_y,
            ScreenCorner::BottomLeft | ScreenCorner::BottomRight => {
                (area_y + area_h - height - margin_y).max(area_y + margin_y)
            }
        };

        let handle = overlay_handle_for_window(window);
        let positioned = window
            .app_handle()
            .state::<crate::commands::AppState>()
            .services
            .overlay
            .position_floating_window(&handle, x, y, width, height)
            .unwrap_or(false);
        if !positioned {
            let _ = window.set_position(Position::Logical(LogicalPosition::new(x, y)));
        }
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (window, corner, width, height, margin_x, margin_y);
    }
}

/// Ensure a normal frameless application window (`main`, `gallery`, `editor-*`, `pin-*`)
/// stays closable by native tiling window managers (such as `yabai -m window --close` on
/// macOS) without showing native titlebar chrome or traffic lights.
pub fn configure_frameless_closable_window(window: &WebviewWindow) {
    use tauri::Manager;

    let app = window.app_handle().clone();
    let label = window.label().to_string();
    let _ = window.app_handle().run_on_main_thread(move || {
        let Some(win) = app.get_webview_window(&label) else {
            return;
        };
        let handle = overlay_handle_for_window(&win);
        let _ = app
            .state::<crate::commands::AppState>()
            .services
            .overlay
            .configure_frameless_closable(&handle);
    });
}

/// Compute initial Pin window logical dimensions preserving exact image aspect ratio
/// while keeping the window comfortably sized within `max_w × max_h`.
pub fn compute_pin_window_size(img_w: u32, img_h: u32, max_w: f64, max_h: f64) -> (f64, f64) {
    let w = f64::from(img_w.max(1));
    let h = f64::from(img_h.max(1));
    let mut scale = (max_w / w).min(max_h / h).min(1.0);
    let mut out_w = w * scale;
    let mut out_h = h * scale;

    // Ensure tiny captures stay easy to grab/close while respecting max bounds.
    let min_dim = 140.0;
    if out_w < min_dim && out_h < min_dim {
        let up = (min_dim / out_w.max(out_h)).min(max_w / w).min(max_h / h);
        scale = scale.max(up);
        out_w = w * scale;
        out_h = h * scale;
    }

    (
        out_w.round().clamp(120.0, max_w),
        out_h.round().clamp(90.0, max_h),
    )
}

/// Set native window opacity (`0.2..=1.0`) when supported by the OS compositor.
pub fn set_pin_window_opacity(window: &WebviewWindow, opacity: f64) -> bool {
    use tauri::Manager;

    let clamped = opacity.clamp(0.2, 1.0);
    let handle = overlay_handle_for_window(window);
    window
        .app_handle()
        .state::<crate::commands::AppState>()
        .services
        .overlay
        .set_window_opacity(&handle, clamped)
        .unwrap_or(false)
}

/// Create and show a frameless, always-on-top, floating `Kaptu Pin` window.
///
/// Synchronously prepares OS window-manager float+pin rules BEFORE building/showing the
/// window (avoiding race conditions and stale post-reload rule caches on Hyprland), and
/// configures an opaque GPU-composited `NSWindow` + zero-IPC native drag monitor on macOS.
pub fn create_and_show_pin_window(
    app: &tauri::AppHandle,
    label: &str,
    frame_key: &str,
    img_w: u32,
    img_h: u32,
    max_w: f64,
    max_h: f64,
) -> Result<(), String> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};

    let (win_w, win_h) = compute_pin_window_size(img_w, img_h, max_w, max_h);
    let state = app.state::<crate::commands::AppState>();
    let _ = state.services.overlay.prepare_floating_pin(win_w, win_h);

    let url = format!("index.html?view=pin&frame={frame_key}&w={img_w}&h={img_h}");
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App(url.into()))
        .title("Kaptu Pin")
        .inner_size(win_w, win_h)
        .min_inner_size(120.0, 90.0)
        .always_on_top(true)
        .decorations(false)
        .skip_taskbar(true)
        .accept_first_mouse(true)
        .visible(false);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .transparent(false)
            .shadow(true)
            .background_color(tauri::window::Color(18, 20, 28, 255));
    }
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.transparent(true).shadow(false);
    }

    let win = builder.build().map_err(|err| err.to_string())?;

    #[cfg(target_os = "macos")]
    {
        let app_main = app.clone();
        let win_label = label.to_string();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = app_main.get_webview_window(&win_label) {
                let handle = overlay_handle_for_window(&w);
                let _ = app_main
                    .state::<crate::commands::AppState>()
                    .services
                    .overlay
                    .configure_pin_window(&handle);
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        configure_frameless_closable_window(&win);
    }

    let _ = win.show();
    let _ = state.services.overlay.ensure_floating_pin(win_w, win_h);
    Ok(())
}

/// Assemble the OS-specific 5-trait backend bundle.
///
/// This is the sole OS branching point inside the Tauri host.
pub fn build_platform_services() -> PlatformServices {
    #[cfg(target_os = "linux")]
    {
        kaptu_linux::create_platform_services()
    }
    #[cfg(target_os = "macos")]
    {
        kaptu_macos::create_platform_services()
    }
    #[cfg(target_os = "windows")]
    {
        kaptu_windows::create_platform_services()
    }
}

/// Return the modifier keycap display style for the current OS.
pub const fn modifier_style() -> ModifierStyle {
    #[cfg(target_os = "macos")]
    {
        ModifierStyle::Meta
    }
    #[cfg(not(target_os = "macos"))]
    {
        ModifierStyle::Ctrl
    }
}

/// Extract an opaque [`OverlayHandle`] from a Tauri `WebviewWindow`.
///
/// On Linux, extracts the underlying `GtkWindow*` pointer so `kaptu-linux` can
/// attach a `gtk-layer-shell` `Layer::Overlay` surface without leaking GTK into `kaptu-core`.
pub fn overlay_handle_for_window(window: &WebviewWindow) -> OverlayHandle {
    let label = window.label().to_string();

    #[cfg(target_os = "linux")]
    {
        use gtk::glib::object::ObjectType;
        let native_ptr = window
            .gtk_window()
            .ok()
            .map(|gtk_win| gtk_win.as_ptr() as usize);
        OverlayHandle {
            window_label: label,
            native_ptr,
        }
    }

    #[cfg(target_os = "macos")]
    {
        let native_ptr = window.ns_window().ok().map(|ptr| ptr as usize);
        OverlayHandle {
            window_label: label,
            native_ptr,
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        OverlayHandle {
            window_label: label,
            native_ptr: None,
        }
    }
}

/// Install a native Escape-key safety handler directly on the overlay window.
///
/// Guarantees `Esc` always dismisses a `gtk-layer-shell` `EXCLUSIVE` overlay and
/// releases keyboard focus even if WebKitGTK has not finished loading or failed.
pub fn install_overlay_escape_handler<F>(window: &WebviewWindow, on_escape: F)
where
    F: Fn() + 'static,
{
    #[cfg(target_os = "linux")]
    {
        use gtk::prelude::WidgetExt;

        const GDK_KEY_ESCAPE: u32 = 0xff1b;

        if let Ok(gtk_win) = window.gtk_window() {
            gtk_win.connect_key_press_event(move |_win, event| {
                if *event.keyval() == GDK_KEY_ESCAPE {
                    on_escape();
                    return gtk::glib::Propagation::Stop;
                }
                gtk::glib::Propagation::Proceed
            });
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (window, on_escape);
    }
}

/// Ensure Wayland/Hyprland display environment variables point to a live socket
/// before GTK initializes.
///
/// Handles tmux/herdr/multiplexer panes or systemd units where `WAYLAND_DISPLAY`
/// is unset or stale (e.g. pointing to a dead `wayland-0` after a compositor restart).
/// Must be called on the main thread before spawning background threads.
pub fn ensure_display_env() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::net::UnixStream;
        use std::path::PathBuf;

        let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);

        let Some(runtime_dir) = runtime_dir else {
            return;
        };

        let current_wayland_alive = std::env::var("WAYLAND_DISPLAY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .is_some_and(|val| {
                let candidate = if val.starts_with('/') {
                    PathBuf::from(&val)
                } else {
                    runtime_dir.join(&val)
                };
                UnixStream::connect(candidate).is_ok()
            });

        if !current_wayland_alive && let Ok(entries) = std::fs::read_dir(&runtime_dir) {
            let mut candidates: Vec<(std::time::SystemTime, String)> = entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().into_string().ok()?;
                    if !name.starts_with("wayland-") || name.ends_with(".lock") {
                        return None;
                    }
                    let path = entry.path();
                    if UnixStream::connect(&path).is_err() {
                        return None;
                    }
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    Some((mtime, name))
                })
                .collect();

            candidates.sort_by_key(|(mtime, _)| *mtime);
            if let Some((_, socket_name)) = candidates.pop() {
                tracing::info!(
                    wayland_display = %socket_name,
                    "detected live Wayland socket for unset/stale WAYLAND_DISPLAY"
                );
                // SAFETY: Called once at process startup before spawning background threads.
                unsafe {
                    std::env::set_var("WAYLAND_DISPLAY", &socket_name);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_pin_window_size, evaluate_gstreamer_elements, parse_gst_inspect_elements};

    #[test]
    fn pin_window_size_preserves_aspect_ratio_within_bounds() {
        // 16:9 4K screenshot fits cleanly inside 640x480 without letterboxing.
        let (w, h) = compute_pin_window_size(3840, 2160, 640.0, 480.0);
        assert_eq!((w, h), (640.0, 360.0));

        // Tall 9:16 portrait capture respects max_h while preserving 9:16 ratio.
        let (pw, ph) = compute_pin_window_size(1080, 1920, 640.0, 480.0);
        assert_eq!((pw, ph), (270.0, 480.0));

        // Small capture stays at 1:1 if already >= 140px.
        let (sw, sh) = compute_pin_window_size(300, 200, 640.0, 480.0);
        assert_eq!((sw, sh), (300.0, 200.0));
    }

    #[test]
    fn parses_gst_inspect_features_and_stops_before_blacklist() {
        let sample = "\
autodetect:  autoaudiosink: Auto audio sink
isomp4:  qtdemux: QuickTime demuxer
libav:  avdec_h264: libav H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10 decoder
typefindfunctions: application/mp4: mp4
Blacklisted files:
  libgstbroken.so
ignored:  fakeelement: should not be parsed after blacklist
Total count: 3 plugins, 3 features
";
        let elems = parse_gst_inspect_elements(sample);
        assert!(elems.contains("autoaudiosink"));
        assert!(elems.contains("qtdemux"));
        assert!(elems.contains("avdec_h264"));
        assert!(!elems.contains("fakeelement"));
    }

    #[test]
    fn disables_inline_video_when_autoaudiosink_is_missing() {
        // Exact Arch ARM crash scenario: base + pipewire present, gst-plugins-good & gst-libav absent.
        let sample = "\
playback:  playbin3: Player Bin 3
pipewire:  pipewiresink: PipeWire sink
";
        let elems = parse_gst_inspect_elements(sample);
        let res = evaluate_gstreamer_elements(&elems, true);
        assert!(!res.supported);
        assert_eq!(
            res.missing_elements,
            vec!["autoaudiosink", "qtdemux", "h264dec"]
        );
        let hint = res.hint.expect("should produce install hint");
        assert!(hint.contains("gst-plugins-good"));
        assert!(hint.contains("gst-libav"));
        assert!(hint.contains("pacman -Syu"));
    }

    #[test]
    fn disables_inline_video_when_only_gst_plugins_good_is_missing() {
        let elems = parse_gst_inspect_elements("libav:  avdec_h264: H.264 decoder\n");
        let res = evaluate_gstreamer_elements(&elems, true);
        assert!(!res.supported);
        assert_eq!(res.missing_elements, vec!["autoaudiosink", "qtdemux"]);
        let hint = res.hint.unwrap();
        assert!(hint.contains("gst-plugins-good"));
        assert!(!hint.contains("gst-libav"));
    }

    #[test]
    fn enables_inline_video_when_all_required_elements_exist() {
        let sample = "\
autodetect:  autoaudiosink: Auto audio sink
isomp4:  qtdemux: QuickTime demuxer
va:  vah264dec: VA-API H.264 Decoder
";
        let elems = parse_gst_inspect_elements(sample);
        let res = evaluate_gstreamer_elements(&elems, false);
        assert!(res.supported);
        assert!(res.missing_elements.is_empty());
        assert!(res.hint.is_none());
    }
}
