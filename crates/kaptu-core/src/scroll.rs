use crate::render::encode_rgba_to_png;
use crate::{KaptuError, Result};

/// Default maximum vertical height (in physical pixels) to keep memory bounded during long scrolls.
pub const DEFAULT_MAX_SCROLL_HEIGHT: u32 = 24_000;

/// Number of horizontal RGB samples stored per row in the fast cache-hot fingerprint.
const SIG_SAMPLES: usize = 128;
const SIG_STRIDE: usize = SIG_SAMPLES * 3;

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

fn build_row_fingerprints(width: usize, height: usize, rgba: &[u8]) -> (Vec<u8>, Vec<u32>) {
    let stride = width * 4;
    // Preserve left-aligned text/terminal prompts (~2.5% left margin) while skipping
    // right-edge vertical scrollbars (~5% right margin).
    let x_start = width / 40;
    let x_end = (width * 95) / 100;
    let span = x_end.saturating_sub(x_start).max(1);

    let mut xs = [0usize; SIG_SAMPLES];
    for (i, slot) in xs.iter_mut().enumerate() {
        *slot = x_start + (i * span.saturating_sub(1)) / (SIG_SAMPLES - 1).max(1);
    }

    let mut sig = vec![0u8; height * SIG_STRIDE];
    let mut energy = vec![0u32; height];

    for (y, e_slot) in energy.iter_mut().enumerate().take(height) {
        let row_off = y * stride;
        let sig_off = y * SIG_STRIDE;
        let mut row_e = 0u32;
        let mut prev_r = 0u8;
        let mut prev_g = 0u8;
        let mut prev_b = 0u8;

        for (i, &x) in xs.iter().enumerate() {
            let idx = row_off + x * 4;
            let r = rgba[idx];
            let g = rgba[idx + 1];
            let b = rgba[idx + 2];
            let dst = sig_off + i * 3;
            sig[dst] = r;
            sig[dst + 1] = g;
            sig[dst + 2] = b;
            if i > 0 {
                row_e += u32::from(r.abs_diff(prev_r))
                    + u32::from(g.abs_diff(prev_g))
                    + u32::from(b.abs_diff(prev_b));
            }
            prev_r = r;
            prev_g = g;
            prev_b = b;
        }
        *e_slot = row_e;
    }

    // Add vertical edge gradient so horizontal dividers/rules also count as textured features.
    for (y, e_slot) in energy.iter_mut().enumerate().take(height).skip(1) {
        let cur = y * SIG_STRIDE;
        let above = (y - 1) * SIG_STRIDE;
        let mut ve = 0u32;
        for k in 0..SIG_STRIDE {
            ve += u32::from(sig[cur + k].abs_diff(sig[above + k]));
        }
        *e_slot += ve / 2;
    }

    (sig, energy)
}

#[inline]
fn sig_row_mad(sig_a: &[u8], y_a: usize, sig_b: &[u8], y_b: usize) -> f64 {
    let off_a = y_a * SIG_STRIDE;
    let off_b = y_b * SIG_STRIDE;
    let mut sum = 0u32;
    for k in 0..SIG_STRIDE {
        sum += u32::from(sig_a[off_a + k].abs_diff(sig_b[off_b + k]));
    }
    f64::from(sum) / (SIG_STRIDE as f64)
}

