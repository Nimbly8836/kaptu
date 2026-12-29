use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use kaptu_core::{Action, CaptureMode};
use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::capture_flow::ShotError;

/// Structured control IPC commands in addition to legacy bare [`Action`] JSON lines.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "ipc", rename_all = "snake_case")]
enum IpcCommand {
    Status,
    Stop,
    Shot {
        mode: CaptureMode,
        timeout_secs: Option<f64>,
    },
}

/// Outcome of a blocking `kaptu shot` IPC call.
pub enum IpcShotReply {
    PngBytes(Vec<u8>),
    Cancelled,
    DaemonUnavailable,
    Failed(String),
}

/// Canonical single-instance IPC socket path (`$XDG_RUNTIME_DIR/kaptu.sock`,
/// falling back to `/tmp/kaptu.sock` on macOS so paths stay well below `SUN_LEN`).
pub fn socket_path() -> PathBuf {
    if let Ok(explicit) = std::env::var("KAPTU_SOCKET") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let dir = std::env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    dir.join("kaptu.sock")
}

#[cfg(not(unix))]
fn windows_ipc_port_path() -> PathBuf {
    kaptu_core::KaptuConfig::default_path()
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join("ipc.port")
}

#[cfg(unix)]
fn send_line_raw(
    path: &std::path::Path,
    line: &str,
    read_timeout: Option<Duration>,
) -> Result<Option<String>, String> {
    use std::os::unix::net::UnixStream;

    let mut stream = match UnixStream::connect(path) {
        Ok(s) => s,
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(None);
        }
        Err(err) => {
            return Err(format!(
                "failed to connect to Kaptu IPC socket {}: {err}",
                path.display()
            ));
        }
    };

    let _ = stream.set_read_timeout(read_timeout);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    stream
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|err| format!("failed to write to Kaptu IPC: {err}"))?;

    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    Ok(Some(reply.trim_end_matches(['\r', '\n']).to_string()))
}

#[cfg(not(unix))]
fn send_line_raw(
    _path: &std::path::Path,
    line: &str,
    read_timeout: Option<Duration>,
) -> Result<Option<String>, String> {
    use std::net::TcpStream;

    let port_file = windows_ipc_port_path();
    let Ok(raw_port) = std::fs::read_to_string(&port_file) else {
        return Ok(None);
    };
    let Ok(port) = raw_port.trim().parse::<u16>() else {
        return Ok(None);
    };

    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };

    let _ = stream.set_read_timeout(read_timeout);
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
    if stream.write_all(format!("{line}\n").as_bytes()).is_err() {
        return Ok(None);
    }
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    Ok(Some(reply.trim_end_matches(['\r', '\n']).to_string()))
}

/// Attempt to forward an [`Action`] to an already-running Kaptu resident daemon.
///
/// Returns `Ok(true)` if the running daemon accepted the action (caller should exit immediately),
/// or `Ok(false)` if no daemon is listening yet.
#[cfg(unix)]
pub fn try_send_action_to_path(path: &std::path::Path, action: Action) -> Result<bool, String> {
    let payload = serde_json::to_string(&action).map_err(|err| err.to_string())?;
    Ok(send_line_raw(path, &payload, Some(Duration::from_millis(500)))?.is_some())
}

pub fn try_send_action_to_running_instance(action: Action) -> Result<bool, String> {
    let payload = serde_json::to_string(&action).map_err(|err| err.to_string())?;
    match send_line_raw(&socket_path(), &payload, Some(Duration::from_millis(500)))? {
        Some(reply) => Ok(reply.starts_with("OK") || reply.is_empty()),
        None => Ok(false),
    }
}

/// Query live recording status JSON from the running daemon (fast <2ms IPC).
pub fn query_status_from_running_instance() -> String {
    let payload = serde_json::to_string(&IpcCommand::Status).unwrap_or_default();
    if let Ok(Some(reply)) =
        send_line_raw(&socket_path(), &payload, Some(Duration::from_millis(500)))
        && reply.starts_with('{')
    {
        return reply;
    }
    r#"{"recording":false,"paused":false,"elapsed_ms":0,"format":null,"width":0,"height":0,"output":null}"#
        .to_string()
}

