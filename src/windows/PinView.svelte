<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { Pin, X } from "@lucide/svelte";
  import { frameUrl } from "../lib/ipc";

  const params = new URLSearchParams(window.location.search);
  const frameKey = params.get("frame");
  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  async function closePin() {
    if (!isTauri()) return;
    await getCurrentWindow().close();
  }
</script>

<div class="h-full w-full p-[1px]">
  <main
    data-tauri-drag-region
    class="kaptu-hud-flat group relative flex h-full w-full items-center justify-center overflow-hidden rounded-[var(--kaptu-radius-md)]"
  >
    {#if frameKey}
      <img
        src={frameUrl(frameKey)}
        alt="Pinned screenshot"
        draggable="false"
        class="pointer-events-none h-full w-full object-contain"
      />
    {:else}
      <div class="flex flex-col items-center gap-2 p-4 text-xs text-[var(--kaptu-text-secondary)]">
        <Pin size={18} class="text-[var(--kaptu-accent)]" />
        <span>Pin to Screen — Milestone 4</span>
      </div>
    {/if}

    <button
      type="button"
      onclick={() => void closePin()}
      aria-label="Close pinned image"
      class="kaptu-hud absolute top-2 right-2 flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] opacity-0 transition-opacity group-hover:opacity-100 hover:text-[var(--kaptu-text-primary)]"
    >
      <X size={13} />
    </button>
  </main>
</div>
