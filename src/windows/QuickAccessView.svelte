<script lang="ts">
  import { onMount } from "svelte";
  import { cubicOut } from "svelte/easing";
  import { fade, fly } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import {
    ArrowDownToLine,
    Check,
    ChevronDown,
    ChevronUp,
    Copy,
    Download,
    Grid3x3,
    Pencil,
    Pin,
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
  } from "../lib/ipc";
  import type { QuickAccessItem, ScrollProgress } from "../lib/types";

  let items = $state<QuickAccessItem[]>([]);
  let activeIndex = $state(0);
  let switchDirection = $state<1 | -1>(1);
  let copiedId = $state<string | null>(null);
  let savedId = $state<string | null>(null);
  let countdown = $state<number | null>(null);
  let scrollProgress = $state<ScrollProgress | null>(null);
  let autoDismissSecs = $state(0);
  let hovered = $state(false);

  let lastTopId: string | null = null;
  let lastWheelSwitchAt = 0;
  let wheelDeltaAccum = 0;
  let wheelResetTimer: ReturnType<typeof setTimeout> | null = null;

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let currentItem = $derived(items[activeIndex] ?? items[0] ?? null);
  let canPrev = $derived(activeIndex > 0);
  let canNext = $derived(activeIndex < items.length - 1);

  /** Smooth directional slide + micro-scale + opacity transition for fast photo flipping. */
  function photoSlide(
    _node: Element,
    params: { dir: 1 | -1; outgoing?: boolean; duration?: number },
  ) {
    const duration = params.duration ?? (params.outgoing ? 150 : 200);
    const travel = params.outgoing ? -params.dir * 34 : params.dir * 40;
    return {
      duration,
      easing: cubicOut,
      css: (t: number, u: number) => {
        const y = u * travel;
        const scale = params.outgoing ? 1 - u * 0.04 : 0.96 + t * 0.04;
        return `transform: translate3d(0, ${y.toFixed(1)}px, 0) scale(${scale.toFixed(4)}); opacity: ${t.toFixed(3)};`;
      },
    };
  }

  function preloadAdjacent(idx: number) {
    for (const neighbor of [idx - 1, idx + 1]) {
      const target = items[neighbor];
      if (!target) continue;
      const img = new Image();
      img.src = frameUrl(target.frame_key);
    }
  }

  function stepPhoto(delta: 1 | -1) {
    if (items.length <= 1) return;
    const next = Math.max(0, Math.min(items.length - 1, activeIndex + delta));
    if (next === activeIndex) return;
    switchDirection = delta;
    activeIndex = next;
    preloadAdjacent(next);
  }

  function handleWheel(event: WheelEvent) {
    if (items.length <= 1) return;
    event.preventDefault();

    const now = performance.now();
    if (now - lastWheelSwitchAt < 210) {
      return;
    }

    wheelDeltaAccum += event.deltaY;
    if (wheelResetTimer) clearTimeout(wheelResetTimer);
    wheelResetTimer = setTimeout(() => {
      wheelDeltaAccum = 0;
    }, 140);

    if (Math.abs(wheelDeltaAccum) >= 22) {
      const dir: 1 | -1 = wheelDeltaAccum > 0 ? 1 : -1;
      wheelDeltaAccum = 0;
      lastWheelSwitchAt = now;
      stepPhoto(dir);
    }
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (event.key === "ArrowUp" || event.key === "k") {
      event.preventDefault();
      stepPhoto(-1);
    } else if (event.key === "ArrowDown" || event.key === "j") {
      event.preventDefault();
      stepPhoto(1);
    } else if (event.key === "Escape" && currentItem) {
      event.preventDefault();
      void handleDismiss(currentItem.id);
    }
  }

  function applyItemsUpdate(nextItems: QuickAccessItem[]) {
    const nextTopId = nextItems[0]?.id ?? null;
    if (nextTopId && nextTopId !== lastTopId) {
      switchDirection = -1;
      activeIndex = 0;
    } else if (activeIndex >= nextItems.length) {
      activeIndex = Math.max(0, nextItems.length - 1);
    }
    lastTopId = nextTopId;
    items = nextItems;
    preloadAdjacent(activeIndex);
  }

  async function handleCopy(id: string) {
    await quickAccessCopy(id);
    copiedId = id;
    setTimeout(() => {
      if (copiedId === id) copiedId = null;
    }, 1200);
  }

  async function handleSave(id: string) {
    await quickAccessSave(id);
    savedId = id;
    setTimeout(() => {
      if (savedId === id) savedId = null;
    }, 1200);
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
    let dismissInterval: ReturnType<typeof setInterval> | null = null;

    window.addEventListener("keydown", handleKeyDown);

    void (async () => {
      const [loadedItems, cfg] = await Promise.all([quickAccessList(), getConfig()]);
      applyItemsUpdate(loadedItems);
      autoDismissSecs = cfg.general.quick_access_auto_dismiss_secs;

      if (isTauri()) {
        unlistenItems = await listen<QuickAccessItem[]>("kaptu://quick-access-updated", (event) => {
          applyItemsUpdate(event.payload);
        });
        unlistenCountdown = await listen<number | null>("kaptu://countdown", (event) => {
          countdown = event.payload;
        });
        unlistenScroll = await listen<ScrollProgress | null>("kaptu://scroll-progress", (event) => {
          scrollProgress = event.payload;
        });
      }

      dismissInterval = setInterval(() => {
        if (hovered || scrollProgress || autoDismissSecs <= 0 || items.length === 0) return;
        const newest = items[0];
        if (newest && Date.now() - newest.created_at_unix_ms >= autoDismissSecs * 1000) {
          void quickAccessDismiss(newest.id);
        }
      }, 1000);
    })();

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      if (unlistenItems) unlistenItems();
      if (unlistenCountdown) unlistenCountdown();
      if (unlistenScroll) unlistenScroll();
      if (dismissInterval) clearInterval(dismissInterval);
      if (wheelResetTimer) clearTimeout(wheelResetTimer);
    };
  });
