<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { ArrowDownToLine, Check, GripVertical, X } from "@lucide/svelte";
  import {
    cancelScrollingCapture,
    finishScrollingCapture,
    getScrollProgress,
  } from "../lib/ipc";
  import type { ScrollProgress } from "../lib/types";

  let progress = $state<ScrollProgress | null>(null);
  let finishing = $state(false);
  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  async function handleFinish() {
    if (finishing) return;
    finishing = true;
    try {
      await finishScrollingCapture();
    } finally {
      finishing = false;
    }
  }

  async function handleCancel() {
    if (finishing) return;
    finishing = true;
    try {
      await cancelScrollingCapture();
    } finally {
      finishing = false;
    }
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;
    void (async () => {
      progress = await getScrollProgress();
      if (isTauri()) {
        unlisten = await listen<ScrollProgress | null>("kaptu://scroll-progress", (event) => {
          progress = event.payload;
          if (!event.payload) {
            finishing = false;
          }
        });
      }
    })();

    return () => {
      if (unlisten) unlisten();
    };
  });
</script>

<main class="flex h-full w-full items-center justify-center p-1">
  {#if progress}
    <div
      role="status"
      class="kaptu-hud flex h-11 w-full items-center justify-between gap-2 rounded-full px-2.5 shadow-2xl"
    >
      <!-- Freely Draggable Handle + Live Stitched Size & Frame Count -->
      <div
        data-tauri-drag-region
        title="Drag to move scroll capture bar anywhere"
        class="flex min-w-0 flex-1 cursor-grab items-center gap-2 py-1 active:cursor-grabbing"
      >
        <GripVertical size={13} class="pointer-events-none shrink-0 text-[var(--kaptu-text-muted)]" />
        <span class="pointer-events-none h-2 w-2 shrink-0 animate-pulse rounded-full bg-[var(--kaptu-accent)] shadow-[0_0_8px_rgba(56,189,248,0.85)]"></span>
        <ArrowDownToLine size={13} class="pointer-events-none shrink-0 text-[var(--kaptu-accent)]" />
        <span class="kaptu-mono-nums pointer-events-none shrink-0 text-xs font-semibold text-[var(--kaptu-text-primary)]">
          {progress.width} × {progress.height}
        </span>
        <span class="kaptu-mono-nums pointer-events-none shrink-0 rounded bg-white/8 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-secondary)]">
          {progress.frames}f
        </span>
        <span class="pointer-events-none truncate text-[10.5px] text-[var(--kaptu-text-muted)]">
          {progress.hint}
        </span>
      </div>

      <!-- Controls: Done & Cancel -->
      <div class="flex shrink-0 items-center gap-1">
        <button
          type="button"
          disabled={finishing}
          onpointerdown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              e.stopPropagation();
              void handleFinish();
            }
          }}
          onclick={(e) => {
            if (e.detail === 0) void handleFinish();
          }}
          title="Finish & stitch scrolling capture"
          class="flex h-7 items-center gap-1 rounded-full bg-[var(--kaptu-accent)] px-3 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90 active:scale-95 disabled:opacity-60"
        >
          <Check size={12} />
          <span>{finishing ? "Saving…" : "Done"}</span>
        </button>

        <button
          type="button"
          disabled={finishing}
          onpointerdown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              e.stopPropagation();
              void handleCancel();
            }
          }}
          onclick={(e) => {
            if (e.detail === 0) void handleCancel();
          }}
          title="Cancel scrolling capture"
          aria-label="Cancel scrolling capture"
          class="flex h-7 w-7 items-center justify-center rounded-full text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] disabled:opacity-40"
        >
          <X size={13} />
        </button>
      </div>
    </div>
  {/if}
</main>
