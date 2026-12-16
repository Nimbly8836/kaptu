import { invoke } from "@tauri-apps/api/core";
import type {
  Action,
  ActionDispatchResponse,
  CaptureCompleteResult,
  CaptureSession,
  KaptuConfig,
  ModifierStyle,
  NormalizedRect,
  UiPlatformInfo,
} from "./types";

const isTauriRuntime = (): boolean =>
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const FALLBACK_CONFIG: KaptuConfig = {
  general: {
    save_dir: "~/Pictures/Kaptu",
    filename_template: "Kaptu_%Y-%m-%d_%H-%M-%S",
    auto_copy: true,
    auto_save: false,
    show_quick_access: true,
    quick_access_corner: "bottom_left",
    quick_access_auto_dismiss_secs: 0,
    capture_delay_secs: 0,
  },
  annotation: {
    color: { r: 244, g: 63, b: 94, a: 255 },
    stroke_width: 3,
    font_size: 16,
    counter_start: 1,
    blur_radius: 12,
    pixelate_block_size: 12,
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
    capture_all_in_one: "Mod+Shift+5",
    capture_area: "Mod+Shift+4",
    capture_window: "Mod+Shift+W",
    capture_fullscreen: "Mod+Shift+3",
    capture_ocr: "Mod+Shift+2",
    pin_clipboard: "Mod+Shift+P",
  },
};

export async function getUiPlatformInfo(): Promise<UiPlatformInfo> {
  if (!isTauriRuntime()) {
    return {
      modifier_style: "ctrl",
      config_path: "~/.config/kaptu/config.toml",
    };
  }
  return invoke<UiPlatformInfo>("get_ui_platform_info");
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

export async function confirmCapture(
  selection: NormalizedRect,
  options?: { copy?: boolean; save?: boolean },
): Promise<CaptureCompleteResult> {
  if (!isTauriRuntime()) {
    return {
      width: Math.round(selection.width),
      height: Math.round(selection.height),
      copied: options?.copy ?? true,
      saved_path: null,
    };
  }
  return invoke<CaptureCompleteResult>("confirm_capture", {
    selection,
    copy: options?.copy ?? null,
    save: options?.save ?? null,
  });
}

export async function cancelCapture(): Promise<void> {
  if (!isTauriRuntime()) {
    return;
  }
  await invoke("cancel_capture");
}

/** Zero-Base64 frame URL served directly from Rust memory via `kaptu://`. */
export function frameUrl(sessionId: string): string {
  return `kaptu://frame/${encodeURIComponent(sessionId)}`;
}

/**
 * The sole permitted UI-level OS formatting helper:
 * renders logical `Mod` shortcuts as `⌘` on macOS and `Ctrl` on Linux/Windows.
 */
export function formatShortcut(shortcut: string, style: ModifierStyle): string {
  const modSymbol = style === "meta" ? "⌘" : "Ctrl";
  const shiftSymbol = style === "meta" ? "⇧" : "Shift";
  const separator = style === "meta" ? "" : " + ";

  return shortcut
    .split("+")
    .map((part) => {
      const token = part.trim();
      if (token === "Mod") return modSymbol;
      if (token === "Shift") return shiftSymbol;
      return token;
    })
    .join(separator);
}
