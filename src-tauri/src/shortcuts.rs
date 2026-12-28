use std::collections::HashMap;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use kaptu_core::Action;
use kaptu_core::config::ShortcutConfig;
use serde::Serialize;
use tauri::AppHandle;

/// Live registration state for a single configurable shortcut slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ShortcutBindingStatus {
    pub key: String,
    pub shortcut: String,
    pub active: bool,
    pub error: Option<String>,
}

/// Manages native OS global hotkeys on macOS & Windows.
/// On Linux/Omarchy, global shortcuts are intentionally delegated to the Wayland
/// compositor (e.g. Hyprland `bind = ..., exec, kaptu capture`) per AGENTS.md.
#[derive(Default)]
pub struct GlobalShortcutManager {
    #[allow(dead_code)] // Populated on macOS/Windows targets only.
    bindings: RwLock<HashMap<u32, Action>>,
    statuses: RwLock<Vec<ShortcutBindingStatus>>,
    #[allow(dead_code)] // Checked on macOS/Windows targets only.
    paused: AtomicBool,
}

impl GlobalShortcutManager {
    pub fn statuses(&self) -> Vec<ShortcutBindingStatus> {
        self.statuses
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub fn action_for_id(&self, id: u32) -> Option<Action> {
        self.bindings
            .read()
            .ok()
            .and_then(|guard| guard.get(&id).copied())
    }
}

/// Whether this OS uses Kaptu's built-in global hotkey registration (`true` on macOS & Windows).
pub const fn supports_global_shortcuts() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

/// Parse a user/config shortcut string (e.g. `"Ctrl+Shift+5"`, `"Mod+Shift+H"`, `"Cmd+Alt+A"`)
/// into a canonical Tauri `Shortcut::from_str` accelerator string (`"Control+Shift+Digit5"`).
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
pub fn normalize_accelerator(raw: &str, is_macos: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty shortcut".to_string());
    }

    let mut has_ctrl = false;
    let mut has_alt = false;
    let mut has_shift = false;
    let mut has_super = false;
    let mut key_code: Option<String> = None;

    for token in trimmed.split('+').map(str::trim).filter(|t| !t.is_empty()) {
        let lower = token.to_ascii_lowercase();
        match lower.as_str() {
            "mod" | "cmdorctrl" | "commandorcontrol" => {
                if is_macos {
                    has_super = true;
                } else {
                    has_ctrl = true;
                }
            }
            "ctrl" | "control" => has_ctrl = true,
            "alt" | "option" | "opt" => has_alt = true,
            "shift" => has_shift = true,
            "cmd" | "command" | "meta" | "super" | "win" => has_super = true,
            _ => {
                if key_code.is_some() {
                    return Err(format!("multiple primary keys in shortcut '{trimmed}'"));
                }
                key_code = Some(parse_key_code(token)?);
            }
        }
    }

    let Some(code) = key_code else {
        return Err(format!("missing primary key in shortcut '{trimmed}'"));
    };

    let is_standalone_allowed = code == "PrintScreen"
        || (code.starts_with('F') && code[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)));

    if !has_ctrl && !has_alt && !has_shift && !has_super && !is_standalone_allowed {
        return Err("include at least one modifier key (Ctrl / Alt / Shift / Cmd)".to_string());
    }

    let mut parts: Vec<&str> = Vec::with_capacity(5);
    if has_ctrl {
        parts.push("Control");
    }
    if has_alt {
        parts.push("Alt");
    }
    if has_shift {
        parts.push("Shift");
    }
    if has_super {
        parts.push("Super");
    }
    parts.push(&code);
    Ok(parts.join("+"))
}

