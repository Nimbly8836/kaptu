use kaptu_core::{KaptuError, OcrBackend, OcrResult, Result};

/// Linux OCR backend (Tesseract or ONNX RapidOCR — wired in Milestone 4).
#[derive(Debug, Default)]
pub struct LinuxOcrBackend;

impl OcrBackend for LinuxOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(KaptuError::NotImplemented(
            "kaptu-linux: LinuxOcrBackend::recognize_rgba (Milestone 4)",
        ))
    }
}
