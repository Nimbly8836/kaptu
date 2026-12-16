use kaptu_core::{CaptureBackend, CapturedFrame, DisplayFrameMeta, KaptuError, Result};

/// Wayland screencopy (`libwayshot`) capture backend for Omarchy / Hyprland.
#[derive(Debug, Default)]
pub struct WayshotCaptureBackend;

#[cfg(target_os = "linux")]
impl WayshotCaptureBackend {
    fn output_to_meta(
        output: &libwayshot::OutputInfo,
        override_physical: Option<(u32, u32)>,
        is_primary: bool,
    ) -> DisplayFrameMeta {
        let pos = output.logical_position();
        let logical = output.logical_size();
        let phys = output.physical_size();
        let (physical_width, physical_height) =
            override_physical.unwrap_or((phys.width, phys.height));

        let logical_width = if logical.width > 0 {
            logical.width as f64
        } else {
            physical_width as f64
        };
        let logical_height = if logical.height > 0 {
            logical.height as f64
        } else {
            physical_height as f64
        };

        let scale_factor = if logical_width > 0.0 {
            (physical_width as f64 / logical_width).max(0.1)
        } else {
            1.0
        };

        let display_name = if output.description.trim().is_empty() {
            output.name.clone()
        } else {
            output.description.clone()
        };

        DisplayFrameMeta {
            id: output.name.clone(),
            name: display_name,
            logical_x: pos.x as f64,
            logical_y: pos.y as f64,
            logical_width,
            logical_height,
            physical_width,
            physical_height,
            scale_factor,
            is_primary,
        }
    }

    fn primary_index(outputs: &[libwayshot::OutputInfo]) -> usize {
        outputs
            .iter()
            .position(|out| {
                let p = out.logical_position();
                p.x == 0 && p.y == 0
            })
            .unwrap_or(0)
    }

    fn capture_output(
        conn: &libwayshot::WayshotConnection,
        output: &libwayshot::OutputInfo,
        is_primary: bool,
    ) -> Result<CapturedFrame> {
        let img = conn
            .screenshot_single_output(output, false)
            .map_err(|err| {
                KaptuError::Capture(format!("libwayshot failed for {}: {err}", output.name))
            })?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let meta = Self::output_to_meta(output, Some((w, h)), is_primary);
        CapturedFrame::new(meta, rgba.into_raw())
    }
}

#[cfg(target_os = "linux")]
impl CaptureBackend for WayshotCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        let conn = libwayshot::WayshotConnection::new()
            .map_err(|err| KaptuError::Capture(format!("Wayland connection failed: {err}")))?;
        let outputs = conn.get_all_outputs();
        let primary = Self::primary_index(outputs);

        Ok(outputs
            .iter()
            .enumerate()
            .map(|(idx, out)| Self::output_to_meta(out, None, idx == primary))
            .collect())
    }

    fn capture_display(&self, display_id: &str) -> Result<CapturedFrame> {
        let conn = libwayshot::WayshotConnection::new()
            .map_err(|err| KaptuError::Capture(format!("Wayland connection failed: {err}")))?;
        let outputs = conn.get_all_outputs();
        let primary = Self::primary_index(outputs);

        let (idx, output) = outputs
            .iter()
            .enumerate()
            .find(|(_, out)| out.name == display_id)
            .ok_or_else(|| {
                KaptuError::Capture(format!("display '{display_id}' not found on Wayland"))
            })?;

        Self::capture_output(&conn, output, idx == primary)
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        let conn = libwayshot::WayshotConnection::new()
            .map_err(|err| KaptuError::Capture(format!("Wayland connection failed: {err}")))?;
        let outputs = conn.get_all_outputs();
        let primary = Self::primary_index(outputs);

        let mut frames = Vec::with_capacity(outputs.len());
        for (idx, output) in outputs.iter().enumerate() {
            frames.push(Self::capture_output(&conn, output, idx == primary)?);
        }
        Ok(frames)
    }
}

#[cfg(not(target_os = "linux"))]
impl CaptureBackend for WayshotCaptureBackend {
    fn list_displays(&self) -> Result<Vec<DisplayFrameMeta>> {
        Err(KaptuError::NotImplemented(
            "WayshotCaptureBackend is Linux-only",
        ))
    }

    fn capture_display(&self, _display_id: &str) -> Result<CapturedFrame> {
        Err(KaptuError::NotImplemented(
            "WayshotCaptureBackend is Linux-only",
        ))
    }

    fn capture_all(&self) -> Result<Vec<CapturedFrame>> {
        Err(KaptuError::NotImplemented(
            "WayshotCaptureBackend is Linux-only",
        ))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod live_tests {
    use super::*;
    use crate::HyprlandWindowLocator;
    use kaptu_core::WindowLocator;
    use kaptu_core::render::encode_rgba_to_bmp;
    use std::time::Instant;

    #[test]
    #[ignore = "requires live Wayland/Hyprland session"]
    fn live_wayshot_and_hyprland_smoke() {
        let t0 = Instant::now();
        let displays = WayshotCaptureBackend
            .list_displays()
            .expect("list_displays");
        assert!(!displays.is_empty(), "expected at least one Wayland output");
        println!("displays ({:?}): {:#?}", t0.elapsed(), displays);

        let t1 = Instant::now();
        let windows = HyprlandWindowLocator
            .list_visible_windows()
            .expect("list_visible_windows");
        println!("windows ({:?}): count={}", t1.elapsed(), windows.len());

        let t2 = Instant::now();
        let frame = WayshotCaptureBackend
            .capture_display(&displays[0].id)
            .expect("capture_display");
        println!(
            "captured {}x{} ({:?})",
            frame.meta.physical_width,
            frame.meta.physical_height,
            t2.elapsed()
        );

        let t3 = Instant::now();
        let bmp = encode_rgba_to_bmp(
            frame.meta.physical_width,
            frame.meta.physical_height,
            &frame.rgba,
        )
        .expect("encode_rgba_to_bmp");
        println!("uncompressed bmp {} bytes ({:?})", bmp.len(), t3.elapsed());
    }
}
