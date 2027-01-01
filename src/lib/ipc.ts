import { invoke } from "@tauri-apps/api/core";
import type {
  Action,
  ActionDispatchResponse,
  BatchSaveResult,
  CaptureCompleteResult,
  CaptureMode,
  CaptureSession,
  EditorExportResult,
  ExportSpec,
  HistoryRecord,
  InlineVideoSupport,
  KaptuConfig,
  KeystrokeDisplayMode,
  ModifierStyle,
  NormalizedRect,
  OcrCompleteResult,
  OcrResult,
  OcrToastPayload,
  PackZipResult,
  QuickAccessItem,
  RecordingCompleteResult,
  RecordingProgress,
  RecordingSpec,
  ScrollProgress,
  ShortcutBindingStatus,
  SystemPermissionKind,
  SystemPermissions,
  UiPlatformInfo,
  UpdateActionResult,
  UpdateCheckResult,
} from "./types";

const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const FALLBACK_CONFIG: KaptuConfig = {
  general: {
    save_dir: "~/Pictures/Kaptu",
    filename_template: "Kaptu_%Y-%m-%d_%H-%M-%S",
    auto_copy: true,
    auto_save: false,
    freeze_screen: false,
    show_quick_access: true,
    quick_access_corner: "top_right",
    quick_access_margin_x: 36,
    quick_access_margin_y: 52,
    quick_access_always_on_top: true,
    quick_access_auto_dismiss_secs: 0,
    capture_delay_secs: 0,
    recording_keystroke_mode: "shortcuts_only",
    recording_cursor_halo: false,
    overlay_idle_reap_secs: 300,
  },
  annotation: {
    color: { r: 244, g: 63, b: 94, a: 255 },
    stroke_width: 6,
    font_size: 26,
    counter_start: 1,
    blur_radius: 14,
    pixelate_block_size: 14,
  },
  background: {
    enabled: false,
    preset_id: "midnight-aurora",
    fill: {
      type: "linear_gradient",
      angle_deg: 135,
      stops: [
        { offset: 0, color: { r: 26, g: 31, b: 58, a: 255 } },
        { offset: 0.5, color: { r: 46, g: 39, b: 86, a: 255 } },
        { offset: 1, color: { r: 20, g: 74, b: 92, a: 255 } },
      ],
    },
    padding: 64,
    inset: 0,
    corner_radius: 14,
    shadow_blur: 32,
    shadow_opacity: 0.42,
    aspect_ratio: "auto",
  },
  history: {
    enabled: true,
    max_entries: 50,
  },
  shortcuts: {
    enabled: true,
    capture_all_in_one: "Alt+Shift+S",
    capture_area: "",
    capture_window: "",
    capture_fullscreen: "",
    capture_scrolling: "",
    capture_record: "",
    capture_ocr: "",
    open_history: "Alt+Shift+H",
    pin_clipboard: "",
  },
  ocr: {
    engine: "auto",
    api_url: "",
    api_key: "",
  },
};

export async function getUiPlatformInfo(): Promise<UiPlatformInfo> {
  if (!isTauriRuntime()) {
    return {
      modifier_style: "ctrl",
      config_path: "~/.config/kaptu/config.toml",
      supports_global_shortcuts: false,
      app_version: "0.2.9",
    };
  }
  return invoke<UiPlatformInfo>("get_ui_platform_info");
}

export async function probeInlineVideoSupport(): Promise<InlineVideoSupport> {
  if (!isTauriRuntime()) {
    return {
      supported: true,
      missing_elements: [],
      hint: null,
    };
  }
  return invoke<InlineVideoSupport>("probe_inline_video_support");
}

export async function getSystemPermissions(): Promise<SystemPermissions> {
  if (!isTauriRuntime()) {
    return {
      supported: false,
      screen_recording: true,
      input_monitoring: true,
      accessibility: true,
    };
  }
  return invoke<SystemPermissions>("get_system_permissions");
}

export async function requestSystemPermission(
  kind: SystemPermissionKind,
): Promise<SystemPermissions> {
  if (!isTauriRuntime()) {
    return getSystemPermissions();
  }
  return invoke<SystemPermissions>("request_system_permission", { kind });
}

export async function setPinOpacity(opacity: number): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("set_pin_opacity", { opacity });
}

export async function pinCopyFrame(frameKey: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("pin_copy_frame", { frameKey });
}

export async function getShortcutStatuses(): Promise<ShortcutBindingStatus[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  return invoke<ShortcutBindingStatus[]>("get_shortcut_statuses");
}

export async function setGlobalShortcutsPaused(paused: boolean): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("set_global_shortcuts_paused", { paused });
}

