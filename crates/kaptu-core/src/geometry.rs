use serde::{Deserialize, Serialize};

use crate::{KaptuError, Result};

/// A 2D point in unified logical desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct LogicalPoint {
    pub x: f64,
    pub y: f64,
}

/// A 2D size in unified logical desktop coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct LogicalSize {
    pub width: f64,
    pub height: f64,
}

/// Normalized logical rectangle used everywhere across frontend and core state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct NormalizedRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Integer pixel rectangle in a captured physical frame buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct PhysicalRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl NormalizedRect {
    /// Construct a normalized rectangle from two arbitrary drag points.
    pub fn from_points(a: LogicalPoint, b: LogicalPoint) -> Self {
        let x = a.x.min(b.x);
        let y = a.y.min(b.y);
        let width = (a.x - b.x).abs();
        let height = (a.y - b.y).abs();
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn is_empty(&self) -> bool {
        self.width <= 0.0 || self.height <= 0.0
    }

    pub fn contains_point(&self, point: LogicalPoint) -> bool {
        point.x >= self.x
            && point.x <= self.right()
            && point.y >= self.y
            && point.y <= self.bottom()
    }

    /// Compute the overlapping rectangle with `bounds`, returning `None` if disjoint.
    pub fn intersect(&self, bounds: NormalizedRect) -> Option<NormalizedRect> {
        let x0 = self.x.max(bounds.x);
        let y0 = self.y.max(bounds.y);
        let x1 = self.right().min(bounds.right());
        let y1 = self.bottom().min(bounds.bottom());
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some(NormalizedRect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            })
        }
    }

    /// Convert a global logical rectangle into a clamped physical pixel rectangle
    /// relative to a specific display frame.
    pub fn to_physical_in_display(&self, display: &DisplayFrameMeta) -> Option<PhysicalRect> {
        let display_bounds = display.logical_rect();
        let clipped = self.intersect(display_bounds)?;

        let rel_x = clipped.x - display.logical_x;
        let rel_y = clipped.y - display.logical_y;

        // Compute independent X/Y scale ratios so fractional HiDPI displays (e.g. macOS scaled
        // Retina or Linux 1.25x/1.5x) never drift by 1px near the bottom/right edges.
        let fallback_scale = display.scale_factor.max(0.1);
        let scale_x = if display.logical_width > 0.0 && display.physical_width > 0 {
            (display.physical_width as f64 / display.logical_width).max(0.1)
        } else {
            fallback_scale
        };
        let scale_y = if display.logical_height > 0.0 && display.physical_height > 0 {
            (display.physical_height as f64 / display.logical_height).max(0.1)
        } else {
            fallback_scale
        };

        let x0 = (rel_x * scale_x).floor().max(0.0) as u32;
        let y0 = (rel_y * scale_y).floor().max(0.0) as u32;
        let x1 = ((rel_x + clipped.width) * scale_x)
            .round()
            .clamp(0.0, display.physical_width as f64) as u32;
        let y1 = ((rel_y + clipped.height) * scale_y)
            .round()
            .clamp(0.0, display.physical_height as f64) as u32;

        if x1 <= x0 || y1 <= y0 {
            return None;
        }

        Some(PhysicalRect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        })
    }
}

/// Normalized metadata for a single display's captured frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayFrameMeta {
    pub id: String,
    pub name: String,
    pub logical_x: f64,
    pub logical_y: f64,
    pub logical_width: f64,
    pub logical_height: f64,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale_factor: f64,
    pub is_primary: bool,
}

impl DisplayFrameMeta {
    pub fn logical_rect(&self) -> NormalizedRect {
        NormalizedRect {
            x: self.logical_x,
            y: self.logical_y,
            width: self.logical_width,
            height: self.logical_height,
        }
    }
}

/// Raw RGBA8 pixel frame captured from a display.
#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub meta: DisplayFrameMeta,
    /// Tightly packed RGBA8 pixels (`physical_width * physical_height * 4` bytes).
    pub rgba: Vec<u8>,
}

impl CapturedFrame {
    pub fn new(meta: DisplayFrameMeta, rgba: Vec<u8>) -> Result<Self> {
        let expected = (meta.physical_width as usize)
            .saturating_mul(meta.physical_height as usize)
            .saturating_mul(4);
        if rgba.len() != expected {
            return Err(KaptuError::InvalidGeometry(format!(
                "RGBA buffer length mismatch: expected {expected} bytes for {}x{}, got {}",
                meta.physical_width,
                meta.physical_height,
                rgba.len()
            )));
        }
        Ok(Self { meta, rgba })
    }

    /// Crop a logical rectangle out of this display frame into a tightly packed RGBA8 buffer.
    pub fn crop_logical(&self, selection: NormalizedRect) -> Result<(PhysicalRect, Vec<u8>)> {
        let rect = selection
            .to_physical_in_display(&self.meta)
            .ok_or_else(|| {
                KaptuError::InvalidGeometry(
                    "selection does not intersect display frame".to_string(),
                )
            })?;
        let cropped = self.crop_physical(rect)?;
        Ok((rect, cropped))
    }

