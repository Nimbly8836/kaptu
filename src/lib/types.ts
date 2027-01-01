/**
 * Exact TypeScript mirrors of `kaptu-core` Rust DTOs.
 * Always update Rust contracts in `crates/kaptu-core` first, then mirror here.
 */

export type Action =
  | { type: "capture_all_in_one" }
  | { type: "capture_area" }
  | { type: "capture_window" }
  | { type: "capture_fullscreen" }
  | { type: "capture_scrolling" }
  | { type: "capture_record" }
  | { type: "capture_ocr" }
  | { type: "repeat_last_capture" }
  | { type: "pin_clipboard" }
  | { type: "open_history" }
  | { type: "open_settings" };

export type CaptureMode =
  | "all_in_one"
  | "area"
  | "window"
  | "fullscreen"
  | "scrolling"
  | "record"
  | "ocr";

export interface ScrollProgress {
  active: boolean;
  width: number;
  height: number;
  frames: number;
  hint: string;
}

export type MouseButton = "left" | "right" | "middle";

export type InputEvent =
  | {
      type: "key_down";
      key: string;
      modifiers: string[];
      unix_ms: number;
    }
  | {
      type: "mouse_click";
      button: MouseButton;
      x: number;
      y: number;
      unix_ms: number;
    }
  | {
      type: "mouse_up";
      button: MouseButton;
      x: number;
      y: number;
      unix_ms: number;
    }
  | {
      type: "mouse_move";
      x: number;
      y: number;
      unix_ms: number;
    };

export type RecordingFormat = "mp4" | "gif";

export interface RecordingSpec {
  selection: NormalizedRect;
  format: RecordingFormat;
  fps: number;
  show_keystrokes: boolean;
  show_mouse_clicks: boolean;
  record_microphone: boolean;
  record_system_audio: boolean;
  keystroke_mode?: KeystrokeDisplayMode;
}

export interface RecordingProgress {
  active: boolean;
  paused: boolean;
  elapsed_ms: number;
  width: number;
  height: number;
  format: RecordingFormat;
  show_keystrokes: boolean;
  show_mouse_clicks: boolean;
  keystroke_mode?: KeystrokeDisplayMode;
  encoder: string;
  hint: string | null;
}

export interface RecordingCompleteResult {
  path: string;
  format: RecordingFormat;
  width: number;
  height: number;
  duration_ms: number;
  size_bytes: number;
  copied_path: boolean;
}

export type ModifierStyle = "meta" | "ctrl";

export interface UiPlatformInfo {
  modifier_style: ModifierStyle;
  config_path: string;
  supports_global_shortcuts: boolean;
  app_version: string;
  media_base_url?: string | null;
}

export interface InlineVideoSupport {
  supported: boolean;
  missing_elements: string[];
  hint: string | null;
}

export interface SystemPermissions {
  supported: boolean;
  screen_recording: boolean;
  input_monitoring: boolean;
  accessibility: boolean;
}

export type SystemPermissionKind = "screen_recording" | "input_monitoring" | "accessibility";

export interface ShortcutBindingStatus {
  key: string;
  shortcut: string;
  active: boolean;
  error: string | null;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string;
  asset_name: string | null;
  download_url: string | null;
}

export interface UpdateActionResult {
  started: boolean;
  message: string;
}

export interface ActionDispatchResponse {
  accepted: boolean;
  action: Action;
  message: string;
}

export interface LogicalPoint {
  x: number;
  y: number;
}

export interface NormalizedRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface DisplayFrameMeta {
  id: string;
  name: string;
  logical_x: number;
  logical_y: number;
  logical_width: number;
  logical_height: number;
  physical_width: number;
  physical_height: number;
  scale_factor: number;
  is_primary: boolean;
}

export interface WindowInfo {
  id: string;
  title: string;
  app_id: string;
  rect: NormalizedRect;
  display_id: string | null;
  z_order: number;
  is_focused: boolean;
}

export interface CaptureSession {
  session_id: string;
  mode: CaptureMode;
  display: DisplayFrameMeta;
  windows: WindowInfo[];
  last_selection: NormalizedRect | null;
  frozen: boolean;
}

export interface QuickAccessItem {
  id: string;
  created_at_unix_ms: number;
  width: number;
  height: number;
  copied: boolean;
  saved_path: string | null;
  frame_key: string;
  media_type?: HistoryMediaType;
  duration_ms?: number | null;
  media_path?: string | null;
}

export type HistoryMediaType = "image" | "video" | "gif";

export interface HistoryRecord {
  id: string;
  created_at_unix_ms: number;
  width: number;
  height: number;
  mode: CaptureMode;
  copied: boolean;
  saved_path: string | null;
  filename: string;
  frame_key: string;
  media_type?: HistoryMediaType;
  duration_ms?: number | null;
  media_path?: string | null;
}

export interface PackZipResult {
  path: string;
  count: number;
  size_bytes: number;
}

export interface BatchSaveResult {
  paths: string[];
}

export interface CaptureCompleteResult {
  width: number;
  height: number;
  copied: boolean;
  saved_path: string | null;
  quick_access_item: QuickAccessItem | null;
}

export interface OcrCompleteResult {
  text: string;
  char_count: number;
  copied: boolean;
}

export interface OcrToastPayload {
  ok: boolean;
  title: string;
  preview: string;
}

