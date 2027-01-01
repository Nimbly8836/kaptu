use std::io::Cursor;
use std::sync::OnceLock;

use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ExtendedColorType, ImageEncoder};
use tiny_skia::{
    Color, FillRule, GradientStop as SkiaStop, LineCap, LineJoin, LinearGradient, Mask, Paint,
    Path, PathBuilder, Pixmap, PixmapPaint, Point, Rect, SpreadMode, Stroke, Transform,
};

use crate::geometry::NormalizedRect;
use crate::scene::{
    AnnotationItem, AspectRatioPreset, BackgroundFill, BackgroundSpec, ExportFormat, ExportSpec,
    RgbaColor,
};
use crate::{KaptuError, Result};

/// Cached system sans-serif font for crisp cross-platform Counter & Text rendering.
fn system_font() -> Option<&'static fontdue::Font> {
    static FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    FONT.get_or_init(|| {
        const CANDIDATES: &[&str] = &[
            // Linux (Omarchy / Arch / Debian / Fedora)
            "/usr/share/fonts/inter/Inter-SemiBold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            // macOS
            "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/SFNS.ttf",
            "/Library/Fonts/Arial Bold.ttf",
            // Windows
            "C:\\Windows\\Fonts\\segoeuib.ttf",
            "C:\\Windows\\Fonts\\arialbd.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = std::fs::read(path)
                && let Ok(font) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            {
                return Some(font);
            }
        }
        None
    })
    .as_ref()
}

/// Cached system CJK fallback font so Chinese / Japanese / Korean annotations
/// export crisply on macOS, Linux, and Windows instead of missing-glyph tofu boxes.
fn cjk_fallback_font() -> Option<&'static fontdue::Font> {
    static CJK_FONT: OnceLock<Option<fontdue::Font>> = OnceLock::new();
    CJK_FONT
        .get_or_init(|| {
            const CJK_CANDIDATES: &[&str] = &[
                // macOS
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/STHeiti Medium.ttc",
                "/System/Library/Fonts/STHeiti Light.ttc",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                // Linux (Arch / Omarchy / Debian / Fedora)
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Medium.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/noto-cjk/NotoSansCJK-Bold.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                "/usr/share/fonts/wenquanyi/wqy-zenhei/wqy-zenhei.ttc",
                "/usr/share/fonts/wqy-zenhei/wqy-zenhei.ttc",
                // Windows
                "C:\\Windows\\Fonts\\msyhbd.ttc",
                "C:\\Windows\\Fonts\\msyh.ttc",
                "C:\\Windows\\Fonts\\simhei.ttf",
            ];
            for path in CJK_CANDIDATES {
                if let Ok(bytes) = std::fs::read(path)
                    && let Ok(font) =
                        fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
                {
                    return Some(font);
                }
            }
            None
        })
        .as_ref()
}

fn font_for_char(ch: char) -> Option<&'static fontdue::Font> {
    if let Some(primary) = system_font()
        && primary.lookup_glyph_index(ch) != 0
    {
        return Some(primary);
    }
    if let Some(cjk) = cjk_fallback_font()
        && cjk.lookup_glyph_index(ch) != 0
    {
        return Some(cjk);
    }
    system_font().or_else(cjk_fallback_font)
}

/// Encode an RGBA8 buffer to uncompressed top-down 32-bit BMP bytes.
///
/// Used exclusively for zero-latency in-memory `kaptu://frame/{id}` streaming
/// to the overlay `<img>` — avoids PNG deflate/inflate CPU overhead on 4K displays.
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

    const HEADER_SIZE: usize = 54;
    let file_size = HEADER_SIZE + pixel_bytes;
    let mut out = vec![0u8; file_size];

    out[0..2].copy_from_slice(b"BM");
    out[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    out[10..14].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());

    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    out[22..26].copy_from_slice(&(-(height as i32)).to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&32u16.to_le_bytes());
    out[34..38].copy_from_slice(&(pixel_bytes as u32).to_le_bytes());
    out[38..42].copy_from_slice(&2835i32.to_le_bytes());
    out[42..46].copy_from_slice(&2835i32.to_le_bytes());

    let dst_pixels = &mut out[HEADER_SIZE..];
    for (src, dst) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst_pixels.as_chunks_mut::<4>().0.iter_mut())
    {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = src[3];
    }

    Ok(out)
}

/// Encode an RGBA8 buffer to PNG bytes using fast compression.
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

/// Encode an RGBA8 buffer to lossless PNG bytes directly from the borrowed slice (zero 33 MB
/// buffer clone) using fast zlib compression + Sub scanline filtering (~3–5× faster on 4K HiDPI).
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != expected || width == 0 || height == 0 {
        return Err(KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        )));
    }

    let mut out = Vec::with_capacity((rgba.len() / 6).max(4096));
    let encoder = PngEncoder::new_with_quality(&mut out, CompressionType::Fast, FilterType::Sub);
    encoder
        .write_image(rgba, width, height, ExtendedColorType::Rgba8)
        .map_err(|err| KaptuError::Render(err.to_string()))?;
    Ok(out)
}

/// Decode a PNG/image buffer, apply the full deterministic [`ExportSpec`] pipeline
/// (crop, redaction, vector annotations, background beautifier), and encode output bytes.
pub fn export_png_bytes(source_png: &[u8], spec: &ExportSpec) -> Result<(u32, u32, Vec<u8>)> {
    let decoded = image::load_from_memory(source_png)
        .map_err(|err| KaptuError::Render(format!("failed to decode source image: {err}")))?
        .to_rgba8();
    let (w, h) = decoded.dimensions();
    let (out_w, out_h, out_rgba) = render_scene_rgba(w, h, decoded.as_raw(), spec)?;
    let encoded = encode_formatted(out_w, out_h, &out_rgba, spec)?;
    Ok((out_w, out_h, encoded))
}

/// Encode an RGBA8 buffer after applying the full [`ExportSpec`] pipeline.
pub fn export_rgba(width: u32, height: u32, rgba: &[u8], spec: &ExportSpec) -> Result<Vec<u8>> {
    let (out_w, out_h, rendered) = render_scene_rgba(width, height, rgba, spec)?;
    encode_formatted(out_w, out_h, &rendered, spec)
}

