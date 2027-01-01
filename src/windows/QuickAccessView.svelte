<script lang="ts">
  import { onMount } from "svelte";
  import { cubicOut } from "svelte/easing";
  import { fade, fly } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import {
    Check,
    Copy,
    Download,
    ExternalLink,
    Grid3x3,
    Pencil,
    Pin,
    Play,
    ScanText,
    Timer,
    Trash2,
    X,
  } from "@lucide/svelte";
  import {
    cancelDelayedCapture,
    dismissOcrToast,
    frameUrl,
    getConfig,
    openGallery,
    quickAccessCopy,
    quickAccessCursorInside,
    quickAccessDelete,
    quickAccessDismiss,
    quickAccessList,
    quickAccessOpenEditor,
    quickAccessOpenMedia,
    quickAccessOpenPin,
    quickAccessPrepareDrag,
    quickAccessSave,
    quickAccessTransientState,
    thumbUrl,
  } from "../lib/ipc";
  import type { KaptuConfig, OcrToastPayload, QuickAccessItem } from "../lib/types";

  let items = $state<QuickAccessItem[]>([]);
  let activeIndex = $state(0);
  let switchDirection = $state<1 | -1>(1);
  let copiedId = $state<string | null>(null);
  let savedId = $state<string | null>(null);
  let countdown = $state<number | null>(null);
  let ocrToast = $state<OcrToastPayload | null>(null);
  let autoDismissSecs = $state(0);
  let autoCopy = $state(true);
  let autoSave = $state(false);
  let hovered = $state(false);
  let draggingOut = $state(false);
  let dragFilePath = $state<string>("");
  let dragPreparedId = "";
  let mainEl: HTMLElement | undefined = $state();

  let lastTopId: string | null = null;
  let lastWheelSwitchAt = 0;
  let wheelDeltaAccum = 0;
  let wheelResetTimer: ReturnType<typeof setTimeout> | null = null;
  let hoverGuardTimer: ReturnType<typeof setInterval> | null = null;
  let hoverGuardInFlight = false;

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  function stopHoverGuard() {
    if (hoverGuardTimer) {
      clearInterval(hoverGuardTimer);
      hoverGuardTimer = null;
    }
    hoverGuardInFlight = false;
  }

  function ensureHoverGuard() {
    if (hoverGuardTimer) return;
    hoverGuardTimer = setInterval(async () => {
      if (!hovered) {
        stopHoverGuard();
        return;
      }
      if (hoverGuardInFlight) return;
      hoverGuardInFlight = true;
      try {
        const inside = await quickAccessCursorInside();
        if (!inside) {
          setHovered(false);
          return;
        }
        if (mainEl && !mainEl.matches(":hover") && !isTauri()) {
          setHovered(false);
        }
      } catch {
        // Ignore transient IPC errors during window teardown
      } finally {
        hoverGuardInFlight = false;
      }
    }, 100);
  }

  function setHovered(next: boolean) {
    if (next) {
      if (!hovered) hovered = true;
      ensureHoverGuard();
    } else {
      if (hovered) hovered = false;
      stopHoverGuard();
    }
  }

  let currentItem = $derived(items[activeIndex] ?? items[0] ?? null);

  $effect(() => {
    const id = currentItem?.id ?? "";
    if (!id) {
      dragFilePath = "";
      dragPreparedId = "";
      return;
    }
    if (id === dragPreparedId) return;
    dragPreparedId = id;
    dragFilePath = currentItem?.saved_path ?? "";
    void quickAccessPrepareDrag(id)
      .then((path) => {
        if (dragPreparedId === id && path) {
          dragFilePath = path;
        }
      })
      .catch(() => {});
  });

  function toFileUri(path: string): string {
    const normalized = path.replace(/\\/g, "/");
    const prefixed = normalized.startsWith("/") ? `file://${normalized}` : `file:///${normalized}`;
    return encodeURI(prefixed);
  }

  function isRecordingItem(item: QuickAccessItem | null): boolean {
    return item?.media_type === "video" || item?.media_type === "gif";
  }

  function formatDuration(ms?: number | null): string {
    const totalSec = Math.max(0, Math.round((ms ?? 0) / 1000));
    const m = Math.floor(totalSec / 60);
    const s = totalSec % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  function handleDragStart(event: DragEvent) {
    if (!currentItem || !event.dataTransfer) return;
    draggingOut = true;
    const path = dragFilePath || currentItem.media_path || currentItem.saved_path || "";
    event.dataTransfer.effectAllowed = "copy";
    if (path) {
      const uri = toFileUri(path);
      const fallbackName =
        currentItem.media_type === "video"
          ? "Kaptu.mp4"
          : currentItem.media_type === "gif"
            ? "Kaptu.gif"
            : "Kaptu.png";
      const mime =
        currentItem.media_type === "video"
          ? "video/mp4"
          : currentItem.media_type === "gif"
            ? "image/gif"
            : "image/png";
      const filename = path.split(/[\\/]/).pop() || fallbackName;
      event.dataTransfer.setData("text/uri-list", `${uri}\r\n`);
      event.dataTransfer.setData("DownloadURL", `${mime}:${filename}:${uri}`);
      event.dataTransfer.setData("text/plain", path);
    } else {
      event.dataTransfer.setData("text/uri-list", frameUrl(currentItem.frame_key));
    }
  }

  function handleDragEnd() {
    setTimeout(() => {
      draggingOut = false;
    }, 80);
  }

  /** Smooth directional slide + micro-scale + opacity transition for fast photo flipping. */
  function photoSlide(
    _node: Element,
    params: { dir: 1 | -1; outgoing?: boolean; duration?: number },
  ) {
    const duration = params.duration ?? (params.outgoing ? 150 : 195);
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
      img.src = thumbUrl(target.frame_key);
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
    } else if ((event.key === "Delete" || event.key === "Backspace") && currentItem) {
      event.preventDefault();
      void handleDelete(currentItem.id);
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
    if (nextTopId !== lastTopId) {
      // Fresh capture arrived — ensure hover controls start hidden even if WebKit
      // cached a stale hover state across window hide/show transitions.
      setHovered(false);
    }
    lastTopId = nextTopId;
    items = nextItems;
    preloadAdjacent(activeIndex);
  }

  /** Trigger floating-bar buttons immediately on primary pointerdown so macOS never drops click #1. */
  function onPrimaryDown(e: PointerEvent, fn: () => void) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    fn();
  }

  function onKeyboardClick(e: MouseEvent, fn: () => void) {
    if (e.detail === 0) {
      e.stopPropagation();
      fn();
    }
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

  async function handleOpenMedia(id: string) {
    await quickAccessOpenMedia(id);
  }

  async function handleDismiss(id: string) {
    await quickAccessDismiss(id);
  }

  async function handleDelete(id: string) {
    await quickAccessDelete(id);
  }

  async function handleOpenGallery() {
    await openGallery();
  }

  onMount(() => {
    let unlistenItems: (() => void) | null = null;
    let unlistenCountdown: (() => void) | null = null;
    let unlistenOcrToast: (() => void) | null = null;
    let unlistenConfig: (() => void) | null = null;
    let dismissInterval: ReturnType<typeof setInterval> | null = null;

    const onLeave = () => {
      setHovered(false);
    };
    const onMouseOut = (event: MouseEvent) => {
      // On Wayland / WebKitGTK / WebView2, fast pointer exits from a small frameless
      // floating window often skip inner `pointerleave` but deliver `mouseout`/`pointerout`
      // with `relatedTarget === null` or document `mouseleave`.
      if (!event.relatedTarget) {
        setHovered(false);
      }
    };
    const onPointerEnterWindow = () => {
      setHovered(true);
    };
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("blur", onLeave);
    window.addEventListener("mouseout", onMouseOut);
    window.addEventListener("pointerout", onMouseOut);
    document.addEventListener("mouseleave", onLeave);
    document.documentElement.addEventListener("mouseleave", onLeave);
    document.addEventListener("pointermove", onPointerEnterWindow, true);
    document.addEventListener("mousemove", onPointerEnterWindow, true);

    void (async () => {
      const [loadedItems, transient, cfg] = await Promise.all([
        quickAccessList(),
        quickAccessTransientState(),
        getConfig(),
      ]);
      applyItemsUpdate(loadedItems);
      countdown = transient.countdown;
      ocrToast = transient.ocr_toast;
      autoDismissSecs = cfg.general.quick_access_auto_dismiss_secs;
      autoCopy = cfg.general.auto_copy;
      autoSave = cfg.general.auto_save;

      if (isTauri()) {
        unlistenItems = await listen<QuickAccessItem[]>("kaptu://quick-access-updated", (event) => {
          applyItemsUpdate(event.payload);
        });
        unlistenCountdown = await listen<number | null>("kaptu://countdown", (event) => {
          countdown = event.payload;
        });
        unlistenOcrToast = await listen<OcrToastPayload | null>("kaptu://ocr-toast", (event) => {
          ocrToast = event.payload;
        });
        unlistenConfig = await listen<KaptuConfig>("kaptu://config-updated", (event) => {
          autoDismissSecs = event.payload.general.quick_access_auto_dismiss_secs;
          autoCopy = event.payload.general.auto_copy;
          autoSave = event.payload.general.auto_save;
        });
      }

      dismissInterval = setInterval(() => {
        if (hovered || countdown !== null || ocrToast !== null || autoDismissSecs <= 0 || items.length === 0) return;
        const newest = items[0];
        if (newest && Date.now() - newest.created_at_unix_ms >= autoDismissSecs * 1000) {
          void quickAccessDismiss(newest.id);
        }
      }, 1000);
    })();

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("blur", onLeave);
      window.removeEventListener("mouseout", onMouseOut);
      window.removeEventListener("pointerout", onMouseOut);
      document.removeEventListener("pointermove", onPointerEnterWindow, true);
      document.removeEventListener("mousemove", onPointerEnterWindow, true);
      document.removeEventListener("mouseleave", onLeave);
      document.documentElement.removeEventListener("mouseleave", onLeave);
      stopHoverGuard();
      if (unlistenItems) unlistenItems();
      if (unlistenCountdown) unlistenCountdown();
      if (unlistenOcrToast) unlistenOcrToast();
      if (unlistenConfig) unlistenConfig();
      if (dismissInterval) clearInterval(dismissInterval);
      if (wheelResetTimer) clearTimeout(wheelResetTimer);
    };
  });
