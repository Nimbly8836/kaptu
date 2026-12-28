use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kaptu_core::{KaptuError, LogicalPoint, NormalizedRect, Result, WindowInfo, WindowLocator};
use serde::Deserialize;

/// Hyprland IPC socket window geometry locator (`j/monitors`, `j/clients`).
#[derive(Debug, Default)]
pub struct HyprlandWindowLocator;

#[derive(Debug, Deserialize)]
struct HyprWorkspaceRef {
    #[serde(default)]
    id: i32,
}

#[derive(Debug, Deserialize)]
struct HyprMonitor {
    id: i64,
    name: String,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    width: f64,
    #[serde(default)]
    height: f64,
    #[serde(default)]
    scale: f64,
    #[serde(rename = "activeWorkspace")]
    active_workspace: HyprWorkspaceRef,
    #[serde(rename = "specialWorkspace", default)]
    special_workspace: Option<HyprWorkspaceRef>,
    #[serde(default)]
    focused: bool,
}

#[derive(Debug, Deserialize)]
struct HyprMonitorLayers {
    #[serde(default)]
    levels: HashMap<String, Vec<HyprLayerSurface>>,
}

#[derive(Debug, Deserialize)]
struct HyprLayerSurface {
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default)]
    w: f64,
    #[serde(default)]
    h: f64,
    #[serde(default)]
    namespace: String,
}

#[derive(Debug, Deserialize)]
struct HyprClient {
    address: String,
    #[serde(default)]
    mapped: bool,
    #[serde(default)]
    hidden: bool,
    at: [f64; 2],
    size: [f64; 2],
    workspace: HyprWorkspaceRef,
    #[serde(default)]
    floating: bool,
    monitor: i64,
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "focusHistoryID", default)]
    focus_history_id: i32,
}

#[derive(Debug, Deserialize)]
struct HyprCursorPos {
    x: f64,
    y: f64,
}

pub fn parse_hyprland_cursor_pos(json: &str) -> Option<LogicalPoint> {
    let pos: HyprCursorPos = serde_json::from_str(json).ok()?;
    if pos.x.is_finite() && pos.y.is_finite() {
        Some(LogicalPoint { x: pos.x, y: pos.y })
    } else {
        None
    }
}

/// Resolve the global logical rectangle of a mapped Hyprland layer-shell surface by namespace
/// from `j/monitors` + `j/layers` JSON payloads.
pub fn parse_hyprland_layer_rect(
    monitors_json: &str,
    layers_json: &str,
    namespace: &str,
) -> Option<NormalizedRect> {
    let monitors: Vec<HyprMonitor> = serde_json::from_str(monitors_json).unwrap_or_default();
    let layers_by_monitor: HashMap<String, HyprMonitorLayers> =
        serde_json::from_str(layers_json).ok()?;

    let monitor_lookup: HashMap<&str, &HyprMonitor> =
        monitors.iter().map(|m| (m.name.as_str(), m)).collect();

    for (monitor_name, mon_layers) in &layers_by_monitor {
        for surfaces in mon_layers.levels.values() {
            for surface in surfaces {
                if surface.namespace == namespace && surface.w > 1.0 && surface.h > 1.0 {
                    let mut x = surface.x;
                    let mut y = surface.y;
                    if let Some(mon) = monitor_lookup.get(monitor_name.as_str()) {
                        let scale = if mon.scale > 0.1 { mon.scale } else { 1.0 };
                        let logical_w = if mon.width > 0.0 {
                            mon.width / scale
                        } else {
                            f64::INFINITY
                        };
                        let logical_h = if mon.height > 0.0 {
                            mon.height / scale
                        } else {
                            f64::INFINITY
                        };
                        // Hyprland `j/layers` may report monitor-local or already-global coords;
                        // add monitor origin when the surface coordinates fall outside monitor's
                        // global range.
                        if mon.x != 0.0 && (x < mon.x || x >= mon.x + logical_w) {
                            x += mon.x;
                        }
                        if mon.y != 0.0 && (y < mon.y || y >= mon.y + logical_h) {
                            y += mon.y;
                        }
                    }
                    return Some(NormalizedRect {
                        x,
                        y,
                        width: surface.w,
                        height: surface.h,
                    });
                }
            }
        }
    }

    None
}

/// Resolve the active Hyprland control socket path (`.socket.sock`).
pub fn resolve_hyprland_socket() -> Result<PathBuf> {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"));

    if let Ok(sig) = std::env::var("HYPRLAND_INSTANCE_SIGNATURE") {
        let trimmed = sig.trim();
        if !trimmed.is_empty() {
            let candidate = runtime_dir.join("hypr").join(trimmed).join(".socket.sock");
            if candidate.exists() {
                return Ok(candidate);
            }
            let legacy = PathBuf::from("/tmp/hypr")
                .join(trimmed)
                .join(".socket.sock");
            if legacy.exists() {
                return Ok(legacy);
            }
        }
    }

    // Fallback when launched from a shell or service without HYPRLAND_INSTANCE_SIGNATURE.
    let hypr_dir = runtime_dir.join("hypr");
    if let Ok(entries) = std::fs::read_dir(&hypr_dir) {
        let mut sockets: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path().join(".socket.sock"))
            .filter(|path| path.exists())
            .collect();
        sockets.sort_by_key(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok());
        if let Some(latest) = sockets.pop() {
            return Ok(latest);
        }
    }

    Err(KaptuError::WindowLocator(
        "Hyprland IPC socket not found (is Hyprland running?)".to_string(),
    ))
}

