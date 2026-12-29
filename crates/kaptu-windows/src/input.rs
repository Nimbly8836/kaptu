use std::sync::Arc;

use kaptu_core::{InputEvent, InputMonitor, InputMonitorGuard, KaptuError, Result};

/// Windows global keystroke & mouse-click monitor using Win32 `GetAsyncKeyState` + `GetCursorPos`.
#[derive(Debug, Default)]
pub struct WindowsInputMonitor;

#[cfg(target_os = "windows")]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use kaptu_core::{InputEvent, InputMonitorGuard, KaptuError, MouseButton, Result};

    #[repr(C)]
    #[derive(Default)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(vkey: i32) -> i16;
        fn GetCursorPos(lp_point: *mut POINT) -> i32;
    }

    struct StopGuard {
        stop: Arc<AtomicBool>,
    }

    impl Drop for StopGuard {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
        }
    }

    impl InputMonitorGuard for StopGuard {}

    fn now_unix_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    fn key_down(vk: i32) -> bool {
        (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
    }

    fn vk_name(vk: i32) -> Option<&'static str> {
        Some(match vk {
            0x08 => "Backspace",
            0x09 => "Tab",
            0x0D => "Enter",
            0x1B => "Esc",
            0x20 => "Space",
            0x25 => "Left",
            0x26 => "Up",
            0x27 => "Right",
            0x28 => "Down",
            0x2E => "Del",
            0x30 => "0",
            0x31 => "1",
            0x32 => "2",
            0x33 => "3",
            0x34 => "4",
            0x35 => "5",
            0x36 => "6",
            0x37 => "7",
            0x38 => "8",
            0x39 => "9",
            0x41 => "A",
            0x42 => "B",
            0x43 => "C",
            0x44 => "D",
            0x45 => "E",
            0x46 => "F",
            0x47 => "G",
            0x48 => "H",
            0x49 => "I",
            0x4A => "J",
            0x4B => "K",
            0x4C => "L",
            0x4D => "M",
            0x4E => "N",
            0x4F => "O",
            0x50 => "P",
            0x51 => "Q",
            0x52 => "R",
            0x53 => "S",
            0x54 => "T",
            0x55 => "U",
            0x56 => "V",
            0x57 => "W",
            0x58 => "X",
            0x59 => "Y",
            0x5A => "Z",
            0x70 => "F1",
            0x71 => "F2",
            0x72 => "F3",
            0x73 => "F4",
            0x74 => "F5",
            0x75 => "F6",
            0x76 => "F7",
            0x77 => "F8",
            0x78 => "F9",
            0x79 => "F10",
            0x7A => "F11",
            0x7B => "F12",
            _ => return None,
        })
    }

    pub fn start_poller(
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();

        std::thread::Builder::new()
            .name("kaptu-win32-input".to_string())
            .spawn(move || {
                let mut prev_state = [false; 256];
                let mut prev_pt: Option<(i32, i32)> = None;
                while !stop_thread.load(Ordering::SeqCst) {
                    let ctrl = key_down(0x11);
                    let shift = key_down(0x10);
                    let alt = key_down(0x12);
                    let win_key = key_down(0x5B) || key_down(0x5C);

                    let mut cur_pt = POINT::default();
                    unsafe { GetCursorPos(&mut cur_pt) };
                    if prev_pt != Some((cur_pt.x, cur_pt.y)) {
                        prev_pt = Some((cur_pt.x, cur_pt.y));
                        callback(InputEvent::MouseMove {
                            x: f64::from(cur_pt.x),
                            y: f64::from(cur_pt.y),
                            unix_ms: now_unix_ms(),
                        });
                    }

                    for &(vk, button) in &[
                        (0x01, MouseButton::Left),
                        (0x02, MouseButton::Right),
                        (0x04, MouseButton::Middle),
                    ] {
                        let down = key_down(vk);
                        if down && !prev_state[vk as usize] {
                            callback(InputEvent::MouseClick {
                                button,
                                x: f64::from(cur_pt.x),
                                y: f64::from(cur_pt.y),
                                unix_ms: now_unix_ms(),
                            });
                        } else if !down && prev_state[vk as usize] {
                            callback(InputEvent::MouseUp {
                                button,
                                x: f64::from(cur_pt.x),
                                y: f64::from(cur_pt.y),
                                unix_ms: now_unix_ms(),
                            });
                        }
                        prev_state[vk as usize] = down;
                    }

                    for vk in 0x08..=0x7Bi32 {
                        let Some(name) = vk_name(vk) else {
                            continue;
                        };
                        let down = key_down(vk);
                        if down && !prev_state[vk as usize] {
                            let mut modifiers = Vec::new();
                            if ctrl {
                                modifiers.push("Ctrl".to_string());
                            }
                            if win_key {
                                modifiers.push("Super".to_string());
                            }
                            if alt {
                                modifiers.push("Alt".to_string());
                            }
                            if shift {
                                modifiers.push("Shift".to_string());
                            }
                            callback(InputEvent::KeyDown {
                                key: name.to_string(),
                                modifiers,
                                unix_ms: now_unix_ms(),
                            });
                        }
                        prev_state[vk as usize] = down;
                    }

                    std::thread::sleep(Duration::from_millis(16));
                }
            })
            .map_err(|err| KaptuError::Overlay(err.to_string()))?;

        Ok(Box::new(StopGuard { stop }))
    }
}

#[cfg(target_os = "windows")]
impl InputMonitor for WindowsInputMonitor {
    fn start(
        &self,
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        imp::start_poller(callback)
    }
}

#[cfg(not(target_os = "windows"))]
impl InputMonitor for WindowsInputMonitor {
    fn start(
        &self,
        _callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>> {
        Err(KaptuError::NotImplemented(
            "WindowsInputMonitor is Windows-only",
        ))
    }
}
