use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use kaptu_core::HistoryStore;
use tauri::http::{Request, Response, StatusCode, header::CONTENT_TYPE};

#[derive(Debug, Clone)]
struct StoredFrame {
    mime: &'static str,
    bytes: Vec<u8>,
}

/// In-memory frame store served via the zero-Base64 `kaptu://` custom protocol.
#[derive(Debug, Default, Clone)]
pub struct FrameStore {
    frames: Arc<RwLock<HashMap<String, StoredFrame>>>,
}

impl FrameStore {
    pub fn insert_bmp(&self, key: impl Into<String>, bmp_bytes: Vec<u8>) {
        if let Ok(mut guard) = self.frames.write() {
            guard.insert(
                key.into(),
                StoredFrame {
                    mime: "image/bmp",
                    bytes: bmp_bytes,
                },
            );
        }
    }

    #[allow(dead_code)] // Used by Quick Access / Editor thumbnails in Milestone 2+.
    pub fn insert_png(&self, key: impl Into<String>, png_bytes: Vec<u8>) {
        if let Ok(mut guard) = self.frames.write() {
            guard.insert(
                key.into(),
                StoredFrame {
                    mime: "image/png",
                    bytes: png_bytes,
                },
            );
        }
    }

    pub fn remove(&self, key: &str) {
        if let Ok(mut guard) = self.frames.write() {
            guard.remove(key);
        }
    }

    pub fn get_bytes(&self, key: &str) -> Option<Vec<u8>> {
        self.get(key).map(|frame| frame.bytes)
    }

    fn get(&self, key: &str) -> Option<StoredFrame> {
        self.frames
            .read()
            .ok()
            .and_then(|guard| guard.get(key).cloned())
    }
}

/// Handle `kaptu://frame/{id}` (macOS/Linux) and `http://kaptu.localhost/frame/{id}`
/// (Windows WebView2) requests directly from Rust memory (active overlay/Quick Access)
/// or on-demand from `HistoryStore` (`hist-*`) with zero Base64 IPC.
pub fn handle_kaptu_uri(
    store: &FrameStore,
    history: Option<&HistoryStore>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let uri = request.uri();
    let host = uri.host().unwrap_or_default();
    let path = uri.path().trim_start_matches('/');

    let frame_key = if host == "frame" && !path.is_empty() {
        Some(path)
    } else if let Some(rest) = path.strip_prefix("frame/")
        && !rest.is_empty()
    {
        Some(rest)
    } else {
        None
    };

    if let Some(key) = frame_key {
        if let Some(frame) = store.get(key)
            && let Ok(resp) = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, frame.mime)
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(frame.bytes)
        {
            return resp;
        }

        if let Some(hist) = history
            && let Ok(Some(png_bytes)) = hist.read_png_by_frame_key(key)
            && let Ok(resp) = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, "image/png")
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(png_bytes)
        {
            return resp;
        }
    }

    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(b"kaptu frame not found".to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_store_serves_and_evicts_png_over_custom_protocol() {
        let store = FrameStore::default();
        let sample_png = b"\x89PNG\r\n\x1a\nfake".to_vec();
        store.insert_png("current", sample_png.clone());

        let req = Request::builder()
            .uri("kaptu://frame/current")
            .body(Vec::new())
            .expect("valid test request");
        let resp = handle_kaptu_uri(&store, None, req);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.body(), &sample_png);

        // Windows WebView2 rewrites custom protocols to `http://<scheme>.localhost/<path>`.
        let win_req = Request::builder()
            .uri("http://kaptu.localhost/frame/current")
            .body(Vec::new())
            .expect("valid windows test request");
        let win_resp = handle_kaptu_uri(&store, None, win_req);
        assert_eq!(win_resp.status(), StatusCode::OK);
        assert_eq!(win_resp.body(), &sample_png);

        store.remove("current");
        let missing_req = Request::builder()
            .uri("kaptu://frame/current")
            .body(Vec::new())
            .expect("valid test request");
        let missing_resp = handle_kaptu_uri(&store, None, missing_req);
        assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);
    }
}
