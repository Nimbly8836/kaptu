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
/// Automatically detects and preserves static sticky headers/footers while using
/// texture-aware template selection and full-overlap verification so webpages with
/// large blank margins, Retina subpixel text, and sticky bars stitch cleanly.
pub struct ScrollStitcher {
    width: u32,
    frame_height: u32,
    total_height: u32,
    max_height: u32,
    /// Accumulated stitched RGBA8 image (`width * total_height * 4` bytes).
    canvas: Vec<u8>,
    /// Most recently accepted raw frame (`width * frame_height * 4` bytes).
    last_frame: Vec<u8>,
    /// Number of trailing rows currently occupied by a sticky/unchanged footer at the bottom of `canvas`.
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
        // Sample ~128 horizontal columns across the middle ~84% (ignoring scrollbars on edges).
        let x_start = w / 12;
        let x_end = (w * 11) / 12;
        let sample_span = x_end.saturating_sub(x_start).max(1);
        let step_x = (sample_span / 128).max(1);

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
            if samples > 0 && (diff_sum as f64 / samples as f64) > 2.2 {
                *changed = true;
                changed_count += 1;
            }
        }

        if changed_count < (h / 50).max(2) {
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
        if band_h < 20 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // 3. Compute horizontal texture energy per row in `last_frame` so we anchor the
        //    template strip on visually rich content (text/UI/images) rather than blank margins.
        let mut row_energy = vec![0u64; h];
        for (y, slot) in row_energy
            .iter_mut()
            .enumerate()
            .take(scroll_bottom)
            .skip(scroll_top)
        {
            let row_off = y * stride;
            let mut energy = 0u64;
            let mut x = x_start + step_x;
            while x < x_end {
                let cur = row_off + x * 4;
                let prev = row_off + (x - step_x) * 4;
                energy += u64::from(self.last_frame[cur].abs_diff(self.last_frame[prev]));
                energy += u64::from(self.last_frame[cur + 1].abs_diff(self.last_frame[prev + 1]));
                energy += u64::from(self.last_frame[cur + 2].abs_diff(self.last_frame[prev + 2]));
                x += step_x;
            }
            // Also include vertical gradient so horizontal rules/bars count as features.
            if y > scroll_top {
                let above_off = (y - 1) * stride;
                let mut vx = x_start;
                while vx < x_end {
                    let cur = row_off + vx * 4;
                    let abv = above_off + vx * 4;
                    energy += u64::from(self.last_frame[cur].abs_diff(self.last_frame[abv]));
                    energy +=
                        u64::from(self.last_frame[cur + 1].abs_diff(self.last_frame[abv + 1]));
                    energy +=
                        u64::from(self.last_frame[cur + 2].abs_diff(self.last_frame[abv + 2]));
                    vx += step_x;
                }
            }
            *slot = energy;
        }

        let strip_h = (band_h / 4).clamp(16, 96).min(band_h.saturating_sub(8));
        let margin = 2usize.min(band_h.saturating_sub(strip_h) / 2);
        let max_ty = scroll_bottom.saturating_sub(strip_h + margin);
        // Prefer lower 65% of scrolling band so we support large downward scroll displacements.
        let min_ty = (scroll_top + band_h / 3).min(max_ty);

        let mut template_y = max_ty;
        let mut best_energy = 0u64;
        let ty_step = (strip_h / 4).clamp(1, 8);
        let mut cand_ty = max_ty;
        loop {
            let energy: u64 = row_energy[cand_ty..cand_ty + strip_h].iter().sum();
            // Slight bias toward lower `cand_ty` (larger max_dy) when energy is comparable.
            if energy > best_energy + best_energy / 8 || best_energy == 0 {
                best_energy = energy;
                template_y = cand_ty;
            }
            if cand_ty <= min_ty {
                break;
            }
            cand_ty = cand_ty.saturating_sub(ty_step).max(min_ty);
        }

        let max_dy = template_y.saturating_sub(scroll_top);
        if max_dy < 2 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        let row_mad = |prev_y: usize, next_y: usize| -> f64 {
            let prev_off = prev_y * stride;
            let next_off = next_y * stride;
            let mut sum = 0u64;
            let mut count = 0u64;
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
            if count == 0 {
                255.0
            } else {
                sum as f64 / count as f64
            }
        };

        let strip_step_y = if strip_h >= 48 {
            3
        } else if strip_h >= 24 {
            2
        } else {
            1
        };

        let score_strip = |dy: usize, coarse: bool| -> f64 {
            let sy_step = if coarse { strip_step_y } else { 1 };
            let mut sum = 0.0f64;
            let mut rows = 0usize;
            let mut r = 0;
            while r < strip_h {
                sum += row_mad(template_y + r, template_y - dy + r);
                rows += 1;
                r += sy_step;
            }
            if rows == 0 { 255.0 } else { sum / rows as f64 }
        };

        // Full-overlap verification across up to 24 evenly distributed rows of the entire
        // scrolling overlap `[scroll_top + dy .. scroll_bottom]`.
        let score_full_overlap = |dy: usize| -> f64 {
            let overlap_h = scroll_bottom.saturating_sub(scroll_top + dy);
            if overlap_h < 6 {
                return 255.0;
            }
            let sample_rows = 24usize.min(overlap_h);
            let mut sum = 0.0f64;
            for i in 0..sample_rows {
                let prev_y = scroll_top
                    + dy
                    + (i * overlap_h.saturating_sub(1)) / sample_rows.saturating_sub(1).max(1);
                let next_y = prev_y - dy;
                sum += row_mad(prev_y, next_y);
            }
            sum / sample_rows as f64
        };

        // 4. Coarse search collecting up to 4 distinct local minima (handles repeating lists/rows).
        let dy_step = if max_dy > 480 {
            4
        } else if max_dy > 160 {
            2
        } else {
            1
        };
        let mut top_candidates: Vec<(usize, f64)> = Vec::with_capacity(5);
        let min_sep = (strip_h / 2).max(8);

        let mut dy = 2usize;
        while dy <= max_dy {
            let mad = score_strip(dy, true);
            if let Some(existing) = top_candidates
                .iter_mut()
                .find(|(c_dy, _)| c_dy.abs_diff(dy) < min_sep)
            {
                if mad < existing.1 {
                    *existing = (dy, mad);
                }
            } else {
                top_candidates.push((dy, mad));
                top_candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
                if top_candidates.len() > 4 {
                    top_candidates.pop();
                }
            }
            dy += dy_step;
        }

        // 5. Refine each candidate pixel-by-pixel and verify across the FULL overlap band.
        let mut best_dy = 0usize;
        let mut best_full_mad = f64::MAX;
        for (cand_dy, _) in top_candidates {
            let refine_lo = cand_dy.saturating_sub(dy_step + 1).max(2);
            let refine_hi = (cand_dy + dy_step + 1).min(max_dy);
            let mut local_best_dy = cand_dy;
            let mut local_best_strip = f64::MAX;
            for test_dy in refine_lo..=refine_hi {
                let m = score_strip(test_dy, false);
                if m < local_best_strip {
                    local_best_strip = m;
                    local_best_dy = test_dy;
                }
            }
            let full_mad = score_full_overlap(local_best_dy);
            if full_mad < best_full_mad {
                best_full_mad = full_mad;
                best_dy = local_best_dy;
            }
        }

        // Reject low-confidence matches (e.g. user jumped pages or scrolled too fast).
        // Threshold 18.0 tolerates macOS Retina subpixel font AA while rejecting mismatches.
        if best_full_mad > 18.0 || best_dy < 2 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // 6. Append newly revealed rows seamlessly without duplicating sticky footers OR
        //    dropping rows when a blank bottom margin scrolls into real content.
        let footer_rows = h.saturating_sub(scroll_bottom);
        let prev_footer = self.sticky_footer_rows as usize;
        let overlap_end = scroll_bottom.min(h.saturating_sub(prev_footer));
        let remove_tail_rows = h
            .saturating_sub(overlap_end)
            .min(self.total_height as usize);

        if remove_tail_rows > 0 {
            let keep_rows = (self.total_height as usize).saturating_sub(remove_tail_rows);
            self.canvas.truncate(keep_rows * stride);
            self.total_height = keep_rows as u32;
        }

        let new_content_start = overlap_end.saturating_sub(best_dy);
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

        // Re-attach current bottom sticky/footer rows once at the bottom.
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
            added_rows: best_dy as u32,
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

    #[test]
    fn stitches_sparse_webpage_with_blank_white_bands_accurately() {
        let w = 200u32;
        let total_h = 500u32;
        let view_h = 180u32;
        let stride = (w as usize) * 4;

        // White background with distinct colored "paragraphs" separated by 50px blank white gaps.
        let mut doc = vec![255u8; (total_h as usize) * stride];
        for para in 0..5u32 {
            let y0 = 20 + para * 90;
            for y in y0..(y0 + 36).min(total_h) {
                for x in 30..(w - 30) {
                    let idx = (y as usize) * stride + (x as usize) * 4;
                    let glyph = (((x + para * 17) * 13 + y * 7) % 180) as u8;
                    doc[idx] = (40 + para as u8 * 35).wrapping_add(glyph / 3);
                    doc[idx + 1] = (70 + (y % 40) as u8).wrapping_add(glyph / 4);
                    doc[idx + 2] = 180u8.saturating_sub(para as u8 * 25);
                    doc[idx + 3] = 255;
                }
            }
        }

        let f0 = slice_viewport(&doc, w, 0, view_h, 0, 0);
        let f1 = slice_viewport(&doc, w, 52, view_h, 0, 0);
        let f2 = slice_viewport(&doc, w, 118, view_h, 0, 0);

        let mut stitcher = ScrollStitcher::new(w, view_h, f0).unwrap();
        assert_eq!(
            stitcher.push_frame(&f1).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 52,
                total_height: view_h + 52,
            }
        );
        assert_eq!(
            stitcher.push_frame(&f2).unwrap(),
            ScrollStitchOutcome::Appended {
                added_rows: 66,
                total_height: view_h + 118,
            }
        );
        assert_eq!(
            stitcher.raw_rgba(),
            &doc[0..(view_h + 118) as usize * stride]
        );
    }
}
