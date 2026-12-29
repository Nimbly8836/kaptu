//! OS-agnostic OCR bounding-box DTOs, smart paragraph/code reflow,
//! Tesseract TSV parsing, and generic HTTP OCR JSON response parsing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{KaptuError, NormalizedRect, Result};

/// A single recognized word/token positioned in physical image pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrWord {
    pub text: String,
    pub rect: NormalizedRect,
}

/// A recognized line of text positioned in physical image pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrLine {
    pub text: String,
    pub rect: NormalizedRect,
    #[serde(default)]
    pub confidence: Option<f32>,
    #[serde(default)]
    pub words: Vec<OcrWord>,
}

/// Result of an OCR recognition call (plain reflowed text + optional positional boxes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrResult {
    pub text: String,
    pub language: Option<String>,
    pub confidence: Option<f32>,
    #[serde(default)]
    pub lines: Vec<OcrLine>,
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x3000..=0x303F
            | 0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

/// Join adjacent OCR tokens cleanly: insert a space between Latin/alphanumeric words,
/// avoid inserting stray spaces between CJK glyphs.
pub fn join_ocr_tokens(left: &str, right: &str) -> String {
    let l = left.trim_end();
    let r = right.trim_start();
    if l.is_empty() {
        return r.to_string();
    }
    if r.is_empty() {
        return l.to_string();
    }
    let last_ch = l.chars().next_back().unwrap_or(' ');
    let first_ch = r.chars().next().unwrap_or(' ');
    if is_cjk(last_ch) || is_cjk(first_ch) {
        format!("{l}{r}")
    } else {
        format!("{l} {r}")
    }
}

fn looks_like_list_item(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ")
        || t.starts_with("* ")
        || t.starts_with("• ")
        || t.starts_with("· ")
        || t.starts_with("[ ]")
        || t.starts_with("[x]")
        || t.starts_with("[X]")
        || t.starts_with("✓ ")
        || t.starts_with("✔ ")
    {
        return true;
    }
    // Numbered list: `1. `, `12) `, `(1) `, `a. `
    let bytes = t.as_bytes();
    if bytes.len() >= 3
        && bytes[0] == b'('
        && let Some(pos) = t.find(')')
        && pos > 1
        && pos <= 4
        && t[1..pos].chars().all(|c| c.is_ascii_alphanumeric())
    {
        return true;
    }
    let digits_end = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    if digits_end > 0
        && digits_end <= 3
        && let Some(rest) = t.get(digits_end..)
        && (rest.starts_with(". ") || rest.starts_with(") ") || rest.starts_with('、'))
    {
        return true;
    }
    // Circled digits ①..⑳ or Chinese numerals 一、 二、
    if let Some(first) = t.chars().next() {
        if ('\u{2460}'..='\u{2473}').contains(&first) {
            return true;
        }
        if matches!(
            first,
            '一' | '二' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十'
        ) && t.chars().nth(1) == Some('、')
        {
            return true;
        }
    }
    false
}

fn looks_like_code_block(lines: &[OcrLine]) -> bool {
    if lines.is_empty() {
        return false;
    }
    let mut symbol_chars = 0usize;
    let mut total_chars = 0usize;
    let mut code_line_hits = 0usize;
    for line in lines {
        let t = line.text.trim();
        if t.is_empty() {
            continue;
        }
        let mut line_syms = 0usize;
        for ch in t.chars() {
            if !ch.is_whitespace() {
                total_chars += 1;
                if matches!(
                    ch,
                    '{' | '}'
                        | '('
                        | ')'
                        | '['
                        | ']'
                        | ';'
                        | '='
                        | '<'
                        | '>'
                        | ':'
                        | '/'
                        | '\\'
                        | '_'
                        | '&'
                        | '|'
                        | '$'
                        | '#'
                ) {
                    symbol_chars += 1;
                    line_syms += 1;
                }
            }
        }
        if line_syms >= 3
            || t.ends_with('{')
            || t.ends_with('}')
            || t.ends_with(';')
            || t.starts_with("//")
            || t.starts_with("fn ")
            || t.starts_with("pub ")
            || t.starts_with("let ")
            || t.starts_with("const ")
            || t.starts_with("import ")
            || t.starts_with("def ")
            || t.starts_with("class ")
        {
            code_line_hits += 1;
        }
    }
    if total_chars == 0 {
        return false;
    }
    let sym_ratio = symbol_chars as f64 / total_chars as f64;
    sym_ratio >= 0.14 || (code_line_hits * 3 >= lines.len().max(1) && code_line_hits >= 2)
}

