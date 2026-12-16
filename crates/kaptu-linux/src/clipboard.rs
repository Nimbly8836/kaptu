use kaptu_core::{ClipboardBackend, KaptuError, Result};

/// Wayland clipboard backend (`wl-clipboard-rs`).
#[derive(Debug, Default)]
pub struct WaylandClipboardBackend;

#[cfg(target_os = "linux")]
impl ClipboardBackend for WaylandClipboardBackend {
    fn write_png(&self, png_bytes: &[u8]) -> Result<()> {
        use wl_clipboard_rs::copy::{MimeType, Options, Source};

        let opts = Options::new();
        opts.copy(
            Source::Bytes(png_bytes.to_vec().into_boxed_slice()),
            MimeType::Specific("image/png".to_string()),
        )
        .map_err(|err| KaptuError::Clipboard(format!("wl-clipboard-rs write_png failed: {err}")))
    }

    fn write_text(&self, text: &str) -> Result<()> {
        use wl_clipboard_rs::copy::{MimeType, Options, Source};

        let opts = Options::new();
        opts.copy(
            Source::Bytes(text.as_bytes().to_vec().into_boxed_slice()),
            MimeType::Text,
        )
        .map_err(|err| KaptuError::Clipboard(format!("wl-clipboard-rs write_text failed: {err}")))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        use std::io::Read;
        use wl_clipboard_rs::paste::{ClipboardType, Error, MimeType, Seat, get_contents};

        match get_contents(
            ClipboardType::Regular,
            Seat::Unspecified,
            MimeType::Specific("image/png"),
        ) {
            Ok((mut pipe, _)) => {
                let mut bytes = Vec::new();
                pipe.read_to_end(&mut bytes).map_err(|err| {
                    KaptuError::Clipboard(format!("failed reading clipboard PNG stream: {err}"))
                })?;
                Ok(Some(bytes))
            }
            Err(Error::NoSeats | Error::ClipboardEmpty | Error::NoMimeType) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(format!(
                "wl-clipboard-rs read_png failed: {err}"
            ))),
        }
    }

    fn read_text(&self) -> Result<Option<String>> {
        use std::io::Read;
        use wl_clipboard_rs::paste::{ClipboardType, Error, MimeType, Seat, get_contents};

        match get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Text) {
            Ok((mut pipe, _)) => {
                let mut text = String::new();
                pipe.read_to_string(&mut text).map_err(|err| {
                    KaptuError::Clipboard(format!("failed reading clipboard text stream: {err}"))
                })?;
                Ok(Some(text))
            }
            Err(Error::NoSeats | Error::ClipboardEmpty | Error::NoMimeType) => Ok(None),
            Err(err) => Err(KaptuError::Clipboard(format!(
                "wl-clipboard-rs read_text failed: {err}"
            ))),
        }
    }
}

#[cfg(not(target_os = "linux"))]
impl ClipboardBackend for WaylandClipboardBackend {
    fn write_png(&self, _png_bytes: &[u8]) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "WaylandClipboardBackend is Linux-only",
        ))
    }

    fn write_text(&self, _text: &str) -> Result<()> {
        Err(KaptuError::NotImplemented(
            "WaylandClipboardBackend is Linux-only",
        ))
    }

    fn read_png(&self) -> Result<Option<Vec<u8>>> {
        Err(KaptuError::NotImplemented(
            "WaylandClipboardBackend is Linux-only",
        ))
    }

    fn read_text(&self) -> Result<Option<String>> {
        Err(KaptuError::NotImplemented(
            "WaylandClipboardBackend is Linux-only",
        ))
    }
}
