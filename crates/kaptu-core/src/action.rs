use serde::{Deserialize, Serialize};

/// Unified action bus enum.
///
/// Every external entry point (CLI single-instance IPC on Omarchy/Hyprland,
/// global shortcuts on macOS/Windows, tray menu, internal UI buttons) dispatches
/// into this single command enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    CaptureAllInOne,
    CaptureArea,
    CaptureWindow,
    CaptureFullscreen,
    CaptureScrolling,
    CaptureRecord,
    CaptureOcr,
    RepeatLastCapture,
    PinClipboard,
    OpenHistory,
    OpenSettings,
}

impl Action {
    /// Parse a CLI subcommand token into an [`Action`].
    pub fn from_cli_subcommand(cmd: &str) -> Option<Self> {
        match cmd {
            "capture" | "all-in-one" => Some(Self::CaptureAllInOne),
            "area" => Some(Self::CaptureArea),
            "window" => Some(Self::CaptureWindow),
            "fullscreen" => Some(Self::CaptureFullscreen),
            "scroll" | "scrolling" => Some(Self::CaptureScrolling),
            "record" | "rec" => Some(Self::CaptureRecord),
            "ocr" | "text" => Some(Self::CaptureOcr),
            "repeat" => Some(Self::RepeatLastCapture),
            "pin" => Some(Self::PinClipboard),
            "history" => Some(Self::OpenHistory),
            "settings" => Some(Self::OpenSettings),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_serializes_as_snake_case_tagged_json() {
        let json = serde_json::to_string(&Action::CaptureAllInOne).unwrap();
        assert_eq!(json, r#"{"type":"capture_all_in_one"}"#);

        let parsed: Action = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, Action::CaptureAllInOne);
    }

    #[test]
    fn cli_subcommand_mapping_covers_core_triggers() {
        assert_eq!(
            Action::from_cli_subcommand("capture"),
            Some(Action::CaptureAllInOne)
        );
        assert_eq!(Action::from_cli_subcommand("ocr"), Some(Action::CaptureOcr));
        assert_eq!(
            Action::from_cli_subcommand("pin"),
            Some(Action::PinClipboard)
        );
        assert_eq!(Action::from_cli_subcommand("unknown"), None);
    }
}
