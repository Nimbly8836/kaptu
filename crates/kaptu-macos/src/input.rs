use std::sync::Arc;

#[cfg(not(target_os = "macos"))]
use kaptu_core::KaptuError;
use kaptu_core::{InputEvent, InputMonitor, InputMonitorGuard, Result};

/// Live macOS TCC privacy permission status for Kaptu's core capture & HUD features.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacOsPermissionStatus {
    pub screen_recording: bool,
    pub input_monitoring: bool,
    pub accessibility: bool,
}

/// Query current macOS TCC permissions without triggering any system prompts.
pub fn check_macos_permissions() -> MacOsPermissionStatus {
    #[cfg(target_os = "macos")]
    {
        imp::check_permissions()
    }
    #[cfg(not(target_os = "macos"))]
    {
        MacOsPermissionStatus {
            screen_recording: true,
            input_monitoring: true,
            accessibility: true,
        }
    }
}

/// Trigger the native macOS permission prompt (if applicable) and open the matching
/// System Settings → Privacy & Security pane (`screen_recording`, `input_monitoring`,
/// or `accessibility`), then return the refreshed permission snapshot.
pub fn request_macos_permission(kind: &str) -> MacOsPermissionStatus {
    #[cfg(target_os = "macos")]
    {
        imp::request_permission(kind)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = kind;
        check_macos_permissions()
    }
}