fn encode_formatted(width: u32, height: u32, rgba: &[u8], spec: &ExportSpec) -> Result<Vec<u8>> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != expected || width == 0 || height == 0 {
        return Err(KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        )));
    }

    match spec.format {
        ExportFormat::Png => encode_rgba_to_png(width, height, rgba),
        ExportFormat::Jpeg => {
            let mut rgb = Vec::with_capacity((width as usize).saturating_mul(height as usize) * 3);
            for px in rgba.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
            let mut out = Cursor::new(Vec::with_capacity((rgb.len() / 8).max(4096)));
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut out,
                spec.jpeg_quality.clamp(1, 100),
            );
            encoder
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|err| KaptuError::Render(err.to_string()))?;
            Ok(out.into_inner())
        }
    }
}

/// Execute the full deterministic cross-platform rendering pipeline on a raw RGBA8 buffer.
pub fn render_scene_rgba(
    width: u32,
    height: u32,
    rgba: &[u8],
    spec: &ExportSpec,
) -> Result<(u32, u32, Vec<u8>)> {
    let expected = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if rgba.len() != expected || width == 0 || height == 0 {
        return Err(KaptuError::Render(format!(
            "invalid RGBA buffer length {} for {}x{}",
            rgba.len(),
            width,
            height
        )));
    }

    // 1. Optional crop (in source pixel coordinates).
    let (crop_x, crop_y, mut cur_w, mut cur_h, mut cur_rgba) = if let Some(crop) = spec.scene.crop {
        let x0 = (crop.x.floor().max(0.0) as u32).min(width.saturating_sub(1));
        let y0 = (crop.y.floor().max(0.0) as u32).min(height.saturating_sub(1));
        let x1 = ((crop.x + crop.width).round().max(1.0) as u32).min(width);
        let y1 = ((crop.y + crop.height).round().max(1.0) as u32).min(height);
        if x1 > x0 && y1 > y0 {
            let cw = x1 - x0;
            let ch = y1 - y0;
            let cropped = crop_rgba_raw(width, rgba, x0, y0, cw, ch);
            (x0 as f32, y0 as f32, cw, ch, cropped)
        } else {
            (0.0, 0.0, width, height, rgba.to_vec())
        }
    } else {
        (0.0, 0.0, width, height, rgba.to_vec())
    };

    // 2. Apply irreversible zero-leakage redaction items (Mosaic, Frosted Blur, Solid Redact).
    // Collect all redacted bounds upfront so perimeter ambient sampling NEVER touches pixels
    // belonging to another overlapping redaction region either.
    let all_redacted_bounds: Vec<(u32, u32, u32, u32)> = spec
        .scene
        .items
        .iter()
        .filter_map(|item| match item {
            AnnotationItem::Pixelate { rect, .. }
            | AnnotationItem::Blur { rect, .. }
            | AnnotationItem::Redact { rect, .. } => {
                clamp_rect_bounds(shift_rect(*rect, -crop_x, -crop_y), cur_w, cur_h)
            }
            _ => None,
        })
        .collect();

    for item in &spec.scene.items {
        match item {
            AnnotationItem::Pixelate {
                id,
                rect,
                block_size,
            } => {
                let shifted = shift_rect(*rect, -crop_x, -crop_y);
                apply_secure_mosaic(
                    &mut cur_rgba,
                    cur_w,
                    cur_h,
                    shifted,
                    (*block_size).max(4),
                    *id,
                    &all_redacted_bounds,
                );
            }
            AnnotationItem::Blur { id, rect, radius } => {
                let shifted = shift_rect(*rect, -crop_x, -crop_y);
                apply_secure_frosted(
                    &mut cur_rgba,
                    cur_w,
                    cur_h,
                    shifted,
                    radius.max(4.0),
                    *id,
                    &all_redacted_bounds,
                );
            }
            AnnotationItem::Redact { rect, color, .. } => {
                let shifted = shift_rect(*rect, -crop_x, -crop_y);
                apply_solid_redact(&mut cur_rgba, cur_w, cur_h, shifted, *color);
            }
            _ => {}
        }
    }

    // 3. Draw vector annotations via `tiny-skia` on a premultiplied Pixmap.
    let mut pixmap = rgba_to_pixmap(cur_w, cur_h, &cur_rgba)?;
    for item in &spec.scene.items {
        draw_vector_item(&mut pixmap, item, -crop_x, -crop_y);
    }

    // 4. Optional Background Beautifier composition (gradient/solid, padding, inset, rounded corners, drop shadow, aspect ratio).
    let final_pixmap = if spec.background.enabled {
        compose_background(&pixmap, &spec.background)?
    } else {
        pixmap
    };

    cur_w = final_pixmap.width();
    cur_h = final_pixmap.height();
    cur_rgba = pixmap_to_rgba(&final_pixmap);

    Ok((cur_w, cur_h, cur_rgba))
}

fn crop_rgba_raw(src_w: u32, src: &[u8], x0: u32, y0: u32, cw: u32, ch: u32) -> Vec<u8> {
    let src_stride = (src_w as usize) * 4;
    let dst_stride = (cw as usize) * 4;
    let mut out = vec![0u8; dst_stride * (ch as usize)];
    for row in 0..(ch as usize) {
        let s_off = ((y0 as usize) + row) * src_stride + (x0 as usize) * 4;
        let d_off = row * dst_stride;
        out[d_off..d_off + dst_stride].copy_from_slice(&src[s_off..s_off + dst_stride]);
    }
    out
}

fn shift_rect(rect: NormalizedRect, dx: f32, dy: f32) -> NormalizedRect {
    NormalizedRect {
        x: rect.x + f64::from(dx),
        y: rect.y + f64::from(dy),
        width: rect.width,
        height: rect.height,
    }
}

fn clamp_rect_bounds(rect: NormalizedRect, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let x0 = rect.x.floor().clamp(0.0, w as f64) as u32;
    let y0 = rect.y.floor().clamp(0.0, h as f64) as u32;
    let x1 = (rect.x + rect.width).ceil().clamp(0.0, w as f64) as u32;
    let y1 = (rect.y + rect.height).ceil().clamp(0.0, h as f64) as u32;
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
fn uuid_seed(id: uuid::Uuid) -> u64 {
    let b = id.as_bytes();
    let lo = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
    let hi = u64::from_le_bytes([b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]]);
    splitmix64(lo ^ hi.rotate_left(17))
}

