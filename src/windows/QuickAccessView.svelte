<script lang="ts">
  import { onMount } from "svelte";
  import { fly, fade } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import {
    ArrowDownToLine,
    Check,
    Copy,
    Download,
    Grid3x3,
    Keyboard,
    MousePointerClick,
    Pencil,
    Pin,
    Square,
    Timer,
    X,
  } from "@lucide/svelte";
  import {
    cancelDelayedCapture,
    cancelScrollingCapture,
    finishScrollingCapture,
    frameUrl,
    getConfig,
    openGallery,
    quickAccessCopy,
    quickAccessDismiss,
    quickAccessList,
    quickAccessOpenEditor,
    quickAccessOpenPin,
    quickAccessSave,
    stopRecording,
    toggleRecordingHud,
  } from "../lib/ipc";
  import type { QuickAccessItem, RecordingProgress, ScrollProgress } from "../lib/types";

  let items = $state<QuickAccessItem[]>([]);
  let copiedId = $state<string | null>(null);
  let countdown = $state<number | null>(null);
  let scrollProgress = $state<ScrollProgress | null>(null);
  let recordingProgress = $state<RecordingProgress | null>(null);
  let autoDismissSecs = $state(0);
  let hovered = $state(false);

  function formatElapsed(ms: number): string {
    const totalSec = Math.floor(ms / 1000);
    const min = Math.floor(totalSec / 60);
    const sec = totalSec % 60;
    return `${String(min).padStart(2, "0")}:${String(sec).padStart(2, "0")}`;
  }

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  async function handleCopy(id: string) {
    await quickAccessCopy(id);
    copiedId = id;
    setTimeout(() => {
      if (copiedId === id) copiedId = null;
    }, 1200);
  }

  async function handleSave(id: string) {
    await quickAccessSave(id);
  }

  async function handleAnnotate(id: string) {
    await quickAccessOpenEditor(id);
  }

  async function handlePin(id: string) {
    await quickAccessOpenPin(id);
  }

  async function handleDismiss(id: string) {
    await quickAccessDismiss(id);
  }

  async function handleOpenGallery() {
    await openGallery();
  }

  onMount(() => {
    let unlistenItems: (() => void) | null = null;
    let unlistenCountdown: (() => void) | null = null;
    let unlistenScroll: (() => void) | null = null;
    let unlistenRecord: (() => void) | null = null;
    let dismissInterval: ReturnType<typeof setInterval> | null = null;

    void (async () => {
      const [loadedItems, cfg] = await Promise.all([quickAccessList(), getConfig()]);
      items = loadedItems;
      autoDismissSecs = cfg.general.quick_access_auto_dismiss_secs;

      if (isTauri()) {
        unlistenItems = await listen<QuickAccessItem[]>("kaptu://quick-access-updated", (event) => {
          items = event.payload;
        });
        unlistenCountdown = await listen<number | null>("kaptu://countdown", (event) => {
          countdown = event.payload;
        });
        unlistenScroll = await listen<ScrollProgress | null>("kaptu://scroll-progress", (event) => {
          scrollProgress = event.payload;
        });
        unlistenRecord = await listen<RecordingProgress | null>(
          "kaptu://recording-progress",
          (event) => {
            recordingProgress = event.payload;
          },
        );
      }

      dismissInterval = setInterval(() => {
        if (hovered || scrollProgress || recordingProgress || autoDismissSecs <= 0 || items.length === 0)
          return;
        const now = Date.now();
        const cutoffMs = autoDismissSecs * 1000;
        for (const item of items) {
          if (now - item.created_at_unix_ms >= cutoffMs) {
            void quickAccessDismiss(item.id);
          }
        }
      }, 1000);
    })();

    return () => {
      if (unlistenItems) unlistenItems();
      if (unlistenCountdown) unlistenCountdown();
      if (unlistenScroll) unlistenScroll();
      if (unlistenRecord) unlistenRecord();
      if (dismissInterval) clearInterval(dismissInterval);
    };
  });
</script>

<main
  onpointerenter={() => (hovered = true)}
  onpointerleave={() => (hovered = false)}
  class="flex h-full w-full flex-col justify-end gap-1.5 p-1"
