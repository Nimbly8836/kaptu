use std::fs;
use std::process::{Command, Stdio};

use kaptu_core::render::{encode_rgba_to_png, export_png_bytes};
use kaptu_core::{CaptureMode, ExportFormat, ExportSpec, OcrEngineMode, OcrResult};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tracing::info;
use uuid::Uuid;

use crate::commands::AppState;
use crate::gallery;

#[derive(Debug, Clone, Serialize)]
pub struct EditorExportResult {
    pub width: u32,
    pub height: u32,
    pub copied: bool,
    pub saved_path: Option<String>,
}

fn resolve_source_bytes(state: &AppState, frame_key: &str) -> Result<Vec<u8>, String> {
    if let Some(bytes) = state.frames.get_bytes(frame_key) {
        return Ok(bytes);
    }
    if let Some(bytes) = state
        .history
        .read_png_by_frame_key(frame_key)
        .map_err(|err| err.to_string())?
    {
        return Ok(bytes);
    }
    Err(format!("source capture '{frame_key}' not found"))
}

/// Deterministically render the annotation scene & background beautifier in Rust and copy PNG to clipboard.
pub fn export_copy(
    app: &AppHandle,
    frame_key: &str,
    mut spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;
    // Clipboard always receives lossless PNG.
    spec.format = ExportFormat::Png;

    let (w, h, png_bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    state
        .services
        .clipboard
        .write_png(&png_bytes)
        .map_err(|err| err.to_string())?;

    info!(frame_key, w, h, "exported annotated capture to clipboard");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: true,
        saved_path: None,
    })
}

/// Deterministically render in Rust, save PNG/JPEG to `config.general.save_dir`, and record in history.
pub fn export_save(
    app: &AppHandle,
    frame_key: &str,
    spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;

    let (w, h, bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    let config = state
        .config
        .read()
        .map_err(|_| "failed to lock config".to_string())?
        .clone();

    let ext = match spec.format {
        ExportFormat::Png => "png",
        ExportFormat::Jpeg => "jpg",
    };

    fs::create_dir_all(&config.general.save_dir).map_err(|err| err.to_string())?;
    let out_path = config.next_output_path(ext);
    fs::write(&out_path, &bytes).map_err(|err| err.to_string())?;
    let path_str = out_path.to_string_lossy().into_owned();

    // Persist PNG copy in history when PNG exported so edited version shows up in 3×3 Gallery too.
    if spec.format == ExportFormat::Png && config.history.enabled {
        let _ = state.history.push_png(
            w,
            h,
            CaptureMode::Area,
            &bytes,
            false,
            Some(path_str.clone()),
            config.history.max_entries,
        );
        gallery::emit_gallery_update(app);
    }

    info!(frame_key, w, h, path = %path_str, "saved annotated capture");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: false,
        saved_path: Some(path_str),
    })
}

/// Deterministically render in Rust and float the result in a frameless Pin window.
pub fn export_pin(
    app: &AppHandle,
    frame_key: &str,
    mut spec: ExportSpec,
) -> Result<EditorExportResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;
    spec.format = ExportFormat::Png;

    let (w, h, png_bytes) = export_png_bytes(&source, &spec).map_err(|err| err.to_string())?;
    let pin_id = Uuid::new_v4();
    let pin_frame_key = format!("pin-{}", pin_id.simple());
    state.frames.insert_png(pin_frame_key.clone(), png_bytes);

    let label = format!("pin-{}", pin_id.simple());
    let scale = (520.0 / (w.max(1) as f64)).min(1.0);
    let win_w = ((w as f64) * scale).clamp(180.0, 760.0);
    let win_h = ((h as f64) * scale).clamp(120.0, 560.0);

    crate::platform::create_and_show_pin_window(app, &label, &pin_frame_key, win_w, win_h)?;

    info!(frame_key, w, h, "pinned annotated capture");
    Ok(EditorExportResult {
        width: w,
        height: h,
        copied: false,
        saved_path: None,
    })
}

/// Run OCR via either the configured HTTP OCR API (`[ocr] engine = "http_api"`) or the native OS
/// `OcrBackend` (Apple Vision / Windows.Media.Ocr / Linux Tesseract TSV).
pub fn run_ocr_rgba(
    state: &AppState,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<OcrResult, String> {
    let ocr_cfg = state
        .config
        .read()
        .map(|cfg| cfg.ocr.clone())
        .unwrap_or_default();

    if ocr_cfg.engine == OcrEngineMode::HttpApi && !ocr_cfg.api_url.trim().is_empty() {
        let png = encode_rgba_to_png(width, height, rgba).map_err(|err| err.to_string())?;
        return run_http_ocr_png(&png, ocr_cfg.api_url.trim(), ocr_cfg.api_key.trim());
    }

    state
        .services
        .ocr
        .recognize_rgba(width, height, rgba)
        .map_err(|err| err.to_string())
}

fn run_http_ocr_png(png_bytes: &[u8], api_url: &str, api_key: &str) -> Result<OcrResult, String> {
    if !(api_url.starts_with("http://") || api_url.starts_with("https://")) {
        return Err("HTTP OCR API URL must start with http:// or https://".to_string());
    }

    let tmp_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("kaptu-ocr");
    fs::create_dir_all(&tmp_dir).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_dir, fs::Permissions::from_mode(0o700));
    }
    let tmp_png = tmp_dir.join(format!("ocr-{}.png", Uuid::new_v4().simple()));
    fs::write(&tmp_png, png_bytes).map_err(|err| err.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_png, fs::Permissions::from_mode(0o600));
    }

    #[cfg(target_os = "windows")]
    let curl_bin = "curl.exe";
    #[cfg(not(target_os = "windows"))]
    let curl_bin = "curl";

    let mut cmd = Command::new(curl_bin);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.args([
        "-fsSL",
        "--max-time",
        "25",
        "-F",
        &format!("file=@{};type=image/png", tmp_png.display()),
        "-F",
        "return_word_box=true",
    ]);
    if !api_key.is_empty() {
        cmd.args(["-H", &format!("Authorization: Bearer {api_key}")]);
        cmd.args(["-H", &format!("X-API-Key: {api_key}")]);
    }
    cmd.arg(api_url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let output = cmd.output();
    let _ = fs::remove_file(&tmp_png);

    let output = output.map_err(|err| format!("failed to invoke curl for HTTP OCR: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("HTTP OCR endpoint returned exit code {}", output.status)
        } else {
            format!("HTTP OCR request failed: {stderr}")
        });
    }

    let body = String::from_utf8_lossy(&output.stdout);
    kaptu_core::parse_http_ocr_json(&body).map_err(|err| err.to_string())
}

/// Run Live Text OCR on the raw unannotated source frame opened in the Annotation Editor.
pub fn ocr_frame(app: &AppHandle, frame_key: &str) -> Result<OcrResult, String> {
    let state = app.state::<AppState>();
    let source = resolve_source_bytes(&state, frame_key)?;
    let img = image::load_from_memory(&source)
        .map_err(|err| format!("failed to decode frame for OCR: {err}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let res = run_ocr_rgba(&state, w, h, img.as_raw())?;
    info!(
        frame_key,
        w,
        h,
        lines = res.lines.len(),
        chars = res.text.chars().count(),
        "editor Live Text OCR completed"
    );
    Ok(res)
}
