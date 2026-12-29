use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kaptu_core::{InputEvent, InputMonitor, InputMonitorGuard, KaptuError, MouseButton, Result};

/// Linux Wayland global keystroke & mouse-click monitor via `/dev/input/event*` (`evdev`)
/// combined with Hyprland `j/cursorpos` for exact click coordinates.
#[derive(Debug, Default)]
pub struct LinuxEvdevInputMonitor;

struct StopGuard {
    stop: Arc<AtomicBool>,
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl InputMonitorGuard for StopGuard {}

/// Map Linux input-event-codes (`KEY_*`) to crisp display labels.
pub fn key_name_for_evdev_code(code: u16) -> Option<&'static str> {
    Some(match code {
        1 => "Esc",
        2 => "1",
        3 => "2",
        4 => "3",
        5 => "4",
        6 => "5",
        7 => "6",
        8 => "7",
        9 => "8",
        10 => "9",
        11 => "0",
        12 => "-",
        13 => "=",
        14 => "Backspace",
        15 => "Tab",
        16 => "Q",
        17 => "W",
        18 => "E",
        19 => "R",
        20 => "T",
        21 => "Y",
        22 => "U",
        23 => "I",
        24 => "O",
        25 => "P",
        26 => "[",
        27 => "]",
        28 | 96 => "Enter",
        30 => "A",
        31 => "S",
        32 => "D",
        33 => "F",
        34 => "G",
        35 => "H",
        36 => "J",
        37 => "K",
        38 => "L",
        39 => ";",
        40 => "'",
        41 => "`",
        43 => "\\",
        44 => "Z",
        45 => "X",
        46 => "C",
        47 => "V",
        48 => "B",
        49 => "N",
        50 => "M",
        51 => ",",
        52 => ".",
        53 => "/",
        57 => "Space",
        59 => "F1",
        60 => "F2",
        61 => "F3",
        62 => "F4",
        63 => "F5",
        64 => "F6",
        65 => "F7",
        66 => "F8",
        67 => "F9",
        68 => "F10",
        87 => "F11",
        88 => "F12",
        103 => "Up",
        105 => "Left",
        106 => "Right",
        108 => "Down",
        111 => "Del",
        _ => return None,
    })
}

#[cfg(target_os = "linux")]
fn now_unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(target_os = "linux")]
fn hyprland_cursor_pos() -> Option<(f64, f64)> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let socket = crate::window::resolve_hyprland_socket().ok()?;
    let mut stream = UnixStream::connect(socket).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(80)));
    stream.write_all(b"j/cursorpos").ok()?;
    let mut raw = String::new();
    stream.read_to_string(&mut raw).ok()?;

    #[derive(serde::Deserialize)]
    struct CursorPos {
        x: f64,
        y: f64,
    }
    serde_json::from_str::<CursorPos>(&raw)
        .ok()
        .map(|p| (p.x, p.y))
}

