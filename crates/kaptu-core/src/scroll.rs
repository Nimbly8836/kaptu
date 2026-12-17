use crate::render::encode_rgba_to_png;
use crate::{KaptuError, Result};

/// Default maximum vertical height (in physical pixels) to keep memory bounded during long scrolls.
pub const DEFAULT_MAX_SCROLL_HEIGHT: u32 = 24_000;

/// Outcome of attempting to stitch a newly captured scrolling frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollStitchOutcome {
    /// No meaningful vertical scroll detected since the previous frame.
    Unchanged,
    /// Successfully matched overlap and appended `added_rows` new vertical pixels.
    Appended { added_rows: u32, total_height: u32 },
    /// Frame changed too drastically (scrolled too fast) to reliably find an overlap.
    NoOverlap,
    /// Reached configured maximum stitched height.
    MaxHeightReached { total_height: u32 },
}

/// Pure-Rust, OS-agnostic incremental vertical image stitcher for Scrolling Capture.
///
/// Automatically detects and preserves static sticky headers/footers while stitching
/// only the actively scrolling content band in the middle.
pub struct ScrollStitcher {
    width: u32,
    frame_height: u32,
    total_height: u32,
    max_height: u32,
    /// Accumulated stitched RGBA8 image (`width * total_height * 4` bytes).
    canvas: Vec<u8>,
    /// Most recently accepted raw frame (`width * frame_height * 4` bytes).
    last_frame: Vec<u8>,
    /// Number of trailing rows currently occupied by a sticky footer at the bottom of `canvas`.
    sticky_footer_rows: u32,
    frames_stitched: usize,
}

