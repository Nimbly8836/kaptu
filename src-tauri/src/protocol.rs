use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use kaptu_core::HistoryStore;
use tauri::http::{
    Request, Response, StatusCode,
    header::{ACCEPT_RANGES, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE},
};
use uuid::Uuid;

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

    pub fn insert_jpeg(&self, key: impl Into<String>, jpeg_bytes: Vec<u8>) {
        if let Ok(mut guard) = self.frames.write() {
            guard.insert(
                key.into(),
                StoredFrame {
                    mime: "image/jpeg",
                    bytes: jpeg_bytes,
                },
            );
        }
    }

    pub fn remove(&self, key: &str) {
        if let Ok(mut guard) = self.frames.write() {
            guard.remove(key);
            guard.remove(&format!("thumb:{key}"));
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

fn parse_byte_range(
    header_val: &str,
    total_len: u64,
    max_open_ended_chunk: Option<u64>,
) -> Option<(u64, u64)> {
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
        match max_open_ended_chunk {
            Some(cap) => start
                .saturating_add(cap.saturating_sub(1))
                .min(total_len - 1),
            None => total_len - 1,
        }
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
        let Some((start, end)) = parse_byte_range(raw_range, total_len, Some(4 * 1024 * 1024))
        else {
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

    // Lightweight preview thumbnails (`kaptu://thumb/{key}` -> max 480×540 JPEG) for
    // 3×3 Gallery grid cards & Quick Access corner cards so WebViews never decode 33 MB 4K bitmaps.
    let thumb_key = if host == "thumb" && !path.is_empty() {
        Some(path)
    } else if let Some(rest) = path.strip_prefix("thumb/")
        && !rest.is_empty()
    {
        Some(rest)
    } else {
        None
    };

    if let Some(key) = thumb_key {
        let cache_key = format!("thumb:{key}");
        if let Some(cached) = store.get(&cache_key)
            && let Ok(resp) = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, cached.mime)
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(cached.bytes)
        {
            return resp;
        }

        if let Some(hist) = history
            && let Ok(Some((thumb_bytes, mime))) = hist.read_or_generate_thumb_by_frame_key(key)
            && let Ok(resp) = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, mime)
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(thumb_bytes)
        {
            return resp;
        }

        if let Some(full) = store.get(key) {
            if let Some((thumb_bytes, mime)) =
                kaptu_core::history::encode_preview_thumbnail(&full.bytes, 480, 360)
            {
                if mime == "image/jpeg" {
                    store.insert_jpeg(cache_key, thumb_bytes.clone());
                } else {
                    store.insert_png(cache_key, thumb_bytes.clone());
                }
                if let Ok(resp) = Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, mime)
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "no-store")
                    .body(thumb_bytes)
                {
                    return resp;
                }
            }
            if let Ok(resp) = Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, full.mime)
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(full.bytes)
            {
                return resp;
            }
        }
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

fn handle_media_http_conn(mut stream: TcpStream, history: &HistoryStore, expected_token: &str) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    // Do not set a short write timeout: when the user pauses a video, the media pipeline applies
    // TCP backpressure until playback resumes; closing early would abort the stream mid-video.
    let _ = stream.set_write_timeout(None);

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).is_err() || req_line.trim().is_empty() {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }

    let mut range_header: Option<String> = None;
    loop {
        let mut hdr = String::new();
        match reader.read_line(&mut hdr) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = hdr.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':')
                    && k.trim().eq_ignore_ascii_case("range")
                {
                    range_header = Some(v.trim().to_string());
                }
            }
        }
    }

    let path_only = raw_target.split('?').next().unwrap_or("");
    let Some(rest) = path_only.strip_prefix("/media/") else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let Some((token, key)) = rest.split_once('/') else {
        let _ = stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    if token != expected_token || key.is_empty() {
        let _ = stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }

    let Some((media_path, mime)) = history.media_file_by_frame_key(key) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };

    let Ok(mut file) = File::open(&media_path) else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let Ok(meta) = file.metadata() else {
        let _ = stream.write_all(
            b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    };
    let total_len = meta.len();

    let (status_line, start, end) = if let Some(ref raw_range) = range_header {
        // Per RFC 9110 §14.1.2, open-ended `Range: bytes=start-` MUST stream all the way to EOF
        // (truncating open-ended ranges causes GStreamer/WebKitGTK to emit EOS mid-video!).
        let Some((s, e)) = parse_byte_range(raw_range, total_len, None) else {
            let hdr = format!(
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total_len}\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(hdr.as_bytes());
            return;
        };
        ("HTTP/1.1 206 Partial Content", s, e)
    } else if total_len == 0 {
        ("HTTP/1.1 200 OK", 0, 0)
    } else {
        ("HTTP/1.1 200 OK", 0, total_len - 1)
    };

    let content_len = if total_len == 0 { 0 } else { end - start + 1 };
    let mut headers = format!(
        "{status_line}\r\nContent-Type: {mime}\r\nAccept-Ranges: bytes\r\nContent-Length: {content_len}\r\nAccess-Control-Allow-Origin: *\r\nCache-Control: no-store\r\nConnection: close\r\n"
    );
    if range_header.is_some() {
        headers.push_str(&format!(
            "Content-Range: bytes {start}-{end}/{total_len}\r\n"
        ));
    }
    headers.push_str("\r\n");
    if stream.write_all(headers.as_bytes()).is_err() || method == "HEAD" || content_len == 0 {
        return;
    }

    if file.seek(SeekFrom::Start(start)).is_err() {
        return;
    }
    let mut remaining = content_len;
    let mut chunk = [0u8; 64 * 1024];
    while remaining > 0 {
        let to_read = (remaining as usize).min(chunk.len());
        match file.read(&mut chunk[..to_read]) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if stream.write_all(&chunk[..n]).is_err() {
                    break;
                }
                remaining -= n as u64;
            }
        }
    }
}

