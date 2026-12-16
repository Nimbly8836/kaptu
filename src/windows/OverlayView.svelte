<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import {
    AppWindow,
    Copy,
    Crop,
    Download,
    Maximize,
    Pencil,
    Pin,
    Pipette,
    RotateCcw,
    ScanText,
    Timer,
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
    copyText,
    frameUrl,
    getActiveSession,
    getConfig,
    overlayReady,
  } from "../lib/ipc";
  import type {
    CaptureMode,
    CaptureSession,
    LogicalPoint,
    NormalizedRect,
    WindowInfo,
  } from "../lib/types";

  type OverlayMode = CaptureMode | "color";
  const DELAY_OPTIONS = [0, 3, 5] as const;

  let canvasEl: HTMLCanvasElement | undefined = $state();
  let session = $state<CaptureSession | null>(null);
  let mode = $state<OverlayMode>("all_in_one");
  let selection = $state<NormalizedRect | null>(null);
  let hoveredWindow = $state<WindowInfo | null>(null);
  let hoverHandle = $state<SelectionHandle>("create");
  let activeHandle = $state<SelectionHandle | null>(null);
  let dragStartPoint = $state<LogicalPoint | null>(null);
  let dragOriginRect = $state<NormalizedRect | null>(null);
  let delaySecs = $state(0);
  let toastText = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;
  let busy = $state(false);

  const engine = new CanvasEngine();

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  const viewportBounds = () => ({
    width: canvasEl?.clientWidth || window.innerWidth,
    height: canvasEl?.clientHeight || window.innerHeight,
  });

  function showToast(message: string) {
    toastText = message;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastText = null;
    }, 1600);
  }

  function toLocalRect(globalRect: NormalizedRect): NormalizedRect {
    if (!session) return globalRect;
    return {
      x: globalRect.x - session.display.logical_x,
      y: globalRect.y - session.display.logical_y,
      width: globalRect.width,
      height: globalRect.height,
    };
  }

  function toGlobalRect(localRect: NormalizedRect): NormalizedRect {
    if (!session) return localRect;
    return {
      x: localRect.x + session.display.logical_x,
      y: localRect.y + session.display.logical_y,
      width: localRect.width,
      height: localRect.height,
    };
  }

  function enterColorPickerMode() {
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

  function applySession(next: CaptureSession) {
    session = next;
    mode = next.mode;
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
    // Keep screen clean before user drags or explicitly activates Color Picker.
    engine.setShowLoupe(false);

    void getConfig().then((cfg) => {
      if (delaySecs === 0 && cfg.general.capture_delay_secs > 0) {
        delaySecs = cfg.general.capture_delay_secs;
      }
    });

    let activeObjectUrl: string | null = null;
    const loadImage = (src: string, useCors: boolean) => {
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
        // Paint frozen frame synchronously BEFORE revealing overlay to eliminate flicker.
        // Use setTimeout(0) instead of requestAnimationFrame because hidden WebKitGTK
        // windows pause rAF until mapped.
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
        void overlayReady(next.session_id);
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
        loadImage(activeObjectUrl, false);
      })
      .catch(() => {
        loadImage(url, true);
      });
  }

  function hitTestWindow(localPoint: LogicalPoint): WindowInfo | null {
    if (!session) return null;
    const gx = localPoint.x + session.display.logical_x;
    const gy = localPoint.y + session.display.logical_y;
    for (const win of session.windows) {
      if (
        gx >= win.rect.x &&
        gx <= win.rect.x + win.rect.width &&
        gy >= win.rect.y &&
        gy <= win.rect.y + win.rect.height
      ) {
        return win;
      }
    }
    return null;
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

  async function finalizeSelection(
    localRect: NormalizedRect,
    options?: { copy?: boolean; save?: boolean; openEditor?: boolean; openPin?: boolean },
  ) {
    if (busy || localRect.width < 2 || localRect.height < 2) return;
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
      engine.setSelection(null);
      engine.setFrameImage(null);
      engine.setShowLoupe(false);
    } finally {
      busy = false;
    }
  }

  async function captureFullDisplay() {
    if (!session) return;
    await finalizeSelection({
      x: 0,
      y: 0,
      width: session.display.logical_width,
      height: session.display.logical_height,
    });
  }

  function cycleDelayTimer() {
    const idx = DELAY_OPTIONS.indexOf(delaySecs as (typeof DELAY_OPTIONS)[number]);
    delaySecs = DELAY_OPTIONS[(idx + 1) % DELAY_OPTIONS.length] ?? 0;
    if (delaySecs > 0) {
      showToast(`Self-timer: ${delaySecs}s — select area/fullscreen or click "Start ${delaySecs}s"`);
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
    engine.setFrameImage(null);
    engine.setShowLoupe(false);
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

  function handleKeyDown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      void dismissOverlay();
      return;
    }

    if (event.key === "Enter" && selection && selection.width >= 2 && selection.height >= 2) {
      event.preventDefault();
      void finalizeSelection(selection);
      return;
    }

    if (event.key === " ") {
      event.preventDefault();
      mode = mode === "window" ? "area" : "window";
      engine.setShowLoupe(false);
      if (mode !== "window") {
        hoveredWindow = null;
        engine.setHoveredWindow(null, null);
      }
      return;
    }

    if ((event.key === "r" || event.key === "R") && session?.last_selection) {
      event.preventDefault();
      restoreLastSelection();
      return;
    }

    if (event.key === "c" || event.key === "C") {
      event.preventDefault();
      if (mode === "color") {
        const cursor = engine.selection.cursor;
        if (cursor) {
          void pickColorAt(cursor);
        }
      } else {
        enterColorPickerMode();
      }
      return;
    }

    if ((event.key === "t" || event.key === "T") && delaySecs > 0) {
      event.preventDefault();
      void runDelayedCaptureNow();
      return;
    }

    // Precision 1px / 10px keyboard nudging (Alt + Arrow resizes).
    if (selection && event.key.startsWith("Arrow")) {
      event.preventDefault();
      const step = event.shiftKey ? 10 : 1;
      const dx = event.key === "ArrowLeft" ? -step : event.key === "ArrowRight" ? step : 0;
      const dy = event.key === "ArrowUp" ? -step : event.key === "ArrowDown" ? step : 0;
      const updated = nudgeSelection(selection, dx, dy, event.altKey, viewportBounds());
      selection = updated;
      engine.setSelection(updated);
    }
  }

  onMount(() => {
    if (!canvasEl) return;
    engine.attach(canvasEl);

    const onResize = () => engine.resizeToContainer();
    window.addEventListener("resize", onResize);
    window.addEventListener("keydown", handleKeyDown);

    let unlisten: (() => void) | null = null;
    void (async () => {
      const existing = await getActiveSession();
      if (existing) {
        applySession(existing);
      }
      if (isTauri()) {
        unlisten = await listen<CaptureSession>("kaptu://session-started", (event) => {
          applySession(event.payload);
        });
      }
    })();

    return () => {
      window.removeEventListener("resize", onResize);
      window.removeEventListener("keydown", handleKeyDown);
      if (unlisten) unlisten();
      if (toastTimer) clearTimeout(toastTimer);
      engine.detach();
    };
  });

  function handlePointerDown(event: PointerEvent) {
    if (event.button !== 0 || busy) return;

    const point = { x: event.clientX, y: event.clientY };

    // Explicit Color Picker mode: click copies HEX and exits cleanly.
    if (mode === "color") {
      void pickColorAt(point);
      return;
    }

    // Single-click window capture when in Window mode with no active editable selection.
    if (mode === "window" && !selection) {
      const hit = hitTestWindow(point);
      if (hit) {
        void finalizeSelection(toLocalRect(hit.rect));
        return;
      }
    }

    const handle = hitTestSelection(selection, point);
    activeHandle = handle;
    dragStartPoint = point;
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.selection.isInteracting = true;
    // Show precision magnifier ONLY while actively creating/resizing edges (not while moving).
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
    const point = { x: event.clientX, y: event.clientY };
    engine.setCursor(point);

    if (mode === "color") {
      engine.setShowLoupe(true);
      return;
    }

    if (activeHandle && dragStartPoint && dragOriginRect) {
      const next = applySelectionDrag(
        activeHandle,
        dragOriginRect,
        dragStartPoint,
        point,
        viewportBounds(),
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
    if (mode === "window" || mode === "all_in_one") {
      const hit = hitTestWindow(point);
      hoveredWindow = hit;
      if (hit) {
        engine.setHoveredWindow(toLocalRect(hit.rect), hit.title || hit.app_id);
      } else {
        engine.setHoveredWindow(null, null);
      }
    }
  }

  function handlePointerUp(event: PointerEvent) {
    if (!activeHandle) return;
    const finishedHandle = activeHandle;
    activeHandle = null;
    dragStartPoint = null;
    dragOriginRect = null;
    engine.selection.isInteracting = false;
    engine.setShowLoupe(mode === "color");

    if (canvasEl?.hasPointerCapture(event.pointerId)) {
      canvasEl.releasePointerCapture(event.pointerId);
    }

    // Tiny click without drag in All-in-One mode captures hovered window if any.
    if (
      finishedHandle === "create" &&
      selection &&
      selection.width < 4 &&
      selection.height < 4
    ) {
      const clickPoint = { x: selection.x, y: selection.y };
      selection = null;
      engine.setSelection(null);
      if (mode === "all_in_one") {
        const hit = hitTestWindow(clickPoint);
        if (hit) {
          void finalizeSelection(toLocalRect(hit.rect));
        }
      }
      return;
    }

    engine.invalidate();
  }

  function toolbarPosition(sel: NormalizedRect): { left: number; top: number } {
    const bounds = viewportBounds();
    const barW = 310;
    const barH = 38;
    const hudReserve = 86;

    const left = Math.max(12, Math.min(bounds.width - barW - 12, sel.x + sel.width - barW));
    let top = sel.y + sel.height + 10;
    if (top + barH > bounds.height - hudReserve) {
      top = sel.y - barH - 10;
    }
    if (top < 12) {
      top = Math.min(bounds.height - hudReserve - barH, sel.y + 12);
    }
    return { left, top };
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
    class="h-full w-full"
  ></canvas>

  <!-- Subtle Idle Shortcut Hint Pill (disappears while selecting) -->
  {#if !selection && !activeHandle && !toastText}
    <div
      class="kaptu-hud pointer-events-none fixed top-5 left-1/2 flex -translate-x-1/2 items-center gap-3 rounded-[var(--kaptu-radius-pill)] px-4 py-1.5 text-[11px] text-[var(--kaptu-text-secondary)] opacity-85"
    >
      {#if mode === "color"}
        <span class="font-medium text-[var(--kaptu-accent)]">Color Picker</span>
        <span>Click pixel to copy HEX</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Exit</span>
      {:else}
        <span>Drag area or click window</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Space</span> Mode</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">C</span> Color</span>
        <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Cancel</span>
      {/if}
    </div>
  {/if}

  <!-- Transient Toast Feedback -->
  {#if toastText}
    <div
      class="kaptu-hud kaptu-mono-nums pointer-events-none fixed top-5 left-1/2 -translate-x-1/2 rounded-[var(--kaptu-radius-pill)] border-[var(--kaptu-border-accent)] px-4 py-1.5 text-xs font-medium text-[var(--kaptu-text-primary)]"
    >
      {toastText}
    </div>
  {/if}

  <!-- Hovered Window Label -->
  {#if hoveredWindow && !selection && mode !== "color"}
    {@const local = toLocalRect(hoveredWindow.rect)}
    <div
      style="left: {Math.max(12, local.x + 8)}px; top: {Math.max(12, local.y + 8)}px;"
      class="kaptu-hud pointer-events-none fixed flex items-center gap-2 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1 text-xs"
    >
      <span class="font-medium text-[var(--kaptu-text-primary)]">
        {hoveredWindow.app_id || "Window"}
      </span>
      <span class="kaptu-mono-nums text-[11px] text-[var(--kaptu-text-secondary)]">
        {Math.round(hoveredWindow.rect.width)} × {Math.round(hoveredWindow.rect.height)}
      </span>
    </div>
  {/if}

  <!-- Floating Selection Action Toolbar (Copy / Save / Annotate / Pin / Clear) -->
  {#if selection && !activeHandle && selection.width >= 4 && selection.height >= 4}
    {@const pos = toolbarPosition(selection)}
    <div
      role="toolbar"
      aria-label="Selection actions"
      tabindex="-1"
      onpointerenter={() => engine.setShowLoupe(false)}
      style="left: {pos.left}px; top: {pos.top}px;"
      class="kaptu-hud fixed flex items-center gap-1 rounded-[var(--kaptu-radius-md)] p-1"
    >
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && finalizeSelection(selection, { copy: true })}
        class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-2.5 py-1 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-all hover:opacity-90 active:scale-[0.97]"
      >
        <Copy size={13} />
        <span>{delaySecs > 0 ? `Copy (${delaySecs}s)` : "Copy"}</span>
      </button>
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && finalizeSelection(selection, { copy: false, save: true })}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
      >
        <Download size={13} />
        <span>Save</span>
      </button>
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && finalizeSelection(selection, { openEditor: true })}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
      >
        <Pencil size={13} />
        <span>Annotate</span>
      </button>
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && finalizeSelection(selection, { openPin: true })}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        <Pin size={13} />
        <span>Pin</span>
      </button>
      <button
        type="button"
        onclick={() => {
          selection = null;
          engine.setSelection(null);
        }}
        aria-label="Clear selection"
        class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        <X size={13} />
      </button>
    </div>
  {/if}

  <!-- Unified All-in-One Floating HUD -->
  <div
    role="toolbar"
    aria-label="Capture modes"
    tabindex="-1"
    onpointerenter={() => engine.setShowLoupe(false)}
    onpointerleave={() => engine.setShowLoupe(mode === "color")}
    class="kaptu-hud fixed bottom-7 left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-[var(--kaptu-radius-pill)] p-1.5"
  >
    <button
      type="button"
      onclick={() => {
        mode = "area";
        hoveredWindow = null;
        engine.setHoveredWindow(null, null);
        engine.setShowLoupe(false);
      }}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'area' || mode === 'all_in_one' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <Crop size={14} />
      <span>Area</span>
    </button>
    <button
      type="button"
      onclick={() => {
        mode = "window";
        selection = null;
        engine.setSelection(null);
        engine.setShowLoupe(false);
      }}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'window' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <AppWindow size={14} />
      <span>Window</span>
    </button>
    <button
      type="button"
      onclick={() => void captureFullDisplay()}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'fullscreen' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <Maximize size={14} />
      <span>Fullscreen</span>
    </button>
    <button
      type="button"
      onclick={() => {
        mode = "ocr";
        engine.setShowLoupe(false);
      }}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'ocr' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <ScanText size={14} />
      <span>Text (OCR)</span>
    </button>
    <button
      type="button"
      onclick={enterColorPickerMode}
      title="Screen Color Picker (C)"
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'color' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <Pipette size={14} />
      <span>Color</span>
    </button>

    <span class="mx-1 h-4 w-px bg-[var(--kaptu-border-subtle)]"></span>

    <button
      type="button"
      disabled={!session?.last_selection}
      onclick={restoreLastSelection}
      title="Repeat last area (R)"
      class="flex items-center gap-1 rounded-[var(--kaptu-radius-pill)] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] disabled:opacity-35"
    >
      <RotateCcw size={13} />
      <span>Last</span>
    </button>

    <button
      type="button"
      onclick={cycleDelayTimer}
      title="Cycle self-timer (0s / 3s / 5s)"
      class="kaptu-mono-nums flex items-center gap-1 rounded-[var(--kaptu-radius-pill)] px-2.5 py-1.5 text-xs transition-colors {delaySecs > 0 ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <Timer size={13} />
      <span>{delaySecs}s</span>
    </button>

    {#if delaySecs > 0}
      <button
        type="button"
        onclick={() => void runDelayedCaptureNow()}
        title="Count down and automatically capture (selected area, or fullscreen if none) (T)"
        class="rounded-[var(--kaptu-radius-pill)] bg-[var(--kaptu-accent)] px-2.5 py-1 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90"
      >
        Start {delaySecs}s
      </button>
    {/if}

    <button
      type="button"
      onclick={() => void dismissOverlay()}
      aria-label="Cancel capture (Esc)"
      class="flex h-7 w-7 items-center justify-center rounded-full text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
    >
      <X size={14} />
    </button>
  </div>
</main>
