<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
  import { Check, Copy, Eye, Pin, X } from "@lucide/svelte";
  import { frameUrl, getUiPlatformInfo, pinCopyFrame, setPinOpacity } from "../lib/ipc";

  const params = new URLSearchParams(window.location.search);
  const frameKey = params.get("frame");
  const initialW = Number(params.get("w") ?? "0");
  const initialH = Number(params.get("h") ?? "0");
  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let isMac = $state(false);
  let aspectRatio = $state(initialW > 0 && initialH > 0 ? initialW / initialH : 0);
  let opacity = $state(1);
  let nativeOpacity = $state(false);
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | null = null;

  let targetWidth = $state(window.innerWidth || 480);
  let resizeRaf: number | null = null;

  async function closePin() {
    if (!isTauri()) return;
    await getCurrentWindow().close();
  }

  async function copyPin() {
    if (!frameKey) return;
    try {
      await pinCopyFrame(frameKey);
      copied = true;
      if (copiedTimer) clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => {
        copied = false;
      }, 1200);
    } catch {
      // Ignore if frame was evicted
    }
  }

  async function applyOpacity(next: number) {
    const clamped = Math.round(Math.min(1, Math.max(0.25, next)) * 100) / 100;
    opacity = clamped;
    if (isTauri()) {
      nativeOpacity = await setPinOpacity(clamped);
    }
  }

  function cycleOpacity() {
    if (opacity > 0.85) {
      void applyOpacity(0.75);
    } else if (opacity > 0.6) {
      void applyOpacity(0.5);
    } else {
      void applyOpacity(1.0);
    }
  }

  function scheduleResize(nextW: number) {
    const ratio = aspectRatio > 0 ? aspectRatio : (window.innerWidth || 1) / Math.max(1, window.innerHeight || 1);
    const minW = Math.max(120, Math.round(90 * ratio));
    const maxW = Math.min(2400, Math.round(1600 * ratio));
    targetWidth = Math.min(maxW, Math.max(minW, nextW));

    if (resizeRaf !== null) return;
    resizeRaf = requestAnimationFrame(() => {
      resizeRaf = null;
      if (!isTauri()) return;
      const w = Math.round(targetWidth);
      const h = Math.max(90, Math.round(w / ratio));
      void getCurrentWindow().setSize(new LogicalSize(w, h));
    });
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    const delta = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
    if (delta === 0) return;

    if (e.altKey) {
      const step = delta < 0 ? 0.08 : -0.08;
      void applyOpacity(opacity + step);
      return;
    }

    const factor = Math.exp(-delta * 0.0014);
    const baseW = targetWidth || window.innerWidth || 480;
    scheduleResize(baseW * factor);
  }

  function handleMouseDown(e: MouseEvent) {
    if (e.button !== 0 || e.detail !== 1 || !isTauri()) return;
    if ((e.target as HTMLElement | null)?.closest("button")) return;
    // On macOS, native AppKit local monitor handles Frame-0 zero-IPC dragging before
    // WKWebView sees this event; on Linux/Windows (or fallback), invoke startDragging directly.
    if (!isMac) {
      void getCurrentWindow().startDragging();
    }
  }

  function handleKeyDown(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      void closePin();
    } else if (mod && e.key.toLowerCase() === "c") {
      e.preventDefault();
      void copyPin();
    } else if (e.key === "[") {
      e.preventDefault();
      void applyOpacity(opacity - 0.1);
    } else if (e.key === "]") {
      e.preventDefault();
      void applyOpacity(opacity + 0.1);
    } else if (e.key === "0" && mod) {
      e.preventDefault();
      void applyOpacity(1.0);
    }
  }

  function handleImageLoad(e: Event) {
    const img = e.currentTarget as HTMLImageElement;
    if (img.naturalWidth > 0 && img.naturalHeight > 0 && aspectRatio <= 0) {
      aspectRatio = img.naturalWidth / img.naturalHeight;
    }
  }

  onMount(() => {
    targetWidth = window.innerWidth || 480;
    void getUiPlatformInfo().then((info) => {
      isMac = info.modifier_style === "meta";
    });
  });

  onDestroy(() => {
    if (copiedTimer) clearTimeout(copiedTimer);
    if (resizeRaf !== null) cancelAnimationFrame(resizeRaf);
  });
</script>

<svelte:window onkeydown={handleKeyDown} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="h-full w-full {isMac ? '' : 'p-[1px]'}"
  style={nativeOpacity ? "" : `opacity: ${opacity};`}
>
  <main
    onmousedown={handleMouseDown}
    onwheel={handleWheel}
    class="{isMac
      ? 'bg-[#12141c]'
      : 'kaptu-hud-flat rounded-[var(--kaptu-radius-md)]'} group relative flex h-full w-full cursor-grab items-center justify-center overflow-hidden active:cursor-grabbing"
  >
    {#if frameKey}
      <img
        src={frameUrl(frameKey)}
        alt="Pinned screenshot"
        draggable="false"
        decoding="async"
        onload={handleImageLoad}
        style="transform: translateZ(0);"
        class="pointer-events-none h-full w-full object-contain"
      />
    {:else}
      <div class="flex flex-col items-center gap-2 p-4 text-xs text-[var(--kaptu-text-secondary)]">
        <Pin size={18} class="text-[var(--kaptu-accent)]" />
        <span>Pin to Screen</span>
      </div>
    {/if}

    <!-- Top-right compact floating controls (inside 116x44px hit-test exclusion zone on macOS) -->
    <div
      class="absolute top-2 right-2 flex items-center gap-1 opacity-0 transition-opacity duration-150 group-hover:opacity-100"
    >
      {#if frameKey}
        <button
          type="button"
          onclick={() => void copyPin()}
          title="Copy pinned image ({isMac ? '⌘C' : 'Ctrl+C'})"
          aria-label="Copy pinned image"
          class="kaptu-hud flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] transition-colors hover:text-[var(--kaptu-text-primary)]"
        >
          {#if copied}
            <Check size={12} class="text-[var(--kaptu-success)]" />
          {:else}
            <Copy size={11} />
          {/if}
        </button>
      {/if}

      <button
        type="button"
        onclick={cycleOpacity}
        title="Opacity {Math.round(opacity * 100)}% (click to cycle, {isMac ? '⌥' : 'Alt'}+Scroll to adjust)"
        aria-label="Adjust pin opacity"
        class="kaptu-hud flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] transition-colors hover:text-[var(--kaptu-text-primary)] {opacity < 0.99
          ? 'text-[var(--kaptu-accent)]'
          : ''}"
      >
        <Eye size={12} />
      </button>

      <button
        type="button"
        onclick={() => void closePin()}
        title="Close pinned image (Esc)"
        aria-label="Close pinned image"
        class="kaptu-hud flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] transition-colors hover:text-[var(--kaptu-text-primary)]"
      >
        <X size={13} />
      </button>
    </div>
  </main>
</div>
