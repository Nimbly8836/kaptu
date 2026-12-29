use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::Result;

/// Mouse button reported by [`InputMonitor`] for click ripple overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Normalized global keystroke or mouse click event rendered by Kaptu's Input HUD.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    KeyDown {
        /// Canonical key label (e.g. `"A"`, `"Enter"`, `"Space"`, `"Esc"`, `"Tab"`, `"5"`).
        key: String,
        /// Active logical modifiers (e.g. `["Mod", "Shift"]`, `"Alt"`, `"Ctrl"`).
        modifiers: Vec<String>,
        unix_ms: i64,
    },
    MouseClick {
        button: MouseButton,
        /// Global logical screen coordinates matching `DisplayFrameMeta`.
        x: f64,
        y: f64,
        unix_ms: i64,
    },
    MouseUp {
        button: MouseButton,
        x: f64,
        y: f64,
        unix_ms: i64,
    },
    MouseMove {
        x: f64,
        y: f64,
        unix_ms: i64,
    },
}

/// RAII handle that stops an active global [`InputMonitor`] session when dropped.
pub trait InputMonitorGuard: Send + Sync {}

/// Trait 6: Passive global keystroke & mouse-click listener powering the
/// CleanShot X-style Keystroke Pill + Mouse Ripple overlay during screen recordings.
pub trait InputMonitor: Send + Sync {
    fn start(
        &self,
        callback: Arc<dyn Fn(InputEvent) + Send + Sync>,
    ) -> Result<Box<dyn InputMonitorGuard>>;
}

/// No-op guard for platforms or tests without an active global listener.
pub struct NoopInputGuard;

impl InputMonitorGuard for NoopInputGuard {}