/// Start a lightweight localhost-only HTTP/1.1 media streaming server (`http://127.0.0.1:<port>/media/<token>`)
/// with full HTTP `Range` (`206 Partial Content`) support so `<video>` elements work reliably in
/// Linux WebKitGTK (GStreamer `souphttpsrc` does not support custom URI schemes), macOS WKWebView,
/// and Windows WebView2.
pub fn spawn_media_http_server(history: Arc<HistoryStore>) -> Option<String> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let token = Uuid::new_v4().simple().to_string();
    let base_url = format!("http://127.0.0.1:{port}/media/{token}");

    let token_bg = token.clone();
    std::thread::Builder::new()
        .name("kaptu-media-http".to_string())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let hist = history.clone();
                let tok = token_bg.clone();
                std::thread::spawn(move || handle_media_http_conn(stream, &hist, &tok));
            }
        })
        .ok()?;

    Some(base_url)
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

    #[test]
    fn media_http_server_streams_range_and_rejects_bad_token() {
        let dir = std::env::temp_dir().join(format!("kaptu-http-media-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let history = Arc::new(HistoryStore::open_at(dir.clone()).unwrap());
        let mp4_path = dir.join("clip.mp4");
        std::fs::write(&mp4_path, b"0123456789ABCDEF").unwrap();
        let rec = history
            .push_recording(
                640,
                360,
                kaptu_core::HistoryMediaType::Video,
                1500,
                mp4_path.to_string_lossy().into_owned(),
                b"\x89PNG\r\n\x1a\n",
                true,
                10,
            )
            .unwrap();

        let base = spawn_media_http_server(history.clone()).expect("bind loopback media server");
        let rest = base.strip_prefix("http://").unwrap();
        let (addr, prefix) = rest.split_once('/').unwrap();

        // 1. Valid token + Range request -> 206 Partial Content
        let mut s = TcpStream::connect(addr).unwrap();
        let req = format!(
            "GET /{prefix}/{} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=2-7\r\n\r\n",
            rec.frame_key
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).unwrap();
        let text = String::from_utf8_lossy(&out);
        assert!(text.starts_with("HTTP/1.1 206 Partial Content"));
        assert!(text.contains("Content-Range: bytes 2-7/16"));
        assert!(text.ends_with("234567"));

        // 2. Wrong token -> 403 Forbidden
        let mut s2 = TcpStream::connect(addr).unwrap();
        let bad_req = format!(
            "GET /media/badtoken/{} HTTP/1.1\r\nHost: {addr}\r\n\r\n",
            rec.frame_key
        );
        s2.write_all(bad_req.as_bytes()).unwrap();
        let mut out2 = Vec::new();
        s2.read_to_end(&mut out2).unwrap();
        assert!(String::from_utf8_lossy(&out2).starts_with("HTTP/1.1 403 Forbidden"));

        // 3. Open-ended `Range: bytes=44-` on a >3 MiB file must stream all the way to EOF!
        let big_path = dir.join("big.mp4");
        let big_len = 3 * 1024 * 1024 + 123;
        std::fs::write(&big_path, vec![0xABu8; big_len]).unwrap();
        let big_rec = history
            .push_recording(
                1280,
                720,
                kaptu_core::HistoryMediaType::Video,
                9000,
                big_path.to_string_lossy().into_owned(),
                b"\x89PNG\r\n\x1a\n",
                true,
                10,
            )
            .unwrap();
        let mut s3 = TcpStream::connect(addr).unwrap();
        let open_req = format!(
            "GET /{prefix}/{} HTTP/1.1\r\nHost: {addr}\r\nRange: bytes=44-\r\n\r\n",
            big_rec.frame_key
        );
        s3.write_all(open_req.as_bytes()).unwrap();
        let mut out3 = Vec::new();
        s3.read_to_end(&mut out3).unwrap();
        let expected_hdr = format!("Content-Range: bytes 44-{}/{big_len}", big_len - 1);
        let hdr_end = out3
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP header separator");
        let hdr_str = std::str::from_utf8(&out3[..hdr_end]).unwrap();
        assert!(hdr_str.starts_with("HTTP/1.1 206 Partial Content"));
        assert!(hdr_str.contains(&expected_hdr));
        assert_eq!(out3.len() - (hdr_end + 4), big_len - 44);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
