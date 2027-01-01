use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::scene::{BackgroundSpec, RgbaColor};
use crate::{KaptuError, Result};

/// Corner where the Quick Access floating preview stack appears.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScreenCorner {
    TopLeft,
    #[default]
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Which keystrokes are visualized in the screen recording HUD overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeystrokeDisplayMode {
    /// Display every key press (typing + shortcuts).
    AllKeys,
    /// Display only shortcut combinations (with Ctrl / Alt / Shift / Super) and special command keys.
    #[default]
    ShortcutsOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub save_dir: PathBuf,
    pub filename_template: String,
    pub auto_copy: bool,
    pub auto_save: bool,
    pub freeze_screen: bool,
    pub show_quick_access: bool,
    pub quick_access_corner: ScreenCorner,
    /// Horizontal offset from the anchored screen edge in logical pixels.
    pub quick_access_margin_x: i32,
    /// Vertical offset from the anchored screen edge in logical pixels.
    pub quick_access_margin_y: i32,
    /// Keep the Quick Access card pinned always-on-top of other windows.
    pub quick_access_always_on_top: bool,
    /// `0` disables automatic dismissal.
    pub quick_access_auto_dismiss_secs: u32,
    pub capture_delay_secs: u32,
    /// Choose whether recording HUD shows all typed keys or shortcut combos only.
    pub recording_keystroke_mode: KeystrokeDisplayMode,
    /// Show a soft cursor spotlight halo & active drag ring during screen recording.
    pub recording_cursor_halo: bool,
    /// Seconds of inactivity after which the hidden capture overlay WebView is destroyed
    /// to reclaim WebKitWebProcess memory (`0` keeps it permanently pre-warmed).
    pub overlay_idle_reap_secs: u32,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        let save_dir = dirs::picture_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Kaptu");
        Self {
            save_dir,
            filename_template: "Kaptu_%Y-%m-%d_%H-%M-%S".to_string(),
            auto_copy: true,
            auto_save: false,
            freeze_screen: false,
            show_quick_access: true,
            quick_access_corner: ScreenCorner::TopRight,
            quick_access_margin_x: 36,
            quick_access_margin_y: 52,
            quick_access_always_on_top: true,
            quick_access_auto_dismiss_secs: 0,
            capture_delay_secs: 0,
            recording_keystroke_mode: KeystrokeDisplayMode::ShortcutsOnly,
            recording_cursor_halo: false,
            overlay_idle_reap_secs: 300,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnnotationDefaults {
    pub color: RgbaColor,
    pub stroke_width: f32,
    pub font_size: f32,
    pub counter_start: u32,
    pub blur_radius: f32,
    pub pixelate_block_size: u32,
}

impl Default for AnnotationDefaults {
    fn default() -> Self {
        Self {
            color: RgbaColor::rgb(244, 63, 94),
            stroke_width: 6.0,
            font_size: 26.0,
            counter_start: 1,
            blur_radius: 14.0,
            pixelate_block_size: 14,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryConfig {
    pub enabled: bool,
    pub max_entries: usize,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: 50,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutConfig {
    /// Enable built-in native global hotkeys on macOS & Windows (ignored on Linux/Wayland).
    pub enabled: bool,
    pub capture_all_in_one: String,
    pub capture_area: String,
    pub capture_window: String,
    pub capture_fullscreen: String,
    pub capture_scrolling: String,
    pub capture_record: String,
    pub capture_ocr: String,
    pub open_history: String,
    pub pin_clipboard: String,
}

impl Default for ShortcutConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            // Conflict-free 3-OS defaults (left-hand single-handed capture + two-handed gallery;
            // avoids macOS ⌘⇧3/4/5, Windows Win+Shift+S, Omarchy Super+Shift+S, Save As & Replace).
            capture_all_in_one: "Alt+Shift+S".to_string(),
            capture_area: String::new(),
            capture_window: String::new(),
            capture_fullscreen: String::new(),
            capture_scrolling: String::new(),
            capture_record: String::new(),
            capture_ocr: String::new(),
            open_history: "Alt+Shift+H".to_string(),
            pin_clipboard: String::new(),
        }
    }
}

impl ShortcutConfig {
    /// Return all configurable shortcut slots paired with their unified [`crate::Action`].
    pub fn bindings(&self) -> Vec<(&'static str, crate::Action, &str)> {
        vec![
            (
                "capture_all_in_one",
                crate::Action::CaptureAllInOne,
                self.capture_all_in_one.as_str(),
            ),
            (
                "capture_area",
                crate::Action::CaptureArea,
                self.capture_area.as_str(),
            ),
            (
                "capture_window",
                crate::Action::CaptureWindow,
                self.capture_window.as_str(),
            ),
            (
                "capture_fullscreen",
                crate::Action::CaptureFullscreen,
                self.capture_fullscreen.as_str(),
            ),
            (
                "capture_scrolling",
                crate::Action::CaptureScrolling,
                self.capture_scrolling.as_str(),
            ),
            (
                "capture_record",
                crate::Action::CaptureRecord,
                self.capture_record.as_str(),
            ),
            (
                "capture_ocr",
                crate::Action::CaptureOcr,
                self.capture_ocr.as_str(),
            ),
            (
                "open_history",
                crate::Action::OpenHistory,
                self.open_history.as_str(),
            ),
            (
                "pin_clipboard",
                crate::Action::PinClipboard,
                self.pin_clipboard.as_str(),
            ),
        ]
    }
}

/// OCR engine selection stored in `config.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OcrEngineMode {
    /// Use the built-in OS OCR backend (Apple Vision / Windows.Media.Ocr / Linux Tesseract).
    #[default]
    Auto,
    /// Send PNG to a user-configured local or LAN HTTP OCR service (e.g. PaddleOCR / PP-OCR).
    HttpApi,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OcrConfig {
    pub engine: OcrEngineMode,
    /// Optional HTTP OCR endpoint URL when `engine = "http_api"`.
    pub api_url: String,
    /// Optional Bearer / API key header for the HTTP OCR endpoint.
    pub api_key: String,
}

impl Default for OcrConfig {
    fn default() -> Self {
        Self {
            engine: OcrEngineMode::Auto,
            api_url: String::new(),
            api_key: String::new(),
        }
    }
}

/// Declarative, dotfiles-friendly `config.toml` shared identically across all OSes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KaptuConfig {
    pub general: GeneralConfig,
    pub annotation: AnnotationDefaults,
    pub background: BackgroundSpec,
    pub history: HistoryConfig,
    pub shortcuts: ShortcutConfig,
    pub ocr: OcrConfig,
}

impl KaptuConfig {
    /// Resolve the canonical `config.toml` path (`KAPTU_CONFIG` overrides the OS default).
    pub fn default_path() -> PathBuf {
        if let Ok(explicit) = std::env::var("KAPTU_CONFIG") {
            let trimmed = explicit.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("kaptu")
            .join("config.toml")
    }

    /// Load `KaptuConfig` from `path`, returning defaults if the file does not exist yet.
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        toml::from_str(&raw).map_err(|err| KaptuError::Config {
            path: path.to_path_buf(),
            message: err.to_string(),
        })
    }

    /// Load from [`KaptuConfig::default_path`].
    pub fn load_default() -> Result<Self> {
        Self::load_from(&Self::default_path())
    }

    /// Persist `KaptuConfig` to `path` as pretty-formatted TOML, creating parent dirs if needed.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self).map_err(|err| KaptuError::Config {
            path: path.to_path_buf(),
            message: err.to_string(),
        })?;
        fs::write(path, serialized)?;
        Ok(())
    }

    /// Save to [`KaptuConfig::default_path`].
    pub fn save_default(&self) -> Result<()> {
        self.save_to(&Self::default_path())
    }

    /// Resolve a collision-free output image path in `general.save_dir`.
    pub fn next_output_path(&self, ext: &str) -> PathBuf {
        let now = chrono::Local::now();
        let stem = now.format(&self.general.filename_template).to_string();
        let clean_ext = ext.trim_start_matches('.');
        let base = self.general.save_dir.join(format!("{stem}.{clean_ext}"));
        if !base.exists() {
            return base;
        }
        for idx in 1u32..10_000 {
            let candidate = self
                .general
                .save_dir
                .join(format!("{stem}_{idx}.{clean_ext}"));
            if !candidate.exists() {
                return candidate;
            }
        }
        self.general
            .save_dir
            .join(format!("{stem}_{}.{clean_ext}", uuid::Uuid::new_v4()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trips_toml() {
        let cfg = KaptuConfig::default();
        let serialized = toml::to_string_pretty(&cfg).unwrap();
        let decoded: KaptuConfig = toml::from_str(&serialized).unwrap();
        assert_eq!(decoded, cfg);
    }

    #[test]
    fn partial_toml_falls_back_to_defaults() {
        let partial = r#"
[general]
auto_save = true
capture_delay_secs = 3
"#;
        let decoded: KaptuConfig = toml::from_str(partial).unwrap();
        assert!(decoded.general.auto_save);
        assert_eq!(decoded.general.capture_delay_secs, 3);
        assert!(decoded.general.auto_copy);
        assert_eq!(decoded.history.max_entries, 50);
    }

    #[test]
    fn save_and_load_from_temp_file() {
        let path = std::env::temp_dir().join(format!("kaptu-config-{}.toml", uuid::Uuid::new_v4()));
        let mut cfg = KaptuConfig::default();
        cfg.general.auto_save = true;
        cfg.history.max_entries = 120;

        cfg.save_to(&path).unwrap();
        let loaded = KaptuConfig::load_from(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert_eq!(loaded, cfg);
    }
}
