<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { Minus, X } from "@lucide/svelte";

  interface Props {
    title?: string;
    subtitle?: string;
  }

  let { title = "Kaptu", subtitle = "" }: Props = $props();

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  async function minimizeWindow() {
    if (!isTauri()) return;
    await getCurrentWindow().minimize();
  }

  async function closeWindow() {
    if (!isTauri()) return;
    await getCurrentWindow().close();
  }
</script>

<header
  data-tauri-drag-region
  class="flex h-11 shrink-0 items-center justify-between border-b border-[var(--kaptu-border-subtle)] px-4"
>
  <div data-tauri-drag-region class="flex items-center gap-2.5">
    <span class="h-2.5 w-2.5 rounded-full bg-[var(--kaptu-accent)] shadow-[0_0_10px_rgba(56,189,248,0.65)]"></span>
    <span class="text-sm font-semibold tracking-tight text-[var(--kaptu-text-primary)]">{title}</span>
    {#if subtitle}
      <span class="text-xs text-[var(--kaptu-text-muted)]">{subtitle}</span>
    {/if}
  </div>

  <div class="flex items-center gap-1">
    <button
      type="button"
      onclick={minimizeWindow}
      aria-label="Minimize window"
      class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
    >
      <Minus size={14} />
    </button>
    <button
      type="button"
      onclick={closeWindow}
      aria-label="Close window"
      class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[rgba(244,63,94,0.18)] hover:text-[var(--kaptu-danger)]"
    >
      <X size={14} />
    </button>
  </div>
</header>
