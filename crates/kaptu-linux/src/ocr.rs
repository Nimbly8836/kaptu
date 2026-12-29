//! Linux / Omarchy OCR backend backed by system `tesseract` CLI.
//!
//! Invokes `tesseract` externally (zero binary bloat, permissive license boundary),
//! auto-detecting installed language packs (preferring `chi_sim+eng` when both exist).

use std::io::Write;
use std::process::{Command, Stdio};

use kaptu_core::render::encode_rgba_to_png;
use kaptu_core::{KaptuError, OcrBackend, OcrResult, Result};

#[derive(Debug, Default)]
pub struct LinuxOcrBackend;

/// Pick the best available Tesseract `-l` language argument from `tesseract --list-langs` output.
pub(crate) fn choose_tesseract_langs(list_langs_output: &str) -> Option<String> {
    let installed: Vec<&str> = list_langs_output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("List of available languages"))
        .collect();

    let has_chi_sim = installed.contains(&"chi_sim");
    let has_chi_tra = installed.contains(&"chi_tra");
    let has_eng = installed.contains(&"eng");

    match (has_chi_sim, has_chi_tra, has_eng) {
        (true, true, true) => Some("chi_sim+chi_tra+eng".to_string()),
        (true, false, true) => Some("chi_sim+eng".to_string()),
        (false, true, true) => Some("chi_tra+eng".to_string()),
        (true, _, false) => Some("chi_sim".to_string()),
        (false, true, false) => Some("chi_tra".to_string()),
        (false, false, true) => Some("eng".to_string()),
        (false, false, false) => None,
    }
}

/// Clean trailing form-feeds and excess whitespace returned by Tesseract stdout.
pub(crate) fn normalize_ocr_output(raw: &str) -> String {
    raw.replace('\u{000c}', "")
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

fn detect_installed_langs() -> Option<String> {
    let output = Command::new("tesseract")
        .arg("--list-langs")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    choose_tesseract_langs(&format!("{stdout}\n{stderr}"))
}

impl OcrBackend for LinuxOcrBackend {
    fn recognize_rgba(&self, width: u32, height: u32, rgba: &[u8]) -> Result<OcrResult> {
        if width == 0 || height == 0 || rgba.is_empty() {
            return Err(KaptuError::Ocr(
                "cannot run OCR on an empty image".to_string(),
            ));
        }

        let png_bytes = encode_rgba_to_png(width, height, rgba)?;

        let detected_langs = detect_installed_langs();
        let mut cmd = Command::new("tesseract");
        cmd.args(["stdin", "stdout", "--psm", "3", "tsv"]);
        if let Some(langs) = &detected_langs {
            cmd.args(["-l", langs]);
        }
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                KaptuError::Ocr(
                    "tesseract not found — install with: sudo pacman -S tesseract tesseract-data-eng tesseract-data-chi_sim"
                        .to_string(),
                )
            } else {
                KaptuError::Ocr(format!("failed to spawn tesseract: {err}"))
            }
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&png_bytes).map_err(|err| {
                KaptuError::Ocr(format!("failed to pipe image to tesseract: {err}"))
            })?;
        }

        let output = child
            .wait_with_output()
            .map_err(|err| KaptuError::Ocr(format!("failed waiting for tesseract: {err}")))?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(KaptuError::Ocr(if stderr.is_empty() {
                format!("tesseract exited with status {}", output.status)
            } else {
                format!("tesseract failed: {stderr}")
            }));
        }

        let raw_tsv = String::from_utf8_lossy(&output.stdout);
        let lines = kaptu_core::parse_tesseract_tsv(&raw_tsv);
        let confidence = {
            let mut sum = 0.0f32;
            let mut n = 0usize;
            for line in &lines {
                if let Some(c) = line.confidence {
                    sum += c;
                    n += 1;
                }
            }
            if n > 0 { Some(sum / n as f32) } else { None }
        };
        let text = if !lines.is_empty() {
            kaptu_core::reflow_ocr_lines(&lines)
        } else {
            normalize_ocr_output(&raw_tsv)
        };
        Ok(OcrResult {
            text,
            language: detected_langs,
            confidence,
            lines,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{choose_tesseract_langs, normalize_ocr_output};

    #[test]
    fn picks_chinese_and_english_when_installed() {
        let out =
            "List of available languages in \"/usr/share/tessdata/\" (3):\nchi_sim\neng\nosd\n";
        assert_eq!(choose_tesseract_langs(out).as_deref(), Some("chi_sim+eng"));
    }

    #[test]
    fn falls_back_to_eng_only() {
        let out = "List of available languages (2):\neng\nosd\n";
        assert_eq!(choose_tesseract_langs(out).as_deref(), Some("eng"));
    }

    #[test]
    fn strips_form_feed_and_trailing_whitespace() {
        assert_eq!(
            normalize_ocr_output("Hello Kaptu  \r\n第二行\t\n\u{000c}\n"),
            "Hello Kaptu\n第二行"
        );
    }
}