</script>

<main
  bind:this={mainEl}
  onpointerenter={() => setHovered(true)}
  onpointermove={() => setHovered(true)}
  onmouseenter={() => setHovered(true)}
  onmousemove={() => setHovered(true)}
  onpointerleave={() => setHovered(false)}
  onmouseleave={() => setHovered(false)}
  class="flex h-full w-full flex-col justify-center gap-1.5 p-[1px]"
>
  <!-- Selection-Following Self-Timer Countdown Pill (hides preview card while counting down) -->
  {#if countdown !== null}
    <div
      role="status"
      in:fly={{ y: 8, duration: 140 }}
      out:fade={{ duration: 100 }}
      class="kaptu-hud-flat flex h-11 w-full shrink-0 items-center justify-between rounded-full px-3.5"
    >
      <div class="flex items-center gap-2">
        <Timer size={14} class="text-[var(--kaptu-accent)]" />
        <span class="text-xs font-medium text-[var(--kaptu-text-primary)]">
          <strong class="kaptu-mono-nums text-[var(--kaptu-accent)]">{countdown}s</strong>
        </span>
      </div>
      <button
        type="button"
        onpointerdown={(e) => onPrimaryDown(e, () => void cancelDelayedCapture())}
        onclick={(e) => onKeyboardClick(e, () => void cancelDelayedCapture())}
        class="rounded-full px-2.5 py-1 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        Cancel
      </button>
    </div>
  {:else if ocrToast !== null}
    <div
      role="status"
      in:fly={{ y: 8, duration: 140 }}
      out:fade={{ duration: 110 }}
      class="kaptu-hud-flat flex h-full w-full items-center gap-2.5 rounded-[13px] border px-3 py-2 {ocrToast.ok
        ? 'border-[var(--kaptu-border-accent)]'
        : 'border-rose-400/35'}"
    >
      <div
        class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[9px] {ocrToast.ok
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'bg-rose-500/15 text-rose-400'}"
      >
        {#if ocrToast.ok}
          <Check size={15} />
        {:else}
          <ScanText size={15} />
        {/if}
      </div>
      <div class="min-w-0 flex-1">
        <div class="truncate text-xs font-semibold text-[var(--kaptu-text-primary)]">
          {ocrToast.title}
        </div>
        <div class="truncate text-[11px] text-[var(--kaptu-text-secondary)]">
          {ocrToast.preview}
        </div>
      </div>
      <button
        type="button"
        onpointerdown={(e) => onPrimaryDown(e, () => void dismissOcrToast())}
        onclick={(e) => onKeyboardClick(e, () => void dismissOcrToast())}
        aria-label="Dismiss OCR notification"
        class="flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-[var(--kaptu-text-muted)] transition-colors hover:bg-white/10 hover:text-[var(--kaptu-text-primary)]"
      >
        <X size={13} />
      </button>
    </div>
  {:else if currentItem}
    <article
      aria-label="Quick Access preview"
      onwheel={handleWheel}
      in:fly={{ y: 14, duration: 170, easing: cubicOut }}
      out:fade={{ duration: 120 }}
      class="group relative flex h-full min-h-0 w-full flex-1 items-center justify-center overflow-hidden rounded-[11px] border border-[var(--kaptu-border-strong)] bg-[#101218] shadow-[0_0_0_1px_rgba(0,0,0,0.24),inset_0_1px_0_rgba(255,255,255,0.09)]"
    >
      <!-- Animated Vertical Photo Carousel (Click -> Gallery, Drag -> Drop PNG file anywhere!) -->
      {#key currentItem.id}
        <div
          role="button"
          tabindex="0"
          draggable="true"
          ondragstart={handleDragStart}
          ondragend={handleDragEnd}
          onclick={() => {
            if (!draggingOut) void handleOpenGallery();
          }}
          onkeydown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              void handleOpenGallery();
            }
          }}
          in:photoSlide={{ dir: switchDirection, outgoing: false, duration: 195 }}
          out:photoSlide={{ dir: switchDirection, outgoing: true, duration: 150 }}
          title={isRecordingItem(currentItem)
            ? "Drag recording file out · Click to open 3×3 Gallery · Scroll to switch"
            : "Drag out as PNG file · Click to open 3×3 Gallery · Scroll to switch"}
          aria-label="Drag file out or click to open 3×3 Capture Gallery"
          class="absolute inset-0 flex h-full w-full cursor-grab items-center justify-center p-1 active:cursor-grabbing"
        >
          <img
            src={thumbUrl(currentItem.frame_key)}
            alt={isRecordingItem(currentItem) ? "Recorded video thumbnail" : "Captured screenshot"}
            draggable="false"
            decoding="async"
            class="pointer-events-none max-h-full max-w-full rounded-[7px] object-contain transition-transform duration-200 {hovered ? 'scale-[1.015]' : ''}"
          />
          {#if isRecordingItem(currentItem)}
            <div class="pointer-events-none absolute inset-0 flex items-center justify-center">
              <span class="flex h-8 w-8 items-center justify-center rounded-full border border-white/25 bg-black/55 text-white shadow-md">
                <Play size={13} class="translate-x-[1px] fill-current" />
              </span>
            </div>
            <span class="kaptu-mono-nums pointer-events-none absolute bottom-1.5 left-1.5 flex items-center gap-1 rounded bg-black/70 px-1.5 py-0.5 text-[9px] leading-none font-semibold text-white/90 transition-opacity duration-150 {hovered ? 'opacity-0' : 'opacity-100'}">
              <span>{currentItem.media_type === "gif" ? "GIF" : "MP4"}</span>
              <span>{formatDuration(currentItem.duration_ms)}</span>
            </span>
          {/if}
        </div>
      {/key}

      <!-- Hover-Only Edge-Docked Controls Layer (keeps center photo 100% clear for scrolling) -->
      <div
        class="pointer-events-none absolute inset-0 z-10 bg-gradient-to-b from-black/45 via-transparent to-black/62 transition-opacity duration-150 {hovered
          ? 'opacity-100'
          : 'opacity-0'}"
      >
        <!-- TOP-LEFT: Compact Index Pill (only when multiple captures exist) -->
        {#if items.length > 1}
          <div
            class="kaptu-mono-nums absolute top-1.5 left-1.5 rounded-full border border-white/14 bg-[rgba(14,16,22,0.78)] px-1.5 py-0.5 text-[9.5px] leading-none font-semibold text-white/90"
          >
            {activeIndex + 1}/{items.length}
          </div>
        {/if}

        <!-- TOP-RIGHT: Close -->
        <button
          type="button"
          onpointerdown={(e) => onPrimaryDown(e, () => void handleDismiss(currentItem.id))}
          onclick={(e) => onKeyboardClick(e, () => void handleDismiss(currentItem.id))}
          title="Close (Esc)"
          aria-label="Close Quick Access"
          class="{hovered ? 'pointer-events-auto' : 'pointer-events-none'} absolute top-1.5 right-1.5 flex h-6 w-6 items-center justify-center rounded-[7px] border border-white/16 bg-[rgba(14,16,22,0.82)] text-white/85 shadow-md transition-all hover:scale-105 hover:border-[rgba(244,63,94,0.6)] hover:bg-[rgba(244,63,94,0.28)] hover:text-white active:scale-95"
        >
          <X size={12} />
        </button>

        <!-- BOTTOM EDGE BAR: Compact Dock (hides Copy/Save when auto-copy/auto-save are enabled) -->
        <div class="absolute inset-x-1.5 bottom-1.5 flex items-center justify-center">
          <div
            class="{hovered ? 'pointer-events-auto' : 'pointer-events-none'} flex items-center gap-0.5 rounded-[8px] border border-white/15 bg-[rgba(14,16,22,0.86)] p-0.5 shadow-lg"
          >
            {#if isRecordingItem(currentItem)}
              <button
                type="button"
                onpointerdown={(e) => onPrimaryDown(e, () => void handleOpenMedia(currentItem.id))}
                onclick={(e) => onKeyboardClick(e, () => void handleOpenMedia(currentItem.id))}
                title="Open in System Player"
                aria-label="Open recording in system player"
                class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-primary)] transition-all hover:bg-white/12 active:scale-95"
              >
                <ExternalLink size={13} />
              </button>

              <button
                type="button"
                onpointerdown={(e) => onPrimaryDown(e, () => void handleCopy(currentItem.id))}
                onclick={(e) => onKeyboardClick(e, () => void handleCopy(currentItem.id))}
                title="Copy file path"
                aria-label="Copy file path"
                class="flex h-6 w-6 items-center justify-center rounded-[6px] transition-all hover:bg-white/12 active:scale-95 {copiedId === currentItem.id
                  ? 'text-[var(--kaptu-success)]'
                  : 'text-[var(--kaptu-text-primary)]'}"
              >
                {#if copiedId === currentItem.id}
                  <Check size={13} />
                {:else}
                  <Copy size={13} />
                {/if}
              </button>
            {:else}
              {#if !autoCopy}
                <button
                  type="button"
                  onpointerdown={(e) => onPrimaryDown(e, () => void handleCopy(currentItem.id))}
                  onclick={(e) => onKeyboardClick(e, () => void handleCopy(currentItem.id))}
                  title="Copy PNG"
                  aria-label="Copy PNG"
                  class="flex h-6 w-6 items-center justify-center rounded-[6px] transition-all hover:bg-white/12 active:scale-95 {copiedId === currentItem.id
                    ? 'text-[var(--kaptu-success)]'
                    : 'text-[var(--kaptu-text-primary)]'}"
                >
                  {#if copiedId === currentItem.id}
                    <Check size={13} />
                  {:else}
                    <Copy size={13} />
                  {/if}
                </button>
              {/if}

              {#if !autoSave}
                <button
                  type="button"
                  onpointerdown={(e) => onPrimaryDown(e, () => void handleSave(currentItem.id))}
                  onclick={(e) => onKeyboardClick(e, () => void handleSave(currentItem.id))}
                  title="Save PNG"
                  aria-label="Save PNG"
                  class="flex h-6 w-6 items-center justify-center rounded-[6px] transition-all hover:bg-white/12 active:scale-95 {savedId === currentItem.id
                    ? 'text-[var(--kaptu-success)]'
                    : 'text-[var(--kaptu-text-primary)]'}"
                >
                  {#if savedId === currentItem.id}
                    <Check size={13} />
                  {:else}
                    <Download size={13} />
                  {/if}
                </button>
              {/if}

              <button
                type="button"
                onpointerdown={(e) => onPrimaryDown(e, () => void handleAnnotate(currentItem.id))}
                onclick={(e) => onKeyboardClick(e, () => void handleAnnotate(currentItem.id))}
                title="Annotate & Beautify"
                aria-label="Annotate and Beautify"
                class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-primary)] transition-all hover:bg-white/12 active:scale-95"
              >
                <Pencil size={13} />
              </button>

              <button
                type="button"
                onpointerdown={(e) => onPrimaryDown(e, () => void handlePin(currentItem.id))}
                onclick={(e) => onKeyboardClick(e, () => void handlePin(currentItem.id))}
                title="Pin to Screen"
                aria-label="Pin to Screen"
                class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-text-primary)] transition-all hover:bg-white/12 active:scale-95"
              >
                <Pin size={13} />
              </button>
            {/if}

            <button
              type="button"
              onpointerdown={(e) => onPrimaryDown(e, () => void handleOpenGallery())}
              onclick={(e) => onKeyboardClick(e, () => void handleOpenGallery())}
              title="Open 3×3 Capture Gallery"
              aria-label="Open 3×3 Capture Gallery"
              class="flex h-6 w-6 items-center justify-center rounded-[6px] text-[var(--kaptu-accent)] transition-all hover:bg-[rgba(56,189,248,0.18)] active:scale-95"
            >
              <Grid3x3 size={13} />
            </button>

            <button
              type="button"
              onpointerdown={(e) => onPrimaryDown(e, () => void handleDelete(currentItem.id))}
              onclick={(e) => onKeyboardClick(e, () => void handleDelete(currentItem.id))}
              title="Delete & restore previous clipboard"
              aria-label="Delete capture and restore previous clipboard"
              class="flex h-6 w-6 items-center justify-center rounded-[6px] text-white/75 transition-all hover:bg-[rgba(244,63,94,0.24)] hover:text-rose-300 active:scale-95"
            >
              <Trash2 size={12.5} />
            </button>
          </div>
        </div>
      </div>
    </article>
  {/if}
</main>
