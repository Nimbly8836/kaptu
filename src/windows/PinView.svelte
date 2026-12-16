<script lang="ts">
  import { Pin } from "@lucide/svelte";
</script>

<main
  data-tauri-drag-region
  class="kaptu-hud flex h-full w-full flex-col items-center justify-center gap-2 rounded-[var(--kaptu-radius-md)] p-4 text-xs text-[var(--kaptu-text-secondary)]"
>
  <Pin size={18} class="text-[var(--kaptu-accent)]" />
  <span>Pin to Screen Window — Milestone 4</span>
</main>