/// Ask the running daemon to stop any active screen recording.
/// Returns `Ok(true)` if a recording was stopped, `Ok(false)` if idle/not running.
pub fn stop_recording_on_running_instance() -> Result<bool, String> {
    let payload = serde_json::to_string(&IpcCommand::Stop).map_err(|err| err.to_string())?;
    match send_line_raw(&socket_path(), &payload, Some(Duration::from_secs(15)))? {
        Some(reply) if reply.starts_with("OK") => Ok(true),
        Some(reply) if reply.starts_with("IDLE") => Ok(false),
        Some(reply) => {
            if let Some(msg) = reply.strip_prefix("ERR ") {
                Err(msg.to_string())
            } else {
                Err(format!("unexpected stop reply: {reply}"))
            }
        }
        None => Ok(false),
    }
}

/// Run a blocking `kaptu shot` capture via the running resident daemon and return raw PNG bytes.
pub fn run_shot_on_running_instance(mode: CaptureMode, timeout_secs: Option<f64>) -> IpcShotReply {
    let Ok(payload) = serde_json::to_string(&IpcCommand::Shot { mode, timeout_secs }) else {
        return IpcShotReply::Failed("failed to serialize shot request".to_string());
    };
    let read_timeout = timeout_secs.map(|s| Duration::from_secs_f64(s + 5.0));
    match send_line_raw(&socket_path(), &payload, read_timeout) {
        Ok(None) => IpcShotReply::DaemonUnavailable,
        Ok(Some(reply)) if reply == "CANCEL" => IpcShotReply::Cancelled,
        Ok(Some(reply)) => {
            if let Some(tmp_path) = reply.strip_prefix("OK ") {
                let path = PathBuf::from(tmp_path.trim());
                let bytes = std::fs::read(&path);
                let _ = std::fs::remove_file(&path);
                match bytes {
                    Ok(png) if !png.is_empty() => IpcShotReply::PngBytes(png),
                    Ok(_) => IpcShotReply::Failed("captured PNG was empty".to_string()),
                    Err(err) => {
                        IpcShotReply::Failed(format!("failed reading shot artifact: {err}"))
                    }
                }
            } else if let Some(msg) = reply.strip_prefix("ERR ") {
                IpcShotReply::Failed(msg.to_string())
            } else {
                IpcShotReply::Failed(format!("unexpected shot reply: {reply}"))
            }
        }
        Err(err) => IpcShotReply::Failed(err),
    }
}

fn handle_ipc_stream<S: Read + Write>(app: AppHandle, mut stream: S) {
    let mut line = String::new();
    let read_ok = BufReader::new(&mut stream).read_line(&mut line).is_ok();
    let trimmed = line.trim();
    if !read_ok || trimmed.is_empty() {
        return;
    }

    // 1. Extended structured control commands (`status`, `stop`, `shot`).
    if let Ok(cmd) = serde_json::from_str::<IpcCommand>(trimmed) {
        match cmd {
            IpcCommand::Status => {
                let snap = crate::record_flow::recording_status_snapshot(&app);
                let json = serde_json::to_string(&snap).unwrap_or_else(|_| {
                    r#"{"recording":false,"paused":false,"elapsed_ms":0}"#.to_string()
                });
                let _ = stream.write_all(format!("{json}\n").as_bytes());
            }
            IpcCommand::Stop => {
                let is_active = crate::record_flow::recording_status_snapshot(&app).recording;
                if !is_active {
                    let _ = stream.write_all(b"IDLE\n");
                    return;
                }
                match crate::record_flow::stop_recording(&app) {
                    Ok(_) => {
                        let _ = stream.write_all(b"OK\n");
                    }
                    Err(err) => {
                        let _ = stream.write_all(format!("ERR {err}\n").as_bytes());
                    }
                }
            }
            IpcCommand::Shot { mode, timeout_secs } => {
                let timeout = timeout_secs.map(Duration::from_secs_f64);
                match crate::capture_flow::run_blocking_shot(&app, mode, timeout) {
                    Ok(png) => {
                        let dir = std::env::var_os("XDG_RUNTIME_DIR")
                            .map(PathBuf::from)
                            .unwrap_or_else(std::env::temp_dir)
                            .join("kaptu-shot");
                        if let Err(err) = std::fs::create_dir_all(&dir) {
                            let _ = stream.write_all(format!("ERR {err}\n").as_bytes());
                            return;
                        }
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(
                                &dir,
                                std::fs::Permissions::from_mode(0o700),
                            );
                        }
                        let tmp = dir.join(format!("shot-{}.png", uuid::Uuid::new_v4().simple()));
                        if let Err(err) = std::fs::write(&tmp, &png) {
                            let _ = stream.write_all(format!("ERR {err}\n").as_bytes());
                            return;
                        }
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(
                                &tmp,
                                std::fs::Permissions::from_mode(0o600),
                            );
                        }
                        let _ = stream.write_all(format!("OK {}\n", tmp.display()).as_bytes());
                    }
                    Err(ShotError::Cancelled) => {
                        let _ = stream.write_all(b"CANCEL\n");
                    }
                    Err(ShotError::Failed(msg)) => {
                        let _ = stream.write_all(format!("ERR {msg}\n").as_bytes());
                    }
                }
            }
        }
        return;
    }

    // 2. Legacy/standard unified `Action` triggers (`kaptu capture`, `kaptu ocr`, etc.).
    match serde_json::from_str::<Action>(trimmed) {
        Ok(action) => {
            let app_handle = app.clone();
            // Reply immediately so CLI exits without waiting for overlay close.
            let _ = stream.write_all(b"OK\n");
            std::thread::spawn(move || {
                if let Err(err) = crate::capture_flow::handle_action(&app_handle, action) {
                    tracing::error!(?action, error = %err, "IPC action failed");
                }
            });
        }
        Err(err) => {
            tracing::warn!(raw = %trimmed, error = %err, "invalid IPC action JSON");
            let _ = stream.write_all(b"ERR invalid action\n");
        }
    }
}

