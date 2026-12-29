use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Arc, RwLock};

use kaptu_core::HistoryStore;
use tauri::http::{
    Request, Response, StatusCode,
    header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE},
};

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

fn parse_byte_range(header_val: &str, total_len: u64) -> Option<(u64, u64)> {
    if total_len == 0 {
        return None;
    }
    let spec = header_val.trim().strip_prefix("bytes=")?;
    let first_range = spec.split(',').next()?.trim();
    let (start_s, end_s) = first_range.split_once('-')?;

    if start_s.is_empty() {
        let suffix_len = end_s.trim().parse::<u64>().ok()?;
        if suffix_len == 0 {
            return None;
        }
        let start = total_len.saturating_sub(suffix_len);
        return Some((start, total_len - 1));
    }

    let start = start_s.trim().parse::<u64>().ok()?;
    if start >= total_len {
        return None;
    }
    let end = if end_s.trim().is_empty() {
        // Serve up to 2 MiB chunks per open-ended range request so video scrubbing stays snappy.
        (start.saturating_add(2 * 1024 * 1024 - 1)).min(total_len - 1)
    } else {
        end_s.trim().parse::<u64>().ok()?.min(total_len - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn serve_media_file(
    path: &std::path::Path,
    mime: &'static str,
    range_header: Option<&str>,
) -> Option<Response<Vec<u8>>> {
    let mut file = File::open(path).ok()?;
    let total_len = file.metadata().ok()?.len();

    if let Some(raw_range) = range_header {
        let Some((start, end)) = parse_byte_range(raw_range, total_len) else {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(CONTENT_RANGE, format!("bytes */{total_len}"))
                .header("Access-Control-Allow-Origin", "*")
                .body(Vec::new())
                .ok();
        };
        let chunk_len = (end - start + 1) as usize;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = vec![0u8; chunk_len];
        file.read_exact(&mut buf).ok()?;
        return Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(CONTENT_TYPE, mime)
            .header(ACCEPT_RANGES, "bytes")
            .header(CONTENT_RANGE, format!("bytes {start}-{end}/{total_len}"))
            .header(CONTENT_LENGTH, chunk_len.to_string())
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "no-store")
            .body(buf)
            .ok();
    }

    let mut buf = Vec::with_capacity(total_len as usize);
    file.read_to_end(&mut buf).ok()?;
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, mime)
        .header(ACCEPT_RANGES, "bytes")
        .header(CONTENT_LENGTH, buf.len().to_string())
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
        .body(buf)
        .ok()
}

/// Handle `kaptu://frame/{id}` / `kaptu://media/{id}` (macOS/Linux) and
/// `http://kaptu.localhost/frame/{id}` / `http://kaptu.localhost/media/{id}` (Windows WebView2)
/// requests directly from Rust memory or `HistoryStore` with zero Base64 IPC.
pub fn handle_kaptu_uri(
    store: &FrameStore,
    history: Option<&HistoryStore>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let uri = request.uri();
    let host = uri.host().unwrap_or_default();
    let path = uri.path().trim_start_matches('/');
    let range_header = request
        .headers()
        .get(RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);

    let media_key = if host == "media" && !path.is_empty() {
        Some(path)
    } else if let Some(rest) = path.strip_prefix("media/")
        && !rest.is_empty()
    {
        Some(rest)
    } else {
        None
    };

    if let Some(key) = media_key
        && let Some(hist) = history
        && let Some((media_path, mime)) = hist.media_file_by_frame_key(key)
        && let Some(resp) = serve_media_file(&media_path, mime, range_header.as_deref())
    {
        return resp;
    }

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

    #[test]
    fn media_protocol_streams_mp4_with_http_byte_ranges() {
        let dir = std::env::temp_dir().join(format!("kaptu-proto-{}", uuid::Uuid::new_v4()));
        let hist = HistoryStore::open_at(dir.clone()).unwrap();
        let mp4_path = dir.join("clip.mp4");
        let payload = b"0123456789abcdefMP4DATA".to_vec();
        std::fs::write(&mp4_path, &payload).unwrap();
        let rec = hist
            .push_recording(
                640,
                360,
                kaptu_core::HistoryMediaType::Video,
                3200,
                mp4_path.to_string_lossy().into_owned(),
                b"\x89PNG\r\n\x1a\nposter",
                true,
                20,
            )
            .unwrap();

        let store = FrameStore::default();
        let range_req = Request::builder()
            .uri(format!("kaptu://media/{}", rec.frame_key))
            .header(RANGE, "bytes=4-9")
            .body(Vec::new())
            .unwrap();
        let resp = handle_kaptu_uri(&store, Some(&hist), range_req);
        assert_eq!(resp.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(resp.body(), b"456789");
        assert_eq!(
            resp.headers().get(CONTENT_RANGE).unwrap().to_str().unwrap(),
            format!("bytes 4-9/{}", payload.len())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