/// Reflow recognized OCR lines into natural reading text:
/// - Code blocks preserve exact line breaks and relative indentation.
/// - Large vertical gaps start a new paragraph (`\n\n`).
/// - List items, trailing colons, indentation shifts, and short lines keep line breaks.
/// - Wrapped prose lines join smoothly (CJK without extra spaces, Latin with a single space).
pub fn reflow_ocr_lines(lines: &[OcrLine]) -> String {
    let valid: Vec<&OcrLine> = lines.iter().filter(|l| !l.text.trim().is_empty()).collect();
    if valid.is_empty() {
        return String::new();
    }
    if valid.len() == 1 {
        return valid[0].text.trim().to_string();
    }

    let mut heights: Vec<f64> = valid
        .iter()
        .map(|l| l.rect.height)
        .filter(|h| *h > 1.0)
        .collect();
    heights.sort_by(|a, b| a.total_cmp(b));
    let median_h = heights
        .get(heights.len() / 2)
        .copied()
        .unwrap_or(20.0)
        .max(8.0);

    let min_x = valid.iter().map(|l| l.rect.x).fold(f64::INFINITY, f64::min);
    let max_right = valid
        .iter()
        .map(|l| l.rect.x + l.rect.width)
        .fold(0.0f64, f64::max);
    let col_width = (max_right - min_x).max(1.0);

    let owned_valid: Vec<OcrLine> = valid.iter().map(|l| (*l).clone()).collect();
    if looks_like_code_block(&owned_valid) {
        let indent_unit = (median_h * 0.55).max(6.0);
        let mut out = String::new();
        for (i, line) in valid.iter().enumerate() {
            if i > 0 {
                let prev = valid[i - 1];
                let vgap = line.rect.y - (prev.rect.y + prev.rect.height);
                if vgap > median_h * 0.9 {
                    out.push_str("\n\n");
                } else {
                    out.push('\n');
                }
            }
            let indent_cols = ((line.rect.x - min_x) / indent_unit).round().max(0.0) as usize;
            let spaces = indent_cols.min(24);
            if spaces >= 2 {
                for _ in 0..spaces {
                    out.push(' ');
                }
            }
            out.push_str(line.text.trim());
        }
        return out;
    }

    let mut out = String::new();
    for (i, line) in valid.iter().enumerate() {
        let text = line.text.trim();
        if i == 0 {
            out.push_str(text);
            continue;
        }
        let prev = valid[i - 1];
        let prev_text = prev.text.trim();
        let vgap = line.rect.y - (prev.rect.y + prev.rect.height);
        let prev_width_ratio = prev.rect.width / col_width;
        let indent_delta = (line.rect.x - prev.rect.x).abs();

        let is_paragraph_break = vgap > median_h * 0.78;
        let keep_line_break = looks_like_list_item(text)
            || prev_text.ends_with(':')
            || prev_text.ends_with('：')
            || prev_width_ratio < 0.72
            || indent_delta > median_h * 1.4;

        if is_paragraph_break {
            out.push_str("\n\n");
            out.push_str(text);
        } else if keep_line_break {
            out.push('\n');
            out.push_str(text);
        } else {
            let joined = join_ocr_tokens(&out, text);
            out = joined;
        }
    }

    out
}

type TsvLineKey = (i32, i32, i32, i32);
type TsvWordEntry = (OcrWord, Option<f32>);