export async function getConfig(): Promise<KaptuConfig> {
  if (!isTauriRuntime()) {
    return structuredClone(FALLBACK_CONFIG);
  }
  return invoke<KaptuConfig>("get_config");
}

export async function saveConfig(config: KaptuConfig): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("save_config", { config });
}

export async function dispatchAction(action: Action): Promise<ActionDispatchResponse> {
  if (!isTauriRuntime()) {
    return {
      accepted: true,
      action,
      message: "Browser preview mode (Tauri runtime not attached)",
    };
  }
  return invoke<ActionDispatchResponse>("dispatch_action", { action });
}

export async function getActiveSession(): Promise<CaptureSession | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return invoke<CaptureSession | null>("get_active_session");
}

export async function overlayReady(sessionId: string): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("overlay_ready", { sessionId });
}

export async function confirmCapture(
  selection: NormalizedRect,
  options?: { copy?: boolean; save?: boolean; openEditor?: boolean; openPin?: boolean },
): Promise<CaptureCompleteResult> {
  if (!isTauriRuntime()) {
    return {
      width: Math.round(selection.width),
      height: Math.round(selection.height),
      copied: options?.copy ?? true,
      saved_path: null,
      quick_access_item: null,
    };
  }
  return invoke<CaptureCompleteResult>("confirm_capture", {
    selection,
    copy: options?.copy ?? null,
    save: options?.save ?? null,
    openEditor: options?.openEditor ?? false,
    openPin: options?.openPin ?? false,
  });
}

export async function confirmOcrCapture(selection: NormalizedRect): Promise<OcrCompleteResult> {
  if (!isTauriRuntime()) {
    return {
      text: "",
      char_count: 0,
      copied: false,
    };
  }
  return invoke<OcrCompleteResult>("confirm_ocr_capture", { selection });
}

export async function dismissOcrToast(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("dismiss_ocr_toast");
}

export async function cancelCapture(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("cancel_capture");
}

export async function freezeActiveCapture(): Promise<CaptureSession | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return invoke<CaptureSession>("freeze_active_capture");
}

export async function captureWithDelay(
  delaySecs: number,
  mode: CaptureMode,
  options?: {
    selection?: NormalizedRect | null;
    copy?: boolean;
    save?: boolean;
    openEditor?: boolean;
    openPin?: boolean;
  },
): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("capture_with_delay", {
    delaySecs,
    mode,
    selection: options?.selection ?? null,
    copy: options?.copy ?? null,
    save: options?.save ?? null,
    openEditor: options?.openEditor ?? false,
    openPin: options?.openPin ?? false,
  });
}

export async function cancelDelayedCapture(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("cancel_delayed_capture");
}

export async function copyText(text: string): Promise<void> {
  if (!isTauriRuntime()) {
    await navigator.clipboard?.writeText(text);
    return;
  }
  await invoke("copy_text", { text });
}

export async function quickAccessList(): Promise<QuickAccessItem[]> {
  if (!isTauriRuntime()) {
    return [];
  }
  return invoke<QuickAccessItem[]>("quick_access_list");
}

export async function quickAccessTransientState(): Promise<{
  countdown: number | null;
  ocr_toast: OcrToastPayload | null;
}> {
  if (!isTauriRuntime()) {
    return { countdown: null, ocr_toast: null };
  }
  return invoke<{ countdown: number | null; ocr_toast: OcrToastPayload | null }>(
    "quick_access_transient_state",
  );
}

export async function quickAccessCursorInside(): Promise<boolean> {
  if (!isTauriRuntime()) return true;
  return invoke<boolean>("quick_access_cursor_inside");
}

export async function checkForUpdates(): Promise<UpdateCheckResult> {
  if (!isTauriRuntime()) {
    return {
      current_version: "0.2.9",
      latest_version: "0.2.9",
      update_available: false,
      release_url: "https://github.com/Nimbly8836/kaptu/releases/latest",
      release_notes: "",
      asset_name: null,
      download_url: null,
    };
  }
  return invoke<UpdateCheckResult>("check_for_updates");
}

export async function installAppUpdate(options?: {
  downloadUrl?: string | null;
  assetName?: string | null;
  releaseUrl?: string | null;
}): Promise<UpdateActionResult> {
  if (!isTauriRuntime()) {
    return { started: false, message: "Updates require desktop runtime" };
  }
  return invoke<UpdateActionResult>("install_app_update", {
    downloadUrl: options?.downloadUrl ?? null,
    assetName: options?.assetName ?? null,
    releaseUrl: options?.releaseUrl ?? null,
  });
}