export interface RgbaColor {
  r: number;
  g: number;
  b: number;
  a: number;
}

export type AnnotationTool =
  | "select"
  | "arrow"
  | "line"
  | "rectangle"
  | "ellipse"
  | "counter"
  | "text"
  | "highlighter"
  | "freehand"
  | "redact"
  | "pixelate"
  | "blur"
  | "crop";

export type AnnotationItem =
  | {
      kind: "arrow";
      id: string;
      start: LogicalPoint;
      end: LogicalPoint;
      color: RgbaColor;
      stroke_width: number;
    }
  | {
      kind: "line";
      id: string;
      start: LogicalPoint;
      end: LogicalPoint;
      color: RgbaColor;
      stroke_width: number;
    }
  | {
      kind: "rectangle";
      id: string;
      rect: NormalizedRect;
      stroke_color: RgbaColor;
      fill_color: RgbaColor | null;
      stroke_width: number;
      corner_radius: number;
    }
  | {
      kind: "ellipse";
      id: string;
      rect: NormalizedRect;
      stroke_color: RgbaColor;
      fill_color: RgbaColor | null;
      stroke_width: number;
    }
  | {
      kind: "counter";
      id: string;
      center: LogicalPoint;
      number: number;
      color: RgbaColor;
      radius: number;
    }
  | {
      kind: "text";
      id: string;
      position: LogicalPoint;
      text: string;
      color: RgbaColor;
      background_color: RgbaColor | null;
      font_size: number;
    }
  | {
      kind: "highlighter";
      id: string;
      points: LogicalPoint[];
      color: RgbaColor;
      stroke_width: number;
    }
  | {
      kind: "freehand";
      id: string;
      points: LogicalPoint[];
      color: RgbaColor;
      stroke_width: number;
    }
  | {
      kind: "pixelate";
      id: string;
      rect: NormalizedRect;
      block_size: number;
    }
  | {
      kind: "blur";
      id: string;
      rect: NormalizedRect;
      radius: number;
    }
  | {
      kind: "redact";
      id: string;
      rect: NormalizedRect;
      color: RgbaColor;
    };

export interface AnnotationScene {
  source_width: number;
  source_height: number;
  crop: NormalizedRect | null;
  items: AnnotationItem[];
}

export type AspectRatioPreset =
  | "auto"
  | "ratio16x9"
  | "ratio4x3"
  | "ratio1x1"
  | "ratio3x2";

export interface GradientStop {
  offset: number;
  color: RgbaColor;
}

export type BackgroundFill =
  | { type: "transparent" }
  | { type: "solid"; color: RgbaColor }
  | { type: "linear_gradient"; angle_deg: number; stops: GradientStop[] };

export interface BackgroundSpec {
  enabled: boolean;
  preset_id: string;
  fill: BackgroundFill;
  padding: number;
  inset: number;
  corner_radius: number;
  shadow_blur: number;
  shadow_opacity: number;
  aspect_ratio: AspectRatioPreset;
}

export type ExportFormat = "png" | "jpeg";

export interface ExportSpec {
  scene: AnnotationScene;
  background: BackgroundSpec;
  format: ExportFormat;
  jpeg_quality: number;
  scale: number;
}

export interface EditorExportResult {
  width: number;
  height: number;
  copied: boolean;
  saved_path: string | null;
}

export type ScreenCorner = "top_left" | "top_right" | "bottom_left" | "bottom_right";

export type KeystrokeDisplayMode = "all_keys" | "shortcuts_only";

export interface GeneralConfig {
  save_dir: string;
  filename_template: string;
  auto_copy: boolean;
  auto_save: boolean;
  freeze_screen: boolean;
  show_quick_access: boolean;
  quick_access_corner: ScreenCorner;
  quick_access_margin_x: number;
  quick_access_margin_y: number;
  quick_access_always_on_top: boolean;
  quick_access_auto_dismiss_secs: number;
  capture_delay_secs: number;
  recording_keystroke_mode: KeystrokeDisplayMode;
  recording_cursor_halo: boolean;
  overlay_idle_reap_secs: number;
}

export interface AnnotationDefaults {
  color: RgbaColor;
  stroke_width: number;
  font_size: number;
  counter_start: number;
  blur_radius: number;
  pixelate_block_size: number;
}

export interface HistoryConfig {
  enabled: boolean;
  max_entries: number;
}

export interface ShortcutConfig {
  enabled: boolean;
  capture_all_in_one: string;
  capture_area: string;
  capture_window: string;
  capture_fullscreen: string;
  capture_scrolling: string;
  capture_record: string;
  capture_ocr: string;
  open_history: string;
  pin_clipboard: string;
}

export type OcrEngineMode = "auto" | "http_api";

export interface OcrConfig {
  engine: OcrEngineMode;
  api_url: string;
  api_key: string;
}

export interface OcrWord {
  text: string;
  rect: NormalizedRect;
}

export interface OcrLine {
  text: string;
  rect: NormalizedRect;
  confidence: number | null;
  words: OcrWord[];
}

export interface OcrResult {
  text: string;
  language: string | null;
  confidence: number | null;
  lines: OcrLine[];
}

export interface KaptuConfig {
  general: GeneralConfig;
  annotation: AnnotationDefaults;
  background: BackgroundSpec;
  history: HistoryConfig;
  shortcuts: ShortcutConfig;
  ocr: OcrConfig;
}
