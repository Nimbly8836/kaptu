<script lang="ts">
  import { onMount } from "svelte";
  import { fade } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import {
    Archive,
    Camera,
    CheckSquare,
    ChevronLeft,
    ChevronRight,
    Copy,
    Download,
    Eye,
    Grid3x3,
    LayoutGrid,
    Maximize2,
    Pencil,
    Pin,
    RefreshCw,
    Square,
    Trash2,
    X,
    ZoomIn,
    ZoomOut,
  } from "@lucide/svelte";
  import {
    closeGallery,
    dispatchAction,
    frameUrl,
    galleryCopy,
    galleryDelete,
    galleryList,
    galleryOpenEditor,
    galleryOpenPin,
    galleryPackZip,
    galleryRefresh,
    gallerySave,
    galleryStitchCollage,
  } from "../lib/ipc";
  import type { HistoryRecord } from "../lib/types";
  import { computeWheelZoom } from "../lib/zoom";

  const PAGE_SIZE = 9;
  const COLS = 3;

  let records = $state<HistoryRecord[]>([]);
  let focusedIndex = $state(0);
  let selectedIds = $state<string[]>([]);
  let page = $state(0);
  let previewRecord = $state<HistoryRecord | null>(null);
  let previewZoom = $state(1);
  let previewPan = $state({ x: 0, y: 0 });
  let previewPanning = $state(false);
  let panStart = { x: 0, y: 0, originX: 0, originY: 0 };
  let previewStageEl: HTMLDivElement | undefined = $state();
  let refreshing = $state(false);
  let busy = $state(false);
  let statusToast = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let totalPages = $derived(Math.max(1, Math.ceil(records.length / PAGE_SIZE)));
  let pageRecords = $derived(records.slice(page * PAGE_SIZE, (page + 1) * PAGE_SIZE));
  let focusedRecord = $derived(records[focusedIndex] ?? null);
  let effectiveTargetIds = $derived(
    selectedIds.length > 0 ? selectedIds : focusedRecord ? [focusedRecord.id] : [],
  );

  function showToast(msg: string) {
    statusToast = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      statusToast = null;
    }, 2400);
  }

  function formatRelativeTime(unixMs: number): string {
    const diffSec = Math.max(0, Math.floor((Date.now() - unixMs) / 1000));
    if (diffSec < 60) return "just now";
    const diffMin = Math.floor(diffSec / 60);
    if (diffMin < 60) return `${diffMin}m ago`;
    const diffHr = Math.floor(diffMin / 60);
    if (diffHr < 24) return `${diffHr}h ago`;
    return `${Math.floor(diffHr / 24)}d ago`;
  }

  function formatBytes(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function clampState(nextRecords: HistoryRecord[]) {
    records = nextRecords;
    const valid = new Set(nextRecords.map((r) => r.id));
    selectedIds = selectedIds.filter((id) => valid.has(id));
    if (previewRecord && !valid.has(previewRecord.id)) {
      previewRecord = null;
    }
    if (records.length === 0) {
      focusedIndex = 0;
      page = 0;
    } else {
      focusedIndex = Math.max(0, Math.min(records.length - 1, focusedIndex));
      page = Math.floor(focusedIndex / PAGE_SIZE);
    }
  }

  function selectionOrder(id: string): number {
    return selectedIds.indexOf(id) + 1;
  }

  function toggleSelect(id: string) {
    if (selectedIds.includes(id)) {
      selectedIds = selectedIds.filter((x) => x !== id);
    } else {
      selectedIds = [...selectedIds, id];
    }
  }

  function selectAllOnPage() {
    const pageIds = pageRecords.map((r) => r.id);
    const allSelected = pageIds.length > 0 && pageIds.every((id) => selectedIds.includes(id));
    if (allSelected) {
      selectedIds = selectedIds.filter((id) => !pageIds.includes(id));
    } else {
      const merged = new Set([...selectedIds, ...pageIds]);
      selectedIds = Array.from(merged);
    }
  }

  async function handleCaptureNow() {
    await closeGallery();
    setTimeout(() => {
      void dispatchAction({ type: "capture_all_in_one" });
    }, 120);
  }

  async function handleRefresh() {
    refreshing = true;
    try {
      const fresh = await galleryRefresh();
      clampState(fresh);
      showToast(`Refreshed · ${fresh.length} captures`);
    } finally {
      refreshing = false;
    }
  }

  async function handleCopy(explicitId?: string) {
    const targetId = explicitId ?? effectiveTargetIds[0];
    if (!targetId || busy) return;
    busy = true;
    try {
      await galleryCopy(targetId);
      showToast("Copied to clipboard");
      setTimeout(() => {
        void closeGallery();
      }, 220);
    } finally {
      busy = false;
    }
  }

  async function handleSave() {
    if (effectiveTargetIds.length === 0 || busy) return;
    busy = true;
    try {
      const res = await gallerySave(effectiveTargetIds);
      showToast(
        res.paths.length === 1
          ? `Saved ${res.paths[0]}`
          : `Saved ${res.paths.length} screenshots`,
      );
    } finally {
      busy = false;
    }
  }

  async function handleEdit(explicitIds?: string[]) {
    const ids = explicitIds ?? effectiveTargetIds;
    if (ids.length === 0 || busy) return;
    busy = true;
    try {
      await galleryOpenEditor(ids);
    } finally {
      busy = false;
    }
  }

  async function handlePin(explicitId?: string) {
    const targetId = explicitId ?? effectiveTargetIds[0];
    if (!targetId || busy) return;
    busy = true;
    try {
      await galleryOpenPin(targetId);
    } finally {
      busy = false;
    }
  }

  async function handlePackZip() {
    if (effectiveTargetIds.length === 0 || busy) return;
    busy = true;
    try {
      const res = await galleryPackZip(effectiveTargetIds);
      showToast(`Packed ${res.count} → ZIP (${formatBytes(res.size_bytes)}) · path copied`);
    } finally {
      busy = false;
    }
  }

  async function handleStitchCollage() {
    if (effectiveTargetIds.length < 2 || busy) return;
    busy = true;
    try {
      const record = await galleryStitchCollage(effectiveTargetIds);
      selectedIds = [];
      focusedIndex = 0;
      page = 0;
      showToast(`Stitched ${record.width}×${record.height} collage & copied`);
    } finally {
      busy = false;
    }
  }

  async function handleDelete() {
    if (effectiveTargetIds.length === 0 || busy) return;
    busy = true;
    try {
      const remaining = await galleryDelete(effectiveTargetIds);
      selectedIds = [];
      clampState(remaining);
      showToast("Removed from history");
    } finally {
      busy = false;
    }
  }

  function resetPreviewZoom() {
    previewZoom = 1;
    previewPan = { x: 0, y: 0 };
  }

  function openPreview(rec: HistoryRecord | null) {
    previewRecord = rec;
    resetPreviewZoom();
  }

  function setZoomClamped(nextZoom: number) {
    const clamped = Math.max(0.25, Math.min(6, Math.round(nextZoom * 10000) / 10000));
    previewZoom = clamped;
    if (clamped <= 1) {
      previewPan = { x: 0, y: 0 };
    }
  }

  function zoomToActualPixels() {
    if (!previewRecord || !previewStageEl) return;
    const stageW = Math.max(1, previewStageEl.clientWidth - 32);
    const stageH = Math.max(1, previewStageEl.clientHeight - 32);
    const fitScale = Math.min(stageW / previewRecord.width, stageH / previewRecord.height, 1);
    setZoomClamped(1 / Math.max(0.05, fitScale));
    previewPan = { x: 0, y: 0 };
  }

  function handlePreviewWheel(event: WheelEvent) {
    event.preventDefault();
    const nextZoom = computeWheelZoom(previewZoom, event, {
      minZoom: 0.25,
      maxZoom: 6,
      mode: "gallery",
    });
    setZoomClamped(nextZoom);
  }

  function handlePreviewPointerDown(event: PointerEvent) {
    if (event.button !== 0 || previewZoom <= 1) return;
    previewPanning = true;
    panStart = {
      x: event.clientX,
      y: event.clientY,
      originX: previewPan.x,
      originY: previewPan.y,
    };
    (event.currentTarget as HTMLElement)?.setPointerCapture(event.pointerId);
  }

  function handlePreviewPointerMove(event: PointerEvent) {
    if (!previewPanning) return;
    previewPan = {
      x: panStart.originX + (event.clientX - panStart.x),
      y: panStart.originY + (event.clientY - panStart.y),
    };
  }

  function handlePreviewPointerUp(event: PointerEvent) {
    if (!previewPanning) return;
    previewPanning = false;
    const target = event.currentTarget as HTMLElement | null;
    if (target?.hasPointerCapture(event.pointerId)) {
      target.releasePointerCapture(event.pointerId);
    }
  }

  function moveFocus(delta: number) {
    if (records.length === 0) return;
    const next = Math.max(0, Math.min(records.length - 1, focusedIndex + delta));
    focusedIndex = next;
    page = Math.floor(next / PAGE_SIZE);
    if (previewRecord) {
      openPreview(records[next] ?? null);
    }
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (event.key === "Escape") {
      event.preventDefault();
      if (previewRecord) {
        openPreview(null);
      } else {
        void closeGallery();
      }
      return;
    }

    if (event.key === "v" || event.key === "V") {
      event.preventDefault();
      openPreview(previewRecord ? null : focusedRecord);
      return;
    }

    if (previewRecord) {
      if (event.key === "+" || event.key === "=") {
        event.preventDefault();
        setZoomClamped(previewZoom * 1.25);
        return;
      }
      if (event.key === "-") {
        event.preventDefault();
        setZoomClamped(previewZoom / 1.25);
        return;
      }
      if (event.key === "0") {
        event.preventDefault();
        resetPreviewZoom();
        return;
      }
      if (event.key === "1") {
        event.preventDefault();
        zoomToActualPixels();
        return;
      }
    }

    if (event.key === "ArrowRight" || event.key === "l") {
      event.preventDefault();
      moveFocus(1);
    } else if (event.key === "ArrowLeft" || event.key === "h") {
      event.preventDefault();
      moveFocus(-1);
    } else if (event.key === "ArrowDown" || event.key === "j") {
      event.preventDefault();
      moveFocus(previewRecord ? 1 : COLS);
    } else if (event.key === "ArrowUp" || event.key === "k") {
      event.preventDefault();
      moveFocus(previewRecord ? -1 : -COLS);
    } else if (event.key === " ") {
      event.preventDefault();
      if (focusedRecord) toggleSelect(focusedRecord.id);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (selectedIds.length > 1) {
        void handleEdit();
      } else {
        void handleCopy();
      }
    } else if (event.key === "r" || event.key === "R") {
      event.preventDefault();
      void handleRefresh();
    } else if (event.key === "e" || event.key === "E") {
      event.preventDefault();
      void handleEdit();
    } else if (event.key === "z" || event.key === "Z") {
      event.preventDefault();
      void handlePackZip();
    } else if (event.key === "g" || event.key === "G") {
      event.preventDefault();
      void handleStitchCollage();
    } else if (event.key === "s" || event.key === "S") {
      event.preventDefault();
      void handleSave();
    } else if (event.key === "p" || event.key === "P") {
      event.preventDefault();
      void handlePin();
    } else if (event.key === "Delete" || event.key === "Backspace") {
      event.preventDefault();
      void handleDelete();
    }
  }

  onMount(() => {
    window.addEventListener("keydown", handleKeyDown);
    let unlisten: (() => void) | null = null;

    void (async () => {
      const initial = await galleryList();
      clampState(initial);
      if (isTauri()) {
        unlisten = await listen<HistoryRecord[]>("kaptu://gallery-updated", (event) => {
          clampState(event.payload);
        });
      }
    })();

    const preventNativeGesture = (e: Event) => e.preventDefault();
    window.addEventListener("gesturestart", preventNativeGesture, { passive: false });
    window.addEventListener("gesturechange", preventNativeGesture, { passive: false });

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("gesturestart", preventNativeGesture);
      window.removeEventListener("gesturechange", preventNativeGesture);
      if (unlisten) unlisten();
      if (toastTimer) clearTimeout(toastTimer);
    };
  });