impl ScrollStitcher {
    pub fn new(width: u32, height: u32, first_rgba: Vec<u8>) -> Result<Self> {
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width < 8 || height < 24 || first_rgba.len() != expected {
            return Err(KaptuError::InvalidGeometry(format!(
                "invalid initial scroll frame {width}x{} ({} bytes)",
                height,
                first_rgba.len()
            )));
        }
        let last_frame = first_rgba.clone();
        Ok(Self {
            width,
            frame_height: height,
            total_height: height,
            max_height: DEFAULT_MAX_SCROLL_HEIGHT,
            canvas: first_rgba,
            last_frame,
            sticky_footer_rows: 0,
            frames_stitched: 1,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn total_height(&self) -> u32 {
        self.total_height
    }

    pub fn frames_stitched(&self) -> usize {
        self.frames_stitched
    }

    /// Compare `next_rgba` against `last_frame`, estimate downward vertical scroll displacement,
    /// and append newly revealed rows to the stitched canvas.
    pub fn push_frame(&mut self, next_rgba: &[u8]) -> Result<ScrollStitchOutcome> {
        let expected = (self.width as usize)
            .saturating_mul(self.frame_height as usize)
            .saturating_mul(4);
        if next_rgba.len() != expected {
            return Err(KaptuError::InvalidGeometry(format!(
                "scroll frame size mismatch: expected {expected} bytes, got {}",
                next_rgba.len()
            )));
        }

        if self.total_height >= self.max_height {
            return Ok(ScrollStitchOutcome::MaxHeightReached {
                total_height: self.total_height,
            });
        }

        let w = self.width as usize;
        let h = self.frame_height as usize;
        let stride = w * 4;
        // Sample up to ~128 horizontal columns across the middle 80% (ignoring scrollbars on edges).
        let x_start = w / 10;
        let x_end = (w * 9) / 10;
        let sample_span = x_end.saturating_sub(x_start).max(1);
        let step_x = (sample_span / 120).max(1);

        // 1. Identify which rows actually changed between `last_frame` and `next_rgba`.
        let mut changed_rows = vec![false; h];
        let mut changed_count = 0usize;
        for (y, changed) in changed_rows.iter_mut().enumerate() {
            let row_off = y * stride;
            let mut diff_sum = 0u64;
            let mut samples = 0u64;
            let mut x = x_start;
            while x < x_end {
                let idx = row_off + x * 4;
                diff_sum += u64::from(self.last_frame[idx].abs_diff(next_rgba[idx]));
                diff_sum += u64::from(self.last_frame[idx + 1].abs_diff(next_rgba[idx + 1]));
                diff_sum += u64::from(self.last_frame[idx + 2].abs_diff(next_rgba[idx + 2]));
                samples += 3;
                x += step_x;
            }
            if samples > 0 && (diff_sum as f64 / samples as f64) > 2.5 {
                *changed = true;
                changed_count += 1;
            }
        }

        if changed_count < (h / 40).max(3) {
            return Ok(ScrollStitchOutcome::Unchanged);
        }

        // 2. Detect static sticky header/footer bounds from unchanged top/bottom rows.
        let scroll_top = changed_rows.iter().position(|&c| c).unwrap_or(0);
        let scroll_bottom = changed_rows
            .iter()
            .rposition(|&c| c)
            .map(|idx| idx + 1)
            .unwrap_or(h);

        let band_h = scroll_bottom.saturating_sub(scroll_top);
        if band_h < 24 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // 3. Pick a template strip near the bottom of `last_frame`'s scrolling band and slide
        //    it upward inside `next_rgba` to find the downward scroll displacement `dy`.
        let strip_h = (band_h / 5).clamp(14, 48).min(band_h.saturating_sub(8));
        let margin = 2usize.min(band_h.saturating_sub(strip_h) / 2);
        let template_y = scroll_bottom.saturating_sub(strip_h + margin);
        let max_dy = template_y.saturating_sub(scroll_top);
        if max_dy < 4 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // Skip rows inside the template strip by `step_y` for fast coarse matching, then refine.
        let step_y = if strip_h >= 24 { 2 } else { 1 };

        let score_dy = |dy: usize, coarse: bool| -> f64 {
            let sy_step = if coarse { step_y } else { 1 };
            let mut sum = 0u64;
            let mut count = 0u64;
            let mut r = 0;
            while r < strip_h {
                let prev_off = (template_y + r) * stride;
                let next_off = (template_y - dy + r) * stride;
                let mut x = x_start;
                while x < x_end {
                    let pi = prev_off + x * 4;
                    let ni = next_off + x * 4;
                    sum += u64::from(self.last_frame[pi].abs_diff(next_rgba[ni]));
                    sum += u64::from(self.last_frame[pi + 1].abs_diff(next_rgba[ni + 1]));
                    sum += u64::from(self.last_frame[pi + 2].abs_diff(next_rgba[ni + 2]));
                    count += 3;
                    x += step_x;
                }
                r += sy_step;
            }
            if count == 0 {
                255.0
            } else {
                sum as f64 / count as f64
            }
        };

        // Coarse search across all valid downward displacements.
        let mut best_dy = 0usize;
        let mut best_mad = f64::MAX;
        for dy in 4..=max_dy {
            let mad = score_dy(dy, true);
            if mad < best_mad {
                best_mad = mad;
                best_dy = dy;
            }
        }

        // Fine full-row verification around best candidate.
        let refine_lo = best_dy.saturating_sub(2).max(4);
        let refine_hi = (best_dy + 2).min(max_dy);
        best_mad = f64::MAX;
        for dy in refine_lo..=refine_hi {
            let mad = score_dy(dy, false);
            if mad < best_mad {
                best_mad = mad;
                best_dy = dy;
            }
        }

        // Reject low-confidence matches (e.g., user jumped pages or scrolled too fast).
        if best_mad > 14.0 || best_dy < 4 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // 4. Append only the newly revealed rows cleanly, replacing any previous sticky footer
        //    so sticky footers appear ONLY once at the very bottom of the final screenshot.
        let footer_rows = h.saturating_sub(scroll_bottom);
        let prev_footer = self.sticky_footer_rows as usize;
        let remove_tail_rows = prev_footer.max(footer_rows).min(self.total_height as usize);

        if remove_tail_rows > 0 {
            let keep_rows = (self.total_height as usize).saturating_sub(remove_tail_rows);
            self.canvas.truncate(keep_rows * stride);
            self.total_height = keep_rows as u32;
        }

        let new_content_start = scroll_bottom.saturating_sub(best_dy);
        let new_content_end = scroll_bottom;
        let new_rows = new_content_end.saturating_sub(new_content_start);
        let allowed_new = (self.max_height.saturating_sub(self.total_height)) as usize;
        let clamped_new = new_rows.min(allowed_new);

        if clamped_new > 0 {
            let src_start = new_content_start * stride;
            let src_end = (new_content_start + clamped_new) * stride;
            self.canvas
                .extend_from_slice(&next_rgba[src_start..src_end]);
            self.total_height += clamped_new as u32;
        }

        // Re-attach current bottom footer rows once at the bottom.
        let remaining_cap = (self.max_height.saturating_sub(self.total_height)) as usize;
        let attach_footer = footer_rows.min(remaining_cap);
        if attach_footer > 0 {
            let f_start = scroll_bottom * stride;
            let f_end = (scroll_bottom + attach_footer) * stride;
            self.canvas.extend_from_slice(&next_rgba[f_start..f_end]);
            self.total_height += attach_footer as u32;
            self.sticky_footer_rows = attach_footer as u32;
        } else {
            self.sticky_footer_rows = 0;
        }

        self.last_frame.copy_from_slice(next_rgba);
        self.frames_stitched += 1;

        Ok(ScrollStitchOutcome::Appended {
            added_rows: clamped_new as u32,
            total_height: self.total_height,
        })
    }

    /// Encode the stitched RGBA canvas into lossless PNG bytes.
    pub fn finish_png(&self) -> Result<(u32, u32, Vec<u8>)> {
        let png = encode_rgba_to_png(self.width, self.total_height, &self.canvas)?;
        Ok((self.width, self.total_height, png))
    }

    #[cfg(test)]
    pub(crate) fn raw_rgba(&self) -> &[u8] {
        &self.canvas
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Generate a deterministic tall document where each row `y` has a unique color pattern.
    fn make_synthetic_doc(width: u32, total_h: u32) -> Vec<u8> {
        let mut buf = vec![0u8; (width as usize) * (total_h as usize) * 4];
        for y in 0..total_h {
            // Unique non-repeating row signature using prime multipliers.
            let r = ((y * 37 + 13) % 251) as u8;
            let g = ((y * 73 + 59) % 251) as u8;
            let b = ((y * 113 + 97) % 251) as u8;
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                let wave = ((x * 5 + y * 3) % 29) as u8;
                buf[idx] = r.wrapping_add(wave);
                buf[idx + 1] = g.wrapping_add(wave);
                buf[idx + 2] = b;
                buf[idx + 3] = 255;
            }
        }
        buf
    }

    fn slice_viewport(
        doc: &[u8],
        width: u32,
        scroll_y: u32,
        view_h: u32,
        sticky_header: u32,
        sticky_footer: u32,
    ) -> Vec<u8> {
        let stride = (width as usize) * 4;
        let mut frame = vec![0u8; (view_h as usize) * stride];

        // Sticky top header (solid navy)
        for y in 0..sticky_header as usize {
            for x in 0..width as usize {
                let idx = y * stride + x * 4;
                frame[idx..idx + 4].copy_from_slice(&[20, 24, 38, 255]);
            }
        }

        // Scrollable middle content
        let content_h = view_h - sticky_header - sticky_footer;
        for row in 0..content_h as usize {
            let src_y = scroll_y as usize + row;
            let dst_y = sticky_header as usize + row;
            frame[dst_y * stride..(dst_y + 1) * stride]
                .copy_from_slice(&doc[src_y * stride..(src_y + 1) * stride]);
        }

        // Sticky bottom footer (solid charcoal)
        for y in (view_h - sticky_footer) as usize..view_h as usize {
            for x in 0..width as usize {
                let idx = y * stride + x * 4;
                frame[idx..idx + 4].copy_from_slice(&[34, 36, 44, 255]);
            }
        }

        frame
    }

    #[test]
    fn stitches_plain_scrolling_frames_pixel_accurately() {
        let w = 160;
        let view_h = 120;
        let doc = make_synthetic_doc(w, 400);

        let f0 = slice_viewport(&doc, w, 0, view_h, 0, 0);
        let f1 = slice_viewport(&doc, w, 45, view_h, 0, 0);
        let f2 = slice_viewport(&doc, w, 100, view_h, 0, 0);

        let mut stitcher = ScrollStitcher::new(w, view_h, f0.clone()).unwrap();
        assert_eq!(
            stitcher.push_frame(&f0).unwrap(),
            ScrollStitchOutcome::Unchanged
        );
        assert_eq!(
            stitcher.push_frame(&f1).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 45,
                total_height: 165,
            }
        );
        assert_eq!(
            stitcher.push_frame(&f2).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 55,
                total_height: 220,
            }
        );

        assert_eq!(stitcher.frames_stitched(), 3);
        let stride = (w as usize) * 4;
        assert_eq!(stitcher.raw_rgba(), &doc[0..220 * stride]);

        let (pw, ph, png) = stitcher.finish_png().unwrap();
        assert_eq!((pw, ph), (w, 220));
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn stitches_page_with_sticky_header_and_footer_without_duplicating_chrome() {
        let w = 160;
        let view_h = 160;
        let header = 24;
        let footer = 16;
        let doc = make_synthetic_doc(w, 500);

        let f0 = slice_viewport(&doc, w, 0, view_h, header, footer);
        let f1 = slice_viewport(&doc, w, 50, view_h, header, footer);
        let f2 = slice_viewport(&doc, w, 110, view_h, header, footer);

        let mut stitcher = ScrollStitcher::new(w, view_h, f0).unwrap();
        assert_eq!(
            stitcher.push_frame(&f1).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 50,
                total_height: view_h + 50,
            }
        );
        assert_eq!(
            stitcher.push_frame(&f2).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 60,
                total_height: view_h + 110,
            }
        );

        let stride = (w as usize) * 4;
        let stitched = stitcher.raw_rgba();
        // Row 0 is sticky header.
        assert_eq!(&stitched[0..4], &[20, 24, 38, 255]);
        // Middle row (header + 120) should match doc row 120, NOT sticky header/footer!
        let check_row = (header as usize + 120) * stride;
        assert_eq!(
            &stitched[check_row..check_row + stride],
            &doc[120 * stride..121 * stride]
        );
        // Very last row is sticky footer.
        let last_row = (stitcher.total_height() as usize - 1) * stride;
        assert_eq!(&stitched[last_row..last_row + 4], &[34, 36, 44, 255]);
    }
}