/// Pure-Rust, OS-agnostic incremental vertical image stitcher for Scrolling Capture.
///
/// Uses global texture-weighted full-overlap matching across the entire scrolling band
/// plus clean-seam selection so webpages with blank white margins, sticky headers/footers,
/// Retina subpixel text, and fast trackpad scrolling stitch seamlessly without broken seams.
pub struct ScrollStitcher {
    width: u32,
    frame_height: u32,
    total_height: u32,
    max_height: u32,
    /// Accumulated stitched RGBA8 image (`width * total_height * 4` bytes).
    canvas: Vec<u8>,
    /// Most recently accepted raw frame (`width * frame_height * 4` bytes).
    last_frame: Vec<u8>,
    /// Cached row fingerprints & texture energy for `last_frame`.
    last_sig: Vec<u8>,
    last_energy: Vec<u32>,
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
        let (last_sig, last_energy) =
            build_row_fingerprints(width as usize, height as usize, &first_rgba);
        let last_frame = first_rgba.clone();
        Ok(Self {
            width,
            frame_height: height,
            total_height: height,
            max_height: DEFAULT_MAX_SCROLL_HEIGHT,
            canvas: first_rgba,
            last_frame,
            last_sig,
            last_energy,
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

        let (next_sig, next_energy) = build_row_fingerprints(w, h, next_rgba);

        // 1. Identify which rows actually changed between `last_frame` and `next_rgba`.
        let mut changed_rows = vec![false; h];
        let mut changed_count = 0usize;
        for (y, changed) in changed_rows.iter_mut().enumerate() {
            if sig_row_mad(&self.last_sig, y, &next_sig, y) > 1.5 {
                *changed = true;
                changed_count += 1;
            }
        }

        if changed_count < (h / 60).max(3) {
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
        let min_overlap = (band_h / 6).clamp(18, 80);
        let max_dy = band_h.saturating_sub(min_overlap);
        if band_h < 24 || max_dy < 3 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // Determine a texture threshold so blank/solid background rows cannot mask misaligned text,
        // while staying sensitive enough for low-contrast dark-mode terminals and code editors.
        let mut max_e = 0u32;
        for &e in &self.last_energy[scroll_top..scroll_bottom] {
            if e > max_e {
                max_e = e;
            }
        }
        let tex_threshold = (max_e / 16).max(60);

        // Score a candidate downward displacement `dy` across the ENTIRE overlapping scrolling band
        // `[scroll_top + dy .. scroll_bottom]`, returning `(combined_score, full_mad, textured_mad)`.
        let score_overlap_sig = |dy: usize, max_samples: usize| -> (f64, f64, f64) {
            let overlap_h = scroll_bottom.saturating_sub(scroll_top + dy);
            if overlap_h < 8 {
                return (255.0, 255.0, 255.0);
            }
            let step = (overlap_h / max_samples).max(1);
            let mut full_sum = 0.0f64;
            let mut full_cnt = 0usize;
            let mut tex_sum = 0.0f64;
            let mut tex_cnt = 0usize;

            let mut prev_y = scroll_top + dy;
            while prev_y < scroll_bottom {
                let next_y = prev_y - dy;
                let mad = sig_row_mad(&self.last_sig, prev_y, &next_sig, next_y);
                full_sum += mad;
                full_cnt += 1;
                if self.last_energy[prev_y] >= tex_threshold || next_energy[next_y] >= tex_threshold
                {
                    tex_sum += mad;
                    tex_cnt += 1;
                }
                prev_y += step;
            }

            let full_mad = if full_cnt > 0 {
                full_sum / full_cnt as f64
            } else {
                255.0
            };
            let tex_mad = if tex_cnt >= 3 {
                tex_sum / tex_cnt as f64
            } else {
                full_mad
            };
            // Heavily weight textured rows so blank margins can NEVER fool the matcher.
            let combined = tex_mad * 0.72 + full_mad * 0.28;
            (combined, full_mad, tex_mad)
        };

        // 3. Global coarse search across ALL valid downward displacements `3..=max_dy`.
        let dy_step = if max_dy > 640 {
            4
        } else if max_dy > 200 {
            2
        } else {
            1
        };
        let min_sep = (band_h / 16).clamp(8, 28);
        let mut candidates: Vec<(usize, f64)> = Vec::with_capacity(7);

        let mut dy = 3usize;
        while dy <= max_dy {
            let (score, _, _) = score_overlap_sig(dy, 36);
            if let Some(existing) = candidates
                .iter_mut()
                .find(|(c_dy, _)| c_dy.abs_diff(dy) < min_sep)
            {
                if score < existing.1 {
                    *existing = (dy, score);
                }
            } else {
                candidates.push((dy, score));
                candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
                if candidates.len() > 6 {
                    candidates.pop();
                }
            }
            dy += dy_step;
        }

        // 4. Fine 1px refinement & dense verification across top candidates.
        let mut best_dy = 0usize;
        let mut best_score = f64::MAX;
        let mut best_full_mad = f64::MAX;
        let mut best_tex_mad = f64::MAX;

        for (cand_dy, _) in candidates {
            let lo = cand_dy.saturating_sub(dy_step + 1).max(3);
            let hi = (cand_dy + dy_step + 1).min(max_dy);
            for test_dy in lo..=hi {
                let (score, full_mad, tex_mad) = score_overlap_sig(test_dy, 96);
                if score < best_score {
                    best_score = score;
                    best_dy = test_dy;
                    best_full_mad = full_mad;
                    best_tex_mad = tex_mad;
                }
            }
        }

        // Strict verification on BOTH full overlap AND textured (text/UI) rows eliminates
        // misaligned/broken seams on real webpages while tolerating macOS Retina subpixel AA.
        if best_dy < 3 || best_full_mad > 11.0 || best_tex_mad > 14.0 {
            return Ok(ScrollStitchOutcome::NoOverlap);
        }

        // 5. Find the cleanest seam row near `overlap_end` so transient bottom-edge artifacts
        //    (e.g. fading scrollbars or hover glow) never create visible horizontal cuts.
        let footer_rows = h.saturating_sub(scroll_bottom);
        let prev_footer = self.sticky_footer_rows as usize;
        let mut overlap_end = scroll_bottom.min(h.saturating_sub(prev_footer));

        let seam_search = (overlap_end.saturating_sub(scroll_top + best_dy) / 3).min(24);
        if seam_search > 0 && overlap_end > best_dy {
            let base_err = sig_row_mad(
                &self.last_sig,
                overlap_end - 1,
                &next_sig,
                overlap_end - 1 - best_dy,
            );
            if base_err > 10.0 {
                let mut clean_end = overlap_end;
                let mut clean_err = base_err;
                for back in 1..=seam_search {
                    let y = overlap_end - 1 - back;
                    if y < scroll_top + best_dy {
                        break;
                    }
                    let err = sig_row_mad(&self.last_sig, y, &next_sig, y - best_dy);
                    if err < clean_err {
                        clean_err = err;
                        clean_end = y + 1;
                    }
                    if err <= 4.0 {
                        break;
                    }
                }
                overlap_end = clean_end;
            }
        }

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
        self.last_sig = next_sig;
        self.last_energy = next_energy;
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

    #[test]
    fn rejects_unrelated_jump_instead_of_producing_broken_seam() {
        let w = 200u32;
        let view_h = 160u32;
        let doc = make_synthetic_doc(w, 400);

        let f0 = slice_viewport(&doc, w, 0, view_h, 0, 0);
        // Completely unrelated second page (inverted channels & distinct horizontal pattern).
        let mut f_unrelated = vec![0u8; f0.len()];
        for y in 0..view_h as usize {
            for x in 0..w as usize {
                let idx = (y * w as usize + x) * 4;
                f_unrelated[idx] = ((x * 17 + y * 5) % 255) as u8;
                f_unrelated[idx + 1] = ((x * 9 + y * 23) % 255) as u8;
                f_unrelated[idx + 2] =
                    (255u32.saturating_sub((x as u32 * 3 + y as u32) % 255)) as u8;
                f_unrelated[idx + 3] = 255;
            }
        }

        let mut stitcher = ScrollStitcher::new(w, view_h, f0).unwrap();
        assert_eq!(
            stitcher.push_frame(&f_unrelated).unwrap(),
            ScrollStitchOutcome::NoOverlap
        );
        assert_eq!(stitcher.total_height(), view_h);
    }
}