export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauriRuntime()) {
    window.open(url, "_blank", "noopener");
    return;
  }
  await invoke("open_external_url", { url });
}

export async function quickAccessCopy(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_copy", { id });
}

export async function quickAccessSave(id: string): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("quick_access_save", { id });
}

export async function quickAccessDismiss(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_dismiss", { id });
}

export async function quickAccessDelete(id: string): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("quick_access_delete", { id });
}

export async function quickAccessPrepareDrag(id: string): Promise<string> {
  if (!isTauriRuntime()) return "";
  return invoke<string>("quick_access_prepare_drag", { id });
}

export async function quickAccessOpenEditor(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_open_editor", { id });
}

export async function quickAccessOpenPin(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_open_pin", { id });
}

export async function quickAccessOpenMedia(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_open_media", { id });
}

export async function quickAccessPreviewPlacement(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("quick_access_preview_placement");
}

export async function openGallery(): Promise<HistoryRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<HistoryRecord[]>("open_gallery");
}

export async function closeGallery(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("close_gallery");
}

export async function galleryList(): Promise<HistoryRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<HistoryRecord[]>("gallery_list");
}

export async function galleryRefresh(): Promise<HistoryRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<HistoryRecord[]>("gallery_refresh");
}

export async function galleryCopy(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("gallery_copy", { id });
}

export async function gallerySave(ids: string[]): Promise<BatchSaveResult> {
  if (!isTauriRuntime()) return { paths: [] };
  return invoke<BatchSaveResult>("gallery_save", { ids });
}

export async function galleryDelete(ids: string[]): Promise<HistoryRecord[]> {
  if (!isTauriRuntime()) return [];
  return invoke<HistoryRecord[]>("gallery_delete", { ids });
}

export async function galleryPackZip(ids: string[]): Promise<PackZipResult> {
  if (!isTauriRuntime()) return { path: "", count: 0, size_bytes: 0 };
  return invoke<PackZipResult>("gallery_pack_zip", { ids });
}

export async function galleryStitchCollage(ids: string[]): Promise<HistoryRecord> {
  return invoke<HistoryRecord>("gallery_stitch_collage", { ids });
}

export async function galleryOpenEditor(ids: string[]): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("gallery_open_editor", { ids });
}

export async function galleryOpenPin(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("gallery_open_pin", { id });
}

export async function galleryOpenMedia(id: string): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("gallery_open_media", { id });
}

export async function editorExportCopy(
  frameKey: string,
  spec: ExportSpec,
): Promise<EditorExportResult> {
  if (!isTauriRuntime()) {
    return { width: spec.scene.source_width, height: spec.scene.source_height, copied: true, saved_path: null };
  }
  return invoke<EditorExportResult>("editor_export_copy", { frameKey, spec });
}

export async function editorExportSave(
  frameKey: string,
  spec: ExportSpec,
): Promise<EditorExportResult> {
  if (!isTauriRuntime()) {
    return { width: spec.scene.source_width, height: spec.scene.source_height, copied: false, saved_path: null };
  }
  return invoke<EditorExportResult>("editor_export_save", { frameKey, spec });
}

export async function editorExportPin(
  frameKey: string,
  spec: ExportSpec,
): Promise<EditorExportResult> {
  if (!isTauriRuntime()) {
    return { width: spec.scene.source_width, height: spec.scene.source_height, copied: false, saved_path: null };
  }
  return invoke<EditorExportResult>("editor_export_pin", { frameKey, spec });
}

export async function editorOcrFrame(frameKey: string): Promise<OcrResult> {
  if (!isTauriRuntime()) {
    return { text: "", language: null, confidence: null, lines: [] };
  }
  return invoke<OcrResult>("editor_ocr_frame", { frameKey });
}

export async function startScrollingCapture(selection: NormalizedRect): Promise<ScrollProgress> {
  if (!isTauriRuntime()) {
    return {
      active: true,
      width: Math.round(selection.width),
      height: Math.round(selection.height),
      frames: 1,
      hint: "Scroll down smoothly…",
    };
  }
  return invoke<ScrollProgress>("start_scrolling_capture", { selection });
}

export async function finishScrollingCapture(): Promise<CaptureCompleteResult> {
  return invoke<CaptureCompleteResult>("finish_scrolling_capture");
}

export async function cancelScrollingCapture(): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("cancel_scrolling_capture");
}

export async function getScrollProgress(): Promise<ScrollProgress | null> {
  if (!isTauriRuntime()) return null;
  return invoke<ScrollProgress | null>("get_scroll_progress");
}

export async function startRecording(spec: RecordingSpec): Promise<RecordingProgress> {
  return invoke<RecordingProgress>("start_recording", { spec });
}

