<script lang="ts">
  import { Copy, Download, Pencil, Pin, X } from "@lucide/svelte";
</script>

<main class="flex h-full w-full items-end p-3">
  <section
    class="kaptu-hud flex w-full flex-col gap-2.5 rounded-[var(--kaptu-radius-lg)] p-2.5"
  >
    <div
      class="flex h-32 w-full items-center justify-center rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-black/35 text-xs text-[var(--kaptu-text-muted)]"
    >
      Quick Access Preview (Milestone 2)
    </div>

    <div class="flex items-center justify-between gap-1">
      <div class="flex items-center gap-1">
        <button
          type="button"
          class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--kaptu-accent)]"
        >
          <Copy size={13} />
          <span>Copy</span>
        </button>
        <button
          type="button"
          class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <Download size={13} />
          <span>Save</span>
        </button>
        <button
          type="button"
          class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <Pencil size={13} />
          <span>Annotate</span>
        </button>
        <button
          type="button"
          class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <Pin size={13} />
          <span>Pin</span>
        </button>
      </div>
      <button
        type="button"
        aria-label="Dismiss preview"
        class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)]"
      >
        <X size={13} />
      </button>
    </div>
  </section>
</main>