#[cfg(unix)]
fn query_hyprland_socket(socket_path: &Path, command: &str) -> Result<String> {
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path).map_err(|err| {
        KaptuError::WindowLocator(format!(
            "failed to connect to Hyprland socket {}: {err}",
            socket_path.display()
        ))
    })?;
    let timeout = Some(Duration::from_millis(500));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    stream
        .write_all(command.as_bytes())
        .map_err(|err| KaptuError::WindowLocator(format!("failed to write Hyprland IPC: {err}")))?;

    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .map_err(|err| KaptuError::WindowLocator(format!("failed to read Hyprland IPC: {err}")))?;
    Ok(response)
}

#[cfg(not(unix))]
fn query_hyprland_socket(_socket_path: &Path, _command: &str) -> Result<String> {
    Err(KaptuError::NotImplemented("Hyprland IPC is Unix-only"))
}

/// Parse Hyprland `j/monitors` and `j/clients` JSON into normalized [`WindowInfo`]s.
///
/// Returned windows are sorted topmost-first (descending `z_order`) for hover hit-testing.
pub fn parse_hyprland_windows(monitors_json: &str, clients_json: &str) -> Result<Vec<WindowInfo>> {
    let monitors: Vec<HyprMonitor> = serde_json::from_str(monitors_json).map_err(|err| {
        KaptuError::WindowLocator(format!("invalid Hyprland monitors JSON: {err}"))
    })?;
    let clients: Vec<HyprClient> = serde_json::from_str(clients_json).map_err(|err| {
        KaptuError::WindowLocator(format!("invalid Hyprland clients JSON: {err}"))
    })?;

    let mut monitor_names: HashMap<i64, String> = HashMap::new();
    let mut visible_workspaces: HashSet<i32> = HashSet::new();
    for monitor in &monitors {
        monitor_names.insert(monitor.id, monitor.name.clone());
        visible_workspaces.insert(monitor.active_workspace.id);
        if let Some(special) = &monitor.special_workspace
            && special.id != 0
        {
            visible_workspaces.insert(special.id);
        }
    }

    let focused_monitor_id = monitors.iter().find(|m| m.focused).map(|m| m.id);

    let mut windows: Vec<WindowInfo> = clients
        .into_iter()
        .filter(|client| {
            client.mapped
                && !client.hidden
                && client.size[0] >= 24.0
                && client.size[1] >= 24.0
                && !client.class.eq_ignore_ascii_case("kaptu")
                && !client.class.eq_ignore_ascii_case("app.kaptu.desktop")
                && visible_workspaces.contains(&client.workspace.id)
        })
        .map(|client| {
            let is_focused = client.focus_history_id == 0
                && focused_monitor_id.is_none_or(|id| id == client.monitor);
            let float_bonus = if client.floating { 10_000 } else { 0 };
            let focus_score = 1_000 - client.focus_history_id.clamp(0, 1_000);
            let z_order = float_bonus + focus_score;

            WindowInfo {
                id: client.address,
                title: client.title,
                app_id: client.class,
                rect: NormalizedRect {
                    x: client.at[0],
                    y: client.at[1],
                    width: client.size[0],
                    height: client.size[1],
                },
                display_id: monitor_names.get(&client.monitor).cloned(),
                z_order,
                is_focused,
            }
        })
        .collect();

    windows.sort_by_key(|w| std::cmp::Reverse(w.z_order));
    Ok(windows)
}

impl WindowLocator for HyprlandWindowLocator {
    fn list_visible_windows(&self) -> Result<Vec<WindowInfo>> {
        let socket = resolve_hyprland_socket()?;
        let monitors_json = query_hyprland_socket(&socket, "j/monitors")?;
        let clients_json = query_hyprland_socket(&socket, "j/clients")?;
        parse_hyprland_windows(&monitors_json, &clients_json)
    }

    fn cursor_position(&self) -> Option<LogicalPoint> {
        let socket = resolve_hyprland_socket().ok()?;
        let raw = query_hyprland_socket(&socket, "j/cursorpos").ok()?;
        parse_hyprland_cursor_pos(&raw)
    }

