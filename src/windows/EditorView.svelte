<script lang="ts">
  import Titlebar from "../components/Titlebar.svelte";
  import { frameUrl } from "../lib/ipc";

  const params = new URLSearchParams(window.location.search);
  const rawFrames = params.get("frames") ?? params.get("frame") ?? "";
  const frameKeys = rawFrames
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);

  let activeIndex = $state(0);
  let activeFrame = $derived(frameKeys[activeIndex] ?? null);
</script>

<div class="kaptu-surface flex h-full w-full flex-col overflow-hidden rounded-[var(--kaptu-radius-lg)]">
  <Titlebar
    title="Kaptu Editor"
    subtitle={frameKeys.length > 1
      ? `${activeIndex + 1} / ${frameKeys.length} captures · Vector Annotations & Beautifier`
      : "Vector Annotations & Background Beautifier"}
  />

  <main class="flex flex-1 flex-col items-center justify-center gap-3 overflow-hidden p-6">
    {#if activeFrame}
      <img
        src={frameUrl(activeFrame)}
        alt="Capture preview in editor"
        class="max-h-[82%] max-w-[92%] rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] shadow-2xl"
      />
      <p class="text-xs text-[var(--kaptu-text-muted)]">
        Full vector annotation tools &amp; Background Beautifier arrive in Milestone 3.
      </p>
    {:else}
      <p class="text-sm text-[var(--kaptu-text-secondary)]">
        Canvas 2D Annotation Editor &amp; Background Beautifier — Milestone 3.
      </p>
    {/if}
  </main>

  {#if frameKeys.length > 1}
    <footer
      class="flex h-20 shrink-0 items-center gap-2 overflow-x-auto border-t border-[var(--kaptu-border-subtle)] bg-black/25 px-4"
    >
      {#each frameKeys as key, idx (key)}
        <button
          type="button"
          onclick={() => (activeIndex = idx)}
          class="relative flex h-14 w-24 shrink-0 items-center justify-center overflow-hidden rounded-[var(--kaptu-radius-sm)] border bg-black/50 transition-all {idx === activeIndex
            ? 'border-[var(--kaptu-accent)] ring-2 ring-[rgba(56,189,248,0.4)]'
            : 'border-[var(--kaptu-border-subtle)] opacity-70 hover:opacity-100'}"
        >
          <img
            src={frameUrl(key)}
            alt={`Capture ${idx + 1}`}
            class="max-h-full max-w-full object-contain"
          />
          <span
            class="kaptu-mono-nums absolute right-1 bottom-1 rounded bg-black/75 px-1 text-[9px] text-[var(--kaptu-text-primary)]"
          >
            {idx + 1}
          </span>
        </button>
      {/each}
    </footer>
  {/if}
</div>
