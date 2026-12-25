<script lang="ts">
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import {
    GripVertical,
    Keyboard,
    MousePointerClick,
    Pause,
    Play,
    Square,
  } from "@lucide/svelte";
  import {
    getRecordingProgress,
    stopRecording,
    toggleRecordingHud,
    toggleRecordingPause,
  } from "../lib/ipc";
  import type { RecordingProgress } from "../lib/types";

  let progress = $state<RecordingProgress | null>(null);
  let stopping = $state(false);
  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  async function handleStop() {
    if (stopping) return;
    stopping = true;
    try {
      await stopRecording();
    } finally {
      stopping = false;
    }
  }

  function formatElapsed(ms: number): string {
    const totalSec = Math.floor(ms / 1000);
    const min = Math.floor(totalSec / 60);
    const sec = totalSec % 60;
    return `${String(min).padStart(2, "0")}:${String(sec).padStart(2, "0")}`;
  }

  onMount(() => {
    let unlisten: (() => void) | null = null;
    void (async () => {
      progress = await getRecordingProgress();
      if (isTauri()) {
        unlisten = await listen<RecordingProgress | null>("kaptu://recording-progress", (event) => {
          progress = event.payload;
          if (!event.payload) {
            stopping = false;
          }
        });
      }
    })();

    return () => {
      if (unlisten) unlisten();
    };
  });
</script>

<main class="flex h-full w-full items-center justify-center p-0.5">
  {#if progress}
    <div
      class="kaptu-hud flex h-10 w-full items-center justify-between gap-1.5 rounded-full px-2 shadow-2xl"
    >
      <!-- Freely Draggable Handle + Live REC Timer -->
      <div
        data-tauri-drag-region
        title="Drag to move recording bar anywhere"
        class="flex min-w-0 flex-1 cursor-grab items-center gap-2 py-1 active:cursor-grabbing"
      >
        <GripVertical size={13} class="pointer-events-none text-[var(--kaptu-text-muted)]" />
        <span
          class="pointer-events-none h-2.5 w-2.5 rounded-full {progress.paused
            ? 'bg-amber-400'
            : 'animate-pulse bg-rose-500 shadow-[0_0_10px_rgba(244,63,94,0.75)]'}"
        ></span>
        <span class="kaptu-mono-nums pointer-events-none text-xs font-semibold text-[var(--kaptu-text-primary)]">
          {formatElapsed(progress.elapsed_ms)}
        </span>
        <span
          class="kaptu-mono-nums pointer-events-none rounded bg-white/8 px-1.5 py-0.5 text-[10px] font-medium uppercase text-[var(--kaptu-text-secondary)]"
        >
          {progress.paused ? "PAUSED" : progress.format}
        </span>
      </div>

      <!-- Controls: Pause/Resume, Keys, Clicks, Stop (fire on primary pointerdown for guaranteed macOS 1st-click) -->
      <div class="flex shrink-0 items-center gap-1">
        <button
          type="button"
          onpointerdown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              e.stopPropagation();
              void toggleRecordingPause();
            }
          }}
          onclick={(e) => {
            if (e.detail === 0) void toggleRecordingPause();
          }}
          title={progress.paused ? "Resume recording" : "Pause recording"}
          aria-label={progress.paused ? "Resume recording" : "Pause recording"}
          class="flex h-7 w-7 items-center justify-center rounded-full border border-white/10 bg-white/[0.06] text-[var(--kaptu-text-primary)] transition-colors hover:bg-white/[0.14] active:scale-95"
        >
          {#if progress.paused}
            <Play size={12} class="fill-current" />
          {:else}
            <Pause size={12} />
          {/if}
        </button>

        <button
          type="button"
          onpointerdown={(e) => {
            if (e.button === 0 && progress) {
              e.preventDefault();
              e.stopPropagation();
              void toggleRecordingHud({ showKeystrokes: !progress.show_keystrokes });
            }
          }}
          onclick={(e) => {
            if (e.detail === 0 && progress) {
              void toggleRecordingHud({ showKeystrokes: !progress.show_keystrokes });
            }
          }}
          title="Toggle keystroke overlay"
          aria-label="Toggle keystroke overlay"
          class="flex h-7 w-7 items-center justify-center rounded-full transition-colors {progress.show_keystrokes
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)]'}"
        >
          <Keyboard size={13} />
        </button>

        <button
          type="button"
          onpointerdown={(e) => {
            if (e.button === 0 && progress) {
              e.preventDefault();
              e.stopPropagation();
              void toggleRecordingHud({ showMouseClicks: !progress.show_mouse_clicks });
            }
          }}
          onclick={(e) => {
            if (e.detail === 0 && progress) {
              void toggleRecordingHud({ showMouseClicks: !progress.show_mouse_clicks });
            }
          }}
          title="Toggle mouse click ripples"
          aria-label="Toggle mouse click ripples"
          class="flex h-7 w-7 items-center justify-center rounded-full transition-colors {progress.show_mouse_clicks
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)]'}"
        >
          <MousePointerClick size={13} />
        </button>

        <button
          type="button"
          disabled={stopping}
          onpointerdown={(e) => {
            if (e.button === 0) {
              e.preventDefault();
              e.stopPropagation();
              void handleStop();
            }
          }}
          onclick={(e) => {
            if (e.detail === 0) void handleStop();
          }}
          title="Stop recording & save"
          class="ml-0.5 flex h-7 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-full bg-rose-500 px-3 text-xs font-semibold text-white transition-opacity hover:opacity-90 active:scale-95 disabled:opacity-60"
        >
          <Square size={10} class="fill-current" />
          <span>{stopping ? "Saving…" : "Stop"}</span>
        </button>
      </div>
    </div>
  {/if}
</main>