>
  <!-- Live Screen Recording Control Bar -->
  {#if recordingProgress}
    <div
      role="status"
      in:fly={{ y: 10, duration: 140 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud flex w-full shrink-0 flex-col gap-1.5 rounded-[12px] p-2.5"
    >
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="h-2.5 w-2.5 animate-pulse rounded-full bg-rose-500 shadow-[0_0_10px_rgba(244,63,94,0.7)]"></span>
          <span class="kaptu-mono-nums text-xs font-semibold text-[var(--kaptu-text-primary)]">
            {formatElapsed(recordingProgress.elapsed_ms)}
          </span>
          <span class="kaptu-mono-nums rounded bg-white/8 px-1.5 py-0.5 text-[10px] uppercase text-[var(--kaptu-text-secondary)]">
            {recordingProgress.format}
          </span>
        </div>

        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() =>
              recordingProgress &&
              toggleRecordingHud({ showKeystrokes: !recordingProgress.show_keystrokes })}
            title="Toggle keystroke overlay"
            aria-label="Toggle keystroke overlay"
            class="flex h-6 w-6 items-center justify-center rounded-[6px] transition-colors {recordingProgress.show_keystrokes
              ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
              : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)]'}"
          >
            <Keyboard size={12} />
          </button>

          <button
            type="button"
            onclick={() =>
              recordingProgress &&
              toggleRecordingHud({ showMouseClicks: !recordingProgress.show_mouse_clicks })}
            title="Toggle mouse click ripples"
            aria-label="Toggle mouse click ripples"
            class="flex h-6 w-6 items-center justify-center rounded-[6px] transition-colors {recordingProgress.show_mouse_clicks
              ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
              : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)]'}"
          >
            <MousePointerClick size={12} />
          </button>

          <button
            type="button"
            onclick={() => void stopRecording()}
            class="flex items-center gap-1 rounded-[7px] bg-rose-500 px-2.5 py-1 text-xs font-semibold text-white transition-opacity hover:opacity-90 active:scale-95"
          >
            <Square size={10} class="fill-current" />
            <span>Stop</span>
          </button>
        </div>
      </div>

      <div class="flex items-center justify-between text-[10px] text-[var(--kaptu-text-secondary)]">
        <span class="truncate">{recordingProgress.hint ?? recordingProgress.encoder}</span>
        <span class="kaptu-mono-nums shrink-0 text-[var(--kaptu-text-muted)]">
          {recordingProgress.width}×{recordingProgress.height}
        </span>
      </div>
    </div>
  {/if}

  <!-- Live Scrolling Capture Control Bar -->
  {#if scrollProgress}
    <div
      role="status"
      in:fly={{ y: 10, duration: 140 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud flex w-full shrink-0 flex-col gap-1.5 rounded-[12px] p-2.5"
    >
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="h-2 w-2 animate-pulse rounded-full bg-[var(--kaptu-accent)]"></span>
          <ArrowDownToLine size={13} class="text-[var(--kaptu-accent)]" />
          <span class="kaptu-mono-nums text-xs font-semibold text-[var(--kaptu-text-primary)]">
            {scrollProgress.width} × {scrollProgress.height}
          </span>
        </div>
        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() => void finishScrollingCapture()}
            class="flex items-center gap-1 rounded-[7px] bg-[var(--kaptu-accent)] px-2.5 py-1 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90 active:scale-95"
          >
            <Check size={12} />
            <span>Done</span>
          </button>
          <button
            type="button"
            onclick={() => void cancelScrollingCapture()}
            aria-label="Cancel scrolling capture"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            <X size={13} />
          </button>
        </div>
      </div>
      <div class="flex items-center justify-between text-[10.5px] text-[var(--kaptu-text-secondary)]">
        <span class="truncate">{scrollProgress.hint}</span>
        <span class="kaptu-mono-nums shrink-0 text-[var(--kaptu-text-muted)]">
          {scrollProgress.frames}f
        </span>
      </div>
    </div>
  {/if}

  <!-- Live Self-Timer Countdown Pill -->
  {#if countdown !== null}
    <div
      role="status"
      in:fly={{ y: 10, duration: 140 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud flex w-full shrink-0 items-center justify-between rounded-[11px] px-3 py-2"
    >
      <div class="flex items-center gap-2">
        <Timer size={13} class="text-[var(--kaptu-accent)]" />
        <span class="text-xs font-medium text-[var(--kaptu-text-primary)]">
          <strong class="kaptu-mono-nums text-[var(--kaptu-accent)]">{countdown}s</strong>
        </span>
      </div>
      <button
        type="button"
        onclick={() => void cancelDelayedCapture()}
        class="rounded px-2 py-0.5 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        Cancel
      </button>
    </div>
  {/if}

  <!-- Compact Minimalist Preview Card (zero icons at rest; controls reveal on hover) -->
  {#each items as item (item.id)}
    <article
      in:fly={{ y: 12, duration: 160 }}
      out:fade={{ duration: 120 }}
      class="group relative flex h-full min-h-[140px] w-full flex-1 items-center justify-center overflow-hidden rounded-[12px] border border-[var(--kaptu-border-strong)] bg-[#101218] shadow-xl"
    >
      <!-- Click image to open 3×3 Capture Gallery -->
      <button
        type="button"
        onclick={() => void handleOpenGallery()}
        aria-label="Open 3×3 Capture Gallery"
        class="flex h-full w-full items-center justify-center p-1"
      >
        <img
          src={frameUrl(item.frame_key)}
          alt="Captured screenshot"
          draggable="false"
          class="pointer-events-none max-h-full max-w-full rounded-[6px] object-contain transition-transform duration-200 group-hover:scale-[1.02]"
        />
      </button>

      <!-- Hover-Only Top Scrim: Dimensions + Close -->
      <div
        class="pointer-events-none absolute inset-x-0 top-0 flex items-center justify-between bg-gradient-to-b from-black/75 via-black/35 to-transparent px-2 pt-1.5 pb-4 opacity-0 transition-opacity duration-150 group-hover:opacity-100"
      >
        <span class="kaptu-mono-nums text-[10px] font-medium text-white/90">
          {item.width} × {item.height}
        </span>
        <button
          type="button"
          onclick={(e) => {
            e.stopPropagation();
            void handleDismiss(item.id);
          }}
          aria-label="Dismiss preview"
          class="pointer-events-auto flex h-5 w-5 items-center justify-center rounded-full bg-black/55 text-white/80 transition-colors hover:bg-black/80 hover:text-white"
        >
          <X size={11} />
        </button>
      </div>

      <!-- Hover-Only Bottom Floating Action Strip -->
      <div
        class="pointer-events-none absolute inset-x-0 bottom-0 flex items-center justify-center bg-gradient-to-t from-black/80 via-black/40 to-transparent px-1.5 pt-5 pb-2 opacity-0 transition-opacity duration-150 group-hover:opacity-100"
      >
        <div
          class="kaptu-hud pointer-events-auto flex items-center gap-0.5 rounded-[9px] p-0.5"
        >
          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              void handleCopy(item.id);
            }}
            title="Copy PNG"
            aria-label="Copy PNG"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] transition-colors hover:bg-[var(--kaptu-surface-hover)] active:scale-95 {copiedId === item.id
              ? 'text-[var(--kaptu-success)]'
              : 'text-[var(--kaptu-text-primary)]'}"
          >
            {#if copiedId === item.id}
              <Check size={12} />
            {:else}
              <Copy size={12} />
            {/if}
          </button>

          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              void handleSave(item.id);
            }}
            title="Save PNG"
            aria-label="Save PNG"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
          >
            <Download size={12} />
          </button>

          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              void handleAnnotate(item.id);
            }}
            title="Edit & Annotate"
            aria-label="Edit & Annotate"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
          >
            <Pencil size={12} />
          </button>

          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              void handlePin(item.id);
            }}
            title="Pin to screen"
            aria-label="Pin to screen"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
          >
            <Pin size={12} />
          </button>

          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              void handleOpenGallery();
            }}
            title="Open 3×3 Gallery"
            aria-label="Open 3×3 Gallery"
            class="flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--kaptu-accent)] hover:bg-[var(--kaptu-surface-hover)]"
          >
            <Grid3x3 size={12} />
          </button>
        </div>
      </div>
    </article>
  {/each}
</main>