#[cfg(target_os = "linux")]
impl InputMonitor for LinuxEvdevInputMonitor {
    fn start(
        &self,
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        use std::fs::OpenOptions;
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        use std::time::Duration;

        // Open all readable `/dev/input/event*` nodes in non-blocking mode.
        let mut files = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if !name_str.starts_with("event") {
                    continue;
                }
                if let Ok(file) = OpenOptions::new()
                    .read(true)
                    .custom_flags(0x800) // O_NONBLOCK on Linux
                    .open(entry.path())
                {
                    files.push(file);
                }
            }
        }

        if files.is_empty() {
            return Err(KaptuError::Overlay(
                "No readable /dev/input/event* devices. Run `sudo usermod -aG input $USER` and re-login to enable keystroke & click overlays on Wayland.".to_string(),
            ));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();

        std::thread::Builder::new()
            .name("kaptu-evdev-input".to_string())
            .spawn(move || {
                // Linux 64-bit `struct input_event` = 24 bytes:
                // tv_sec (8), tv_usec (8), type (2), code (2), value (4)
                const EV_SIZE: usize = 24;
                const EV_KEY: u16 = 1;
                const EV_REL: u16 = 2;
                const EV_ABS: u16 = 3;
                const BTN_LEFT: u16 = 0x110;
                const BTN_RIGHT: u16 = 0x111;
                const BTN_MIDDLE: u16 = 0x112;

                let mut ctrl = false;
                let mut shift = false;
                let mut alt = false;
                let mut super_key = false;
                let mut last_move_ms: i64 = 0;
                let mut last_pos: Option<(f64, f64)> = None;
                let mut buf = [0u8; EV_SIZE * 16];

                while !stop_thread.load(Ordering::SeqCst) {
                    let mut any_data = false;
                    let mut saw_motion = false;
                    for file in &mut files {
                        loop {
                            match file.read(&mut buf) {
                                Ok(n) if n >= EV_SIZE => {
                                    any_data = true;
                                    for chunk in buf[..n].as_chunks::<EV_SIZE>().0 {
                                        let ev_type = u16::from_ne_bytes([chunk[16], chunk[17]]);
                                        let code = u16::from_ne_bytes([chunk[18], chunk[19]]);
                                        let value = i32::from_ne_bytes([
                                            chunk[20], chunk[21], chunk[22], chunk[23],
                                        ]);
                                        if ev_type == EV_REL || ev_type == EV_ABS {
                                            saw_motion = true;
                                            continue;
                                        }
                                        if ev_type != EV_KEY {
                                            continue;
                                        }
                                        let pressed = value != 0;
                                        match code {
                                            29 | 97 => {
                                                ctrl = pressed;
                                                continue;
                                            }
                                            42 | 54 => {
                                                shift = pressed;
                                                continue;
                                            }
                                            56 | 100 => {
                                                alt = pressed;
                                                continue;
                                            }
                                            125 | 126 => {
                                                super_key = pressed;
                                                continue;
                                            }
                                            _ => {}
                                        }

                                        if matches!(code, BTN_LEFT | BTN_RIGHT | BTN_MIDDLE) {
                                            let button = match code {
                                                BTN_LEFT => MouseButton::Left,
                                                BTN_RIGHT => MouseButton::Right,
                                                _ => MouseButton::Middle,
                                            };
                                            if value == 1
                                                && let Some((x, y)) = hyprland_cursor_pos()
                                            {
                                                last_pos = Some((x, y));
                                                callback(InputEvent::MouseClick {
                                                    button,
                                                    x,
                                                    y,
                                                    unix_ms: now_unix_ms(),
                                                });
                                            } else if value == 0
                                                && let Some((x, y)) = hyprland_cursor_pos()
                                            {
                                                last_pos = Some((x, y));
                                                callback(InputEvent::MouseUp {
                                                    button,
                                                    x,
                                                    y,
                                                    unix_ms: now_unix_ms(),
                                                });
                                            }
                                            continue;
                                        }

                                        // Only emit keystrokes on fresh press (`value == 1`).
                                        if value != 1 {
                                            continue;
                                        }

                                        if let Some(key) = key_name_for_evdev_code(code) {
                                            let mut modifiers = Vec::new();
                                            if ctrl {
                                                modifiers.push("Ctrl".to_string());
                                            }
                                            if super_key {
                                                modifiers.push("Super".to_string());
                                            }
                                            if alt {
                                                modifiers.push("Alt".to_string());
                                            }
                                            if shift {
                                                modifiers.push("Shift".to_string());
                                            }
                                            callback(InputEvent::KeyDown {
                                                key: key.to_string(),
                                                modifiers,
                                                unix_ms: now_unix_ms(),
                                            });
                                        }
                                    }
                                }
                                _ => break,
                            }
                        }
                    }

                    if saw_motion {
                        let now = now_unix_ms();
                        if now - last_move_ms >= 16
                            && let Some((x, y)) = hyprland_cursor_pos()
                        {
                            let moved = last_pos
                                .map(|(px, py)| (x - px).abs() >= 1.0 || (y - py).abs() >= 1.0)
                                .unwrap_or(true);
                            if moved {
                                last_move_ms = now;
                                last_pos = Some((x, y));
                                callback(InputEvent::MouseMove { x, y, unix_ms: now });
                            }
                        }
                    }

                    if !any_data {
                        std::thread::sleep(Duration::from_millis(8));
                    }
                }
            })
            .map_err(|err| KaptuError::Overlay(err.to_string()))?;

        Ok(Box::new(StopGuard { stop }))
    }
}

#[cfg(not(target_os = "linux"))]
impl InputMonitor for LinuxEvdevInputMonitor {
    fn start(
        &self,
        _callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        Err(KaptuError::NotImplemented(
            "LinuxEvdevInputMonitor is Linux-only",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_common_evdev_scancodes() {
        assert_eq!(key_name_for_evdev_code(1), Some("Esc"));
        assert_eq!(key_name_for_evdev_code(28), Some("Enter"));
        assert_eq!(key_name_for_evdev_code(57), Some("Space"));
        assert_eq!(key_name_for_evdev_code(30), Some("A"));
        assert_eq!(key_name_for_evdev_code(999), None);
    }
}