/// Start listening on the local IPC socket so `kaptu capture` wakes the resident daemon in <2ms.
#[cfg(unix)]
pub fn spawn_ipc_listener(app: AppHandle) {
    use std::os::unix::net::UnixListener;

    let path = socket_path();
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }

    let listener = match UnixListener::bind(&path) {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(path = %path.display(), error = %err, "failed to bind Kaptu IPC socket");
            return;
        }
    };

    tracing::info!(path = %path.display(), "listening for single-instance CLI actions");

    std::thread::Builder::new()
        .name("kaptu-ipc-listener".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                match incoming {
                    Ok(stream) => {
                        let app_handle = app.clone();
                        std::thread::spawn(move || handle_ipc_stream(app_handle, stream));
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "IPC accept error");
                    }
                }
            }
        })
        .ok();
}

#[cfg(not(unix))]
pub fn spawn_ipc_listener(app: AppHandle) {
    use std::net::TcpListener;

    let listener = match TcpListener::bind("127.0.0.1:0") {
        Ok(l) => l,
        Err(err) => {
            tracing::error!(error = %err, "failed to bind Kaptu Windows loopback IPC");
            return;
        }
    };
    let Ok(addr) = listener.local_addr() else {
        return;
    };
    let port_file = windows_ipc_port_path();
    if let Some(parent) = port_file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&port_file, addr.port().to_string());
    tracing::info!(
        port = addr.port(),
        "listening for Windows single-instance IPC actions"
    );

    std::thread::Builder::new()
        .name("kaptu-ipc-listener".to_string())
        .spawn(move || {
            for incoming in listener.incoming() {
                match incoming {
                    Ok(stream) => {
                        let app_handle = app.clone();
                        std::thread::spawn(move || handle_ipc_stream(app_handle, stream));
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "Windows IPC accept error");
                    }
                }
            }
        })
        .ok();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn short_test_socket(prefix: &str) -> PathBuf {
        let short = &uuid::Uuid::new_v4().simple().to_string()[..8];
        PathBuf::from("/tmp").join(format!("{prefix}-{short}.sock"))
    }

    #[test]
    fn client_round_trips_action_over_unix_socket() {
        let path = short_test_socket("kaptu-ipc");
        let listener = UnixListener::bind(&path).expect("bind test socket");

        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).expect("read");
            let action: Action = serde_json::from_str(line.trim()).expect("parse action");
            let _ = stream.write_all(b"OK\n");
            action
        });

        let sent = try_send_action_to_path(&path, Action::CaptureAllInOne).expect("send");
        assert!(sent);
        let received = server.join().expect("join");
        assert_eq!(received, Action::CaptureAllInOne);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_socket_returns_false_cleanly() {
        let path = short_test_socket("kaptu-no");
        let sent = try_send_action_to_path(&path, Action::CaptureAllInOne).expect("send");
        assert!(!sent);
    }
}
