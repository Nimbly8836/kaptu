//! Native macOS Apple Vision (`VNRecognizeTextRequest`) OCR backend.
//!
//! Zero external models or bundle size overhead — uses macOS's built-in Neural Engine /
//! Live Text recognition pipeline with accurate Chinese + English + code support.

use kaptu_core::{OcrBackend, OcrResult, Result};

#[derive(Debug, Default)]
pub struct MacOsOcrBackend;

#[cfg(target_os = "macos")]
impl OcrBackend for MacOsOcrBackend {
    fn recognize_rgba(&self, width: u32, height: u32, rgba: &[u8]) -> Result<OcrResult> {
        use kaptu_core::KaptuError;
        use objc2::rc::{Allocated, Retained, autoreleasepool};
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2::{msg_send, sel};
        use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSString};

        #[link(name = "Vision", kind = "framework")]
        unsafe extern "C" {
            static VNErrorDomain: *const AnyObject;
        }

        if width == 0 || height == 0 || rgba.is_empty() {
            return Err(KaptuError::Ocr(
                "cannot run OCR on an empty image".to_string(),
            ));
        }

        // Encode cropped RGBA8 to lossless PNG so VNImageRequestHandler handles color
        // space and pixel format cleanly without raw CGImage lifetime hazards.
        let png_bytes = kaptu_core::render::encode_rgba_to_png(width, height, rgba)?;

        // Force LLVM and ld to preserve the Vision.framework link in release builds so the
        // Objective-C runtime registers VNRecognizeTextRequest and VNImageRequestHandler.
        let _ = unsafe { std::ptr::read_volatile(std::ptr::addr_of!(VNErrorDomain)) };

        autoreleasepool(|_| {
            let req_cls = AnyClass::get(c"VNRecognizeTextRequest").ok_or_else(|| {
                KaptuError::Ocr("Vision framework VNRecognizeTextRequest unavailable".to_string())
            })?;
            let handler_cls = AnyClass::get(c"VNImageRequestHandler").ok_or_else(|| {
                KaptuError::Ocr("Vision framework VNImageRequestHandler unavailable".to_string())
            })?;

            // SAFETY: VNRecognizeTextRequest::new returns an initialized +1 retained instance.
            let request: Retained<AnyObject> = unsafe { msg_send![req_cls, new] };

            // VNRequestTextRecognitionLevelAccurate = 0 (highest quality for CJK + small UI text).
            let _: () = unsafe { msg_send![&request, setRecognitionLevel: 0isize] };
            let _: () = unsafe { msg_send![&request, setUsesLanguageCorrection: true] };

            let preferred_langs = NSArray::from_retained_slice(&[
                NSString::from_str("zh-Hans"),
                NSString::from_str("zh-Hant"),
                NSString::from_str("en-US"),
            ]);
            let _: () = unsafe { msg_send![&request, setRecognitionLanguages: &*preferred_langs] };

            // Enable automatic language detection on macOS 13+ when supported.
            let auto_sel = sel!(setAutomaticallyDetectsLanguage:);
            let supports_auto: bool = unsafe { msg_send![&request, respondsToSelector: auto_sel] };
            if supports_auto {
                let _: () = unsafe { msg_send![&request, setAutomaticallyDetectsLanguage: true] };
            }

            let data = NSData::with_bytes(&png_bytes);
            let options = NSDictionary::<NSString, AnyObject>::new();

            let alloc: Allocated<AnyObject> = unsafe { msg_send![handler_cls, alloc] };
            let handler: Option<Retained<AnyObject>> =
                unsafe { msg_send![alloc, initWithData: &*data, options: &*options] };
            let handler = handler.ok_or_else(|| {
                KaptuError::Ocr("failed to create VNImageRequestHandler from PNG".to_string())
            })?;

            let requests = NSArray::from_retained_slice(&[request.clone()]);
            let perform_res: std::result::Result<(), Retained<NSError>> =
                unsafe { msg_send![&handler, performRequests: &*requests, error: _] };
            if let Err(err) = perform_res {
                let desc = err.localizedDescription().to_string();
                return Err(KaptuError::Ocr(format!("Apple Vision OCR failed: {desc}")));
            }

            let observations: Option<Retained<NSArray<AnyObject>>> =
                unsafe { msg_send![&request, results] };
            let Some(observations) = observations else {
                return Ok(OcrResult {
                    text: String::new(),
                    language: None,
                    confidence: None,
                    lines: Vec::new(),
                });
            };

            let count = observations.count();
            let mut ocr_lines = Vec::with_capacity(count);
            let mut conf_sum = 0.0f64;
            let mut conf_count = 0usize;
            let img_w = f64::from(width);
            let img_h = f64::from(height);

            for i in 0..count {
                let obs = observations.objectAtIndex(i);
                let candidates: Option<Retained<NSArray<AnyObject>>> =
                    unsafe { msg_send![&obs, topCandidates: 1usize] };
                if let Some(candidates) = candidates
                    && candidates.count() > 0
                {
                    let top = candidates.objectAtIndex(0);
                    let line_ns: Retained<NSString> = unsafe { msg_send![&top, string] };
                    let conf: f32 = unsafe { msg_send![&top, confidence] };
                    let line = line_ns.to_string();
                    if !line.trim().is_empty() {
                        // Vision CGRect/NSRect uses normalized bottom-left coordinates [0..1].
                        let bbox: objc2_foundation::NSRect =
                            unsafe { msg_send![&obs, boundingBox] };
                        let rect = kaptu_core::NormalizedRect {
                            x: (bbox.origin.x * img_w).max(0.0),
                            y: ((1.0 - bbox.origin.y - bbox.size.height) * img_h).max(0.0),
                            width: (bbox.size.width * img_w).max(1.0),
                            height: (bbox.size.height * img_h).max(1.0),
                        };
                        ocr_lines.push(kaptu_core::OcrLine {
                            text: line.trim().to_string(),
                            rect,
                            confidence: Some(conf),
                            words: Vec::new(),
                        });
                        conf_sum += f64::from(conf);
                        conf_count += 1;
                    }
                }
            }

            let confidence = if conf_count > 0 {
                Some((conf_sum / conf_count as f64) as f32)
            } else {
                None
            };

            let text = kaptu_core::reflow_ocr_lines(&ocr_lines);
            Ok(OcrResult {
                text,
                language: Some("auto".to_string()),
                confidence,
                lines: ocr_lines,
            })
        })
    }
}

#[cfg(not(target_os = "macos"))]
impl OcrBackend for MacOsOcrBackend {
    fn recognize_rgba(&self, _width: u32, _height: u32, _rgba: &[u8]) -> Result<OcrResult> {
        Err(kaptu_core::KaptuError::NotImplemented(
            "MacOsOcrBackend is macOS-only",
        ))
    }
}