</script>

<!-- Standard Frameless Floating Gallery Window (no full-screen dark backdrop) -->
<section
  aria-label="Kaptu Capture Gallery"
  class="kaptu-surface flex h-full w-full flex-col overflow-hidden rounded-[var(--kaptu-radius-lg)]"
>
  <!-- Draggable Header Bar -->
  <header
    data-tauri-drag-region
    class="flex h-13 shrink-0 items-center justify-between border-b border-[var(--kaptu-border-subtle)] px-5"
  >
    <div data-tauri-drag-region class="flex items-center gap-3">
        <div
          class="flex h-7 w-7 items-center justify-center rounded-[8px] bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
        >
          <Grid3x3 size={15} />
        </div>
        <div class="flex items-baseline gap-2.5">
          <h1 class="text-sm font-semibold tracking-tight text-[var(--kaptu-text-primary)]">
            Capture Gallery
          </h1>
          <span
            class="kaptu-mono-nums rounded-full bg-white/[0.06] px-2 py-0.5 text-[11px] text-[var(--kaptu-text-secondary)]"
          >
            {records.length}
          </span>
          {#if selectedIds.length > 0}
            <span
              class="kaptu-mono-nums rounded-full bg-[var(--kaptu-accent-soft)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--kaptu-accent)]"
            >
              {selectedIds.length} selected
            </span>
          {/if}
        </div>
      </div>

      <div class="flex items-center gap-2">
        <button
          type="button"
          onclick={selectAllOnPage}
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97]"
        >
          <CheckSquare size={13} />
          <span>Select Page</span>
        </button>

        {#if selectedIds.length > 0}
          <button
            type="button"
            onclick={() => (selectedIds = [])}
            class="rounded-[var(--kaptu-radius-sm)] px-2 py-1.5 text-xs text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            Clear
          </button>
        {/if}

        <button
          type="button"
          disabled={refreshing}
          onclick={() => void handleRefresh()}
          title="Refresh captures (R)"
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.02] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:border-[var(--kaptu-border-strong)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97]"
        >
          <RefreshCw size={13} class={refreshing ? "animate-spin" : ""} />
          <span>Refresh</span>
          <span class="kaptu-kbd">R</span>
        </button>

        <button
          type="button"
          onclick={() => void closeGallery()}
          aria-label="Close gallery (Esc)"
          class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <X size={15} />
        </button>
      </div>
    </header>

    <!-- Main Content: 3×3 Grid OR Quick Lightbox Preview -->
    <div class="relative flex-1 overflow-hidden p-4">
      {#if previewRecord}
        {@const isTallPreview = previewRecord.height / Math.max(1, previewRecord.width) > 2.0}
        <!-- Zoomable Lightbox Preview -->
        <div
          transition:fade={{ duration: 120 }}
          class="flex h-full w-full flex-col gap-3"
        >
          <div class="flex items-center justify-between gap-2">
            <button
              type="button"
              onclick={() => openPreview(null)}
              class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
            >
              <ChevronLeft size={14} />
              <span>Back to 3×3 Grid</span>
              <span class="kaptu-kbd">V</span>
            </button>

            <!-- Zoom Controls -->
            <div class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 p-0.5">
              <button
                type="button"
                onclick={() => setZoomClamped(previewZoom / 1.25)}
                title="Zoom out (-)"
                aria-label="Zoom out"
                class="flex h-6 w-6 items-center justify-center rounded-[5px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                <ZoomOut size={13} />
              </button>
              <button
                type="button"
                onclick={resetPreviewZoom}
                title="Reset to Fit (0)"
                class="kaptu-mono-nums min-w-[52px] rounded-[5px] px-1.5 py-0.5 text-[11px] font-medium text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
              >
                {Math.round(previewZoom * 100)}%
              </button>
              <button
                type="button"
                onclick={() => setZoomClamped(previewZoom * 1.25)}
                title="Zoom in (+)"
                aria-label="Zoom in"
                class="flex h-6 w-6 items-center justify-center rounded-[5px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                <ZoomIn size={13} />
              </button>
              <span class="mx-0.5 h-3.5 w-px bg-[var(--kaptu-border-subtle)]"></span>
              <button
                type="button"
                onclick={zoomToActualPixels}
                title="Actual 1:1 pixels (1)"
                class="kaptu-mono-nums rounded-[5px] px-1.5 py-0.5 text-[10.5px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                1:1
              </button>
              <button
                type="button"
                onclick={resetPreviewZoom}
                title="Fit to window (0)"
                aria-label="Fit to window"
                class="flex h-6 w-6 items-center justify-center rounded-[5px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                <Maximize2 size={12} />
              </button>
            </div>

            <div class="kaptu-mono-nums flex items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <span>{previewRecord.width} × {previewRecord.height}</span>
              <span class="text-[var(--kaptu-text-muted)]">·</span>
              <span>{formatRelativeTime(previewRecord.created_at_unix_ms)}</span>
            </div>
          </div>

          <div
            bind:this={previewStageEl}
            role="application"
            aria-label="Zoomable screenshot preview — scroll to zoom, drag to pan, double-click to toggle 200%"
            onwheel={(e) => {
              if (isTallPreview && previewZoom <= 1.01 && !e.ctrlKey && !e.metaKey) {
                return;
              }
              handlePreviewWheel(e);
            }}
            onpointerdown={handlePreviewPointerDown}
            onpointermove={handlePreviewPointerMove}
            onpointerup={handlePreviewPointerUp}
            ondblclick={() => {
              if (previewZoom > 1.05) {
                resetPreviewZoom();
              } else {
                setZoomClamped(2);
              }
            }}
            class="kaptu-checker relative flex flex-1 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] p-4 {isTallPreview && previewZoom <= 1.01
              ? 'items-start justify-center overflow-y-auto overflow-x-hidden'
              : 'items-center justify-center overflow-hidden'} {previewZoom > 1
              ? previewPanning
                ? 'cursor-grabbing'
                : 'cursor-grab'
              : isTallPreview
                ? 'cursor-ns-resize'
                : 'cursor-zoom-in'}"
          >
            <img
              src={frameUrl(previewRecord.frame_key)}
              alt="Full capture preview"
              draggable="false"
              style="transform: translate3d({previewPan.x}px, {previewPan.y}px, 0) scale({previewZoom});"
              class="pointer-events-none rounded-[6px] shadow-2xl transition-transform {isTallPreview && previewZoom <= 1.01
                ? 'h-auto w-full max-w-[780px]'
                : 'max-h-full max-w-full object-contain'} {previewPanning ? 'duration-0' : 'duration-100'}"
            />

            {#if focusedIndex > 0}
              <button
                type="button"
                aria-label="Previous screenshot"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={() => moveFocus(-1)}
                class="kaptu-hud absolute left-3 top-1/2 flex h-9 w-9 -translate-y-1/2 items-center justify-center rounded-full text-[var(--kaptu-text-primary)] opacity-80 transition-opacity hover:opacity-100"
              >
                <ChevronLeft size={18} />
              </button>
            {/if}

            {#if focusedIndex < records.length - 1}
              <button
                type="button"
                aria-label="Next screenshot"
                onpointerdown={(e) => e.stopPropagation()}
                onclick={() => moveFocus(1)}
                class="kaptu-hud absolute right-3 top-1/2 flex h-9 w-9 -translate-y-1/2 items-center justify-center rounded-full text-[var(--kaptu-text-primary)] opacity-80 transition-opacity hover:opacity-100"
              >
                <ChevronRight size={18} />
              </button>
            {/if}

            <div
              class="kaptu-hud pointer-events-none absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-2 rounded-full px-3 py-1 text-[10.5px] text-[var(--kaptu-text-secondary)] opacity-80"
            >
              <span>Scroll to zoom</span>
              <span>·</span>
              <span>Drag to pan</span>
              <span>·</span>
              <span>Double-click 200%</span>
            </div>
          </div>
        </div>
      {:else if pageRecords.length === 0}
        <!-- Clean Empty State -->
        <div class="flex h-full flex-col items-center justify-center gap-3 text-center">
          <div
            class="flex h-14 w-14 items-center justify-center rounded-2xl border border-[var(--kaptu-border-subtle)] bg-white/[0.03] text-[var(--kaptu-text-muted)]"
          >
            <Grid3x3 size={24} />
          </div>
          <div class="flex flex-col gap-1">
            <p class="text-sm font-medium text-[var(--kaptu-text-primary)]">
              No screenshots yet
            </p>
            <p class="text-xs text-[var(--kaptu-text-muted)]">
              Your recent captures appear here for quick switching, multi-editing, and ZIP packing.
            </p>
          </div>
          <button
            type="button"
            onclick={() => void handleCaptureNow()}
            class="mt-1 flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3.5 py-1.5 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90 active:scale-[0.97]"
          >
            <Camera size={14} />
            <span>Capture Now</span>
          </button>
        </div>
      {:else}
        <!-- 3×3 Thumbnail Grid -->
        <div class="grid h-full grid-cols-3 grid-rows-3 gap-3.5">
          {#each pageRecords as rec, idx (rec.id)}
            {@const globalIdx = page * PAGE_SIZE + idx}
            {@const isFocused = globalIdx === focusedIndex}
            {@const order = selectionOrder(rec.id)}
            {@const isSelected = order > 0}
            <div
              role="button"
              tabindex="0"
              onclick={(e) => {
                if (e.ctrlKey || e.metaKey) {
                  focusedIndex = globalIdx;
                  toggleSelect(rec.id);
                } else if (e.shiftKey && focusedRecord) {
                  const start = Math.min(focusedIndex, globalIdx);
                  const end = Math.max(focusedIndex, globalIdx);
                  const rangeIds = records.slice(start, end + 1).map((r) => r.id);
                  selectedIds = Array.from(new Set([...selectedIds, ...rangeIds]));
                  focusedIndex = globalIdx;
                } else {
                  focusedIndex = globalIdx;
                }
              }}
              ondblclick={() => {
                focusedIndex = globalIdx;
                openPreview(rec);
              }}
              onkeydown={() => {}}
              class="group relative flex flex-col overflow-hidden rounded-[var(--kaptu-radius-md)] border transition-all duration-150 {isSelected
                ? 'border-[var(--kaptu-accent)] shadow-[0_0_0_2px_rgba(56,189,248,0.28),0_10px_24px_rgba(0,0,0,0.45)]'
                : isFocused
                  ? 'border-white/40 shadow-[0_0_0_1px_rgba(255,255,255,0.22),0_10px_24px_rgba(0,0,0,0.4)]'
                  : 'border-[var(--kaptu-border-subtle)] hover:border-white/28'}"
            >
              <!-- Matte Checkerboard Preview Area -->
              <div
                class="kaptu-checker relative flex flex-1 items-center justify-center overflow-hidden p-2"
              >
                <img
                  src={frameUrl(rec.frame_key)}
                  alt="Captured screenshot"
                  draggable="false"
                  class="max-h-full max-w-full rounded-[4px] object-contain shadow-md transition-transform duration-200 group-hover:scale-[1.025]"
                />

                <!-- Multi-Select Numbered Order Badge -->
                <button
                  type="button"
                  aria-label={isSelected ? "Deselect capture" : "Select capture"}
                  onclick={(e) => {
                    e.stopPropagation();
                    focusedIndex = globalIdx;
                    toggleSelect(rec.id);
                  }}
                  class="kaptu-mono-nums absolute top-2 left-2 flex h-6 w-6 items-center justify-center rounded-[7px] border text-[11px] font-bold transition-all active:scale-95 {isSelected
                    ? 'border-[var(--kaptu-accent)] bg-[var(--kaptu-accent)] text-slate-950 shadow-[var(--kaptu-accent-glow)]'
                    : 'border-white/20 bg-black/65 text-white/75 opacity-0 group-hover:opacity-100'}"
                >
                  {#if isSelected}
                    {order}
                  {:else}
                    <Square size={12} />
                  {/if}
                </button>

                <!-- Relative Time Chip -->
                <span
                  class="kaptu-mono-nums pointer-events-none absolute top-2 right-2 rounded-md border border-white/10 bg-black/72 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-secondary)]"
                >
                  {formatRelativeTime(rec.created_at_unix_ms)}
                </span>

                <!-- Floating Hover Quick-Action Pill -->
                <div
                  class="kaptu-hud absolute right-2 bottom-2 flex items-center gap-0.5 rounded-[8px] p-0.5 opacity-0 transition-opacity duration-150 group-hover:opacity-100"
                >
                  <button
                    type="button"
                    title="Quick preview (V)"
                    onclick={(e) => {
                      e.stopPropagation();
                      focusedIndex = globalIdx;
                      openPreview(rec);
                    }}
                    class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
                  >
                    <Eye size={12} />
                  </button>
                  <button
                    type="button"
                    title="Copy (Enter)"
                    onclick={(e) => {
                      e.stopPropagation();
                      void handleCopy(rec.id);
                    }}
                    class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-accent)]"
                  >
                    <Copy size={12} />
                  </button>
                  <button
                    type="button"
                    title="Edit (E)"
                    onclick={(e) => {
                      e.stopPropagation();
                      void handleEdit([rec.id]);
                    }}
                    class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
                  >
                    <Pencil size={12} />
                  </button>
                </div>
              </div>

              <!-- Card Footer Metadata -->
              <div
                class="flex h-7 shrink-0 items-center justify-between border-t border-[var(--kaptu-border-subtle)] bg-[rgba(15,16,20,0.94)] px-2.5 text-[11px]"
              >
                <span class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">
                  {rec.width} × {rec.height}
                </span>
                <span class="flex items-center gap-1.5 text-[10px] font-medium text-[var(--kaptu-text-muted)]">
                  <span
                    class="h-1.5 w-1.5 rounded-full {rec.saved_path
                      ? 'bg-[var(--kaptu-success)]'
                      : rec.copied
                        ? 'bg-[var(--kaptu-accent)]'
                        : 'bg-white/25'}"
                  ></span>
                  <span>{rec.saved_path ? "Saved" : rec.copied ? "Copied" : rec.mode}</span>
                </span>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <!-- Floating Status Toast inside Gallery -->
      {#if statusToast}
        <div
          transition:fade={{ duration: 120 }}
          class="kaptu-hud kaptu-mono-nums pointer-events-none absolute bottom-4 left-1/2 -translate-x-1/2 rounded-[var(--kaptu-radius-pill)] px-4 py-1.5 text-xs text-[var(--kaptu-text-primary)]"
        >
          {statusToast}
        </div>
      {/if}
    </div>

    <!-- Bottom Action & Pagination Dock -->
    <footer
      class="flex h-14 shrink-0 items-center justify-between border-t border-[var(--kaptu-border-subtle)] bg-[rgba(14,15,19,0.96)] px-5"
    >
      <div class="flex items-center gap-1.5">
        {#if selectedIds.length <= 1}
          <button
            type="button"
            disabled={effectiveTargetIds.length === 0 || busy}
            onclick={() => void handleCopy()}
            class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3 py-1.5 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90 active:scale-[0.97] disabled:opacity-40 disabled:shadow-none"
          >
            <Copy size={13} />
            <span>Copy</span>
            <kbd class="rounded bg-black/15 px-1 py-0.5 font-mono text-[9.5px] leading-none text-slate-950/80">↵</kbd>
          </button>
        {/if}

        <button
          type="button"
          disabled={effectiveTargetIds.length === 0 || busy}
          onclick={() => void handleEdit()}
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-3 py-1.5 text-xs transition-all active:scale-[0.97] disabled:opacity-40 {selectedIds.length > 1
            ? 'bg-[var(--kaptu-accent)] font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)]'
            : 'border border-[var(--kaptu-border-subtle)] bg-white/[0.02] text-[var(--kaptu-text-primary)] hover:border-[var(--kaptu-border-strong)] hover:bg-[var(--kaptu-surface-hover)]'}"
        >
          <Pencil size={13} />
          <span>{selectedIds.length > 1 ? `Edit (${selectedIds.length})` : "Edit"}</span>
          {#if selectedIds.length <= 1}
            <span class="kaptu-kbd">E</span>
          {/if}
        </button>

        <button
          type="button"
          disabled={effectiveTargetIds.length === 0 || busy}
          onclick={() => void handlePackZip()}
          title="Bundle selected screenshots into a ZIP archive (Z)"
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.02] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] transition-colors hover:border-[var(--kaptu-border-strong)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.97] disabled:opacity-40"
        >
          <Archive size={13} />
          <span>{selectedIds.length > 1 ? `Pack ZIP (${selectedIds.length})` : "ZIP"}</span>
          <span class="kaptu-kbd">Z</span>
        </button>

        <button
          type="button"
          disabled={effectiveTargetIds.length < 2 || busy}
          onclick={() => void handleStitchCollage()}
          title="Stitch selected screenshots into one grid collage PNG (G)"
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.02] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] transition-colors hover:border-[var(--kaptu-border-strong)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.97] disabled:opacity-35"
        >
          <LayoutGrid size={13} />
          <span>Collage</span>
          <span class="kaptu-kbd">G</span>
        </button>

        <button
          type="button"
          disabled={effectiveTargetIds.length === 0 || busy}
          onclick={() => void handleSave()}
          class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97] disabled:opacity-40"
        >
          <Download size={13} />
          <span>{selectedIds.length > 1 ? `Save (${selectedIds.length})` : "Save"}</span>
        </button>

        {#if selectedIds.length <= 1}
          <button
            type="button"
            disabled={effectiveTargetIds.length === 0 || busy}
            onclick={() => void handlePin()}
            class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97] disabled:opacity-40"
          >
            <Pin size={13} />
            <span>Pin</span>
          </button>
        {/if}

        <button
          type="button"
          disabled={effectiveTargetIds.length === 0 || busy}
          onclick={() => void handleDelete()}
          aria-label="Delete selected captures"
          class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] transition-colors hover:bg-[rgba(244,63,94,0.16)] hover:text-[var(--kaptu-danger)] disabled:opacity-35"
        >
          <Trash2 size={13} />
        </button>
      </div>

      <!-- Pagination & Hints -->
      <div class="flex items-center gap-3">
        {#if totalPages > 1}
          <div class="kaptu-mono-nums flex items-center gap-1 text-xs text-[var(--kaptu-text-secondary)]">
            <button
              type="button"
              disabled={page === 0}
              onclick={() => {
                page = Math.max(0, page - 1);
                focusedIndex = page * PAGE_SIZE;
              }}
              aria-label="Previous page"
              class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] hover:bg-[var(--kaptu-surface-hover)] disabled:opacity-30"
            >
              <ChevronLeft size={14} />
            </button>
            <span class="px-1.5">{page + 1} / {totalPages}</span>
            <button
              type="button"
              disabled={page >= totalPages - 1}
              onclick={() => {
                page = Math.min(totalPages - 1, page + 1);
                focusedIndex = page * PAGE_SIZE;
              }}
              aria-label="Next page"
              class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] hover:bg-[var(--kaptu-surface-hover)] disabled:opacity-30"
            >
              <ChevronRight size={14} />
            </button>
          </div>
        {:else}
          <div class="hidden items-center gap-2 text-[11px] text-[var(--kaptu-text-muted)] md:flex">
            <span class="flex items-center gap-1"><span class="kaptu-kbd">Space</span> Select</span>
            <span class="flex items-center gap-1"><span class="kaptu-kbd">V</span> Preview</span>
            <span class="flex items-center gap-1"><span class="kaptu-kbd">Esc</span> Close</span>
          </div>
        {/if}
      </div>
    </footer>
</section>