export async function stopRecording(): Promise<RecordingCompleteResult> {
  return invoke<RecordingCompleteResult>("stop_recording");
}

export async function toggleRecordingPause(): Promise<boolean> {
  if (!isTauriRuntime()) return false;
  return invoke<boolean>("toggle_recording_pause");
}

export async function getRecordingProgress(): Promise<RecordingProgress | null> {
  if (!isTauriRuntime()) return null;
  return invoke<RecordingProgress | null>("get_recording_progress");
}

export interface InputHudConfig {
  show_keystrokes: boolean;
  show_mouse_clicks: boolean;
  keystroke_mode?: KeystrokeDisplayMode;
  cursor_halo?: boolean;
  display_x: number;
  display_y: number;
  display_width: number;
  display_height: number;
  border_rect: NormalizedRect | null;
  border_color: string;
}

export async function getInputHudConfig(): Promise<InputHudConfig | null> {
  if (!isTauriRuntime()) return null;
  return invoke<InputHudConfig | null>("get_input_hud_config");
}

export async function toggleRecordingHud(options: {
  showKeystrokes?: boolean;
  showMouseClicks?: boolean;
  keystrokeMode?: KeystrokeDisplayMode;
}): Promise<void> {
  if (!isTauriRuntime()) return;
  await invoke("toggle_recording_hud", {
    showKeystrokes: options.showKeystrokes ?? null,
    showMouseClicks: options.showMouseClicks ?? null,
    keystrokeMode: options.keystrokeMode ?? null,
  });
}

/** Zero-Base64 frame URL served directly from Rust memory via `kaptu://` (or `http://kaptu.localhost` on WebView2). */
export function frameUrl(sessionId: string): string {
  const encoded = encodeURIComponent(sessionId);
  if (
    typeof window !== "undefined" &&
    window.location.protocol === "http:" &&
    window.location.hostname.endsWith(".localhost")
  ) {
    return `http://kaptu.localhost/frame/${encoded}`;
  }
  return `kaptu://frame/${encoded}`;
}

/** Lightweight 480px preview thumbnail URL (`kaptu://thumb/{key}`) for Gallery grid cards & Quick Access. */
export function thumbUrl(frameKey: string): string {
  const encoded = encodeURIComponent(frameKey);
  if (
    typeof window !== "undefined" &&
    window.location.protocol === "http:" &&
    window.location.hostname.endsWith(".localhost")
  ) {
    return `http://kaptu.localhost/thumb/${encoded}`;
  }
  return `kaptu://thumb/${encoded}`;
}

/** Zero-Base64 video/GIF streaming URL with HTTP Range support (uses local loopback HTTP when available so WebKitGTK GStreamer plays natively). */
export function mediaUrl(frameKey: string, mediaBaseUrl?: string | null): string {
  const encoded = encodeURIComponent(frameKey);
  if (mediaBaseUrl) {
    return `${mediaBaseUrl}/${encoded}`;
  }
  if (
    typeof window !== "undefined" &&
    window.location.protocol === "http:" &&
    window.location.hostname.endsWith(".localhost")
  ) {
    return `http://kaptu.localhost/media/${encoded}`;
  }
  return `kaptu://media/${encoded}`;
}

/**
 * The sole permitted UI-level OS formatting helper:
 * renders logical `Mod` / `Cmd` / `Ctrl` / `Alt` / `Shift` tokens cleanly per OS.
 */
export function formatShortcut(shortcut: string, style: ModifierStyle): string {
  if (!shortcut.trim()) return "";
  const isMac = style === "meta";
  const separator = isMac ? "" : " + ";

  return shortcut
    .split("+")
    .map((part) => {
      const token = part.trim();
      const lower = token.toLowerCase();
      if (lower === "mod" || lower === "cmdorctrl" || lower === "commandorcontrol") {
        return isMac ? "⌘" : "Ctrl";
      }
      if (lower === "cmd" || lower === "command" || lower === "meta" || lower === "super") {
        return isMac ? "⌘" : "Win";
      }
      if (lower === "ctrl" || lower === "control") return isMac ? "⌃" : "Ctrl";
      if (lower === "alt" || lower === "option" || lower === "opt") return isMac ? "⌥" : "Alt";
      if (lower === "shift") return isMac ? "⇧" : "Shift";
      if (lower === "printscreen" || lower === "prtsc") return "PrtSc";
      if (lower.startsWith("key") && token.length === 4) return token.slice(3).toUpperCase();
      if (lower.startsWith("digit") && token.length === 6) return token.slice(5);
      return token.length === 1 ? token.toUpperCase() : token;
    })
    .join(separator);
}