/// macOS passive global keystroke & mouse-click monitor using CoreGraphics `CGEventTapCreate`
/// (`kCGSessionEventTap` + `kCGEventTapOptionListenOnly`, with non-blocking channel dispatch,
/// timeout auto-recovery, and Accessibility fallback).
#[derive(Debug, Default)]
pub struct MacOsEventTapMonitor;

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::c_void;
    use std::process::Command;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use std::sync::mpsc::SyncSender;

    use kaptu_core::{InputEvent, InputMonitorGuard, KaptuError, MouseButton, Result};

    use super::MacOsPermissionStatus;

    const K_CG_HID_EVENT_TAP: u32 = 0;
    const K_CG_SESSION_EVENT_TAP: u32 = 1;
    const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
    const K_CG_EVENT_TAP_OPTION_LISTEN_ONLY: u32 = 1;

    const K_CG_EVENT_LEFT_MOUSE_DOWN: u32 = 1;
    const K_CG_EVENT_LEFT_MOUSE_UP: u32 = 2;
    const K_CG_EVENT_RIGHT_MOUSE_DOWN: u32 = 3;
    const K_CG_EVENT_RIGHT_MOUSE_UP: u32 = 4;
    const K_CG_EVENT_MOUSE_MOVED: u32 = 5;
    const K_CG_EVENT_LEFT_MOUSE_DRAGGED: u32 = 6;
    const K_CG_EVENT_RIGHT_MOUSE_DRAGGED: u32 = 7;
    const K_CG_EVENT_KEY_DOWN: u32 = 10;
    const K_CG_EVENT_OTHER_MOUSE_DOWN: u32 = 25;
    const K_CG_EVENT_OTHER_MOUSE_UP: u32 = 26;
    const K_CG_EVENT_OTHER_MOUSE_DRAGGED: u32 = 27;
    const K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
    const K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

    static LAST_MOVE_MS: AtomicI64 = AtomicI64::new(0);

    const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;

    const FLAG_SHIFT: u64 = 1 << 17;
    const FLAG_CTRL: u64 = 1 << 18;
    const FLAG_ALT: u64 = 1 << 19;
    const FLAG_CMD: u64 = 1 << 20;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }

    type CGEventTapCallBack = unsafe extern "C" fn(
        proxy: *mut c_void,
        event_type: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
        fn CGPreflightListenEventAccess() -> bool;
        fn CGRequestListenEventAccess() -> bool;
        fn CGEventTapCreate(
            tap: u32,
            place: u32,
            options: u32,
            events_of_interest: u64,
            callback: CGEventTapCallBack,
            user_info: *mut c_void,
        ) -> *mut c_void;
        fn CGEventTapEnable(tap: *mut c_void, enable: bool);
        fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
        fn CGEventGetFlags(event: *mut c_void) -> u64;
        fn CGEventGetIntegerValueField(event: *mut c_void, field: u32) -> i64;
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        static kAXTrustedCheckOptionPrompt: *const c_void;
        fn AXIsProcessTrusted() -> bool;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFRunLoopCommonModes: *const c_void;
        static kCFBooleanTrue: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: u8;
        static kCFTypeDictionaryValueCallBacks: u8;
        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *mut c_void;
        fn CFMachPortCreateRunLoopSource(
            allocator: *const c_void,
            port: *mut c_void,
            order: isize,
        ) -> *mut c_void;
        fn CFRunLoopGetCurrent() -> *mut c_void;
        fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
        fn CFRunLoopRun();
        fn CFRunLoopStop(rl: *mut c_void);
        fn CFRelease(cf: *mut c_void);
    }

    pub fn check_permissions() -> MacOsPermissionStatus {
        // SAFETY: Stateless CoreGraphics / ApplicationServices preflight queries.
        unsafe {
            MacOsPermissionStatus {
                screen_recording: CGPreflightScreenCaptureAccess(),
                input_monitoring: CGPreflightListenEventAccess(),
                accessibility: AXIsProcessTrusted(),
            }
        }
    }

    fn prompt_accessibility_permission() {
        // SAFETY: Standard CoreFoundation dictionary with immortal Apple constants.
        unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let opts = CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                (&raw const kCFTypeDictionaryKeyCallBacks).cast::<c_void>(),
                (&raw const kCFTypeDictionaryValueCallBacks).cast::<c_void>(),
            );
            if !opts.is_null() {
                let _ = AXIsProcessTrustedWithOptions(opts);
                CFRelease(opts);
            }
        }
    }

    fn open_privacy_pane(pane: &str) {
        let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
        let _ = Command::new("open").arg(url).spawn();
    }

    pub fn request_permission(kind: &str) -> MacOsPermissionStatus {
        match kind {
            "screen_recording" => {
                unsafe {
                    let _ = CGRequestScreenCaptureAccess();
                }
                open_privacy_pane("Privacy_ScreenCapture");
            }
            "input_monitoring" => {
                unsafe {
                    let _ = CGRequestListenEventAccess();
                }
                open_privacy_pane("Privacy_ListenEvent");
            }
            "accessibility" => {
                prompt_accessibility_permission();
                open_privacy_pane("Privacy_Accessibility");
            }
            _ => {}
        }
        check_permissions()
    }

    struct TapContext {
        tx: SyncSender<InputEvent>,
        tap_ptr: AtomicUsize,
    }

    pub struct MacOsTapGuard {
        stop: Arc<AtomicBool>,
        run_loop_ptr: Arc<AtomicUsize>,
    }

    impl Drop for MacOsTapGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            let rl = self.run_loop_ptr.load(Ordering::SeqCst);
            if rl != 0 {
                // SAFETY: `rl` is a live CFRunLoopRef owned by the tap thread.
                unsafe { CFRunLoopStop(rl as *mut c_void) };
            }
        }
    }

    impl InputMonitorGuard for MacOsTapGuard {}

    fn now_unix_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    fn key_name_for_macos_keycode(code: i64) -> Option<&'static str> {
        Some(match code {
            0x00 => "A",
            0x01 => "S",
            0x02 => "D",
            0x03 => "F",
            0x04 => "H",
            0x05 => "G",
            0x06 => "Z",
            0x07 => "X",
            0x08 => "C",
            0x09 => "V",
            0x0B => "B",
            0x0C => "Q",
            0x0D => "W",
            0x0E => "E",
            0x0F => "R",
            0x10 => "Y",
            0x11 => "T",
            0x12 => "1",
            0x13 => "2",
            0x14 => "3",
            0x15 => "4",
            0x16 => "6",
            0x17 => "5",
            0x18 => "=",
            0x19 => "9",
            0x1A => "7",
            0x1B => "-",
            0x1C => "8",
            0x1D => "0",
            0x1E => "]",
            0x1F => "O",
            0x20 => "U",
            0x21 => "[",
            0x22 => "I",
            0x23 => "P",
            0x24 | 0x4C => "Enter",
            0x25 => "L",
            0x26 => "J",
            0x27 => "'",
            0x28 => "K",
            0x29 => ";",
            0x2A => "\\",
            0x2B => ",",
            0x2C => "/",
            0x2D => "N",
            0x2E => "M",
            0x2F => ".",
            0x30 => "Tab",
            0x31 => "Space",
            0x32 => "`",
            0x33 => "Backspace",
            0x35 => "Esc",
            0x73 => "Home",
            0x74 => "PgUp",
            0x75 => "Del",
            0x77 => "End",
            0x79 => "PgDn",
            0x7A => "F1",
            0x78 => "F2",
            0x63 => "F3",
            0x76 => "F4",
            0x60 => "F5",
            0x61 => "F6",
            0x62 => "F7",
            0x64 => "F8",
            0x65 => "F9",
            0x6D => "F10",
            0x67 => "F11",
            0x6F => "F12",
            0x7B => "Left",
            0x7C => "Right",
            0x7D => "Down",
            0x7E => "Up",
            _ => return None,
        })
    }

    unsafe extern "C" fn tap_callback(
        _proxy: *mut c_void,
        event_type: u32,
        event: *mut c_void,
        user_info: *mut c_void,
    ) -> *mut c_void {
        if user_info.is_null() {
            return event;
        }
        // SAFETY: `user_info` points to boxed `TapContext` alive for the lifetime of the run loop.
        let ctx = unsafe { &*(user_info as *const TapContext) };

        // Automatically recover if macOS temporarily disables the tap on timeout or user input.
        if event_type == K_CG_EVENT_TAP_DISABLED_BY_TIMEOUT
            || event_type == K_CG_EVENT_TAP_DISABLED_BY_USER_INPUT
        {
            let tap = ctx.tap_ptr.load(Ordering::Relaxed);
            if tap != 0 {
                unsafe { CGEventTapEnable(tap as *mut c_void, true) };
            }
            return event;
        }

        if event.is_null() {
            return event;
        }

        match event_type {
            K_CG_EVENT_LEFT_MOUSE_DOWN
            | K_CG_EVENT_RIGHT_MOUSE_DOWN
            | K_CG_EVENT_OTHER_MOUSE_DOWN => {
                let pt = unsafe { CGEventGetLocation(event) };
                let button = match event_type {
                    K_CG_EVENT_LEFT_MOUSE_DOWN => MouseButton::Left,
                    K_CG_EVENT_RIGHT_MOUSE_DOWN => MouseButton::Right,
                    _ => MouseButton::Middle,
                };
                let _ = ctx.tx.try_send(InputEvent::MouseClick {
                    button,
                    x: pt.x,
                    y: pt.y,
                    unix_ms: now_unix_ms(),
                });
            }
            K_CG_EVENT_LEFT_MOUSE_UP | K_CG_EVENT_RIGHT_MOUSE_UP | K_CG_EVENT_OTHER_MOUSE_UP => {
                let pt = unsafe { CGEventGetLocation(event) };
                let button = match event_type {
                    K_CG_EVENT_LEFT_MOUSE_UP => MouseButton::Left,
                    K_CG_EVENT_RIGHT_MOUSE_UP => MouseButton::Right,
                    _ => MouseButton::Middle,
                };
                let _ = ctx.tx.try_send(InputEvent::MouseUp {
                    button,
                    x: pt.x,
                    y: pt.y,
                    unix_ms: now_unix_ms(),
                });
            }
            K_CG_EVENT_MOUSE_MOVED
            | K_CG_EVENT_LEFT_MOUSE_DRAGGED
            | K_CG_EVENT_RIGHT_MOUSE_DRAGGED
            | K_CG_EVENT_OTHER_MOUSE_DRAGGED => {
                let now = now_unix_ms();
                let prev = LAST_MOVE_MS.load(Ordering::Relaxed);
                if now - prev >= 16 {
                    LAST_MOVE_MS.store(now, Ordering::Relaxed);
                    let pt = unsafe { CGEventGetLocation(event) };
                    let _ = ctx.tx.try_send(InputEvent::MouseMove {
                        x: pt.x,
                        y: pt.y,
                        unix_ms: now,
                    });
                }
            }
            K_CG_EVENT_KEY_DOWN => {
                let keycode =
                    unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) };
                if let Some(key) = key_name_for_macos_keycode(keycode) {
                    let flags = unsafe { CGEventGetFlags(event) };
                    let mut modifiers = Vec::new();
                    if flags & FLAG_CMD != 0 {
                        modifiers.push("Mod".to_string());
                    }
                    if flags & FLAG_CTRL != 0 {
                        modifiers.push("Ctrl".to_string());
                    }
                    if flags & FLAG_ALT != 0 {
                        modifiers.push("Alt".to_string());
                    }
                    if flags & FLAG_SHIFT != 0 {
                        modifiers.push("Shift".to_string());
                    }
                    let _ = ctx.tx.try_send(InputEvent::KeyDown {
                        key: key.to_string(),
                        modifiers,
                        unix_ms: now_unix_ms(),
                    });
                }
            }
            _ => {}
        }

        event
    }

    pub fn start_tap(
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        let stop = Arc::new(AtomicBool::new(false));
        let run_loop_ptr = Arc::new(AtomicUsize::new(0));
        let (tx_ready, rx_ready) = std::sync::mpsc::sync_channel::<Result<()>>(1);

        let rl_ref = run_loop_ptr.clone();
        std::thread::Builder::new()
            .name("kaptu-macos-event-tap".to_string())
            .spawn(move || {
                let mask: u64 = (1u64 << K_CG_EVENT_LEFT_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_LEFT_MOUSE_UP)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_UP)
                    | (1u64 << K_CG_EVENT_MOUSE_MOVED)
                    | (1u64 << K_CG_EVENT_LEFT_MOUSE_DRAGGED)
                    | (1u64 << K_CG_EVENT_RIGHT_MOUSE_DRAGGED)
                    | (1u64 << K_CG_EVENT_OTHER_MOUSE_DOWN)
                    | (1u64 << K_CG_EVENT_OTHER_MOUSE_UP)
                    | (1u64 << K_CG_EVENT_OTHER_MOUSE_DRAGGED)
                    | (1u64 << K_CG_EVENT_KEY_DOWN);

                // Decouple WebView IPC emission off the CoreGraphics callback thread so
                // tap_callback always finishes in <2us and never trips macOS timeout disable.
                let (ev_tx, ev_rx) = std::sync::mpsc::sync_channel::<InputEvent>(64);
                let ctx_box = Box::new(TapContext {
                    tx: ev_tx,
                    tap_ptr: AtomicUsize::new(0),
                });
                let ctx_ptr = Box::into_raw(ctx_box);

                let has_listen = unsafe { CGPreflightListenEventAccess() };
                let has_ax = unsafe { AXIsProcessTrusted() };

                // 1. Prefer `kCGSessionEventTap` + `kCGEventTapOptionListenOnly` (least-privilege
                //    Input Monitoring; never requires root).
                // 2. If user only granted Accessibility (not Input Monitoring), fall back to
                //    `kCGSessionEventTap` + `kCGEventTapOptionDefault` (callback still returns
                //    every event untouched and never blocks).
                // 3. Final fallback: `kCGHIDEventTap` + `ListenOnly`.
                let mut tap = unsafe {
                    CGEventTapCreate(
                        K_CG_SESSION_EVENT_TAP,
                        K_CG_HEAD_INSERT_EVENT_TAP,
                        K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
                        mask,
                        tap_callback,
                        ctx_ptr as *mut c_void,
                    )
                };
                if tap.is_null() && has_ax {
                    tap = unsafe {
                        CGEventTapCreate(
                            K_CG_SESSION_EVENT_TAP,
                            K_CG_HEAD_INSERT_EVENT_TAP,
                            K_CG_EVENT_TAP_OPTION_DEFAULT,
                            mask,
                            tap_callback,
                            ctx_ptr as *mut c_void,
                        )
                    };
                }
                if tap.is_null() {
                    tap = unsafe {
                        CGEventTapCreate(
                            K_CG_HID_EVENT_TAP,
                            K_CG_HEAD_INSERT_EVENT_TAP,
                            K_CG_EVENT_TAP_OPTION_LISTEN_ONLY,
                            mask,
                            tap_callback,
                            ctx_ptr as *mut c_void,
                        )
                    };
                }

                if tap.is_null() {
                    let _ = unsafe { Box::from_raw(ctx_ptr) };
                    // Trigger the native macOS Input Monitoring prompt so Kaptu appears in
                    // System Settings -> Privacy & Security -> Input Monitoring immediately.
                    if !has_listen {
                        unsafe {
                            let _ = CGRequestListenEventAccess();
                        }
                    }
                    tracing::warn!(
                        has_listen,
                        has_ax,
                        "macOS CGEventTapCreate returned NULL — Input Monitoring or Accessibility permission required"
                    );
                    let _ = tx_ready.send(Err(KaptuError::Overlay(
                        "Enable macOS Input Monitoring (or Accessibility) for Kaptu in System Settings → Privacy & Security, then reopen Kaptu to show keystrokes & clicks.".to_string(),
                    )));
                    return;
                }

                unsafe {
                    (*ctx_ptr).tap_ptr.store(tap as usize, Ordering::Relaxed);
                }

                let source = unsafe { CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0) };
                if source.is_null() {
                    unsafe { CFRelease(tap) };
                    let _ = unsafe { Box::from_raw(ctx_ptr) };
                    let _ = tx_ready.send(Err(KaptuError::Overlay(
                        "Failed to create CFRunLoopSource for CGEventTap".to_string(),
                    )));
                    return;
                }

                let dispatch_thread = std::thread::Builder::new()
                    .name("kaptu-macos-input-dispatch".to_string())
                    .spawn(move || {
                        while let Ok(ev) = ev_rx.recv() {
                            callback(ev);
                        }
                    })
                    .ok();

                let rl = unsafe { CFRunLoopGetCurrent() };
                rl_ref.store(rl as usize, Ordering::SeqCst);
                unsafe {
                    CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
                    CGEventTapEnable(tap, true);
                }

                let _ = tx_ready.send(Ok(()));

                unsafe {
                    CFRunLoopRun();
                    rl_ref.store(0, Ordering::SeqCst);
                    CGEventTapEnable(tap, false);
                    CFRelease(source);
                    CFRelease(tap);
                    drop(Box::from_raw(ctx_ptr));
                }
                if let Some(handle) = dispatch_thread {
                    let _ = handle.join();
                }
            })
            .map_err(|err| KaptuError::Overlay(err.to_string()))?;

        match rx_ready.recv() {
            Ok(Ok(())) => Ok(Box::new(MacOsTapGuard { stop, run_loop_ptr })),
            Ok(Err(err)) => Err(err),
            Err(_) => Err(KaptuError::Overlay(
                "macOS event tap thread exited early".to_string(),
            )),
        }
    }
}

#[cfg(target_os = "macos")]
impl InputMonitor for MacOsEventTapMonitor {
    fn start(
        &self,
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        imp::start_tap(callback)
    }
}

#[cfg(not(target_os = "macos"))]
impl InputMonitor for MacOsEventTapMonitor {
    fn start(
        &self,
        _callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        Err(KaptuError::NotImplemented(
            "MacOsEventTapMonitor is macOS-only",
        ))
    }
}
