use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::geometry::{LogicalPoint, NormalizedRect};

/// Standard 8-bit RGBA color shared across configuration, annotations, and renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl RgbaColor {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

/// Annotation tools available in Kaptu's vector editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationTool {
    Select,
    Arrow,
    Line,
    Rectangle,
    Ellipse,
    Counter,
    Text,
    Highlighter,
    Freehand,
    Pixelate,
    Blur,
    Crop,
}

/// Editable vector annotation item stored inside [`AnnotationScene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationItem {
    Arrow {
        id: Uuid,
        start: LogicalPoint,
        end: LogicalPoint,
        color: RgbaColor,
        stroke_width: f32,
    },
    Line {
        id: Uuid,
        start: LogicalPoint,
        end: LogicalPoint,
        color: RgbaColor,
        stroke_width: f32,
    },
    Rectangle {
        id: Uuid,
        rect: NormalizedRect,
        stroke_color: RgbaColor,
        fill_color: Option<RgbaColor>,
        stroke_width: f32,
        corner_radius: f32,
    },
    Ellipse {
        id: Uuid,
        rect: NormalizedRect,
        stroke_color: RgbaColor,
        fill_color: Option<RgbaColor>,
        stroke_width: f32,
    },
    Counter {
        id: Uuid,
        center: LogicalPoint,
        number: u32,
        color: RgbaColor,
        radius: f32,
    },
    Text {
        id: Uuid,
        position: LogicalPoint,
        text: String,
        color: RgbaColor,
        background_color: Option<RgbaColor>,
        font_size: f32,
    },
    Highlighter {
        id: Uuid,
        points: Vec<LogicalPoint>,
        color: RgbaColor,
        stroke_width: f32,
    },
    Freehand {
        id: Uuid,
        points: Vec<LogicalPoint>,
        color: RgbaColor,
        stroke_width: f32,
    },
    Pixelate {
        id: Uuid,
        rect: NormalizedRect,
        block_size: u32,
    },
    Blur {
        id: Uuid,
        rect: NormalizedRect,
        radius: f32,
    },
    /// Irreversible 100% opaque solid-color blackout redaction.
    Redact {
        id: Uuid,
        rect: NormalizedRect,
        color: RgbaColor,
    },
}

/// Complete vector editing state for one capture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AnnotationScene {
    pub source_width: u32,
    pub source_height: u32,
    pub crop: Option<NormalizedRect>,
    pub items: Vec<AnnotationItem>,
}

/// Aspect ratio presets for the Background Beautifier tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AspectRatioPreset {
    #[default]
    Auto,
    Ratio16x9,
    Ratio4x3,
    Ratio1x1,
    Ratio3x2,
}

/// Background fill specification for the Beautifier tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackgroundFill {
    Transparent,
    Solid {
        color: RgbaColor,
    },
    LinearGradient {
        angle_deg: f32,
        stops: Vec<GradientStop>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GradientStop {
    /// Position in `0.0..=1.0`.
    pub offset: f32,
    pub color: RgbaColor,
}

/// Background Beautifier parameters shared identically between frontend preview and Rust export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackgroundSpec {
    pub enabled: bool,
    pub preset_id: String,
    pub fill: BackgroundFill,
    pub padding: f32,
    pub inset: f32,
    pub corner_radius: f32,
    pub shadow_blur: f32,
    pub shadow_opacity: f32,
    pub aspect_ratio: AspectRatioPreset,
}

impl Default for BackgroundSpec {
    fn default() -> Self {
        Self {
            enabled: false,
            preset_id: "midnight-aurora".to_string(),
            fill: BackgroundFill::LinearGradient {
                angle_deg: 135.0,
                stops: vec![
                    GradientStop {
                        offset: 0.0,
                        color: RgbaColor::rgb(26, 31, 58),
                    },
                    GradientStop {
                        offset: 0.5,
                        color: RgbaColor::rgb(46, 39, 86),
                    },
                    GradientStop {
                        offset: 1.0,
                        color: RgbaColor::rgb(20, 74, 92),
                    },
                ],
            },
            padding: 64.0,
            inset: 0.0,
            corner_radius: 14.0,
            shadow_blur: 32.0,
            shadow_opacity: 0.42,
            aspect_ratio: AspectRatioPreset::Auto,
        }
    }
}

/// Output image format for Rust export pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    #[default]
    Png,
    Jpeg,
}

/// Authoritative export specification passed from frontend to Rust (`kaptu-core::render`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportSpec {
    pub scene: AnnotationScene,
    pub background: BackgroundSpec,
    pub format: ExportFormat,
    /// JPEG quality `1..=100` (ignored for PNG).
    pub jpeg_quality: u8,
    /// Output multiplier (`1.0` = native capture resolution).
    pub scale: f32,
}

impl Default for ExportSpec {
    fn default() -> Self {
        Self {
            scene: AnnotationScene::default(),
            background: BackgroundSpec::default(),
            format: ExportFormat::Png,
            jpeg_quality: 92,
            scale: 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotation_scene_round_trips_json() {
        let scene = AnnotationScene {
            source_width: 1280,
            source_height: 720,
            crop: None,
            items: vec![
                AnnotationItem::Arrow {
                    id: Uuid::new_v4(),
                    start: LogicalPoint { x: 10.0, y: 20.0 },
                    end: LogicalPoint { x: 120.0, y: 90.0 },
                    color: RgbaColor::rgb(255, 82, 82),
                    stroke_width: 3.0,
                },
                AnnotationItem::Counter {
                    id: Uuid::new_v4(),
                    center: LogicalPoint { x: 200.0, y: 140.0 },
                    number: 1,
                    color: RgbaColor::rgb(59, 130, 246),
                    radius: 16.0,
                },
            ],
        };

        let json = serde_json::to_string(&scene).unwrap();
        let decoded: AnnotationScene = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, scene);
    }
}
