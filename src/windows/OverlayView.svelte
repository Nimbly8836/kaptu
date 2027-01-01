<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import {
    AppWindow,
    ArrowDownToLine,
    Check,
    Download,
    Keyboard,
    Mic,
    MicOff,
    Monitor,
    MousePointerClick,
    Pencil,
    Pin,
    Pipette,
    RotateCcw,
    Scan,
    ScanText,
    Snowflake,
    Timer,
    Video,
    Volume2,
    VolumeX,
    X,
  } from "@lucide/svelte";
  import { CanvasEngine } from "../engine/canvas-engine";
  import {
    applySelectionDrag,
    cursorForHandle,
    hitTestSelection,
    nudgeSelection,
    type SelectionHandle,
  } from "../engine/selection-interaction";
  import {
    cancelCapture,
    captureWithDelay,
    confirmCapture,
    confirmOcrCapture,
    copyText,
    frameUrl,
    freezeActiveCapture,
    getActiveSession,
    getConfig,
    getUiPlatformInfo,
    overlayReady,
    startRecording,
    startScrollingCapture,
  } from "../lib/ipc";
  import type {
    CaptureMode,
    CaptureSession,
    KeystrokeDisplayMode,
    LogicalPoint,
    ModifierStyle,
    NormalizedRect,
    RecordingFormat,
    WindowInfo,
  } from "../lib/types";

  type OverlayMode = CaptureMode | "color";
  const DELAY_OPTIONS = [0, 3, 5] as const;

  let canvasEl: HTMLCanvasElement | undefined = $state();
  let hudEl: HTMLDivElement | undefined = $state();
  let hudSize = $state({ w: 0, h: 0 });
  let viewportSize = $state({ w: window.innerWidth, h: window.innerHeight });
  let modifierStyle = $state<ModifierStyle>("ctrl");
  let session = $state<CaptureSession | null>(null);
  let mode = $state<OverlayMode>("all_in_one");
  let selection = $state<NormalizedRect | null>(null);
  let hoveredWindow = $state<WindowInfo | null>(null);
  let hoveredStack = $state<WindowInfo[]>([]);
  let hoveredStackIndex = $state(0);
  let lastWindowWheelAt = 0;
  let hoverHandle = $state<SelectionHandle>("create");
  let activeHandle = $state<SelectionHandle | null>(null);
  let dragStartPoint = $state<LogicalPoint | null>(null);
  let dragOriginRect = $state<NormalizedRect | null>(null);
  let spaceHeld = false;
  let spacePanAnchor: LogicalPoint | null = null;
  let spacePanOrigin: NormalizedRect | null = null;
  let delaySecs = $state(0);
  let recordFormat = $state<RecordingFormat>("mp4");
  let recordShowKeys = $state(true);
  let recordShowClicks = $state(true);
  let recordKeystrokeMode = $state<KeystrokeDisplayMode>("shortcuts_only");
  let recordMic = $state(false);
  let recordSystemAudio = $state(false);
  let toastText = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let busy = $state(false);

  const engine = new CanvasEngine();

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  const modKeycap = $derived(modifierStyle === "meta" ? "⌘" : "Ctrl+");

  const viewportBounds = () => {
    const rect = canvasEl?.getBoundingClientRect();
    return {
      width: (rect && rect.width > 0 ? rect.width : 0) || viewportSize.w || window.innerWidth || session?.display.logical_width || 1,
      height: (rect && rect.height > 0 ? rect.height : 0) || viewportSize.h || window.innerHeight || session?.display.logical_height || 1,
    };
  };

  /**
   * Ratio between OS/Wayland logical display coordinates (`session.display.logical_*`) and
   * WebView CSS viewport pixels (`canvasEl.clientWidth/Height`).
   *
   * Critical on Linux Wayland/WebKitGTK when GNOME `text-scaling-factor` (e.g. 1.3636) or
   * browser zoom scales the WebView CSS pixel space relative to the compositor's logical output
   * (e.g. 1760×990 CSS px covering a 2400×1350 logical / 3840×2160 physical monitor).
   */
  function cssToLogicalScale(): { sx: number; sy: number } {
    if (!session || session.display.logical_width <= 0 || session.display.logical_height <= 0) {
      return { sx: 1, sy: 1 };
    }
    const { width, height } = viewportBounds();
    return {
      sx: session.display.logical_width / Math.max(1, width),
      sy: session.display.logical_height / Math.max(1, height),
    };
  }

  function pointerToCanvasPoint(event: PointerEvent): LogicalPoint {
    const rect = canvasEl?.getBoundingClientRect();
    if (!rect) return { x: event.clientX, y: event.clientY };
    return {
      x: event.clientX - rect.left,
      y: event.clientY - rect.top,
    };
  }

  function showToast(message: string) {
    toastText = message;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastText = null;
    }, 1600);
  }

  function toLocalRect(globalRect: NormalizedRect): NormalizedRect {
    if (!session) return globalRect;
    const { sx, sy } = cssToLogicalScale();
    return {
      x: (globalRect.x - session.display.logical_x) / sx,
      y: (globalRect.y - session.display.logical_y) / sy,
      width: globalRect.width / sx,
      height: globalRect.height / sy,
    };
  }

  function toGlobalRect(localRect: NormalizedRect): NormalizedRect {
    if (!session) return localRect;
    const { sx, sy } = cssToLogicalScale();
    return {
      x: session.display.logical_x + localRect.x * sx,
      y: session.display.logical_y + localRect.y * sy,
      width: localRect.width * sx,
      height: localRect.height * sy,
    };
  }

  let pendingColorModeAfterFreeze = false;

  async function enterColorPickerMode() {
    if (session && !session.frozen) {
      pendingColorModeAfterFreeze = true;
      showToast("Sampling screen pixels…");
      await freezeActiveCapture();
      return;
    }
    mode = "color";
    selection = null;
    hoveredWindow = null;
    activeHandle = null;
    engine.selection.isInteracting = false;
    engine.setSelection(null);
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(true);
    showToast("Color Picker — click any pixel to copy HEX");
  }

  async function triggerFreezeNow() {
    if (!session || session.frozen || busy) return;
    busy = true;
    try {
      await freezeActiveCapture();
      showToast("Screen frozen");
    } finally {
      busy = false;
    }
  }

  function applySession(next: CaptureSession) {
    const enterColor = pendingColorModeAfterFreeze && next.frozen;
    pendingColorModeAfterFreeze = false;

    session = next;
    const liveRect = canvasEl?.getBoundingClientRect();
    viewportSize = {
      w: Math.round((liveRect && liveRect.width > 0 ? liveRect.width : window.innerWidth) || next.display.logical_width),
      h: Math.round((liveRect && liveRect.height > 0 ? liveRect.height : window.innerHeight) || next.display.logical_height),
    };
    mode = enterColor ? "color" : next.mode;
    selection = null;
    activeHandle = null;
    dragStartPoint = null;
    dragOriginRect = null;
    hoveredWindow = null;
    hoverHandle = "create";
    busy = false;
    engine.selection.isInteracting = false;
    engine.setSelection(null);
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(enterColor);

    void getConfig().then((cfg) => {
      if (delaySecs === 0 && cfg.general.capture_delay_secs > 0) {
        delaySecs = cfg.general.capture_delay_secs;
      }
      recordKeystrokeMode = cfg.general.recording_keystroke_mode ?? "shortcuts_only";
    });

    // Live transparent overlay mode (CleanShot X default): paint transparent scrim
    // immediately over the live desktop with zero frozen-screen lag or Dock ghosting.
    if (!next.frozen) {
      engine.resizeToContainer();
      engine.setFrameImage(null);
      engine.renderNow();
      setTimeout(() => {
        void overlayReady(next.session_id);
        requestAnimationFrame(() => {
          const r = canvasEl?.getBoundingClientRect();
          if (r && r.width > 0 && r.height > 0) {
            viewportSize = { w: Math.round(r.width), h: Math.round(r.height) };
          }
          engine.resizeToContainer();
        });
      }, 0);
      return;
    }

    let activeObjectUrl: string | null = null;
    const loadImage = (src: string, useCors: boolean, allowPlainFallback: boolean) => {
      const img = new Image();
      if (useCors) {
        img.crossOrigin = "anonymous";
      }
      img.onload = () => {
        engine.resizeToContainer();
        engine.setFrameImage(img);
        if (activeObjectUrl) {
          URL.revokeObjectURL(activeObjectUrl);
          activeObjectUrl = null;
        }
        engine.renderNow();
        setTimeout(() => {
          void overlayReady(next.session_id);
        }, 0);
      };
      img.onerror = () => {
        if (activeObjectUrl) {
          URL.revokeObjectURL(activeObjectUrl);
          activeObjectUrl = null;
        }
        if (allowPlainFallback) {
          loadImage(url, false, false);
        } else {
          void overlayReady(next.session_id);
        }
      };
      img.src = src;
    };

    const url = frameUrl(next.session_id);
    void fetch(url)
      .then((resp) => {
        if (!resp.ok) throw new Error(`HTTP ${resp.status}`);
        return resp.blob();
      })
      .then((blob) => {
        activeObjectUrl = URL.createObjectURL(blob);
        loadImage(activeObjectUrl, false, true);
      })
      .catch(() => {
        loadImage(url, true, true);
      });
  }

  function hitTestWindowStack(localPoint: LogicalPoint): WindowInfo[] {
    if (!session) return [];
    const { sx, sy } = cssToLogicalScale();
    const gx = session.display.logical_x + localPoint.x * sx;
    const gy = session.display.logical_y + localPoint.y * sy;
    const matches: WindowInfo[] = [];
    for (const win of session.windows) {
      if (
        gx >= win.rect.x &&
        gx <= win.rect.x + win.rect.width &&
        gy >= win.rect.y &&
        gy <= win.rect.y + win.rect.height
      ) {
        matches.push(win);
      }
    }
    return matches;
  }

  function hitTestWindow(localPoint: LogicalPoint): WindowInfo | null {
    const stack = hitTestWindowStack(localPoint);
    if (stack.length === 0) return null;
    if (hoveredWindow && stack.some((w) => w.id === hoveredWindow?.id)) {
      return hoveredWindow;
    }
    return stack[0] ?? null;
  }

  function applyHoveredWindowFromStack(stack: WindowInfo[], nextIndex: number) {
    hoveredStack = stack;
    if (stack.length === 0) {
      hoveredStackIndex = 0;
      hoveredWindow = null;
      engine.setHoveredWindow(null, null);
      return;
    }
    const clamped = Math.max(0, Math.min(stack.length - 1, nextIndex));
    hoveredStackIndex = clamped;
    const hit = stack[clamped];
    hoveredWindow = hit;
    engine.setHoveredWindow(toLocalRect(hit.rect), hit.title || hit.app_id);
  }

  function handleCanvasWheel(event: WheelEvent) {
    if (selection || activeHandle || mode === "color") return;
    if (hoveredStack.length <= 1) return;
    event.preventDefault();
    const now = performance.now();
    if (now - lastWindowWheelAt < 90) return;
    lastWindowWheelAt = now;
    const delta = event.deltaY > 0 ? 1 : event.deltaY < 0 ? -1 : 0;
    if (delta === 0) return;
    applyHoveredWindowFromStack(hoveredStack, hoveredStackIndex + delta);
  }

  function restoreLastSelection() {
    if (!session?.last_selection) return;
    const local = toLocalRect(session.last_selection);
    const bounds = viewportBounds();
    const clamped: NormalizedRect = {
      x: Math.max(0, Math.min(bounds.width - 4, local.x)),
      y: Math.max(0, Math.min(bounds.height - 4, local.y)),
      width: Math.max(4, Math.min(bounds.width, local.width)),
      height: Math.max(4, Math.min(bounds.height, local.height)),
    };
    mode = "area";
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(false);
    selection = clamped;
    engine.setSelection(clamped);
    showToast("Restored last region");
  }

  function updateSelectionDimension(axis: "width" | "height", rawVal: string) {
    if (!selection) return;
    const parsed = Number.parseInt(rawVal, 10);
    if (!Number.isFinite(parsed) || parsed < 4) return;
    const bounds = viewportBounds();
    const next: NormalizedRect = { ...selection };
    if (axis === "width") {
      next.width = Math.min(bounds.width - next.x, parsed);
    } else {
      next.height = Math.min(bounds.height - next.y, parsed);
    }
    selection = next;
    engine.setSelection(next);
  }

  async function finalizeSelection(
    localRect: NormalizedRect,
    options?: { copy?: boolean; save?: boolean; openEditor?: boolean; openPin?: boolean },
  ) {
    if (busy || localRect.width < 2 || localRect.height < 2) return;
    if (mode === "scrolling" && !options?.openEditor && !options?.openPin && !options?.save) {
      await beginScrollingOnSelection(localRect);
      return;
    }
    if (mode === "record" && !options?.openEditor && !options?.openPin && !options?.save) {
      await beginRecordingOnSelection(localRect);
      return;
    }
    if (mode === "ocr" && !options?.openEditor && !options?.openPin && !options?.save) {
      await extractTextFromSelection(localRect);
      return;
    }
    busy = true;
    try {
      const globalRect = toGlobalRect(localRect);
      if (delaySecs > 0) {
        const targetDelay = delaySecs;
        delaySecs = 0;
        const captureMode: CaptureMode = mode === "color" ? "area" : mode;
        await captureWithDelay(targetDelay, captureMode, {
          selection: globalRect,
          ...options,
        });
      } else {
        await confirmCapture(globalRect, options);
      }
      selection = null;
      activeHandle = null;
      session = null;
      engine.releaseIdleBuffers();
    } finally {
      busy = false;
    }
  }

  async function extractTextFromSelection(localRect: NormalizedRect) {
    if (busy || localRect.width < 2 || localRect.height < 2) return;
    busy = true;
    try {
      await confirmOcrCapture(toGlobalRect(localRect));
      selection = null;
      activeHandle = null;
      session = null;
      engine.releaseIdleBuffers();
    } catch {
      // Failure details are presented via the selection-anchored OCR toast.
    } finally {
      busy = false;
    }
  }

  async function beginScrollingOnSelection(localRect: NormalizedRect) {
    if (busy || localRect.width < 16 || localRect.height < 32) {
      showToast("Select a taller area to scroll-capture");
      return;
    }
    busy = true;
    try {
      await startScrollingCapture(toGlobalRect(localRect));
      selection = null;
      activeHandle = null;
      session = null;
      engine.releaseIdleBuffers();
    } catch (err) {
      showToast(`Scroll capture failed: ${String(err)}`);
    } finally {
      busy = false;
    }
  }

  async function beginRecordingOnSelection(localRect: NormalizedRect) {
    if (busy || localRect.width < 16 || localRect.height < 16) {
      showToast("Select a recording area first");
      return;
    }
    busy = true;
    try {
      await startRecording({
        selection: toGlobalRect(localRect),
        format: recordFormat,
        fps: recordFormat === "gif" ? 12 : 30,
        show_keystrokes: recordShowKeys,
        show_mouse_clicks: recordShowClicks,
        record_microphone: recordMic,
        record_system_audio: recordSystemAudio,
        keystroke_mode: recordKeystrokeMode,
      });
      selection = null;
      activeHandle = null;
      session = null;
      engine.releaseIdleBuffers();
    } catch (err) {
      showToast(`Recording failed: ${String(err)}`);
    } finally {
      busy = false;
    }
  }

  function selectWindowRect(hit: WindowInfo) {
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    const local = toLocalRect(hit.rect);
    selection = local;
    engine.setSelection(local);
    if (mode === "window") {
      mode = "area";
    }
  }

  function cycleDelayTimer() {
    const idx = DELAY_OPTIONS.indexOf(delaySecs as (typeof DELAY_OPTIONS)[number]);
    delaySecs = DELAY_OPTIONS[(idx + 1) % DELAY_OPTIONS.length] ?? 0;
    if (delaySecs > 0) {
      showToast(`Self-timer: ${delaySecs}s — press Copy/Enter or Start ${delaySecs}s`);
    } else {
      showToast("Self-timer off");
    }
  }

  async function runDelayedCaptureNow() {
    if (delaySecs <= 0) return;
    const targetDelay = delaySecs;
    delaySecs = 0;
    const captureMode: CaptureMode = mode === "color" ? "all_in_one" : mode;
    const targetRect =
      selection && selection.width >= 2 && selection.height >= 2
        ? toGlobalRect(selection)
        : null;
    selection = null;
    engine.setSelection(null);
    engine.setFrameImage(null);
    engine.setShowLoupe(false);
    await captureWithDelay(targetDelay, captureMode, {
      selection: targetRect,
    });
  }

  async function dismissOverlay() {
    dragStartPoint = null;
    dragOriginRect = null;
    activeHandle = null;
    selection = null;
    hoveredWindow = null;
    engine.selection.isInteracting = false;
    engine.setSelection(null);
    engine.setHoveredWindow(null, null);
    session = null;
    engine.releaseIdleBuffers();
    await cancelCapture();
  }

  async function pickColorAt(point: LogicalPoint) {
    const sample = engine.samplePixelAt(point);
    if (!sample || sample.hex === "------") return;
    await copyText(sample.hex);
    showToast(`Copied ${sample.hex}`);
    setTimeout(() => {
      void dismissOverlay();
    }, 350);
  }

  function clearSelectionOnly() {
    dragStartPoint = null;
    dragOriginRect = null;
    activeHandle = null;
    spacePanAnchor = null;
    spacePanOrigin = null;
    selection = null;
    engine.selection.isInteracting = false;
    engine.setSelection(null);
    engine.setShowLoupe(mode === "color");
  }

  function activateAreaMode() {
    mode = "area";
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(false);
  }

  function activateWindowMode() {
    // Keep `record` / `scrolling` mode active so users can pick Record first then pick a Window!
    if (mode !== "record" && mode !== "scrolling") {
      mode = "window";
    }
    selection = null;
    engine.setSelection(null);
    engine.setShowLoupe(false);
    if (mode === "record") {
      showToast("Click any window to record");
    } else if (mode === "scrolling") {
      showToast("Click any window to scroll-capture");
    } else {
      showToast("Window mode — click window");
    }
  }

  function activateScrollingMode() {
    if (selection && selection.width >= 16 && selection.height >= 32) {
      void beginScrollingOnSelection(selection);
    } else {
      mode = "scrolling";
      hoveredWindow = null;
      engine.setHoveredWindow(null, null);
      engine.setShowLoupe(false);
      showToast("Scrolling Capture — drag scrollable area, then Enter");
    }
  }

  function activateRecordMode() {
    // Preserve an already-selected region or currently hovered window so the user
    // never has to re-select the target window after switching to Record.
    if (!hasSelection && hoveredWindow) {
      const local = toLocalRect(hoveredWindow.rect);
      selection = local;
      engine.setSelection(local);
    }
    mode = "record";
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(false);
    if (!selection || selection.width < 2 || selection.height < 2) {
      showToast("Record — drag an area, press F (Full), or W (Window)");
    }
  }

  function selectFullDisplayRect() {
    const bounds = viewportBounds();
    const full: NormalizedRect = { x: 0, y: 0, width: bounds.width, height: bounds.height };
    if (mode !== "record" && mode !== "scrolling") {
      mode = "area";
    }
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.setShowLoupe(false);
    selection = full;
    engine.setSelection(full);
    showToast("Selected full display");
  }

  function handleKeyUp(event: KeyboardEvent) {
    if (event.key === " ") {
      spaceHeld = false;
      spacePanAnchor = null;
      spacePanOrigin = null;
    }
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (event.target instanceof HTMLInputElement) {
      if (event.key === "Enter" && selection) {
        event.preventDefault();
        (event.target as HTMLInputElement).blur();
      } else if (event.key === "Escape") {
        event.preventDefault();
        (event.target as HTMLInputElement).blur();
      }
      return;
    }

    const mod = event.metaKey || event.ctrlKey;
    const key = event.key.toLowerCase();

    if (event.key === "Escape") {
      event.preventDefault();
      void dismissOverlay();
      return;
    }

    // Hold Space while actively dragging a new selection to pan/reposition it on the fly!
    if (event.key === " " && activeHandle === "create" && selection) {
      event.preventDefault();
      if (!spaceHeld) {
        spaceHeld = true;
        spacePanAnchor = engine.selection.cursor ? { ...engine.selection.cursor } : null;
        spacePanOrigin = { ...selection };
      }
      return;
    }

    const activeRect =
      selection && selection.width >= 2 && selection.height >= 2
        ? selection
        : hoveredWindow
          ? toLocalRect(hoveredWindow.rect)
          : null;

    if (event.key === "Enter" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect);
      return;
    }

    if (mod && key === "a") {
      event.preventDefault();
      selectFullDisplayRect();
      return;
    }

    if (mod && key === "c" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect, { copy: true, save: false });
      return;
    }

    if (mod && key === "s" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect, { copy: false, save: true });
      return;
    }

    if ((event.key === "Backspace" || event.key === "Delete") && selection) {
      event.preventDefault();
      clearSelectionOnly();
      showToast("Selection cleared");
      return;
    }

    if (!mod && key === "d" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect, { copy: false, save: true });
      return;
    }

    if (!mod && key === "e" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect, { openEditor: true });
      return;
    }

    if (!mod && key === "p" && activeRect) {
      event.preventDefault();
      void finalizeSelection(activeRect, { openPin: true });
      return;
    }

    if (!mod && key === "o" && activeRect) {
      event.preventDefault();
      void extractTextFromSelection(activeRect);
      return;
    }

    // First-letter shortcuts for all capture HUD tools (zero conflicts)
    if (!mod && key === "a") {
      event.preventDefault();
      activateAreaMode();
      return;
    }

    if (!mod && key === "f") {
      event.preventDefault();
      selectFullDisplayRect();
      return;
    }

    if (!mod && key === "w") {
      event.preventDefault();
      activateWindowMode();
      return;
    }

    if (!mod && key === "s") {
      event.preventDefault();
      activateScrollingMode();
      return;
    }

    if (!mod && key === "r") {
      event.preventDefault();
      activateRecordMode();
      return;
    }

    if (!mod && key === "l" && session?.last_selection) {
      event.preventDefault();
      restoreLastSelection();
      return;
    }

    if (!mod && key === "z") {
      event.preventDefault();
      void triggerFreezeNow();
      return;
    }

    // Quick icon-bar shortcuts while configuring Screen Recording
    if (!mod && mode === "record") {
      if (key === "g") {
        event.preventDefault();
        recordFormat = recordFormat === "mp4" ? "gif" : "mp4";
        showToast(`Format: ${recordFormat.toUpperCase()}`);
        return;
      }
      if (key === "m") {
        event.preventDefault();
        recordMic = !recordMic;
        showToast(recordMic ? "Microphone on" : "Microphone off");
        return;
      }
      if (key === "u") {
        event.preventDefault();
        recordSystemAudio = !recordSystemAudio;
        showToast(recordSystemAudio ? "System audio on" : "System audio off");
        return;
      }
      if (key === "k") {
        event.preventDefault();
        if (event.shiftKey) {
          recordKeystrokeMode =
            recordKeystrokeMode === "shortcuts_only" ? "all_keys" : "shortcuts_only";
          recordShowKeys = true;
          showToast(
            recordKeystrokeMode === "shortcuts_only"
              ? "Keys HUD: Modifiers & shortcuts only"
              : "Keys HUD: All keys",
          );
        } else {
          recordShowKeys = !recordShowKeys;
          showToast(recordShowKeys ? "Keystrokes HUD on" : "Keystrokes HUD off");
        }
        return;
      }
      if (key === "b") {
        event.preventDefault();
        recordShowClicks = !recordShowClicks;
        showToast(recordShowClicks ? "Click ripples on" : "Click ripples off");
        return;
      }
    }

    if (event.key === " ") {
      event.preventDefault();
      mode = mode === "window" ? "area" : "window";
      engine.setShowLoupe(false);
      if (mode !== "window") {
        hoveredWindow = null;
        engine.setHoveredWindow(null, null);
      }
      showToast(mode === "window" ? "Window mode — click window (Shift+Click to adjust)" : "Area mode");
      return;
    }

    if (!mod && key === "c") {
      event.preventDefault();
      if (mode === "color") {
        const cursor = engine.selection.cursor;
        if (cursor) {
          void pickColorAt(cursor);
        }
      } else {
        void enterColorPickerMode();
      }
      return;
    }

    if (!mod && key === "t") {
      event.preventDefault();
      if (event.shiftKey && delaySecs > 0) {
        void runDelayedCaptureNow();
      } else {
        cycleDelayTimer();
      }
      return;
    }

    if (selection && event.key.startsWith("Arrow")) {
      event.preventDefault();
      const step = event.shiftKey ? 10 : 1;
      let dx = 0;
      let dy = 0;
      if (event.key === "ArrowLeft") dx = -step;
      else if (event.key === "ArrowRight") dx = step;
      else if (event.key === "ArrowUp") dy = -step;
      else if (event.key === "ArrowDown") dy = step;
      const updated = nudgeSelection(selection, dx, dy, event.altKey, viewportBounds());
      selection = updated;
      engine.setSelection(updated);
    }
  }

  onMount(() => {
    if (!canvasEl) return;
    engine.attach(canvasEl);

    const onResize = () => {
      viewportSize = { w: window.innerWidth, h: window.innerHeight };
      engine.resizeToContainer();
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("keyup", handleKeyUp);

    const canvasObserver = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) {
        viewportSize = {
          w: Math.round(entry.contentRect.width),
          h: Math.round(entry.contentRect.height),
        };
      }
      engine.resizeToContainer();
    });
    canvasObserver.observe(canvasEl);

    const hudObserver = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) {
        const nextW = Math.ceil(entry.borderBoxSize?.[0]?.inlineSize ?? entry.contentRect.width);
        const nextH = Math.ceil(entry.borderBoxSize?.[0]?.blockSize ?? entry.contentRect.height);
        if (hudSize.w !== nextW || hudSize.h !== nextH) {
          hudSize = { w: nextW, h: nextH };
        }
      }
    });
    if (hudEl) {
      hudObserver.observe(hudEl);
    }

    let unlisten: (() => void) | null = null;
    let unlistenHidden: (() => void) | null = null;
    const releaseIdleOverlay = () => {
      session = null;
      selection = null;
      hoveredWindow = null;
      hoveredStack = [];
      hoveredStackIndex = 0;
      activeHandle = null;
      busy = false;
      engine.releaseBackingStore();
    };

    void (async () => {
      const [info, existing] = await Promise.all([getUiPlatformInfo(), getActiveSession()]);
      modifierStyle = info.modifier_style;
      if (existing) {
        applySession(existing);
      } else {
        engine.releaseBackingStore();
      }
      if (isTauri()) {
        unlisten = await listen<CaptureSession>("kaptu://session-started", (event) => {
          applySession(event.payload);
        });
        unlistenHidden = await listen("kaptu://overlay-hidden", () => {
          releaseIdleOverlay();
        });
      }
    })();

    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("keyup", handleKeyUp);
      canvasObserver.disconnect();
      hudObserver.disconnect();
      if (unlisten) unlisten();
      if (unlistenHidden) unlistenHidden();
      if (toastTimer) clearTimeout(toastTimer);
      engine.detach();
    };
  });

  function handlePointerDown(event: PointerEvent) {
    if (event.button !== 0 || busy) return;

    const point = pointerToCanvasPoint(event);

    if (mode === "color") {
      void pickColorAt(point);
      return;
    }

    if (mode === "window" && !selection) {
      const hit = hitTestWindow(point);
      if (hit) {
        selectWindowRect(hit);
        return;
      }
    }

    const handle = hitTestSelection(selection, point);
    activeHandle = handle;
    dragStartPoint = point;
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.selection.isInteracting = true;
    engine.setShowLoupe(handle !== "move");

    if (handle === "create") {
      const initial = { x: point.x, y: point.y, width: 0, height: 0 };
      dragOriginRect = initial;
      selection = initial;
      engine.setSelection(initial);
    } else if (selection) {
      dragOriginRect = { ...selection };
    }

    canvasEl?.setPointerCapture(event.pointerId);
  }

  function handlePointerMove(event: PointerEvent) {
    const point = pointerToCanvasPoint(event);
    engine.setCursor(point);

    if (mode === "color") {
      engine.setShowLoupe(true);
      return;
    }

    if (activeHandle && dragStartPoint && dragOriginRect) {
      if (spaceHeld && activeHandle === "create" && spacePanOrigin && spacePanAnchor) {
        const bounds = viewportBounds();
        const dx = point.x - spacePanAnchor.x;
        const dy = point.y - spacePanAnchor.y;
        const maxX = Math.max(0, bounds.width - spacePanOrigin.width);
        const maxY = Math.max(0, bounds.height - spacePanOrigin.height);
        const next: NormalizedRect = {
          x: Math.max(0, Math.min(maxX, spacePanOrigin.x + dx)),
          y: Math.max(0, Math.min(maxY, spacePanOrigin.y + dy)),
          width: spacePanOrigin.width,
          height: spacePanOrigin.height,
        };
        // Shift dragStartPoint alongside the panned rectangle so releasing Space keeps sizing smoothly.
        dragStartPoint = {
          x: dragStartPoint.x + (next.x - (selection?.x ?? next.x)),
          y: dragStartPoint.y + (next.y - (selection?.y ?? next.y)),
        };
        selection = next;
        engine.setSelection(next);
        return;
      }

      const next = applySelectionDrag(
        activeHandle,
        dragOriginRect,
        dragStartPoint,
        point,
        viewportBounds(),
        {
          lockSquare: event.shiftKey,
          fromCenter: event.altKey,
        },
      );
      selection = next;
      engine.setSelection(next);
      return;
    }

    engine.setShowLoupe(false);

    if (selection && selection.width >= 2 && selection.height >= 2) {
      hoverHandle = hitTestSelection(selection, point);
      return;
    }

    hoverHandle = "create";
    if (mode === "window" || mode === "all_in_one" || mode === "record" || mode === "scrolling") {
      const stack = hitTestWindowStack(point);
      const sameStack =
        stack.length === hoveredStack.length &&
        stack.every((w, i) => w.id === hoveredStack[i]?.id);
      const nextIdx = sameStack ? hoveredStackIndex : 0;
      applyHoveredWindowFromStack(stack, nextIdx);
    }
  }

  function handlePointerUp(event: PointerEvent) {
    if (!activeHandle) return;
    const finishedHandle = activeHandle;
    activeHandle = null;
    dragStartPoint = null;
    dragOriginRect = null;
    spaceHeld = false;
    spacePanAnchor = null;
    spacePanOrigin = null;
    engine.selection.isInteracting = false;
    engine.setShowLoupe(mode === "color");

    if (canvasEl?.hasPointerCapture(event.pointerId)) {
      canvasEl.releasePointerCapture(event.pointerId);
    }

    if (
      finishedHandle === "create" &&
      selection &&
      selection.width < 4 &&
      selection.height < 4
    ) {
      const clickPoint = { x: selection.x, y: selection.y };
      selection = null;
      engine.setSelection(null);
      if (mode === "all_in_one" || mode === "record" || mode === "scrolling") {
        const hit = hitTestWindow(clickPoint);
        if (hit) {
          selectWindowRect(hit);
        }
      }
      return;
    }

    engine.invalidate();
  }

  let hasSelection = $derived(
    Boolean(selection && selection.width >= 4 && selection.height >= 4),
  );

  // Follow directly beneath the active selection (live ResizeObserver bounds so HUD never
  // clips off-screen; flips above or inside bottom when selection spans full height).
  let hudRect = $derived.by<NormalizedRect>(() => {
    const bounds = viewportBounds();
    const measuredW = hudSize.w > 0 ? hudSize.w : hasSelection ? 680 : 460;
    const measuredH = hudSize.h > 0 ? hudSize.h : 58;
    const margin = 14;

    if (selection && selection.width >= 4 && selection.height >= 4) {
      const centerX = selection.x + selection.width * 0.5;
      const left = Math.max(
        margin,
        Math.min(bounds.width - measuredW - margin, centerX - measuredW * 0.5),
      );
      let top = selection.y + selection.height + 14;
      if (top + measuredH > bounds.height - margin) {
        top = selection.y - measuredH - 14;
      }
      if (top < margin) {
        top = Math.min(
          bounds.height - measuredH - margin,
          Math.max(margin, selection.y + selection.height - measuredH - 14),
        );
      }
      return { x: Math.round(left), y: Math.round(top), width: measuredW, height: measuredH };
    }

    const left = Math.max(margin, Math.min(bounds.width - measuredW - margin, (bounds.width - measuredW) * 0.5));
    const top = Math.max(margin, bounds.height - measuredH - 28);
    return { x: Math.round(left), y: Math.round(top), width: measuredW, height: measuredH };
  });

  let hudStyle = $derived(`left: ${hudRect.x}px; top: ${hudRect.y}px;`);

  $effect(() => {
    engine.setHudExclusionRect(activeHandle ? null : hudRect);
  });

  function handleContextMenu(event: MouseEvent) {
    event.preventDefault();
    if (selection) {
      clearSelectionOnly();
      showToast("Selection cleared");
    } else {
      void dismissOverlay();
    }
  }

  let activeCursor = $derived(
    mode === "color"
      ? "crosshair"
      : cursorForHandle(activeHandle ?? hoverHandle, mode === "window" && !selection),
  );