#[inline]
fn point_inside_any(x: u32, y: u32, excluded: &[(u32, u32, u32, u32)]) -> bool {
    excluded
        .iter()
        .any(|&(rx0, ry0, rx1, ry1)| x >= rx0 && x < rx1 && y >= ry0 && y < ry1)
}

/// Sample ONLY pixels strictly outside all redacted rectangles to estimate the surrounding
/// ambient background color (channel-wise median, immune to stray text touching the border).
///
/// Guarantees zero mutual information (`I(output; secret) == 0`) with any pixel inside `rect`.
fn sample_outer_ambient_rgb(
    rgba: &[u8],
    w: u32,
    h: u32,
    bounds: (u32, u32, u32, u32),
    excluded: &[(u32, u32, u32, u32)],
) -> [u8; 3] {
    let (x0, y0, x1, y1) = bounds;
    let mut rs = Vec::with_capacity(64);
    let mut gs = Vec::with_capacity(64);
    let mut bs = Vec::with_capacity(64);
    let stride = w as usize;

    let mut push_sample = |sx: u32, sy: u32| {
        if sx < w && sy < h && !point_inside_any(sx, sy, excluded) {
            let idx = ((sy as usize) * stride + (sx as usize)) * 4;
            if idx + 3 < rgba.len() && rgba[idx + 3] > 16 {
                rs.push(rgba[idx]);
                gs.push(rgba[idx + 1]);
                bs.push(rgba[idx + 2]);
            }
        }
    };

    let rw = (x1 - x0).max(1);
    let rh = (y1 - y0).max(1);
    let h_steps = 12u32;
    let v_steps = 8u32;

    for offset in [2u32, 4u32] {
        // Top & bottom exterior rows
        for i in 0..=h_steps {
            let sx = x0 + (rw.saturating_sub(1) * i) / h_steps;
            if y0 >= offset {
                push_sample(sx, y0 - offset);
            }
            if y1 + offset - 1 < h {
                push_sample(sx, y1 + offset - 1);
            }
        }
        // Left & right exterior columns
        for i in 0..=v_steps {
            let sy = y0 + (rh.saturating_sub(1) * i) / v_steps;
            if x0 >= offset {
                push_sample(x0 - offset, sy);
            }
            if x1 + offset - 1 < w {
                push_sample(x1 + offset - 1, sy);
            }
        }
    }

    if rs.is_empty() {
        return [24, 26, 32];
    }

    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

/// Irreversible zero-leakage synthetic mosaic: NEVER reads any source pixel inside `rect`.
///
/// Generates deterministic synthetic mosaic tiles tinted around the outer ambient background
/// color so depixelization tools (Depix, neural unblurring) cannot recover a single bit.
fn apply_secure_mosaic(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    rect: NormalizedRect,
    block: u32,
    id: uuid::Uuid,
    excluded: &[(u32, u32, u32, u32)],
) {
    let Some((x0, y0, x1, y1)) = clamp_rect_bounds(rect, w, h) else {
        return;
    };
    let ambient = sample_outer_ambient_rgb(rgba, w, h, (x0, y0, x1, y1), excluded);
    let seed = uuid_seed(id);
    let stride = w as usize;

    let mut row = 0u64;
    let mut by = y0;
    while by < y1 {
        let by_end = (by + block).min(y1);
        let mut col = 0u64;
        let mut bx = x0;
        while bx < x1 {
            let bx_end = (bx + block).min(x1);
            let h1 = splitmix64(
                seed ^ col.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                    ^ row.wrapping_mul(0xbf58_476d_1ce4_e5b9),
            );
            let h2 = splitmix64(h1);

            // Synthetic luminance variation (-28..=+28) + subtle chroma variation (-6..=+6)
            let lum_jitter = ((h1 & 0xff) as i32 * 56 / 255) - 28;
            let dr = (((h2) & 0xff) as i32 * 12 / 255) - 6;
            let dg = (((h2 >> 8) & 0xff) as i32 * 12 / 255) - 6;
            let db = (((h2 >> 16) & 0xff) as i32 * 12 / 255) - 6;

            let tile = [
                (i32::from(ambient[0]) + lum_jitter + dr).clamp(0, 255) as u8,
                (i32::from(ambient[1]) + lum_jitter + dg).clamp(0, 255) as u8,
                (i32::from(ambient[2]) + lum_jitter + db).clamp(0, 255) as u8,
                255u8,
            ];

            for py in by..by_end {
                let row_off = (py as usize) * stride;
                for px in bx..bx_end {
                    let idx = (row_off + (px as usize)) * 4;
                    rgba[idx..idx + 4].copy_from_slice(&tile);
                }
            }
            bx = bx_end;
            col += 1;
        }
        by = by_end;
        row += 1;
    }
}

/// Irreversible zero-leakage frosted ambient cover: NEVER reads any source pixel inside `rect`.
///
/// Replaces the region with smooth value-noise frosted texture tinted to the exterior ambient
/// color so zero character silhouettes or frequency components survive deconvolution attacks.
fn apply_secure_frosted(
    rgba: &mut [u8],
    w: u32,
    h: u32,
    rect: NormalizedRect,
    radius: f32,
    id: uuid::Uuid,
    excluded: &[(u32, u32, u32, u32)],
) {
    let Some((x0, y0, x1, y1)) = clamp_rect_bounds(rect, w, h) else {
        return;
    };
    let ambient = sample_outer_ambient_rgb(rgba, w, h, (x0, y0, x1, y1), excluded);
    let seed = uuid_seed(id) ^ 0xa5a5_5a5a_f0f0_0f0f;
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let cell = (radius * 1.4).round().clamp(6.0, 48.0);
    let grid_w = ((rw as f32 / cell).ceil() as usize) + 2;
    let grid_h = ((rh as f32 / cell).ceil() as usize) + 2;

    // Coarse deterministic lattice for smooth frosted cloud variation.
    let mut lattice = vec![0.0f32; grid_w * grid_h];
    for gy in 0..grid_h {
        for gx in 0..grid_w {
            let hv = splitmix64(
                seed ^ (gx as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                    ^ (gy as u64).wrapping_mul(0x94d0_49bb_1331_11eb),
            );
            let unit = ((hv & 0xffff) as f32) / 65535.0; // 0.0..=1.0
            lattice[gy * grid_w + gx] = (unit * 2.0 - 1.0) * 20.0;
        }
    }

    let stride = w as usize;
    for ly in 0..rh {
        let fy = (ly as f32) / cell;
        let gy = (fy.floor() as usize).min(grid_h - 2);
        let ty = fy - (gy as f32);
        let sy = ty * ty * (3.0 - 2.0 * ty);
        let row_off = ((y0 as usize) + ly) * stride;

        for lx in 0..rw {
            let fx = (lx as f32) / cell;
            let gx = (fx.floor() as usize).min(grid_w - 2);
            let tx = fx - (gx as f32);
            let sx = tx * tx * (3.0 - 2.0 * tx);

            let v00 = lattice[gy * grid_w + gx];
            let v10 = lattice[gy * grid_w + gx + 1];
            let v01 = lattice[(gy + 1) * grid_w + gx];
            let v11 = lattice[(gy + 1) * grid_w + gx + 1];
            let top = v00 + (v10 - v00) * sx;
            let bot = v01 + (v11 - v01) * sx;
            let cloud = top + (bot - top) * sy;

            // Fine frosted micro-grain (-5..=+5)
            let gh = splitmix64(
                seed ^ ((lx as u64).wrapping_mul(0x517c_c1b7_2722_0a95))
                    ^ ((ly as u64).wrapping_mul(0x2545_f491_4f6c_dd1d)),
            );
            let grain = (((gh & 0xff) as f32) / 255.0 * 10.0) - 5.0;
            let delta = (cloud + grain).round() as i32;

            let idx = (row_off + (x0 as usize) + lx) * 4;
            rgba[idx] = (i32::from(ambient[0]) + delta).clamp(0, 255) as u8;
            rgba[idx + 1] = (i32::from(ambient[1]) + delta).clamp(0, 255) as u8;
            rgba[idx + 2] = (i32::from(ambient[2]) + delta).clamp(0, 255) as u8;
            rgba[idx + 3] = 255;
        }
    }
}

/// Irreversible 100% opaque solid blackout/color redaction.
fn apply_solid_redact(rgba: &mut [u8], w: u32, h: u32, rect: NormalizedRect, color: RgbaColor) {
    let Some((x0, y0, x1, y1)) = clamp_rect_bounds(rect, w, h) else {
        return;
    };
    let fill = [color.r, color.g, color.b, 255u8];
    let stride = w as usize;
    for py in y0..y1 {
        let row_off = (py as usize) * stride;
        for px in x0..x1 {
            let idx = (row_off + (px as usize)) * 4;
            rgba[idx..idx + 4].copy_from_slice(&fill);
        }
    }
}

fn rgba_to_pixmap(w: u32, h: u32, rgba: &[u8]) -> Result<Pixmap> {
    let mut pixmap = Pixmap::new(w, h)
        .ok_or_else(|| KaptuError::Render(format!("failed to allocate {w}x{h} pixmap")))?;
    let dst = pixmap.data_mut();
    for (src_px, dst_px) in rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = u16::from(src_px[3]);
        dst_px[0] = ((u16::from(src_px[0]) * a + 127) / 255) as u8;
        dst_px[1] = ((u16::from(src_px[1]) * a + 127) / 255) as u8;
        dst_px[2] = ((u16::from(src_px[2]) * a + 127) / 255) as u8;
        dst_px[3] = src_px[3];
    }
    Ok(pixmap)
}

fn pixmap_to_rgba(pixmap: &Pixmap) -> Vec<u8> {
    let src = pixmap.data();
    let mut out = vec![0u8; src.len()];
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = s[3];
        if a == 0 {
            d.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            d.copy_from_slice(s);
        } else {
            let af = f32::from(a) / 255.0;
            d[0] = (f32::from(s[0]) / af).round().clamp(0.0, 255.0) as u8;
            d[1] = (f32::from(s[1]) / af).round().clamp(0.0, 255.0) as u8;
            d[2] = (f32::from(s[2]) / af).round().clamp(0.0, 255.0) as u8;
            d[3] = a;
        }
    }
    out
}