</script>

<main
  onpointerenter={() => (hovered = true)}
  onpointerleave={() => (hovered = false)}
  class="flex h-full w-full flex-col justify-end gap-2 p-1.5"
>
  <!-- Live Scrolling Capture Control Bar -->
  {#if scrollProgress}
    <div
      role="status"
      in:fly={{ y: 10, duration: 140 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud flex w-full shrink-0 flex-col gap-1.5 rounded-[13px] p-2.5"
    >
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <span class="h-2 w-2 animate-pulse rounded-full bg-[var(--kaptu-accent)]"></span>
          <ArrowDownToLine size={14} class="text-[var(--kaptu-accent)]" />
          <span class="kaptu-mono-nums text-xs font-semibold text-[var(--kaptu-text-primary)]">
            {scrollProgress.width} × {scrollProgress.height}
          </span>
        </div>
        <div class="flex items-center gap-1.5">
          <button
            type="button"
            onclick={() => void finishScrollingCapture()}
            class="flex items-center gap-1 rounded-[8px] bg-[var(--kaptu-accent)] px-3 py-1 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90 active:scale-95"
          >
            <Check size={13} />
            <span>Done</span>
          </button>
          <button
            type="button"
            onclick={() => void cancelScrollingCapture()}
            aria-label="Cancel scrolling capture"
            class="flex h-7 w-7 items-center justify-center rounded-[8px] text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            <X size={14} />
          </button>
        </div>
      </div>
      <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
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
      class="kaptu-hud flex w-full shrink-0 items-center justify-between rounded-[12px] px-3 py-2"
    >
      <div class="flex items-center gap-2">
        <Timer size={14} class="text-[var(--kaptu-accent)]" />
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

  <!-- Ergonomic Quick Access Carousel: Enlarged Action Buttons Distributed Around All 4 Sides -->
  {#if currentItem}
    <section
      aria-label="Quick Access preview"
      onwheel={handleWheel}
      in:fly={{ y: 14, duration: 170, easing: cubicOut }}
      out:fade={{ duration: 120 }}
      class="grid h-full min-h-[212px] w-full flex-1 grid-cols-[38px_1fr_38px] grid-rows-[32px_1fr_38px] items-center justify-items-center gap-1.5"
    >
      <!-- TOP BAR: Dimensions + Photo Counter + Close -->
      <div class="col-span-3 flex h-full w-full items-center justify-between px-1">
        <div class="kaptu-hud flex items-center gap-2 rounded-full px-2.5 py-1">
          <span class="kaptu-mono-nums text-[10.5px] font-medium text-[var(--kaptu-text-primary)]">
            {currentItem.width} × {currentItem.height}
          </span>
          {#if items.length > 1}
            <span class="h-3 w-px bg-white/15"></span>
            <span class="kaptu-mono-nums text-[10.5px] font-semibold text-[var(--kaptu-accent)]">
              {activeIndex + 1} / {items.length}
            </span>
          {/if}
        </div>

        <button
          type="button"
          onclick={() => void handleDismiss(currentItem.id)}
          title="Close Quick Access (Esc)"
          aria-label="Close Quick Access"
          class="kaptu-hud flex h-8 w-8 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] transition-all hover:scale-105 hover:bg-[rgba(244,63,94,0.22)] hover:text-[var(--kaptu-danger)] active:scale-95"
        >
          <X size={16} />
        </button>
      </div>

      <!-- LEFT RAIL: Copy & Save -->
      <div class="flex flex-col items-center justify-center gap-2">
        <button
          type="button"
          onclick={() => void handleCopy(currentItem.id)}
          title="Copy PNG"
          aria-label="Copy PNG"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95 {copiedId === currentItem.id
            ? 'border-[var(--kaptu-success)] text-[var(--kaptu-success)]'
            : 'text-[var(--kaptu-text-primary)]'}"
        >
          {#if copiedId === currentItem.id}
            <Check size={17} />
          {:else}
            <Copy size={17} />
          {/if}
        </button>

        <button
          type="button"
          onclick={() => void handleSave(currentItem.id)}
          title="Save PNG"
          aria-label="Save PNG"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95 {savedId === currentItem.id
            ? 'border-[var(--kaptu-success)] text-[var(--kaptu-success)]'
            : 'text-[var(--kaptu-text-primary)]'}"
        >
          {#if savedId === currentItem.id}
            <Check size={17} />
          {:else}
            <Download size={17} />
          {/if}
        </button>
      </div>

      <!-- CENTER VIEWPORT: Animated Vertical Photo Carousel -->
      <div
        class="group relative h-full w-full overflow-hidden rounded-[13px] border border-[var(--kaptu-border-strong)] bg-[#101218] shadow-[var(--kaptu-shadow-hud)]"
      >
        {#key currentItem.id}
          <button
            type="button"
            in:photoSlide={{ dir: switchDirection, outgoing: false, duration: 195 }}
            out:photoSlide={{ dir: switchDirection, outgoing: true, duration: 150 }}
            onclick={() => void handleOpenGallery()}
            title="Click to open 3×3 Gallery · Scroll to switch photos"
            aria-label="Open 3×3 Capture Gallery"
            class="absolute inset-0 flex h-full w-full items-center justify-center p-1.5"
          >
            <img
              src={frameUrl(currentItem.frame_key)}
              alt="Captured screenshot"
              draggable="false"
              class="pointer-events-none max-h-full max-w-full rounded-[7px] object-contain transition-transform duration-200 group-hover:scale-[1.02]"
            />
          </button>
        {/key}

        {#if items.length > 1}
          <!-- Compact Vertical Position Dots inside right edge of viewport -->
          <div
            class="pointer-events-none absolute top-1/2 right-1.5 z-10 flex -translate-y-1/2 flex-col gap-1 rounded-full bg-black/45 px-1 py-1.5 opacity-75 transition-opacity group-hover:opacity-100"
          >
            {#each items.slice(0, 6) as dotItem, idx (dotItem.id)}
              <span
                class="w-1 rounded-full transition-all duration-150 {idx === activeIndex || (activeIndex >= 6 && idx === 5)
                  ? 'h-3 bg-[var(--kaptu-accent)]'
                  : 'h-1 bg-white/35'}"
              ></span>
            {/each}
          </div>
        {/if}
      </div>

      <!-- RIGHT RAIL: Up / Down Photo Switching -->
      <div class="flex flex-col items-center justify-center gap-2">
        <button
          type="button"
          disabled={!canPrev}
          onclick={() => stepPhoto(-1)}
          title="Previous (newer) screenshot (↑)"
          aria-label="Previous screenshot"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] text-[var(--kaptu-text-primary)] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95 disabled:pointer-events-none disabled:opacity-25"
        >
          <ChevronUp size={19} />
        </button>

        <button
          type="button"
          disabled={!canNext}
          onclick={() => stepPhoto(1)}
          title="Next (older) screenshot (↓)"
          aria-label="Next screenshot"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] text-[var(--kaptu-text-primary)] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95 disabled:pointer-events-none disabled:opacity-25"
        >
          <ChevronDown size={19} />
        </button>
      </div>

      <!-- BOTTOM RAIL: Annotate, Pin, 3×3 Gallery -->
      <div class="col-span-3 flex items-center justify-center gap-2.5">
        <button
          type="button"
          onclick={() => void handleAnnotate(currentItem.id)}
          title="Annotate & Beautify"
          aria-label="Annotate and Beautify"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] text-[var(--kaptu-text-primary)] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95"
        >
          <Pencil size={17} />
        </button>

        <button
          type="button"
          onclick={() => void handlePin(currentItem.id)}
          title="Pin to Screen"
          aria-label="Pin to Screen"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] text-[var(--kaptu-text-primary)] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[rgba(34,37,46,0.96)] active:scale-95"
        >
          <Pin size={17} />
        </button>

        <button
          type="button"
          onclick={() => void handleOpenGallery()}
          title="Open 3×3 Capture Gallery"
          aria-label="Open 3×3 Capture Gallery"
          class="kaptu-hud flex h-9 w-9 items-center justify-center rounded-[11px] text-[var(--kaptu-accent)] transition-all hover:scale-105 hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-accent-soft)] active:scale-95"
        >
          <Grid3x3 size={17} />
        </button>
      </div>
    </section>
  {/if}
</main>