    fn layer_surface_rect(&self, namespace: &str) -> Option<NormalizedRect> {
        let socket = resolve_hyprland_socket().ok()?;
        let monitors_json = query_hyprland_socket(&socket, "j/monitors").unwrap_or_default();
        let layers_json = query_hyprland_socket(&socket, "j/layers").ok()?;
        parse_hyprland_layer_rect(&monitors_json, &layers_json, namespace)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITORS_FIXTURE: &str = r#"[
      {
        "id": 0,
        "name": "DP-1",
        "activeWorkspace": { "id": 1, "name": "1" },
        "specialWorkspace": { "address": "", "type": "", "name": "" },
        "focused": true
      },
      {
        "id": 1,
        "name": "HDMI-A-1",
        "activeWorkspace": { "id": 2, "name": "2" },
        "specialWorkspace": { "id": 0, "name": "" },
        "focused": false
      }
    ]"#;

    const CLIENTS_FIXTURE: &str = r#"[
      {
        "address": "0x1001",
        "mapped": true,
        "hidden": false,
        "at": [16, 48],
        "size": [940, 1016],
        "workspace": { "id": 1, "name": "1" },
        "floating": false,
        "monitor": 0,
        "class": "Alacritty",
        "title": "kaptu",
        "focusHistoryID": 1
      },
      {
        "address": "0x1002",
        "mapped": true,
        "hidden": false,
        "at": [400, 260],
        "size": [600, 420],
        "workspace": { "id": 1, "name": "1" },
        "floating": true,
        "monitor": 0,
        "class": "org.gnome.Calculator",
        "title": "Calculator",
        "focusHistoryID": 0
      },
      {
        "address": "0x1003",
        "mapped": true,
        "hidden": false,
        "at": [1936, 48],
        "size": [1888, 1016],
        "workspace": { "id": 2, "name": "2" },
        "floating": false,
        "monitor": 1,
        "class": "firefox",
        "title": "Docs",
        "focusHistoryID": 2
      },
      {
        "address": "0x1004",
        "mapped": true,
        "hidden": false,
        "at": [0, 0],
        "size": [1920, 1080],
        "workspace": { "id": 9, "name": "9" },
        "floating": false,
        "monitor": 0,
        "class": "Slack",
        "title": "Other workspace",
        "focusHistoryID": 3
      },
      {
        "address": "0x1005",
        "mapped": true,
        "hidden": true,
        "at": [10, 10],
        "size": [200, 200],
        "workspace": { "id": 1, "name": "1" },
        "floating": true,
        "monitor": 0,
        "class": "hidden-app",
        "title": "Hidden",
        "focusHistoryID": 4
      }
    ]"#;

    #[test]
    fn parses_active_workspace_windows_and_prioritizes_floating_focused() {
        let windows = parse_hyprland_windows(MONITORS_FIXTURE, CLIENTS_FIXTURE).unwrap();
        assert_eq!(windows.len(), 3);

        // Floating focused window comes first.
        assert_eq!(windows[0].id, "0x1002");
        assert_eq!(windows[0].app_id, "org.gnome.Calculator");
        assert_eq!(windows[0].display_id.as_deref(), Some("DP-1"));
        assert!(windows[0].is_focused);

        // Tiled window on DP-1 next, then Firefox on HDMI-A-1.
        assert_eq!(windows[1].id, "0x1001");
        assert_eq!(windows[1].display_id.as_deref(), Some("DP-1"));
        assert!(!windows[1].is_focused);

        assert_eq!(windows[2].id, "0x1003");
        assert_eq!(windows[2].display_id.as_deref(), Some("HDMI-A-1"));
        assert_eq!(
            windows[2].rect,
            NormalizedRect {
                x: 1936.0,
                y: 48.0,
                width: 1888.0,
                height: 1016.0,
            }
        );
    }

    #[test]
    fn parses_hyprland_cursor_position_json() {
        let pt = parse_hyprland_cursor_pos(r#"{"x": 2140, "y": 512}"#).unwrap();
        assert_eq!(
            pt,
            LogicalPoint {
                x: 2140.0,
                y: 512.0
            }
        );
    }

    #[test]
    fn parses_hyprland_layer_rect_with_monitor_offset() {
        let monitors = r#"[
          {
            "id": 0, "name": "DP-1", "x": 0, "y": 0, "width": 2400, "height": 1350, "scale": 1.0,
            "activeWorkspace": { "id": 1 }, "focused": false
          },
          {
            "id": 1, "name": "HDMI-A-1", "x": 2400, "y": 0, "width": 3840, "height": 2160, "scale": 2.0,
            "activeWorkspace": { "id": 2 }, "focused": true
          }
        ]"#;
        let layers = r#"{
          "HDMI-A-1": {
            "levels": {
              "2": [
                { "x": 36, "y": 876, "w": 240, "h": 152, "namespace": "kaptu-quick-access" }
              ]
            }
          }
        }"#;
        let rect = parse_hyprland_layer_rect(monitors, layers, "kaptu-quick-access").unwrap();
        assert_eq!(
            rect,
            NormalizedRect {
                x: 2436.0,
                y: 876.0,
                width: 240.0,
                height: 152.0,
            }
        );
    }
}