fn skia_color(c: RgbaColor) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn solid_paint(c: RgbaColor) -> Paint<'static> {
    let mut p = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    p.set_color(skia_color(c));
    p
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.clamp(0.0, (w * 0.5).min(h * 0.5));
    if r <= 0.01 {
        return Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    // Kappa approximation for quarter-circle cubic Bezier.
    let k = r * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn draw_vector_item(pixmap: &mut Pixmap, item: &AnnotationItem, ox: f32, oy: f32) {
    match item {
        AnnotationItem::Line {
            start,
            end,
            color,
            stroke_width,
            ..
        } => {
            let mut pb = PathBuilder::new();
            pb.move_to(start.x as f32 + ox, start.y as f32 + oy);
            pb.line_to(end.x as f32 + ox, end.y as f32 + oy);
            if let Some(path) = pb.finish() {
                let stroke = Stroke {
                    width: (*stroke_width).max(1.0),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                pixmap.stroke_path(
                    &path,
                    &solid_paint(*color),
                    &stroke,
                    Transform::identity(),
                    None,
                );
            }
        }
        AnnotationItem::Arrow {
            start,
            end,
            color,
            stroke_width,
            ..
        } => {
            let sx = start.x as f32 + ox;
            let sy = start.y as f32 + oy;
            let ex = end.x as f32 + ox;
            let ey = end.y as f32 + oy;
            let dx = ex - sx;
            let dy = ey - sy;
            let len = (dx * dx + dy * dy).sqrt();
            if len < 2.0 {
                return;
            }
            let ux = dx / len;
            let uy = dy / len;
            let px = -uy;
            let py = ux;

            // Bold tapered arrow with swept concave wings & rounded tail matching Canvas 2D 1-to-1.
            let head_len = (stroke_width * 6.8).clamp(26.0, 76.0).min(len * 0.56);
            let wing_half = head_len * 0.48;
            let neck_half = (stroke_width * 1.15).max(4.0).min(wing_half * 0.46);
            let tail_half = (neck_half * 0.40).max(2.0);
            let neck_dist = head_len * 0.78;

            let wing_base_x = ex - ux * head_len;
            let wing_base_y = ey - uy * head_len;
            let neck_x = ex - ux * neck_dist;
            let neck_y = ey - uy * neck_dist;

            let build_arrow = |shift_y: f32| -> Option<Path> {
                let mut pb = PathBuilder::new();
                pb.move_to(ex, ey + shift_y);
                pb.line_to(
                    wing_base_x + px * wing_half,
                    wing_base_y + py * wing_half + shift_y,
                );
                pb.line_to(neck_x + px * neck_half, neck_y + py * neck_half + shift_y);
                pb.line_to(sx + px * tail_half, sy + py * tail_half + shift_y);
                pb.quad_to(
                    sx - ux * tail_half * 1.1,
                    sy - uy * tail_half * 1.1 + shift_y,
                    sx - px * tail_half,
                    sy - py * tail_half + shift_y,
                );
                pb.line_to(neck_x - px * neck_half, neck_y - py * neck_half + shift_y);
                pb.line_to(
                    wing_base_x - px * wing_half,
                    wing_base_y - py * wing_half + shift_y,
                );
                pb.close();
                pb.finish()
            };

            if let Some(shadow_path) = build_arrow(2.0) {
                pixmap.fill_path(
                    &shadow_path,
                    &solid_paint(RgbaColor::new(0, 0, 0, 72)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }

            if let Some(arrow_path) = build_arrow(0.0) {
                pixmap.fill_path(
                    &arrow_path,
                    &solid_paint(*color),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
        AnnotationItem::Rectangle {
            rect,
            stroke_color,
            fill_color,
            stroke_width,
            corner_radius,
            ..
        } => {
            if let Some(path) = rounded_rect_path(
                rect.x as f32 + ox,
                rect.y as f32 + oy,
                rect.width as f32,
                rect.height as f32,
                *corner_radius,
            ) {
                if let Some(fill) = fill_color {
                    pixmap.fill_path(
                        &path,
                        &solid_paint(*fill),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                if *stroke_width > 0.0 {
                    let stroke = Stroke {
                        width: *stroke_width,
                        line_join: LineJoin::Round,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(
                        &path,
                        &solid_paint(*stroke_color),
                        &stroke,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        AnnotationItem::Ellipse {
            rect,
            stroke_color,
            fill_color,
            stroke_width,
            ..
        } => {
            if let Some(oval) = Rect::from_xywh(
                rect.x as f32 + ox,
                rect.y as f32 + oy,
                rect.width as f32,
                rect.height as f32,
            ) && let Some(path) = PathBuilder::from_oval(oval)
            {
                if let Some(fill) = fill_color {
                    pixmap.fill_path(
                        &path,
                        &solid_paint(*fill),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                if *stroke_width > 0.0 {
                    let stroke = Stroke {
                        width: *stroke_width,
                        ..Stroke::default()
                    };
                    pixmap.stroke_path(
                        &path,
                        &solid_paint(*stroke_color),
                        &stroke,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        AnnotationItem::Freehand {
            points,
            color,
            stroke_width,
            ..
        } => {
            draw_polyline(pixmap, points, ox, oy, *color, (*stroke_width).max(1.0));
        }
        AnnotationItem::Highlighter {
            points,
            color,
            stroke_width,
            ..
        } => {
            let translucent = RgbaColor::new(color.r, color.g, color.b, 96);
            draw_polyline(
                pixmap,
                points,
                ox,
                oy,
                translucent,
                (*stroke_width).max(10.0),
            );
        }
        AnnotationItem::Counter {
            center,
            number,
            color,
            radius,
            ..
        } => {
            let cx = center.x as f32 + ox;
            let cy = center.y as f32 + oy;
            let r = (*radius).max(10.0);

            // Subtle drop shadow ring
            if let Some(shadow_circle) = PathBuilder::from_circle(cx, cy + 2.0, r + 1.0) {
                pixmap.fill_path(
                    &shadow_circle,
                    &solid_paint(RgbaColor::new(0, 0, 0, 90)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }

            if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
                pixmap.fill_path(
                    &circle,
                    &solid_paint(*color),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                let ring = Stroke {
                    width: 2.0,
                    ..Stroke::default()
                };
                pixmap.stroke_path(
                    &circle,
                    &solid_paint(RgbaColor::rgb(255, 255, 255)),
                    &ring,
                    Transform::identity(),
                    None,
                );
            }

            let label = number.to_string();
            let font_size = (r * 1.15).max(11.0);
            draw_centered_text(
                pixmap,
                &label,
                cx,
                cy,
                font_size,
                RgbaColor::rgb(255, 255, 255),
            );
        }
        AnnotationItem::Text {
            position,
            text,
            color,
            background_color,
            font_size,
            ..
        } => {
            if text.is_empty() {
                return;
            }
            let x = position.x as f32 + ox;
            let y = position.y as f32 + oy;
            let size = (*font_size).max(10.0);
            let (tw, th) = measure_text(text, size);
            let pad_x = 9.0;
            let pad_y = 5.0;

            if let Some(bg) = background_color
                && let Some(pill) = rounded_rect_path(
                    x - pad_x,
                    y - pad_y,
                    tw + pad_x * 2.0,
                    th + pad_y * 2.0,
                    7.0,
                )
            {
                pixmap.fill_path(
                    &pill,
                    &solid_paint(*bg),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }

            draw_text_top_left(pixmap, text, x, y, size, *color);
        }
        AnnotationItem::Pixelate { .. }
        | AnnotationItem::Blur { .. }
        | AnnotationItem::Redact { .. } => {}
    }
}

fn draw_polyline(
    pixmap: &mut Pixmap,
    points: &[crate::geometry::LogicalPoint],
    ox: f32,
    oy: f32,
    color: RgbaColor,
    width: f32,
) {
    let Some(first) = points.first() else {
        return;
    };
    let mut pb = PathBuilder::new();
    pb.move_to(first.x as f32 + ox, first.y as f32 + oy);
    if points.len() == 1 {
        pb.line_to(first.x as f32 + ox + 0.5, first.y as f32 + oy + 0.5);
    } else {
        for pt in &points[1..] {
            pb.line_to(pt.x as f32 + ox, pt.y as f32 + oy);
        }
    }
    if let Some(path) = pb.finish() {
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(
            &path,
            &solid_paint(color),
            &stroke,
            Transform::identity(),
            None,
        );
    }
}

fn measure_text(text: &str, font_size: f32) -> (f32, f32) {
    if let Some(primary) = system_font().or_else(cjk_fallback_font) {
        let mut width = 0.0f32;
        for ch in text.chars() {
            let font = font_for_char(ch).unwrap_or(primary);
            let (metrics, _) = font.rasterize(ch, font_size);
            width += metrics.advance_width;
        }
        let line_h = primary
            .horizontal_line_metrics(font_size)
            .map(|m| m.new_line_size)
            .unwrap_or(font_size * 1.2);
        (width.max(font_size * 0.5), line_h)
    } else {
        (
            (text.chars().count() as f32) * font_size * 0.62,
            font_size * 1.15,
        )
    }
}

fn draw_centered_text(
    pixmap: &mut Pixmap,
    text: &str,
    cx: f32,
    cy: f32,
    font_size: f32,
    color: RgbaColor,
) {
    let (tw, th) = measure_text(text, font_size);
    draw_text_top_left(pixmap, text, cx - tw * 0.5, cy - th * 0.5, font_size, color);
}

fn draw_text_top_left(
    pixmap: &mut Pixmap,
    text: &str,
    start_x: f32,
    start_y: f32,
    font_size: f32,
    color: RgbaColor,
) {
    let Some(primary_font) = system_font().or_else(cjk_fallback_font) else {
        // Minimal geometric fallback if no system font exists (e.g. stripped container).
        if let Some(rect) = rounded_rect_path(
            start_x,
            start_y + font_size * 0.35,
            font_size * 0.45,
            font_size * 0.45,
            2.0,
        ) {
            pixmap.fill_path(
                &rect,
                &solid_paint(color),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        return;
    };

    let ascent = primary_font
        .horizontal_line_metrics(font_size)
        .map(|m| m.ascent)
        .unwrap_or(font_size * 0.8);
    let baseline_y = start_y + ascent;

    let pw = pixmap.width() as i32;
    let ph = pixmap.height() as i32;
    let data = pixmap.data_mut();

    let mut pen_x = start_x;
    for ch in text.chars() {
        let font = font_for_char(ch).unwrap_or(primary_font);
        let (metrics, bitmap) = font.rasterize(ch, font_size);
        let gx0 = (pen_x + metrics.xmin as f32).round() as i32;
        let gy0 = (baseline_y - metrics.height as f32 - metrics.ymin as f32).round() as i32;

        for row in 0..metrics.height {
            let py = gy0 + row as i32;
            if py < 0 || py >= ph {
                continue;
            }
            for col in 0..metrics.width {
                let px = gx0 + col as i32;
                if px < 0 || px >= pw {
                    continue;
                }
                let cov = bitmap[row * metrics.width + col];
                if cov == 0 {
                    continue;
                }
                let src_a = (f32::from(cov) / 255.0) * (f32::from(color.a) / 255.0);
                let inv_a = 1.0 - src_a;
                let idx = ((py as usize) * (pw as usize) + (px as usize)) * 4;
                // Porter-Duff source-over on premultiplied Pixmap bytes.
                data[idx] = (f32::from(color.r) * src_a + f32::from(data[idx]) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                data[idx + 1] = (f32::from(color.g) * src_a + f32::from(data[idx + 1]) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                data[idx + 2] = (f32::from(color.b) * src_a + f32::from(data[idx + 2]) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                data[idx + 3] = (255.0 * src_a + f32::from(data[idx + 3]) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
        pen_x += metrics.advance_width;
    }
}

fn aspect_ratio_value(preset: AspectRatioPreset) -> Option<f32> {
    match preset {
        AspectRatioPreset::Auto => None,
        AspectRatioPreset::Ratio16x9 => Some(16.0 / 9.0),
        AspectRatioPreset::Ratio4x3 => Some(4.0 / 3.0),
        AspectRatioPreset::Ratio1x1 => Some(1.0),
        AspectRatioPreset::Ratio3x2 => Some(3.0 / 2.0),
    }
}

/// Composite an annotated screenshot onto Kaptu's Background Beautifier canvas
/// (gradient/solid fill, padding, inset, rounded corners, realistic drop shadow, aspect ratio).
fn compose_background(screenshot: &Pixmap, spec: &BackgroundSpec) -> Result<Pixmap> {
    let img_w = screenshot.width() as f32;
    let img_h = screenshot.height() as f32;
    let inset = spec.inset.max(0.0);
    let padding = spec.padding.max(0.0);

    let card_w = img_w + inset * 2.0;
    let card_h = img_h + inset * 2.0;

    let mut canvas_w = (card_w + padding * 2.0).ceil();
    let mut canvas_h = (card_h + padding * 2.0).ceil();

    if let Some(target_ratio) = aspect_ratio_value(spec.aspect_ratio) {
        let current_ratio = canvas_w / canvas_h.max(1.0);
        if current_ratio < target_ratio {
            canvas_w = (canvas_h * target_ratio).ceil();
        } else if current_ratio > target_ratio {
            canvas_h = (canvas_w / target_ratio).ceil();
        }
    }

    let cw = (canvas_w as u32).max(1);
    let ch = (canvas_h as u32).max(1);

    let mut out = Pixmap::new(cw, ch)
        .ok_or_else(|| KaptuError::Render(format!("failed to allocate {cw}x{ch} canvas")))?;

    // 1. Fill background (Transparent / Solid / LinearGradient).
    match &spec.fill {
        BackgroundFill::Transparent => {}
        BackgroundFill::Solid { color } => {
            out.fill(skia_color(*color));
        }
        BackgroundFill::LinearGradient { angle_deg, stops } => {
            if stops.len() >= 2 {
                let rad = (angle_deg - 90.0).to_radians();
                let dx = rad.cos();
                let dy = rad.sin();
                let half_diag = ((canvas_w * dx).abs() + (canvas_h * dy).abs()) * 0.5;
                let cx = canvas_w * 0.5;
                let cy = canvas_h * 0.5;
                let start = Point::from_xy(cx - dx * half_diag, cy - dy * half_diag);
                let end = Point::from_xy(cx + dx * half_diag, cy + dy * half_diag);

                let skia_stops: Vec<SkiaStop> = stops
                    .iter()
                    .map(|s| SkiaStop::new(s.offset.clamp(0.0, 1.0), skia_color(s.color)))
                    .collect();

                if let Some(shader) = LinearGradient::new(
                    start,
                    end,
                    skia_stops,
                    SpreadMode::Pad,
                    Transform::identity(),
                ) {
                    let paint = Paint {
                        shader,
                        anti_alias: true,
                        ..Paint::default()
                    };
                    if let Some(full) = Rect::from_xywh(0.0, 0.0, canvas_w, canvas_h) {
                        out.fill_rect(full, &paint, Transform::identity(), None);
                    }
                }
            } else if let Some(first) = stops.first() {
                out.fill(skia_color(first.color));
            }
        }
    }

    let card_x = ((canvas_w - card_w) * 0.5).round();
    let card_y = ((canvas_h - card_h) * 0.5).round();
    let corner_r = spec.corner_radius.max(0.0);

    // 2. Soft multi-pass Gaussian drop shadow behind the card.
    if spec.shadow_blur > 0.5 && spec.shadow_opacity > 0.01 {
        let shadow_r = (spec.shadow_blur * 0.45).round().clamp(1.0, 48.0) as usize;
        let offset_y = (spec.shadow_blur * 0.28).round();
        if let Some(shadow_path) =
            rounded_rect_path(card_x, card_y + offset_y, card_w, card_h, corner_r)
            && let Some(mut shadow_pm) = Pixmap::new(cw, ch)
        {
            shadow_pm.fill_path(
                &shadow_path,
                &solid_paint(RgbaColor::new(0, 0, 0, 255)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            let mut alpha_buf: Vec<u8> = shadow_pm
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| px[3])
                .collect();
            let mut tmp_alpha = vec![0u8; alpha_buf.len()];
            for _ in 0..3 {
                box_blur_h_alpha(
                    &alpha_buf,
                    &mut tmp_alpha,
                    cw as usize,
                    ch as usize,
                    shadow_r,
                );
                box_blur_v_alpha(
                    &tmp_alpha,
                    &mut alpha_buf,
                    cw as usize,
                    ch as usize,
                    shadow_r,
                );
            }
            let opacity = spec.shadow_opacity.clamp(0.0, 1.0);
            let out_data = out.data_mut();
            for (idx, &a_val) in alpha_buf.iter().enumerate() {
                if a_val == 0 {
                    continue;
                }
                let sa = (f32::from(a_val) / 255.0) * opacity;
                let inv = 1.0 - sa;
                let p = idx * 4;
                out_data[p] = (f32::from(out_data[p]) * inv).round() as u8;
                out_data[p + 1] = (f32::from(out_data[p + 1]) * inv).round() as u8;
                out_data[p + 2] = (f32::from(out_data[p + 2]) * inv).round() as u8;
                out_data[p + 3] = (255.0 * sa + f32::from(out_data[p + 3]) * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
        }
    }

    // 3. Optional Inset frame around screenshot (samples top-left screenshot edge for seamless fit).
    if inset > 0.5
        && let Some(frame_path) = rounded_rect_path(card_x, card_y, card_w, card_h, corner_r)
    {
        let edge_px = screenshot.data();
        let frame_color = if edge_px.len() >= 4 && edge_px[3] > 200 {
            RgbaColor::rgb(edge_px[0], edge_px[1], edge_px[2])
        } else {
            RgbaColor::rgb(24, 26, 34)
        };
        out.fill_path(
            &frame_path,
            &solid_paint(frame_color),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // 4. Composite rounded-corner clipped screenshot onto canvas.
    let img_x = card_x + inset;
    let img_y = card_y + inset;
    let inner_r = if inset > 0.5 {
        (corner_r - inset * 0.6).max(0.0)
    } else {
        corner_r
    };

    let mask = if inner_r > 0.5 {
        Mask::new(cw, ch).and_then(|mut m| {
            let clip_path = rounded_rect_path(img_x, img_y, img_w, img_h, inner_r)?;
            m.fill_path(&clip_path, FillRule::Winding, true, Transform::identity());
            Some(m)
        })
    } else {
        None
    };

    out.draw_pixmap(
        img_x as i32,
        img_y as i32,
        screenshot.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        mask.as_ref(),
    );

    Ok(out)
}

fn box_blur_h_alpha(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let denom = (2 * r + 1) as u32;
    for y in 0..h {
        let row = y * w;
        let mut acc = 0u32;
        for i in -(r as isize)..=(r as isize) {
            let x = i.clamp(0, (w - 1) as isize) as usize;
            acc += u32::from(src[row + x]);
        }
        for x in 0..w {
            dst[row + x] = (acc / denom) as u8;
            let rem = x.saturating_sub(r);
            let add = (x + r + 1).min(w - 1);
            acc = acc + u32::from(src[row + add]) - u32::from(src[row + rem]);
        }
    }
}

fn box_blur_v_alpha(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    let denom = (2 * r + 1) as u32;
    for x in 0..w {
        let mut acc = 0u32;
        for i in -(r as isize)..=(r as isize) {
            let y = i.clamp(0, (h - 1) as isize) as usize;
            acc += u32::from(src[y * w + x]);
        }
        for y in 0..h {
            dst[y * w + x] = (acc / denom) as u8;
            let rem = y.saturating_sub(r);
            let add = (y + r + 1).min(h - 1);
            acc = acc + u32::from(src[add * w + x]) - u32::from(src[rem * w + x]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::LogicalPoint;
    use crate::scene::{AnnotationScene, GradientStop};
    use uuid::Uuid;

    #[test]
    fn encode_rgba_to_bmp_produces_valid_bmp_header() {
        let rgba = vec![
            255, 0, 128, 255, 0, 255, 128, 255, 10, 20, 30, 255, 40, 50, 60, 255,
        ];
        let bmp = encode_rgba_to_bmp(2, 2, &rgba).unwrap();
        assert!(bmp.starts_with(b"BM"));
        assert_eq!(bmp.len(), 54 + 16);
        assert_eq!(&bmp[54..58], &[128, 0, 255, 255]);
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

    #[test]
    fn pixelate_and_vector_annotations_modify_target_pixels() {
        // 80x80 pure black canvas
        let mut rgba = vec![0u8; 80 * 80 * 4];
        for px in rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        // Make top-left 16x16 half red / half white so pixelate averages it.
        for y in 0..16 {
            for x in 0..8 {
                let idx = (y * 80 + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&[200, 0, 0, 255]);
            }
            for x in 8..16 {
                let idx = (y * 80 + x) * 4;
                rgba[idx..idx + 4].copy_from_slice(&[200, 200, 200, 255]);
            }
        }

        let spec = ExportSpec {
            scene: AnnotationScene {
                source_width: 80,
                source_height: 80,
                crop: None,
                items: vec![
                    AnnotationItem::Pixelate {
                        id: Uuid::new_v4(),
                        rect: NormalizedRect {
                            x: 0.0,
                            y: 0.0,
                            width: 16.0,
                            height: 16.0,
                        },
                        block_size: 16,
                    },
                    AnnotationItem::Arrow {
                        id: Uuid::new_v4(),
                        start: LogicalPoint { x: 20.0, y: 40.0 },
                        end: LogicalPoint { x: 60.0, y: 40.0 },
                        color: RgbaColor::rgb(56, 189, 248),
                        stroke_width: 4.0,
                    },
                    AnnotationItem::Counter {
                        id: Uuid::new_v4(),
                        center: LogicalPoint { x: 40.0, y: 60.0 },
                        number: 1,
                        color: RgbaColor::rgb(244, 63, 94),
                        radius: 12.0,
                    },
                ],
            },
            background: BackgroundSpec::default(),
            ..ExportSpec::default()
        };

        let (w, h, out) = render_scene_rgba(80, 80, &rgba, &spec).unwrap();
        assert_eq!((w, h), (80, 80));

        // Secure Mosaic completely destroys the original (200,0,0)/(200,200,200) pixels inside (0..16, 0..16)
        // and synthesizes opaque tiles around the outside ambient background (~20,20,20).
        assert_eq!(out[3], 255);
        assert!(
            out[0] < 90,
            "red secret channel (200) must be replaced by dark ambient synthetic mosaic, got {}",
            out[0]
        );

        // Arrow midpoint (40, 40) should be sky cyan.
        let arrow_idx = (40 * 80 + 40) * 4;
        assert!(out[arrow_idx + 2] > 200);
    }

    #[test]
    fn redaction_modes_are_mathematically_zero_leakage() {
        // Two images with identical exterior background (30, 34, 42) but completely different
        // secret pixels inside three redacted boxes (including overlapping regions!).
        let w = 120u32;
        let h = 80u32;
        let mut img_a = vec![0u8; (w * h * 4) as usize];
        let mut img_b = vec![0u8; (w * h * 4) as usize];
        for px in img_a.as_chunks_mut::<4>().0 {
            *px = [30, 34, 42, 255];
        }
        for px in img_b.as_chunks_mut::<4>().0 {
            *px = [30, 34, 42, 255];
        }

        // Write completely different high-contrast secret patterns inside all three redacted regions.
        for y in 12..64u32 {
            for x in 10..110u32 {
                let idx = ((y * w + x) * 4) as usize;
                // Secret A: bright white/red stripe password pattern
                let stripe = if (x + y) % 3 == 0 { 255 } else { 0 };
                img_a[idx..idx + 4].copy_from_slice(&[255, stripe, 0, 255]);
                // Secret B: completely different cyan/green checkerboard
                let check = if ((x / 2) + (y / 2)) % 2 == 0 {
                    255
                } else {
                    10
                };
                img_b[idx..idx + 4].copy_from_slice(&[0, check, 255, 255]);
            }
        }

        let spec = ExportSpec {
            scene: AnnotationScene {
                source_width: w,
                source_height: h,
                crop: None,
                items: vec![
                    AnnotationItem::Pixelate {
                        id: Uuid::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888),
                        rect: NormalizedRect {
                            x: 10.0,
                            y: 12.0,
                            width: 40.0,
                            height: 52.0,
                        },
                        block_size: 10,
                    },
                    AnnotationItem::Blur {
                        id: Uuid::from_u128(0xaaaa_bbbb_cccc_dddd_eeee_ffff_0000_1111),
                        rect: NormalizedRect {
                            x: 42.0, // intentionally overlaps Pixelate!
                            y: 12.0,
                            width: 38.0,
                            height: 52.0,
                        },
                        radius: 12.0,
                    },
                    AnnotationItem::Redact {
                        id: Uuid::from_u128(0x9999_8888_7777_6666_5555_4444_3333_2222),
                        rect: NormalizedRect {
                            x: 76.0, // intentionally overlaps Blur!
                            y: 12.0,
                            width: 34.0,
                            height: 52.0,
                        },
                        color: RgbaColor::rgb(12, 14, 18),
                    },
                ],
            },
            background: BackgroundSpec::default(),
            ..ExportSpec::default()
        };

        let (_, _, out_a) = render_scene_rgba(w, h, &img_a, &spec).unwrap();
        let (_, _, out_b) = render_scene_rgba(w, h, &img_b, &spec).unwrap();

        // Bit-for-bit identical output proves 0 bits of secret data leaked into the exported image!
        assert_eq!(out_a, out_b);
    }

    #[test]
    fn background_beautifier_applies_padding_gradient_and_aspect_ratio() {
        let rgba = vec![255u8; 100 * 60 * 4];
        let spec = ExportSpec {
            scene: AnnotationScene {
                source_width: 100,
                source_height: 60,
                crop: None,
                items: Vec::new(),
            },
            background: BackgroundSpec {
                enabled: true,
                preset_id: "test-grad".to_string(),
                fill: BackgroundFill::LinearGradient {
                    angle_deg: 90.0,
                    stops: vec![
                        GradientStop {
                            offset: 0.0,
                            color: RgbaColor::rgb(20, 40, 80),
                        },
                        GradientStop {
                            offset: 1.0,
                            color: RgbaColor::rgb(80, 20, 60),
                        },
                    ],
                },
                padding: 20.0,
                inset: 4.0,
                corner_radius: 12.0,
                shadow_blur: 16.0,
                shadow_opacity: 0.4,
                aspect_ratio: AspectRatioPreset::Ratio16x9,
            },
            ..ExportSpec::default()
        };

        let (w, h, out) = render_scene_rgba(100, 60, &rgba, &spec).unwrap();
        // Base size is (100+8+40, 60+8+40) = (148, 108); 16:9 expands width to ceil(108*16/9)=192.
        assert_eq!((w, h), (192, 108));
        // Top-left corner pixel should come from the gradient, not white screenshot.
        assert!(out[0] < 100 && out[2] > 40);
        // Center pixel should be white screenshot.
        let center = ((h as usize / 2) * (w as usize) + (w as usize / 2)) * 4;
        assert_eq!(&out[center..center + 3], &[255, 255, 255]);
    }
}