fn parse_key_code(token: &str) -> Result<String, String> {
    let trimmed = token.trim();
    if trimmed.len() == 1 {
        let ch = trimmed.chars().next().unwrap();
        if ch.is_ascii_alphabetic() {
            return Ok(format!("Key{}", ch.to_ascii_uppercase()));
        }
        if ch.is_ascii_digit() {
            return Ok(format!("Digit{ch}"));
        }
        return match ch {
            '`' => Ok("Backquote".to_string()),
            '-' => Ok("Minus".to_string()),
            '=' => Ok("Equal".to_string()),
            '[' => Ok("BracketLeft".to_string()),
            ']' => Ok("BracketRight".to_string()),
            '\\' => Ok("Backslash".to_string()),
            ';' => Ok("Semicolon".to_string()),
            '\'' => Ok("Quote".to_string()),
            ',' => Ok("Comma".to_string()),
            '.' => Ok("Period".to_string()),
            '/' => Ok("Slash".to_string()),
            _ => Err(format!("unsupported key '{trimmed}'")),
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('f')
        && let Ok(num) = rest.parse::<u8>()
        && (1..=24).contains(&num)
    {
        return Ok(format!("F{num}"));
    }
    if let Some(rest) = lower.strip_prefix("key")
        && rest.len() == 1
        && rest.chars().all(|c| c.is_ascii_alphabetic())
    {
        return Ok(format!("Key{}", rest.to_ascii_uppercase()));
    }
    if let Some(rest) = lower.strip_prefix("digit")
        && rest.len() == 1
        && rest.chars().all(|c| c.is_ascii_digit())
    {
        return Ok(format!("Digit{rest}"));
    }

    match lower.as_str() {
        "space" => Ok("Space".to_string()),
        "enter" | "return" => Ok("Enter".to_string()),
        "tab" => Ok("Tab".to_string()),
        "backspace" => Ok("Backspace".to_string()),
        "delete" | "del" => Ok("Delete".to_string()),
        "insert" | "ins" => Ok("Insert".to_string()),
        "home" => Ok("Home".to_string()),
        "end" => Ok("End".to_string()),
        "pageup" | "pgup" => Ok("PageUp".to_string()),
        "pagedown" | "pgdn" => Ok("PageDown".to_string()),
        "up" | "arrowup" => Ok("ArrowUp".to_string()),
        "down" | "arrowdown" => Ok("ArrowDown".to_string()),
        "left" | "arrowleft" => Ok("ArrowLeft".to_string()),
        "right" | "arrowright" => Ok("ArrowRight".to_string()),
        "printscreen" | "prtsc" | "prtscr" | "snapshot" => Ok("PrintScreen".to_string()),
        "backquote" | "grave" => Ok("Backquote".to_string()),
        "minus" => Ok("Minus".to_string()),
        "equal" => Ok("Equal".to_string()),
        "bracketleft" => Ok("BracketLeft".to_string()),
        "bracketright" => Ok("BracketRight".to_string()),
        "backslash" => Ok("Backslash".to_string()),
        "semicolon" => Ok("Semicolon".to_string()),
        "quote" => Ok("Quote".to_string()),
        "comma" => Ok("Comma".to_string()),
        "period" => Ok("Period".to_string()),
        "slash" => Ok("Slash".to_string()),
        _ => Err(format!("unsupported key '{trimmed}'")),
    }
}

/// Attach `tauri-plugin-global-shortcut` on macOS & Windows; no-op on Linux.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn attach_plugin(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    use tauri::Manager;
    use tauri_plugin_global_shortcut::ShortcutState;
    use tracing::{error, info};

    builder.plugin(
        tauri_plugin_global_shortcut::Builder::new()
            .with_handler(|app, shortcut, event| {
                if event.state() != ShortcutState::Pressed {
                    return;
                }
                let state = app.state::<crate::commands::AppState>();
                if state.shortcuts.paused.load(Ordering::SeqCst) {
                    return;
                }
                let Some(action) = state.shortcuts.action_for_id(shortcut.id()) else {
                    return;
                };
                info!(
                    ?action,
                    shortcut_id = shortcut.id(),
                    "global shortcut triggered"
                );
                let app_handle = app.clone();
                std::thread::spawn(move || {
                    if let Err(err) = crate::capture_flow::handle_action(&app_handle, action) {
                        error!(?action, error = %err, "global shortcut action failed");
                    }
                });
            })
            .build(),
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn attach_plugin(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder
}

/// Synchronize OS global hotkeys with `shortcuts` on macOS & Windows; no-op on Linux.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub fn sync_from_config(app: &AppHandle, shortcuts: &ShortcutConfig) -> Vec<ShortcutBindingStatus> {
    use std::str::FromStr;

    use tauri::Manager;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};
    use tracing::{info, warn};

    let state = app.state::<crate::commands::AppState>();
    let _ = app.global_shortcut().unregister_all();

    let mut new_bindings: HashMap<u32, Action> = HashMap::new();
    let mut new_statuses: Vec<ShortcutBindingStatus> = Vec::new();
    let is_macos = cfg!(target_os = "macos");
    let paused = state.shortcuts.paused.load(Ordering::SeqCst);

    for (key, action, raw) in shortcuts.bindings() {
        let trimmed = raw.trim();
        if !shortcuts.enabled || trimmed.is_empty() {
            new_statuses.push(ShortcutBindingStatus {
                key: key.to_string(),
                shortcut: trimmed.to_string(),
                active: false,
                error: None,
            });
            continue;
        }

        let normalized = match normalize_accelerator(trimmed, is_macos) {
            Ok(norm) => norm,
            Err(err) => {
                new_statuses.push(ShortcutBindingStatus {
                    key: key.to_string(),
                    shortcut: trimmed.to_string(),
                    active: false,
                    error: Some(err),
                });
                continue;
            }
        };

        let parsed = match Shortcut::from_str(&normalized) {
            Ok(sc) => sc,
            Err(err) => {
                new_statuses.push(ShortcutBindingStatus {
                    key: key.to_string(),
                    shortcut: trimmed.to_string(),
                    active: false,
                    error: Some(format!("invalid shortcut: {err}")),
                });
                continue;
            }
        };

        if new_bindings.contains_key(&parsed.id()) {
            new_statuses.push(ShortcutBindingStatus {
                key: key.to_string(),
                shortcut: trimmed.to_string(),
                active: false,
                error: Some("Duplicate shortcut already assigned to another action".to_string()),
            });
            continue;
        }

        if paused {
            new_statuses.push(ShortcutBindingStatus {
                key: key.to_string(),
                shortcut: trimmed.to_string(),
                active: false,
                error: None,
            });
            continue;
        }

        match app.global_shortcut().register(parsed) {
            Ok(()) => {
                info!(
                    key,
                    shortcut = trimmed,
                    normalized,
                    "registered global shortcut"
                );
                new_bindings.insert(parsed.id(), action);
                new_statuses.push(ShortcutBindingStatus {
                    key: key.to_string(),
                    shortcut: trimmed.to_string(),
                    active: true,
                    error: None,
                });
            }
            Err(err) => {
                warn!(key, shortcut = trimmed, error = %err, "failed to register global shortcut");
                let hint = if is_macos {
                    "In use by macOS or another app (check System Settings → Keyboard Shortcuts or pick another key)"
                        .to_string()
                } else {
                    "In use by Windows or another app — click to choose another key".to_string()
                };
                new_statuses.push(ShortcutBindingStatus {
                    key: key.to_string(),
                    shortcut: trimmed.to_string(),
                    active: false,
                    error: Some(hint),
                });
            }
        }
    }

    if let Ok(mut guard) = state.shortcuts.bindings.write() {
        *guard = new_bindings;
    }
    if let Ok(mut guard) = state.shortcuts.statuses.write() {
        *guard = new_statuses.clone();
    }

    new_statuses
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn sync_from_config(app: &AppHandle, shortcuts: &ShortcutConfig) -> Vec<ShortcutBindingStatus> {
    use tauri::Manager;

    let statuses: Vec<ShortcutBindingStatus> = shortcuts
        .bindings()
        .into_iter()
        .map(|(key, _action, raw)| ShortcutBindingStatus {
            key: key.to_string(),
            shortcut: raw.trim().to_string(),
            active: false,
            error: None,
        })
        .collect();
    if let Ok(mut guard) = app
        .state::<crate::commands::AppState>()
        .shortcuts
        .statuses
        .write()
    {
        *guard = statuses.clone();
    }
    statuses
}

/// Temporarily pause or resume OS global hotkey hooks while the user records a new combo in Settings.
pub fn set_paused(app: &AppHandle, paused: bool) {
    use tauri::Manager;

    let state = app.state::<crate::commands::AppState>();
    state.shortcuts.paused.store(paused, Ordering::SeqCst);

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;

        if paused {
            let _ = app.global_shortcut().unregister_all();
        } else if let Ok(cfg) = state.config.read() {
            let shortcuts = cfg.shortcuts.clone();
            drop(cfg);
            sync_from_config(app, &shortcuts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_cross_platform_modifiers_and_keys() {
        assert_eq!(
            normalize_accelerator("Ctrl+Shift+5", true).unwrap(),
            "Control+Shift+Digit5"
        );
        assert_eq!(
            normalize_accelerator("Mod+Shift+5", true).unwrap(),
            "Shift+Super+Digit5"
        );
        assert_eq!(
            normalize_accelerator("Mod+Shift+5", false).unwrap(),
            "Control+Shift+Digit5"
        );
        assert_eq!(
            normalize_accelerator("Cmd+Alt+H", true).unwrap(),
            "Alt+Super+KeyH"
        );
        assert_eq!(
            normalize_accelerator("PrintScreen", false).unwrap(),
            "PrintScreen"
        );
        assert_eq!(normalize_accelerator("F9", true).unwrap(), "F9");
    }

    #[test]
    fn rejects_unmodified_typing_keys_and_invalid_combos() {
        assert!(normalize_accelerator("A", false).is_err());
        assert!(normalize_accelerator("Ctrl+Shift", true).is_err());
        assert!(normalize_accelerator("Ctrl+A+B", false).is_err());
        assert!(normalize_accelerator("", false).is_err());
    }
}