    /// Crop an explicit physical pixel rectangle out of this display frame.
    pub fn crop_physical(&self, rect: PhysicalRect) -> Result<Vec<u8>> {
        if rect.width == 0 || rect.height == 0 {
            return Err(KaptuError::InvalidGeometry(
                "crop rectangle cannot be empty".to_string(),
            ));
        }
        if rect.x + rect.width > self.meta.physical_width
            || rect.y + rect.height > self.meta.physical_height
        {
            return Err(KaptuError::InvalidGeometry(format!(
                "crop rect {:?} exceeds frame bounds {}x{}",
                rect, self.meta.physical_width, self.meta.physical_height
            )));
        }

        let src_stride = (self.meta.physical_width as usize) * 4;
        let dst_stride = (rect.width as usize) * 4;
        let mut out = vec![0u8; dst_stride * (rect.height as usize)];

        for row in 0..(rect.height as usize) {
            let src_offset = ((rect.y as usize) + row) * src_stride + (rect.x as usize) * 4;
            let dst_offset = row * dst_stride;
            out[dst_offset..dst_offset + dst_stride]
                .copy_from_slice(&self.rgba[src_offset..src_offset + dst_stride]);
        }

        Ok(out)
    }
}

/// Normalized visible desktop window descriptor used for hover auto-snapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: String,
    pub title: String,
    pub app_id: String,
    pub rect: NormalizedRect,
    pub display_id: Option<String>,
    /// Higher value means closer to the front (topmost).
    pub z_order: i32,
    pub is_focused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_hidpi_display() -> DisplayFrameMeta {
        DisplayFrameMeta {
            id: "DP-1".to_string(),
            name: "Primary".to_string(),
            logical_x: 1920.0,
            logical_y: 0.0,
            logical_width: 1920.0,
            logical_height: 1080.0,
            physical_width: 3840,
            physical_height: 2160,
            scale_factor: 2.0,
            is_primary: true,
        }
    }

    #[test]
    fn from_points_normalizes_reverse_drag() {
        let rect = NormalizedRect::from_points(
            LogicalPoint { x: 300.0, y: 200.0 },
            LogicalPoint { x: 100.0, y: 50.0 },
        );
        assert_eq!(
            rect,
            NormalizedRect {
                x: 100.0,
                y: 50.0,
                width: 200.0,
                height: 150.0,
            }
        );
    }

    #[test]
    fn logical_to_physical_accounts_for_offset_and_hidpi_scale() {
        let display = sample_hidpi_display();
        let selection = NormalizedRect {
            x: 1930.0,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        };
        let physical = selection.to_physical_in_display(&display).unwrap();
        assert_eq!(
            physical,
            PhysicalRect {
                x: 20,
                y: 40,
                width: 200,
                height: 100,
            }
        );
    }

    #[test]
    fn crop_logical_extracts_exact_rgba_pixels() {
        let meta = DisplayFrameMeta {
            id: "eDP-1".to_string(),
            name: "Laptop".to_string(),
            logical_x: 0.0,
            logical_y: 0.0,
            logical_width: 2.0,
            logical_height: 2.0,
            physical_width: 4,
            physical_height: 4,
            scale_factor: 2.0,
            is_primary: true,
        };

        // 4x4 image where each pixel encodes (x, y, 128, 255).
        let mut rgba = Vec::with_capacity(4 * 4 * 4);
        for y in 0u8..4 {
            for x in 0u8..4 {
                rgba.extend_from_slice(&[x, y, 128, 255]);
            }
        }
        let frame = CapturedFrame::new(meta, rgba).unwrap();

        // Select bottom-right logical quadrant (1..2, 1..2) -> physical (2..4, 2..4).
        let (rect, cropped) = frame
            .crop_logical(NormalizedRect {
                x: 1.0,
                y: 1.0,
                width: 1.0,
                height: 1.0,
            })
            .unwrap();
        assert_eq!(
            rect,
            PhysicalRect {
                x: 2,
                y: 2,
                width: 2,
                height: 2,
            }
        );
        assert_eq!(
            cropped,
            vec![
                2, 2, 128, 255, 3, 2, 128, 255, // row y=2
                2, 3, 128, 255, 3, 3, 128, 255, // row y=3
            ]
        );
    }

    #[test]
    fn fractional_scaled_display_maps_full_bounds_without_drift() {
        let display = DisplayFrameMeta {
            id: "scaled-retina".to_string(),
            name: "MacBook Scaled".to_string(),
            logical_x: -1728.0,
            logical_y: 0.0,
            logical_width: 1728.0,
            logical_height: 1117.0,
            physical_width: 3456,
            physical_height: 2234,
            scale_factor: 2.0,
            is_primary: false,
        };
        let full = display.logical_rect();
        let phys = full.to_physical_in_display(&display).unwrap();
        assert_eq!(
            phys,
            PhysicalRect {
                x: 0,
                y: 0,
                width: 3456,
                height: 2234,
            }
        );
    }
}
