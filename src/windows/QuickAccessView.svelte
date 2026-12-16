<script lang="ts">
  import { onMount } from "svelte";
  import { fly, fade } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import { Check, Copy, Download, Grid3x3, Pencil, Pin, Timer, X } from "@lucide/svelte";
  import {
    cancelDelayedCapture,
    frameUrl,
    getConfig,
    openGallery,
    quickAccessCopy,
    quickAccessDismiss,
    quickAccessList,
    quickAccessOpenEditor,
    quickAccessOpenPin,
    quickAccessSave,
  } from "../lib/ipc";
  import type { QuickAccessItem } from "../lib/types";

  let items = $state<QuickAccessItem[]>([]);
  let copiedId = $state<string | null>(null);
  let countdown = $state<number | null>(null);
  let autoDismissSecs = $state(0);
  let hovered = $state(false);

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
      }

      dismissInterval = setInterval(() => {
        if (hovered || autoDismissSecs <= 0 || items.length === 0) return;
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
      if (dismissInterval) clearInterval(dismissInterval);
    };
  });
</script>

<main
  onpointerenter={() => (hovered = true)}
  onpointerleave={() => (hovered = false)}
  class="flex h-full w-full flex-col justify-end gap-2 p-2"
>
  <!-- Live Self-Timer Countdown Pill -->
  {#if countdown !== null}
    <div
      role="status"
      in:fly={{ y: 12, duration: 150 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud flex w-full shrink-0 items-center justify-between rounded-[var(--kaptu-radius-md)] px-3.5 py-2.5"
    >
      <div class="flex items-center gap-2.5">
        <div
          class="flex h-6 w-6 items-center justify-center rounded-full bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
        >
          <Timer size={13} />
        </div>
        <span class="text-xs font-medium text-[var(--kaptu-text-primary)]">
          Capturing in
          <strong class="kaptu-mono-nums ml-0.5 text-sm text-[var(--kaptu-accent)]">{countdown}s</strong>
        </span>
      </div>
      <button
        type="button"
        onclick={() => void cancelDelayedCapture()}
        class="rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] px-2.5 py-1 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97]"
      >
        Cancel
      </button>
    </div>
  {/if}

  <!-- Latest Capture Quick Access Card -->
  {#each items as item (item.id)}
    <article
      in:fly={{ y: 16, duration: 180 }}
      out:fade={{ duration: 130 }}
      class="kaptu-hud flex w-full shrink-0 flex-col gap-2 rounded-[var(--kaptu-radius-lg)] p-2.5"
    >
      <!-- Thumbnail Button -> Expands 3×3 Capture Gallery -->
      <button
        type="button"
        onclick={() => void handleOpenGallery()}
        title="Open 3×3 Capture Gallery"
        class="kaptu-checker group relative flex h-36 w-full items-center justify-center overflow-hidden rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] p-1.5 transition-colors hover:border-[var(--kaptu-border-accent)]"
      >
        <img
          src={frameUrl(item.frame_key)}
          alt="Captured screenshot"
          draggable="false"
          class="pointer-events-none max-h-full max-w-full rounded-[4px] object-contain shadow-lg transition-transform duration-200 group-hover:scale-[1.02]"
        />

        <!-- Dimensions Pill -->
        <div
          class="kaptu-mono-nums pointer-events-none absolute top-1.5 left-1.5 rounded-md border border-white/10 bg-black/72 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-primary)]"
        >
          {item.width} × {item.height}
        </div>

        <!-- Status Dot Badge -->
        {#if item.saved_path}
          <div
            class="pointer-events-none absolute top-1.5 right-1.5 flex items-center gap-1 rounded-md border border-emerald-400/25 bg-black/75 px-1.5 py-0.5 text-[10px] font-medium text-[var(--kaptu-success)]"
          >
            <span class="h-1.5 w-1.5 rounded-full bg-[var(--kaptu-success)]"></span>
            <span>Saved</span>
          </div>
        {:else if item.copied}
          <div
            class="pointer-events-none absolute top-1.5 right-1.5 flex items-center gap-1 rounded-md border border-sky-400/25 bg-black/75 px-1.5 py-0.5 text-[10px] font-medium text-[var(--kaptu-accent)]"
          >
            <span class="h-1.5 w-1.5 rounded-full bg-[var(--kaptu-accent)]"></span>
            <span>Copied</span>
          </div>
        {/if}

        <!-- Hover Gallery Cue -->
        <div
          class="kaptu-hud pointer-events-none absolute right-2 bottom-2 flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[10.5px] font-medium text-[var(--kaptu-text-primary)] opacity-0 transition-opacity duration-150 group-hover:opacity-100"
        >
          <Grid3x3 size={11} class="text-[var(--kaptu-accent)]" />
          <span>Gallery</span>
        </div>
      </button>

      <!-- Action Strip -->
      <div class="flex items-center justify-between gap-1">
        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() => void handleCopy(item.id)}
            class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--kaptu-accent)] transition-all hover:bg-[rgba(56,189,248,0.24)] active:scale-[0.97]"
          >
            {#if copiedId === item.id}
              <Check size={12} />
              <span>Copied</span>
            {:else}
              <Copy size={12} />
              <span>Copy</span>
            {/if}
          </button>

          <button
            type="button"
            onclick={() => void handleSave(item.id)}
            class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97]"
          >
            <Download size={12} />
            <span>Save</span>
          </button>

          <button
            type="button"
            onclick={() => void handleAnnotate(item.id)}
            class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.97]"
          >
            <Pencil size={12} />
            <span>Edit</span>
          </button>

          <button
            type="button"
            onclick={() => void handlePin(item.id)}
            title="Pin to screen"
            class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] active:scale-[0.95]"
          >
            <Pin size={12} />
          </button>

          <button
            type="button"
            onclick={() => void handleOpenGallery()}
            title="Open 3×3 Capture Gallery"
            class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-accent)] active:scale-[0.95]"
          >
            <Grid3x3 size={12} />
          </button>
        </div>

        <button
          type="button"
          onclick={() => void handleDismiss(item.id)}
          aria-label="Dismiss preview"
          class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <X size={13} />
        </button>
      </div>
    </article>
  {/each}
</main>
