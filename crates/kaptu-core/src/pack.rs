use image::{GenericImage, Rgba, RgbaImage};

use crate::render::encode_rgba_to_png;
use crate::{KaptuError, Result};

/// Standard IEEE 802.3 CRC-32 checksum used by ZIP archives.
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Package multiple named byte payloads (e.g. already-compressed PNG screenshots)
/// into a 100% standard Store-mode ZIP archive with zero extra crate dependencies.
pub fn pack_files_to_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut central_dir = Vec::new();

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let size = data.len() as u32;
        let local_offset = archive.len() as u32;

        // Local File Header (30 bytes + name)
        archive.extend_from_slice(&0x0403_4B50u32.to_le_bytes()); // signature
        archive.extend_from_slice(&20u16.to_le_bytes()); // version needed (2.0)
        archive.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        archive.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        archive.extend_from_slice(&0u16.to_le_bytes()); // mod time
        archive.extend_from_slice(&0u16.to_le_bytes()); // mod date
        archive.extend_from_slice(&crc.to_le_bytes());
        archive.extend_from_slice(&size.to_le_bytes()); // compressed size
        archive.extend_from_slice(&size.to_le_bytes()); // uncompressed size
        archive.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        archive.extend_from_slice(&0u16.to_le_bytes()); // extra len
        archive.extend_from_slice(name_bytes);
        archive.extend_from_slice(data);

        // Central Directory Header (46 bytes + name)
        central_dir.extend_from_slice(&0x0201_4B50u32.to_le_bytes()); // signature
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 flag
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // method = Store
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod time
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // mod date
        central_dir.extend_from_slice(&crc.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&size.to_le_bytes());
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // disk start
        central_dir.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central_dir.extend_from_slice(&local_offset.to_le_bytes());
        central_dir.extend_from_slice(name_bytes);
    }

    let cd_offset = archive.len() as u32;
    let cd_size = central_dir.len() as u32;
    let count = entries.len() as u16;
    archive.extend_from_slice(&central_dir);

    // End of Central Directory Record (22 bytes)
    archive.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes()); // disk number
    archive.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    archive.extend_from_slice(&count.to_le_bytes());
    archive.extend_from_slice(&count.to_le_bytes());
    archive.extend_from_slice(&cd_size.to_le_bytes());
    archive.extend_from_slice(&cd_offset.to_le_bytes());
    archive.extend_from_slice(&0u16.to_le_bytes()); // comment len

    archive
}

/// Stitch multiple PNG screenshots into a single balanced grid collage PNG with clean padding.
pub fn stitch_pngs_to_collage(
    png_blobs: &[Vec<u8>],
    gap: u32,
    padding: u32,
) -> Result<(u32, u32, Vec<u8>)> {
    if png_blobs.is_empty() {
        return Err(KaptuError::InvalidGeometry(
            "cannot create collage from empty selection".to_string(),
        ));
    }

    let images: Vec<RgbaImage> = png_blobs
        .iter()
        .map(|bytes| {
            image::load_from_memory(bytes)
                .map(|img| img.to_rgba8())
                .map_err(|err| {
                    KaptuError::Render(format!("failed to decode PNG for collage: {err}"))
                })
        })
        .collect::<Result<Vec<_>>>()?;

    let count = images.len();
    let cols = (count as f64).sqrt().ceil() as usize;
    let rows = count.div_ceil(cols);

    // Compute per-column max width and per-row max height so each image keeps sharp 1:1 pixels.
    let mut col_widths = vec![0u32; cols];
    let mut row_heights = vec![0u32; rows];
    for (idx, img) in images.iter().enumerate() {
        let r = idx / cols;
        let c = idx % cols;
        col_widths[c] = col_widths[c].max(img.width());
        row_heights[r] = row_heights[r].max(img.height());
    }

    let total_w: u32 = padding * 2
        + col_widths.iter().sum::<u32>()
        + gap.saturating_mul(cols.saturating_sub(1) as u32);
    let total_h: u32 = padding * 2
        + row_heights.iter().sum::<u32>()
        + gap.saturating_mul(rows.saturating_sub(1) as u32);

    // Deep slate backdrop matching Kaptu's aesthetic.
    let mut canvas = RgbaImage::from_pixel(total_w, total_h, Rgba([18, 20, 26, 255]));

    let mut y = padding;
    for (r, &row_h) in row_heights.iter().enumerate() {
        let mut x = padding;
        for (c, &col_w) in col_widths.iter().enumerate() {
            let idx = r * cols + c;
            if let Some(img) = images.get(idx) {
                let offset_x = x + (col_w - img.width()) / 2;
                let offset_y = y + (row_h - img.height()) / 2;
                canvas
                    .copy_from(img, offset_x, offset_y)
                    .map_err(|err| KaptuError::Render(err.to_string()))?;
            }
            x += col_w + gap;
        }
        y += row_h + gap;
    }

    let png = encode_rgba_to_png(total_w, total_h, canvas.as_raw())?;
    Ok((total_w, total_h, png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_packer_writes_valid_store_archive_with_crc32() {
        let zip = pack_files_to_zip(&[("a.txt", b"hello"), ("b.txt", b"kaptu")]);
        assert_eq!(&zip[0..4], &0x0403_4B50u32.to_le_bytes());
        assert_eq!(
            &zip[zip.len() - 22..zip.len() - 18],
            &0x0605_4B50u32.to_le_bytes()
        );
        // Standard CRC-32 of "hello" is 0x3610A686.
        assert_eq!(crc32_ieee(b"hello"), 0x3610_A686);
    }

    #[test]
    fn collage_stitches_two_pngs_side_by_side() {
        let p1 = encode_rgba_to_png(10, 20, &vec![255u8; 10 * 20 * 4]).unwrap();
        let p2 = encode_rgba_to_png(14, 16, &vec![128u8; 14 * 16 * 4]).unwrap();
        let (w, h, out) = stitch_pngs_to_collage(&[p1, p2], 8, 12).unwrap();
        assert_eq!(w, 12 + 10 + 8 + 14 + 12);
        assert_eq!(h, 12 + 20 + 12);
        assert!(out.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