/// Parse `tesseract stdin stdout --psm 3 tsv` output into positioned [`OcrLine`] records
/// with per-word bounding boxes in physical image pixels.
pub fn parse_tesseract_tsv(tsv: &str) -> Vec<OcrLine> {
    let mut grouped: BTreeMap<TsvLineKey, Vec<TsvWordEntry>> = BTreeMap::new();

    for (idx, raw_line) in tsv.lines().enumerate() {
        if idx == 0 && raw_line.starts_with("level\t") {
            continue;
        }
        let cols: Vec<&str> = raw_line.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let Ok(level) = cols[0].parse::<i32>() else {
            continue;
        };
        if level != 5 {
            continue;
        }
        let text = cols[11].trim();
        if text.is_empty() {
            continue;
        }
        let page = cols[1].parse::<i32>().unwrap_or(0);
        let block = cols[2].parse::<i32>().unwrap_or(0);
        let par = cols[3].parse::<i32>().unwrap_or(0);
        let line = cols[4].parse::<i32>().unwrap_or(0);
        let left = cols[6].parse::<f64>().unwrap_or(0.0);
        let top = cols[7].parse::<f64>().unwrap_or(0.0);
        let width = cols[8].parse::<f64>().unwrap_or(0.0);
        let height = cols[9].parse::<f64>().unwrap_or(0.0);
        if width <= 0.0 || height <= 0.0 {
            continue;
        }
        let conf = cols[10]
            .parse::<f32>()
            .ok()
            .filter(|c| *c >= 0.0)
            .map(|c| (c / 100.0).clamp(0.0, 1.0));

        grouped.entry((page, block, par, line)).or_default().push((
            OcrWord {
                text: text.to_string(),
                rect: NormalizedRect {
                    x: left,
                    y: top,
                    width,
                    height,
                },
            },
            conf,
        ));
    }

    let mut lines = Vec::with_capacity(grouped.len());
    for words_with_conf in grouped.into_values() {
        let mut line_text = String::new();
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut conf_sum = 0.0f32;
        let mut conf_n = 0usize;
        let mut words = Vec::with_capacity(words_with_conf.len());

        for (word, conf) in words_with_conf {
            line_text = join_ocr_tokens(&line_text, &word.text);
            min_x = min_x.min(word.rect.x);
            min_y = min_y.min(word.rect.y);
            max_x = max_x.max(word.rect.x + word.rect.width);
            max_y = max_y.max(word.rect.y + word.rect.height);
            if let Some(c) = conf {
                conf_sum += c;
                conf_n += 1;
            }
            words.push(word);
        }

        if !line_text.trim().is_empty() && max_x > min_x && max_y > min_y {
            lines.push(OcrLine {
                text: line_text,
                rect: NormalizedRect {
                    x: min_x,
                    y: min_y,
                    width: max_x - min_x,
                    height: max_y - min_y,
                },
                confidence: if conf_n > 0 {
                    Some(conf_sum / conf_n as f32)
                } else {
                    None
                },
                words,
            });
        }
    }

    lines.sort_by(|a, b| {
        let y_diff = a.rect.y - b.rect.y;
        let tol = (a.rect.height.min(b.rect.height) * 0.45).max(4.0);
        if y_diff.abs() <= tol {
            a.rect.x.total_cmp(&b.rect.x)
        } else {
            a.rect.y.total_cmp(&b.rect.y)
        }
    });
    lines
}

fn rect_from_box_or_poly(val: &Value) -> Option<NormalizedRect> {
    let arr = val.as_array()?;
    if arr.len() == 4 && arr.iter().all(|v| v.is_number()) {
        let x0 = arr[0].as_f64()?;
        let y0 = arr[1].as_f64()?;
        let x1 = arr[2].as_f64()?;
        let y1 = arr[3].as_f64()?;
        let min_x = x0.min(x1);
        let min_y = y0.min(y1);
        let w = (x1 - x0).abs();
        let h = (y1 - y0).abs();
        if w > 0.0 && h > 0.0 {
            return Some(NormalizedRect {
                x: min_x,
                y: min_y,
                width: w,
                height: h,
            });
        }
        return None;
    }
    // Polygon: [[x, y], ...]
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut found = false;
    for pt in arr {
        if let Some(pair) = pt.as_array()
            && pair.len() >= 2
            && let (Some(x), Some(y)) = (pair[0].as_f64(), pair[1].as_f64())
        {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            found = true;
        }
    }
    if found && max_x > min_x && max_y > min_y {
        Some(NormalizedRect {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        })
    } else {
        None
    }
}

