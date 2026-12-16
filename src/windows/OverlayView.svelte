<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { AppWindow, Check, Copy, Crop, Download, Maximize, ScanText, X } from "@lucide/svelte";
  import { CanvasEngine } from "../engine/canvas-engine";
  import { cancelCapture, confirmCapture, frameUrl, getActiveSession } from "../lib/ipc";
  import type {
    CaptureMode,
    CaptureSession,
    LogicalPoint,
    NormalizedRect,
    WindowInfo,
  } from "../lib/types";

  let canvasEl: HTMLCanvasElement | undefined = $state();
  let session: CaptureSession | null = $state(null);
  let mode: CaptureMode = $state("all_in_one");
  let dragStart: LogicalPoint | null = $state(null);
  let selection: NormalizedRect | null = $state(null);
  let hoveredWindow: WindowInfo | null = $state(null);
  let busy = $state(false);

  const engine = new CanvasEngine();

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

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

  function applySession(next: CaptureSession) {
    session = next;
    mode = next.mode;
    selection = null;
    dragStart = null;
    hoveredWindow = null;
    busy = false;
    engine.setSelection(null);
    engine.setHoveredWindow(null, null);

    const img = new Image();
    img.onload = () => {
      engine.setFrameImage(img);
    };
    img.src = frameUrl(next.session_id);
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

  async function finalizeSelection(
    localRect: NormalizedRect,
    options?: { copy?: boolean; save?: boolean },
  ) {
    if (busy || localRect.width < 2 || localRect.height < 2) return;
    busy = true;
    try {
      await confirmCapture(toGlobalRect(localRect), options);
      selection = null;
      engine.setSelection(null);
      engine.setFrameImage(null);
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

  async function dismissOverlay() {
    dragStart = null;
    selection = null;
    hoveredWindow = null;
    engine.setSelection(null);
    engine.setHoveredWindow(null, null);
    engine.setFrameImage(null);
    await cancelCapture();
  }

  onMount(() => {
    if (!canvasEl) return;
    engine.attach(canvasEl);

    const onResize = () => engine.resizeToContainer();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        void dismissOverlay();
      } else if (event.key === "Enter" && selection) {
        event.preventDefault();
        void finalizeSelection(selection);
      } else if (event.key === " ") {
        event.preventDefault();
        mode = mode === "window" ? "area" : "window";
        if (mode !== "window") {
          hoveredWindow = null;
          engine.setHoveredWindow(null, null);
        }
      }
    };

    window.addEventListener("resize", onResize);
    window.addEventListener("keydown", onKeyDown);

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
      window.removeEventListener("keydown", onKeyDown);
      if (unlisten) unlisten();
      engine.detach();
    };
  });

  function handlePointerDown(event: PointerEvent) {
    if (event.button !== 0 || busy) return;

    const point = { x: event.clientX, y: event.clientY };

    // Single-click window capture when in Window mode.
    if (mode === "window") {
      const hit = hitTestWindow(point);
      if (hit) {
        void finalizeSelection(toLocalRect(hit.rect));
        return;
      }
    }

    dragStart = point;
    hoveredWindow = null;
    engine.setHoveredWindow(null, null);
    engine.selection.isDragging = true;
    const initial = { x: point.x, y: point.y, width: 0, height: 0 };
    selection = initial;
    engine.setSelection(initial);
  }

  function handlePointerMove(event: PointerEvent) {
    const point = { x: event.clientX, y: event.clientY };
    engine.setCursor(point);

    if (dragStart) {
      const x = Math.min(dragStart.x, point.x);
      const y = Math.min(dragStart.y, point.y);
      const width = Math.abs(point.x - dragStart.x);
      const height = Math.abs(point.y - dragStart.y);
      const next = { x, y, width, height };
      selection = next;
      engine.setSelection(next);
      return;
    }

    if ((mode === "window" || mode === "all_in_one") && !selection) {
      const hit = hitTestWindow(point);
      hoveredWindow = hit;
      if (hit) {
        engine.setHoveredWindow(toLocalRect(hit.rect), hit.title || hit.app_id);
      } else {
        engine.setHoveredWindow(null, null);
      }
    }
  }

  function handlePointerUp() {
    if (!dragStart) return;
    dragStart = null;
    engine.selection.isDragging = false;

    // Tiny click without drag in All-in-One mode captures hovered window if any.
    if (selection && selection.width < 4 && selection.height < 4) {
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
</script>

<main class="relative h-full w-full overflow-hidden">
  <canvas
    bind:this={canvasEl}
    onpointerdown={handlePointerDown}
    onpointermove={handlePointerMove}
    onpointerup={handlePointerUp}
    class="h-full w-full {mode === 'window' ? 'cursor-pointer' : 'cursor-crosshair'}"
  ></canvas>

  <!-- Hovered Window Label -->
  {#if hoveredWindow && !selection}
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

  <!-- Selection Action Toolbar (Copy / Save / Confirm / Cancel) -->
  {#if selection && !dragStart && selection.width >= 4 && selection.height >= 4}
    <div
      style="left: {Math.min(window.innerWidth - 280, Math.max(12, selection.x + selection.width - 252))}px; top: {Math.min(window.innerHeight - 108, selection.y + selection.height + 10)}px;"
      class="kaptu-hud fixed flex items-center gap-1 rounded-[var(--kaptu-radius-md)] p-1"
    >
      <button
        type="button"
        disabled={busy}
        onclick={() => selection && finalizeSelection(selection, { copy: true, save: false })}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-2.5 py-1 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90"
      >
        <Copy size={13} />
        <span>Copy</span>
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
        onclick={() => selection && finalizeSelection(selection, { copy: true, save: true })}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        <Check size={13} />
        <span>Both</span>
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
    class="kaptu-hud fixed bottom-7 left-1/2 flex -translate-x-1/2 items-center gap-1 rounded-[var(--kaptu-radius-pill)] p-1.5"
  >
    <button
      type="button"
      onclick={() => {
        mode = "area";
        hoveredWindow = null;
        engine.setHoveredWindow(null, null);
      }}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'area' || mode === 'all_in_one' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <Crop size={14} />
      <span>Area</span>
    </button>
    <button
      type="button"
      onclick={() => (mode = "window")}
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
      onclick={() => (mode = "ocr")}
      class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5 text-xs font-medium transition-colors {mode === 'ocr' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
    >
      <ScanText size={14} />
      <span>Text (OCR)</span>
    </button>

    {#if selection && selection.width > 0 && selection.height > 0}
      <span class="kaptu-mono-nums mx-1.5 text-xs text-[var(--kaptu-text-secondary)]">
        {Math.round(selection.width)} × {Math.round(selection.height)}
      </span>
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