</script>

<main class="relative h-full w-full overflow-hidden">
  <canvas
    bind:this={canvasEl}
    style="cursor: {activeCursor};"
    onpointerdown={handlePointerDown}
    onpointermove={handlePointerMove}
    onpointerup={handlePointerUp}
    onwheel={handleCanvasWheel}
    oncontextmenu={handleContextMenu}
    class="h-full w-full"
  ></canvas>

  <!-- Subtle Idle Shortcut Hint Pill (disappears while selecting) -->
  {#if !hasSelection && !activeHandle && !toastText}
    <div
      class="kaptu-hud pointer-events-none fixed top-5 left-1/2 flex -translate-x-1/2 items-center gap-3 rounded-[var(--kaptu-radius-pill)] px-4 py-1.5 text-[11px] text-[var(--kaptu-text-secondary)] opacity-85"
    >
      {#if mode === "color"}
        <span class="font-medium text-[var(--kaptu-accent)]">Color Picker</span>
        <span>Click pixel to copy HEX</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Exit</span>
      {:else if mode === "record"}
        <span class="flex items-center gap-1.5 font-medium text-rose-400">
          <span class="h-2 w-2 rounded-full bg-rose-500"></span>
          Record
        </span>
        <span>Drag area · <span class="kaptu-kbd">F</span> Full · <span class="kaptu-kbd">W</span> Window</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Cancel</span>
      {:else if mode === "scrolling"}
        <span class="font-medium text-[var(--kaptu-accent)]">Scrolling Capture</span>
        <span>Drag scrollable area · <span class="kaptu-kbd">W</span> Window</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Cancel</span>
      {:else}
        <span>Drag area</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">F</span> Full</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">W</span> Window</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">S</span> Scroll</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">R</span> Record</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">C</span> Color</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span></span>
      {/if}
    </div>
  {/if}

  <!-- Transient Toast Feedback (follows active selection/HUD instead of fixed top bezel) -->
  {#if toastText}
    {@const bounds = viewportBounds()}
    {@const toastLeft = hasSelection
      ? Math.max(120, Math.min(bounds.width - 120, hudRect.x + hudRect.width * 0.5))
      : bounds.width * 0.5}
    {@const toastTop = hasSelection
      ? hudRect.y >= 54
        ? hudRect.y - 38
        : Math.min(bounds.height - 44, hudRect.y + hudRect.height + 10)
      : 20}
    <div
      style="left: {Math.round(toastLeft)}px; top: {Math.round(toastTop)}px;"
      class="kaptu-hud kaptu-mono-nums pointer-events-none fixed -translate-x-1/2 rounded-[var(--kaptu-radius-pill)] border-[var(--kaptu-border-accent)] px-4 py-1.5 text-xs font-medium text-[var(--kaptu-text-primary)]"
    >
      {toastText}
    </div>
  {/if}

  <!-- Hovered Window Label (clamped away from top hint pill and right/bottom edges) -->
  {#if hoveredWindow && !selection && mode !== "color"}
    {@const local = toLocalRect(hoveredWindow.rect)}
    {@const bounds = viewportBounds()}
    {@const labelLeft = Math.max(12, Math.min(bounds.width - 260, local.x + 10))}
    {@const labelTop = Math.max(local.y < 48 ? 50 : 12, Math.min(bounds.height - 96, local.y + 10))}
    <div
      style="left: {Math.round(labelLeft)}px; top: {Math.round(labelTop)}px;"
      class="kaptu-hud pointer-events-none fixed flex max-w-[250px] items-center gap-2 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1 text-xs"
    >
      <span class="truncate font-medium text-[var(--kaptu-text-primary)]">
        {hoveredWindow.app_id || "Window"}
      </span>
      {#if hoveredStack.length > 1}
        <span
          class="kaptu-mono-nums shrink-0 rounded bg-[var(--kaptu-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--kaptu-accent)]"
          title="Scroll wheel to pick windows underneath"
        >
          {hoveredStackIndex + 1}/{hoveredStack.length} · Scroll
        </span>
      {/if}
    </div>
  {/if}

  <!-- Compact Icon-First Centered Recording Quick Setup Pill (inside selected region) -->
  {#if mode === "record" && hasSelection && selection && !activeHandle}
    {@const cx = Math.max(175, Math.min(viewportBounds().width - 175, selection.x + selection.width * 0.5))}
    {@const cy = Math.max(64, Math.min(viewportBounds().height - 96, selection.y + selection.height * 0.5))}
    <div
      role="dialog"
      aria-label="Recording quick options"
      tabindex="-1"
      onpointerdown={(e) => e.stopPropagation()}
      onpointerenter={() => engine.setShowLoupe(false)}
      style="left: {Math.round(cx)}px; top: {Math.round(cy)}px;"
      class="kaptu-hud fixed z-20 flex -translate-x-1/2 -translate-y-1/2 items-center gap-1 rounded-[14px] px-2 py-1.5 shadow-2xl"
    >
      <!-- Format Toggle (MP4 / GIF) -->
      <button
        type="button"
        onclick={() => (recordFormat = recordFormat === "mp4" ? "gif" : "mp4")}
        title="Switch format: MP4 / GIF (G)"
        class="kaptu-mono-nums flex h-8 items-center gap-1 rounded-[8px] bg-white/[0.08] px-2 text-[11px] font-semibold text-[var(--kaptu-text-primary)] transition-colors hover:bg-white/[0.14]"
      >
        <span>{recordFormat.toUpperCase()}</span>
      </button>

      <span class="mx-0.5 h-5 w-px bg-white/[0.08]"></span>

      <!-- Icon-First Toggles: Mic, System Audio, Keystrokes (+ Modifier/All quick pill), Mouse Clicks -->
      <button
        type="button"
        onclick={() => (recordMic = !recordMic)}
        title={recordMic ? "Microphone: On (M)" : "Microphone: Off (M)"}
        aria-label="Toggle microphone"
        class="relative flex h-8 w-8 items-center justify-center rounded-[8px] transition-colors {recordMic
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        {#if recordMic}
          <Mic size={15} />
        {:else}
          <MicOff size={15} />
        {/if}
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8px] leading-none opacity-45">M</span>
      </button>

      <button
        type="button"
        onclick={() => (recordSystemAudio = !recordSystemAudio)}
        title={recordSystemAudio ? "System Audio: On (U)" : "System Audio: Off (U)"}
        aria-label="Toggle system audio"
        class="relative flex h-8 w-8 items-center justify-center rounded-[8px] transition-colors {recordSystemAudio
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        {#if recordSystemAudio}
          <Volume2 size={15} />
        {:else}
          <VolumeX size={15} />
        {/if}
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8px] leading-none opacity-45">U</span>
      </button>

      <div class="flex items-center rounded-[8px] {recordShowKeys ? 'bg-[var(--kaptu-accent-soft)]' : ''}">
        <button
          type="button"
          onclick={() => (recordShowKeys = !recordShowKeys)}
          title={recordShowKeys ? "Keystrokes HUD: On (K)" : "Keystrokes HUD: Off (K)"}
          aria-label="Toggle keystrokes HUD"
          class="relative flex h-8 w-8 items-center justify-center rounded-[8px] transition-colors {recordShowKeys
            ? 'text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          <Keyboard size={15} />
          <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8px] leading-none opacity-45">K</span>
        </button>
        {#if recordShowKeys}
          <button
            type="button"
            onclick={() =>
              (recordKeystrokeMode =
                recordKeystrokeMode === "shortcuts_only" ? "all_keys" : "shortcuts_only")}
            title={recordKeystrokeMode === "shortcuts_only"
              ? "Showing modifier shortcuts only — click for All Keys (Shift+K)"
              : "Showing all keys — click for Modifiers Only (Shift+K)"}
            class="kaptu-mono-nums mr-1 rounded-[5px] bg-black/35 px-1.5 py-0.5 text-[10px] font-semibold text-[var(--kaptu-accent)] transition-colors hover:bg-black/55"
          >
            {recordKeystrokeMode === "shortcuts_only" ? (modifierStyle === "meta" ? "⌘" : "⌃") : "Aa"}
          </button>
        {/if}
      </div>

      <button
        type="button"
        onclick={() => (recordShowClicks = !recordShowClicks)}
        title={recordShowClicks ? "Mouse Clicks: On (B)" : "Mouse Clicks: Off (B)"}
        aria-label="Toggle mouse clicks HUD"
        class="relative flex h-8 w-8 items-center justify-center rounded-[8px] transition-colors {recordShowClicks
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <MousePointerClick size={15} />
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8px] leading-none opacity-45">B</span>
      </button>

      <span class="mx-0.5 h-5 w-px bg-white/[0.08]"></span>

      <!-- Primary Start Recording Button -->
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && beginRecordingOnSelection(selection)}
        title="Start recording (Enter)"
        class="flex h-8 items-center gap-1.5 rounded-[8px] bg-rose-500 px-3 text-xs font-semibold text-white shadow-[0_4px_14px_rgba(244,63,94,0.35)] transition-all hover:bg-rose-400 active:scale-[0.97] disabled:opacity-50"
      >
        <span class="h-2 w-2 rounded-full bg-white"></span>
        <span>Rec</span>
      </button>
    </div>
  {/if}

  <!-- Selection-Anchored Dual-Pill All-in-One HUD (completely hidden while dragging/resizing selection) -->
  <div
    bind:this={hudEl}
    role="toolbar"
    aria-label="Capture controls"
    tabindex="-1"
    onpointerenter={() => engine.setShowLoupe(false)}
    onpointerleave={() => engine.setShowLoupe(mode === "color")}
    style={hudStyle}
    class="fixed flex items-stretch gap-2 transition-opacity duration-100 {activeHandle ? 'invisible pointer-events-none opacity-0' : 'opacity-100'}"
  >
    <!-- Left Island: Vertical Icon + Label Mode Strip with First-Letter Key Hints -->
    <div class="kaptu-hud flex items-center gap-0.5 rounded-[13px] px-1.5 py-1">
      <button
        type="button"
        onclick={activateAreaMode}
        title="Area capture (A)"
        class="group relative flex min-w-[46px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'area' || mode === 'all_in_one'
          ? 'bg-white/[0.11] text-[var(--kaptu-text-primary)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">A</span>
        <Scan size={15} />
        <span class="text-[10px] leading-none font-medium">Area</span>
      </button>

      <button
        type="button"
        onclick={selectFullDisplayRect}
        title={`Fullscreen capture (F / ${modKeycap}A)`}
        class="group relative flex min-w-[54px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'fullscreen'
          ? 'bg-white/[0.11] text-[var(--kaptu-text-primary)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">F</span>
        <Monitor size={15} />
        <span class="text-[10px] leading-none font-medium">Fullscreen</span>
      </button>

      <button
        type="button"
        onclick={activateWindowMode}
        title="Window capture (W / Space)"
        class="group relative flex min-w-[48px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'window'
          ? 'bg-white/[0.11] text-[var(--kaptu-text-primary)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">W</span>
        <AppWindow size={15} />
        <span class="text-[10px] leading-none font-medium">Window</span>
      </button>

      <button
        type="button"
        onclick={activateScrollingMode}
        title="Scrolling Capture (S)"
        class="group relative flex min-w-[50px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'scrolling'
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">S</span>
        <ArrowDownToLine size={15} />
        <span class="text-[10px] leading-none font-medium">Scrolling</span>
      </button>

      <button
        type="button"
        onclick={activateRecordMode}
        title="Screen Recording (R)"
        class="group relative flex min-w-[46px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'record'
          ? 'bg-rose-500/20 text-rose-400'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">R</span>
        <Video size={15} />
        <span class="text-[10px] leading-none font-medium">Record</span>
      </button>

      <button
        type="button"
        onclick={cycleDelayTimer}
        title="Cycle self-timer 0s/3s/5s (T)"
        class="group relative flex min-w-[46px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {delaySecs > 0
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">T</span>
        <Timer size={15} />
        <span class="kaptu-mono-nums text-[10px] leading-none font-medium">
          {delaySecs > 0 ? `${delaySecs}s` : "Timer"}
        </span>
      </button>

      {#if !hasSelection}
        <button
          type="button"
          onclick={() => void enterColorPickerMode()}
          title="Screen Color Picker (C)"
          class="group relative flex min-w-[44px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {mode === 'color'
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">C</span>
          <Pipette size={15} />
          <span class="text-[10px] leading-none font-medium">Color</span>
        </button>

        <button
          type="button"
          disabled={Boolean(session?.frozen) || busy}
          onclick={() => void triggerFreezeNow()}
          title="Freeze screen frame (Z)"
          class="group relative flex min-w-[44px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 transition-colors {session?.frozen
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">Z</span>
          <Snowflake size={15} />
          <span class="text-[10px] leading-none font-medium">Freeze</span>
        </button>
      {/if}

      {#if session?.last_selection && !hasSelection}
        <button
          type="button"
          onclick={restoreLastSelection}
          title="Repeat last area (L)"
          class="group relative flex min-w-[44px] flex-col items-center justify-center gap-0.5 rounded-[9px] px-2 py-1.5 text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-1 text-[8.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">L</span>
          <RotateCcw size={15} />
          <span class="text-[10px] leading-none font-medium">Last</span>
        </button>
      {/if}
    </div>

    <!-- Right Island: Live Dimensions & Instant Actions -->
    <div class="kaptu-hud flex items-center gap-1.5 rounded-[13px] px-2 py-1.5">
      {#if hasSelection && selection}
        <!-- Editable W × H Dimension Readout -->
        <div class="flex items-center gap-1 pr-1">
          <input
            type="text"
            inputmode="numeric"
            aria-label="Selection width"
            value={Math.round(selection.width)}
            onchange={(e) => updateSelectionDimension("width", (e.currentTarget as HTMLInputElement).value)}
            class="kaptu-mono-nums w-[46px] rounded-[6px] border border-white/10 bg-black/45 px-1.5 py-1 text-center text-[11px] font-medium text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
          />
          <span class="text-[10px] text-[var(--kaptu-text-muted)]">×</span>
          <input
            type="text"
            inputmode="numeric"
            aria-label="Selection height"
            value={Math.round(selection.height)}
            onchange={(e) => updateSelectionDimension("height", (e.currentTarget as HTMLInputElement).value)}
            class="kaptu-mono-nums w-[46px] rounded-[6px] border border-white/10 bg-black/45 px-1.5 py-1 text-center text-[11px] font-medium text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
          />
        </div>

        <span class="h-5 w-px bg-[var(--kaptu-border-subtle)]"></span>

        {#if mode === "record"}
          <button
            type="button"
            disabled={busy}
            onclick={() => selection && beginRecordingOnSelection(selection)}
            title="Start recording (Enter)"
            class="flex items-center gap-1.5 rounded-[7px] bg-rose-500 px-2.5 py-1 text-xs font-semibold text-white transition-opacity hover:opacity-90 active:scale-95"
          >
            <span class="h-2 w-2 rounded-full bg-white"></span>
            <span>Rec</span>
          </button>
        {:else if mode === "scrolling"}
          <button
            type="button"
            disabled={busy}
            onclick={() => selection && beginScrollingOnSelection(selection)}
            title="Start Scrolling Capture (Enter)"
            class="flex items-center gap-1.5 rounded-[7px] bg-[var(--kaptu-accent)] px-3 py-1 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90 active:scale-95 disabled:opacity-50"
          >
            <ArrowDownToLine size={13} />
            <span>Start Scroll</span>
          </button>
        {:else if mode === "ocr"}
          <button
            type="button"
            disabled={busy}
            onclick={() => selection && extractTextFromSelection(selection)}
            title="Extract text & copy to clipboard (Enter / O)"
            class="flex items-center gap-1.5 rounded-[7px] bg-[var(--kaptu-accent)] px-3 py-1 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90 active:scale-95 disabled:opacity-50"
          >
            <ScanText size={13} />
            <span>Copy Text</span>
          </button>
        {:else}
          <button
            type="button"
            disabled={busy}
            onclick={() => selection && finalizeSelection(selection)}
            title={delaySecs > 0 ? `Capture in ${delaySecs}s (Enter)` : `Confirm & Copy (Enter / ${modKeycap}C)`}
            aria-label="Confirm capture"
            class="flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-primary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] active:scale-95"
          >
            <Check size={15} />
          </button>

          <button
            type="button"
            disabled={busy}
            onclick={() => selection && finalizeSelection(selection, { copy: false, save: true })}
            title={`Save PNG (D / ${modKeycap}S)`}
            aria-label="Save PNG"
            class="group relative flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            <Download size={14} />
            <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-0.5 text-[7.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">D</span>
          </button>

          <button
            type="button"
            disabled={busy}
            onclick={() => selection && finalizeSelection(selection, { openEditor: true })}
            title="Annotate & Beautify (E)"
            aria-label="Annotate"
            class="group relative flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            <Pencil size={14} />
            <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-0.5 text-[7.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">E</span>
          </button>

          <button
            type="button"
            disabled={busy}
            onclick={() => selection && finalizeSelection(selection, { openPin: true })}
            title="Pin to screen (P)"
            aria-label="Pin"
            class="group relative flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            <Pin size={14} />
            <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-0.5 text-[7.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">P</span>
          </button>

          <button
            type="button"
            disabled={busy}
            onclick={() => selection && extractTextFromSelection(selection)}
            title="Extract Text / OCR (O)"
            aria-label="Extract text (OCR)"
            class="group relative flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-accent-soft)] hover:text-[var(--kaptu-accent)] active:scale-95"
          >
            <ScanText size={14} />
            <span class="kaptu-mono-nums pointer-events-none absolute top-0.5 right-0.5 text-[7.5px] leading-none opacity-40 transition-opacity group-hover:opacity-90">O</span>
          </button>
        {/if}
      {:else if delaySecs > 0}
        <button
          type="button"
          onclick={() => void runDelayedCaptureNow()}
          title="Count down and capture automatically (T)"
          class="rounded-[8px] bg-[var(--kaptu-accent)] px-3 py-1.5 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90"
        >
          Start {delaySecs}s
        </button>
      {/if}

      <button
        type="button"
        onclick={() => void dismissOverlay()}
        title="Cancel (Esc)"
        aria-label="Cancel capture"
        class="flex h-7 w-7 items-center justify-center rounded-[7px] text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        <X size={14} />
      </button>
    </div>
  </div>
</main>
