use std::io::Cursor;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder, ImageFormat, RgbaImage};

use crate::scene::{ExportFormat, ExportSpec};
use crate::{KaptuError, Result};

/// Encode an RGBA8 buffer to uncompressed top-down 32-bit BMP bytes.
///
/// Used exclusively for zero-latency in-memory `kaptu://frame/{id}` streaming
/// to the overlay `<img>` — avoids PNG deflate/inflate CPU overhead on 4K displays
/// (~15ms vs ~1000ms).
pub fn encode_rgba_to_bmp(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let pixel_bytes = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != pixel_bytes {
        return Err(KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        )));
    }

    const HEADER_SIZE: u32 = 54;
    let file_size = HEADER_SIZE.saturating_add(pixel_bytes as u32);
    let mut out = Vec::with_capacity(file_size as usize);

    // BITMAPFILEHEADER (14 bytes)
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // reserved
    out.extend_from_slice(&HEADER_SIZE.to_le_bytes());

    // BITMAPINFOHEADER (40 bytes), negative height = top-down scanlines
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp (BGRA)
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB (uncompressed)
    out.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes()); // 72 DPI X
    out.extend_from_slice(&2835i32.to_le_bytes()); // 72 DPI Y
    out.extend_from_slice(&0u32.to_le_bytes()); // colors used
    out.extend_from_slice(&0u32.to_le_bytes()); // important colors

    for &[r, g, b, a] in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[b, g, r, a]);
    }

    Ok(out)
}

/// Encode an RGBA8 buffer to PNG bytes using fast compression for low-latency
/// in-memory `kaptu://frame/{id}` streaming (critical on 4K HiDPI displays).
pub fn encode_rgba_to_png_fast(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != expected {
        return Err(KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        )));
    }
    let mut out = Vec::with_capacity(rgba.len() / 3);
    let encoder =
        PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::NoFilter);
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|err| KaptuError::Render(err.to_string()))?;
    Ok(out)
}

/// Encode an RGBA8 buffer to PNG bytes.
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let img = RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or_else(|| {
        KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        ))
    })?;

    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png)
        .map_err(|err| KaptuError::Render(err.to_string()))?;
    Ok(out.into_inner())
}

/// Encode an RGBA8 buffer using the requested [`ExportSpec`].
///
/// Milestone 0 provides deterministic baseline PNG/JPEG encoding; Milestone 3 expands
/// this pipeline with full `tiny-skia` vector annotation flattening, blur/pixelate redaction,
/// rounded corners, drop shadows, and gradient background composition.
pub fn export_rgba(width: u32, height: u32, rgba: &[u8], spec: &ExportSpec) -> Result<Vec<u8>> {
    let img = RgbaImage::from_raw(width, height, rgba.to_vec()).ok_or_else(|| {
        KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        ))
    })?;

    let mut out = Cursor::new(Vec::new());
    match spec.format {
        ExportFormat::Png => {
            img.write_to(&mut out, ImageFormat::Png)
                .map_err(|err| KaptuError::Render(err.to_string()))?;
        }
        ExportFormat::Jpeg => {
            let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
            let mut encoder =
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, spec.jpeg_quality);
            encoder
                .encode_image(&rgb)
                .map_err(|err| KaptuError::Render(err.to_string()))?;
        }
    }

    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_rgba_to_bmp_produces_valid_bmp_header() {
        let rgba = vec![
            255, 0, 128, 255, 0, 255, 128, 255, 10, 20, 30, 255, 40, 50, 60, 255,
        ];
        let bmp = encode_rgba_to_bmp(2, 2, &rgba).unwrap();
        assert!(bmp.starts_with(b"BM"));
        assert_eq!(bmp.len(), 54 + 16);
        assert_eq!(&bmp[54..58], &[128, 0, 255, 255]); // BGRA swap
    }

    #[test]
    fn encode_rgba_to_png_produces_valid_png_signature() {
        let rgba = vec![
            255, 0, 128, 255, 0, 255, 128, 255, 10, 20, 30, 255, 40, 50, 60, 255,
        ];
        let png = encode_rgba_to_png(2, 2, &rgba).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn export_rgba_supports_jpeg_format() {
        let rgba = vec![120u8; 4 * 4 * 4];
        let spec = ExportSpec {
            format: ExportFormat::Jpeg,
            jpeg_quality: 85,
            ..ExportSpec::default()
        };
        let jpeg = export_rgba(4, 4, &rgba, &spec).unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
    }
}
