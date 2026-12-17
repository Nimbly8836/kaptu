use std::path::PathBuf;

use kaptu_core::Action;
use tauri::AppHandle;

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

/// Attempt to forward an [`Action`] to an already-running Kaptu resident daemon.
///
/// Returns `Ok(true)` if the running daemon accepted the action (caller should exit immediately),
/// or `Ok(false)` if no daemon is listening yet.
#[cfg(unix)]
pub fn try_send_action_to_path(path: &std::path::Path, action: Action) -> Result<bool, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = match UnixStream::connect(path) {
        Ok(s) => s,
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Ok(false);
        }
        Err(err) => {
            return Err(format!(
                "failed to connect to Kaptu IPC socket {}: {err}",
                path.display()
            ));
        }
    };

    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let payload = serde_json::to_string(&action).map_err(|err| err.to_string())?;
    stream
        .write_all(format!("{payload}\n").as_bytes())
        .map_err(|err| format!("failed to write action to Kaptu IPC: {err}"))?;

    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    let _ = reader.read_line(&mut reply);
    Ok(true)
}

#[cfg(unix)]
pub fn try_send_action_to_running_instance(action: Action) -> Result<bool, String> {
    try_send_action_to_path(&socket_path(), action)
}

#[cfg(not(unix))]
pub fn try_send_action_to_running_instance(_action: Action) -> Result<bool, String> {
    Ok(false)
}

/// Start listening on the local IPC socket so `kaptu capture` wakes the resident daemon in <2ms.
#[cfg(unix)]
pub fn spawn_ipc_listener(app: AppHandle) {
    use std::io::{BufRead, BufReader, Write};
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
                let mut stream = match incoming {
                    Ok(s) => s,
                    Err(err) => {
                        tracing::warn!(error = %err, "IPC accept error");
                        continue;
                    }
                };

                let mut line = String::new();
                let read_ok = BufReader::new(&stream).read_line(&mut line).is_ok();
                if !read_ok || line.trim().is_empty() {
                    continue;
                }

                match serde_json::from_str::<Action>(line.trim()) {
                    Ok(action) => {
                        let app_handle = app.clone();
                        // Reply immediately so CLI exits without waiting for overlay close.
                        let _ = stream.write_all(b"OK\n");
                        std::thread::spawn(move || {
                            if let Err(err) =
                                crate::capture_flow::handle_action(&app_handle, action)
                            {
                                tracing::error!(?action, error = %err, "IPC action failed");
                            }
                        });
                    }
                    Err(err) => {
                        tracing::warn!(raw = %line.trim(), error = %err, "invalid IPC action JSON");
                        let _ = stream.write_all(b"ERR invalid action\n");
                    }
                }
            }
        })
        .ok();
}

#[cfg(not(unix))]
pub fn spawn_ipc_listener(_app: AppHandle) {}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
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
