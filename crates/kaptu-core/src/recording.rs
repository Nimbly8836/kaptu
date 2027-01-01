use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

use image::imageops::FilterType;
use image::{RgbaImage, imageops};
use serde::{Deserialize, Serialize};

use crate::config::KeystrokeDisplayMode;
use crate::geometry::NormalizedRect;
use crate::{KaptuError, Result};

/// Output container format for Kaptu screen recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RecordingFormat {
    #[default]
    Mp4,
    Gif,
}

/// User-selected recording configuration passed from the All-in-One overlay to Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingSpec {
    pub selection: NormalizedRect,
    pub format: RecordingFormat,
    /// Target frames per second (default: 30 for MP4, 15 for GIF).
    pub fps: u32,
    pub show_keystrokes: bool,
    pub show_mouse_clicks: bool,
    #[serde(default)]
    pub record_microphone: bool,
    #[serde(default)]
    pub record_system_audio: bool,
    #[serde(default)]
    pub keystroke_mode: Option<KeystrokeDisplayMode>,
}

/// Live status payload streamed to the floating draggable recording bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingProgress {
    pub active: bool,
    pub paused: bool,
    pub elapsed_ms: u64,
    pub width: u32,
    pub height: u32,
    pub format: RecordingFormat,
    pub show_keystrokes: bool,
    pub show_mouse_clicks: bool,
    #[serde(default)]
    pub keystroke_mode: KeystrokeDisplayMode,
    pub encoder: String,
    pub hint: Option<String>,
}

/// Completion summary returned when a recording stops and finishes encoding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordingCompleteResult {
    pub path: String,
    pub format: RecordingFormat,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub copied_path: bool,
}

/// Pure-Rust streaming animated GIF encoder (MIT/Apache-2.0 `gif` crate — zero AGPL/GPL).
///
/// Automatically downscales wide Retina/4K captures proportionally so GIF files stay
/// sharp, fast to encode, and lightweight for sharing.
pub struct GifStreamWriter {
    encoder: gif::Encoder<BufWriter<File>>,
    out_w: u16,
    out_h: u16,
    delay_cs: u16,
    frames_written: usize,
}

impl GifStreamWriter {
    pub fn create(
        path: &Path,
        src_width: u32,
        src_height: u32,
        fps: u32,
        max_width: u32,
    ) -> Result<Self> {
        if src_width == 0 || src_height == 0 {
            return Err(KaptuError::InvalidGeometry(
                "recording dimensions cannot be zero".to_string(),
            ));
        }

        let (out_w, out_h) = compute_scaled_dimensions(src_width, src_height, max_width);
        let w16 = u16::try_from(out_w)
            .map_err(|_| KaptuError::Render(format!("GIF width {out_w} exceeds u16")))?;
        let h16 = u16::try_from(out_h)
            .map_err(|_| KaptuError::Render(format!("GIF height {out_h} exceeds u16")))?;

        let file = File::create(path)?;
        let writer = BufWriter::new(file);
        let mut encoder = gif::Encoder::new(writer, w16, h16, &[])
            .map_err(|err| KaptuError::Render(format!("GIF encoder init failed: {err}")))?;
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .map_err(|err| KaptuError::Render(format!("GIF set_repeat failed: {err}")))?;

        let clamped_fps = fps.clamp(5, 30);
        // GIF frame delay is in centiseconds (1/100s).
        let delay_cs = ((100u32 + clamped_fps / 2) / clamped_fps).max(3) as u16;

        Ok(Self {
            encoder,
            out_w: w16,
            out_h: h16,
            delay_cs,
            frames_written: 0,
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (u32::from(self.out_w), u32::from(self.out_h))
    }

    pub fn frames_written(&self) -> usize {
        self.frames_written
    }

    pub fn write_rgba_frame(&mut self, src_w: u32, src_h: u32, rgba: &[u8]) -> Result<()> {
        let mut pixels = if src_w == u32::from(self.out_w) && src_h == u32::from(self.out_h) {
            rgba.to_vec()
        } else {
            let img = RgbaImage::from_raw(src_w, src_h, rgba.to_vec()).ok_or_else(|| {
                KaptuError::Render(format!(
                    "invalid RGBA frame {} bytes for {}x{}",
                    rgba.len(),
                    src_w,
                    src_h
                ))
            })?;
            imageops::resize(
                &img,
                u32::from(self.out_w),
                u32::from(self.out_h),
                FilterType::Triangle,
            )
            .into_raw()
        };

        // NeuQuant speed 10 delivers crisp colors at >30fps on CPU.
        let mut frame = gif::Frame::from_rgba_speed(self.out_w, self.out_h, &mut pixels, 10);
        frame.delay = self.delay_cs;
        self.encoder
            .write_frame(&frame)
            .map_err(|err| KaptuError::Render(format!("GIF write_frame failed: {err}")))?;
        self.frames_written += 1;
        Ok(())
    }
}

/// Compute even-aligned scaled dimensions bounded by `max_width` (even dimensions
/// are required by H.264/yuv420p encoders as well as clean GIF output).
pub fn compute_scaled_dimensions(src_w: u32, src_h: u32, max_width: u32) -> (u32, u32) {
    let (w, h) = if max_width > 0 && src_w > max_width {
        let scale = f64::from(max_width) / f64::from(src_w);
        (
            max_width,
            ((f64::from(src_h) * scale).round() as u32).max(2),
        )
    } else {
        (src_w, src_h)
    };
    let even_w = (w & !1).max(2);
    let even_h = (h & !1).max(2);
    (even_w, even_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif_stream_writer_produces_valid_animated_gif89a() {
        let path = std::env::temp_dir().join(format!("kaptu-test-{}.gif", uuid::Uuid::new_v4()));
        {
            let mut writer = GifStreamWriter::create(&path, 64, 48, 12, 1200).unwrap();
            let mut f1 = vec![0u8; 64 * 48 * 4];
            let mut f2 = vec![0u8; 64 * 48 * 4];
            for px in f1.as_chunks_mut::<4>().0 {
                *px = [56, 189, 248, 255];
            }
            for px in f2.as_chunks_mut::<4>().0 {
                *px = [244, 63, 94, 255];
            }
            writer.write_rgba_frame(64, 48, &f1).unwrap();
            writer.write_rgba_frame(64, 48, &f2).unwrap();
            assert_eq!(writer.frames_written(), 2);
        }

        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(bytes.starts_with(b"GIF89a"));
        assert!(bytes.len() > 64);
    }

    #[test]
    fn scaled_dimensions_stay_even_and_capped() {
        assert_eq!(compute_scaled_dimensions(3840, 2160, 1200), (1200, 674));
        assert_eq!(compute_scaled_dimensions(301, 201, 1200), (300, 200));
    }
}