/// Parse common HTTP OCR API JSON responses:
/// 1. Simple PP-OCR: `{"results": [{"text": "...", "confidence": 0.98, "box": [x0,y0,x1,y1] | [[x,y],...]}]}`
/// 2. Official PaddleX / AI Studio: `{"result": {"ocrResults": [{"prunedResult": {"rec_texts": [...], "rec_polys": [...]}}]}}`
/// 3. Generic JSON: `{"text": "...", "lines": [...]}`
pub fn parse_http_ocr_json(raw: &str) -> Result<OcrResult> {
    let val: Value = serde_json::from_str(raw)
        .map_err(|err| KaptuError::Ocr(format!("invalid HTTP OCR JSON response: {err}")))?;

    let mut lines = Vec::new();
    let mut conf_sum = 0.0f32;
    let mut conf_n = 0usize;

    if let Some(results) = val.get("results").and_then(Value::as_array) {
        for item in results {
            let text = item
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if text.is_empty() {
                continue;
            }
            let rect = item
                .get("box")
                .or_else(|| item.get("poly"))
                .or_else(|| item.get("rect"))
                .and_then(rect_from_box_or_poly)
                .unwrap_or(NormalizedRect {
                    x: 0.0,
                    y: 0.0,
                    width: 0.0,
                    height: 0.0,
                });
            let conf = item
                .get("confidence")
                .or_else(|| item.get("score"))
                .and_then(Value::as_f64)
                .map(|c| c as f32);
            if let Some(c) = conf {
                conf_sum += c;
                conf_n += 1;
            }
            let mut words = Vec::new();
            if let Some(w_arr) = item.get("words").and_then(Value::as_array) {
                for w in w_arr {
                    if let Some(wt) = w.get("text").and_then(Value::as_str)
                        && !wt.trim().is_empty()
                        && let Some(wr) = w
                            .get("box")
                            .or_else(|| w.get("poly"))
                            .and_then(rect_from_box_or_poly)
                    {
                        words.push(OcrWord {
                            text: wt.trim().to_string(),
                            rect: wr,
                        });
                    }
                }
            }
            lines.push(OcrLine {
                text,
                rect,
                confidence: conf,
                words,
            });
        }
    } else if let Some(ocr_results) = val
        .get("result")
        .and_then(|r| r.get("ocrResults"))
        .and_then(Value::as_array)
    {
        for page in ocr_results {
            let Some(pruned) = page.get("prunedResult") else {
                continue;
            };
            let texts = pruned
                .get("rec_texts")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let polys = pruned
                .get("rec_polys")
                .or_else(|| pruned.get("dt_polys"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let scores = pruned
                .get("rec_scores")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            for (i, t_val) in texts.iter().enumerate() {
                let text = t_val.as_str().unwrap_or("").trim().to_string();
                if text.is_empty() {
                    continue;
                }
                let rect = polys
                    .get(i)
                    .and_then(rect_from_box_or_poly)
                    .unwrap_or(NormalizedRect {
                        x: 0.0,
                        y: 0.0,
                        width: 0.0,
                        height: 0.0,
                    });
                let conf = scores.get(i).and_then(Value::as_f64).map(|c| c as f32);
                if let Some(c) = conf {
                    conf_sum += c;
                    conf_n += 1;
                }
                lines.push(OcrLine {
                    text,
                    rect,
                    confidence: conf,
                    words: Vec::new(),
                });
            }
        }
    } else if let Some(plain) = val.get("text").and_then(Value::as_str) {
        return Ok(OcrResult {
            text: plain.trim().to_string(),
            language: Some("http-api".to_string()),
            confidence: None,
            lines: Vec::new(),
        });
    }

    let text = if lines.iter().any(|l| l.rect.height > 1.0) {
        reflow_ocr_lines(&lines)
    } else {
        lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    };

    Ok(OcrResult {
        text,
        language: Some("http-api".to_string()),
        confidence: if conf_n > 0 {
            Some(conf_sum / conf_n as f32)
        } else {
            None
        },
        lines,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_line(text: &str, x: f64, y: f64, w: f64, h: f64) -> OcrLine {
        OcrLine {
            text: text.to_string(),
            rect: NormalizedRect {
                x,
                y,
                width: w,
                height: h,
            },
            confidence: Some(0.95),
            words: Vec::new(),
        }
    }

    #[test]
    fn reflow_joins_wrapped_prose_and_splits_paragraphs() {
        let lines = vec![
            mk_line("Kaptu captures screens fast", 20.0, 10.0, 380.0, 20.0),
            mk_line("across Linux, macOS, and Windows.", 20.0, 34.0, 360.0, 20.0),
            mk_line("Second paragraph starts here.", 20.0, 76.0, 300.0, 20.0),
        ];
        let out = reflow_ocr_lines(&lines);
        assert_eq!(
            out,
            "Kaptu captures screens fast across Linux, macOS, and Windows.\n\nSecond paragraph starts here."
        );
    }

    #[test]
    fn reflow_preserves_code_lines_and_indentation() {
        let lines = vec![
            mk_line("pub fn main() {", 10.0, 10.0, 220.0, 18.0),
            mk_line("let x = compute(1, 2);", 42.0, 32.0, 280.0, 18.0),
            mk_line("}", 10.0, 54.0, 18.0, 18.0),
        ];
        let out = reflow_ocr_lines(&lines);
        assert!(out.contains("pub fn main() {\n"));
        assert!(out.contains("   let x = compute(1, 2);\n"));
        assert!(out.ends_with('}'));
    }

    #[test]
    fn parses_tesseract_tsv_into_lines_and_words() {
        let tsv = "\
level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext
5\t1\t1\t1\t1\t1\t10\t20\t50\t18\t96.5\tHello
5\t1\t1\t1\t1\t2\t68\t20\t55\t18\t94.0\tKaptu
5\t1\t1\t1\t2\t1\t10\t50\t30\t18\t92.0\t你好
5\t1\t1\t1\t2\t2\t42\t50\t30\t18\t90.0\t世界
";
        let lines = parse_tesseract_tsv(tsv);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Hello Kaptu");
        assert_eq!(lines[0].words.len(), 2);
        assert_eq!(lines[0].rect.x, 10.0);
        assert_eq!(lines[0].rect.width, 113.0);
        assert_eq!(lines[1].text, "你好世界");
    }

    #[test]
    fn parses_pp_ocr_and_paddlex_json() {
        let pp = r#"{"results":[{"text":"Hello","confidence":0.99,"box":[10,20,100,42]},{"text":"World","confidence":0.95,"box":[[10,60],[110,60],[110,82],[10,82]]}]}"#;
        let res = parse_http_ocr_json(pp).unwrap();
        assert_eq!(res.lines.len(), 2);
        assert!(res.text.contains("Hello"));
        assert!(res.text.contains("World"));

        let px = r#"{"result":{"ocrResults":[{"prunedResult":{"rec_texts":["Rust OCR"],"rec_polys":[[[5,5],[85,5],[85,25],[5,25]]],"rec_scores":[0.97]}}]}}"#;
        let res2 = parse_http_ocr_json(px).unwrap();
        assert_eq!(res2.lines.len(), 1);
        assert_eq!(res2.lines[0].text, "Rust OCR");
        assert_eq!(res2.lines[0].rect.width, 80.0);
    }
}
