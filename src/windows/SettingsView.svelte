<script lang="ts">
  import { onMount } from "svelte";
  import {
    Camera,
    Check,
    FolderOpen,
    Grid3x3,
    Pin,
    Save,
    ScanText,
    SlidersHorizontal,
  } from "@lucide/svelte";
  import Titlebar from "../components/Titlebar.svelte";
  import {
    dispatchAction,
    formatShortcut,
    getConfig,
    getUiPlatformInfo,
    saveConfig,
  } from "../lib/ipc";
  import type { Action, KaptuConfig, ModifierStyle, ScreenCorner } from "../lib/types";

  const CORNERS: { value: ScreenCorner; label: string }[] = [
    { value: "bottom_left", label: "Bottom Left" },
    { value: "bottom_right", label: "Bottom Right" },
    { value: "top_left", label: "Top Left" },
    { value: "top_right", label: "Top Right" },
  ];

  const DELAYS = [0, 3, 5] as const;
  const DISMISS_OPTS = [
    { value: 0, label: "Manual" },
    { value: 5, label: "5s" },
    { value: 10, label: "10s" },
    { value: 20, label: "20s" },
  ] as const;

  let config = $state<KaptuConfig | null>(null);
  let modifierStyle = $state<ModifierStyle>("ctrl");
  let configPath = $state("~/.config/kaptu/config.toml");
  let statusMessage = $state("Ready");
  let saving = $state(false);

  onMount(async () => {
    try {
      const [platform, loadedConfig] = await Promise.all([getUiPlatformInfo(), getConfig()]);
      modifierStyle = platform.modifier_style;
      configPath = platform.config_path;
      config = loadedConfig;
    } catch (err) {
      statusMessage = `Failed to initialize: ${String(err)}`;
    }
  });

  async function handleSave() {
    if (!config) return;
    saving = true;
    try {
      await saveConfig(config);
      statusMessage = `Saved ${configPath}`;
    } catch (err) {
      statusMessage = `Save failed: ${String(err)}`;
    } finally {
      saving = false;
    }
  }

  async function triggerAction(action: Action) {
    try {
      const res = await dispatchAction(action);
      statusMessage = res.message;
    } catch (err) {
      statusMessage = `Action failed: ${String(err)}`;
    }
  }
</script>

<div class="kaptu-surface flex h-full w-full flex-col overflow-hidden rounded-[var(--kaptu-radius-lg)]">
  <Titlebar title="Kaptu" subtitle="All-in-One Capture" />

  <div class="flex flex-1 flex-col gap-5 overflow-y-auto p-5">
    <!-- Unified Action Bus -->
    <section class="flex flex-col gap-2.5">
      <div class="flex items-center justify-between">
        <h2 class="text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
          Quick Actions
        </h2>
        <span class="kaptu-mono-nums text-[11px] text-[var(--kaptu-text-muted)]">
          {configPath}
        </span>
      </div>

      <div class="grid grid-cols-2 gap-2.5">
        <button
          type="button"
          onclick={() => triggerAction({ type: "capture_all_in_one" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
        >
          <div class="flex items-center gap-3">
            <div
              class="flex h-8 w-8 items-center justify-center rounded-[8px] bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
            >
              <Camera size={16} />
            </div>
            <div>
              <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">All-in-One Capture</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Area · Window · Screen · Color</div>
            </div>
          </div>
          {#if config}
            <span class="kaptu-kbd">{formatShortcut(config.shortcuts.capture_all_in_one, modifierStyle)}</span>
          {/if}
        </button>

        <button
          type="button"
          onclick={() => triggerAction({ type: "open_history" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
        >
          <div class="flex items-center gap-3">
            <div
              class="flex h-8 w-8 items-center justify-center rounded-[8px] bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
            >
              <Grid3x3 size={16} />
            </div>
            <div>
              <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Capture Gallery (3×3)</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Browse · Multi-Edit · ZIP · Collage</div>
            </div>
          </div>
          <span class="kaptu-kbd">kaptu history</span>
        </button>

        <button
          type="button"
          onclick={() => triggerAction({ type: "capture_ocr" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
        >
          <div class="flex items-center gap-3">
            <div
              class="flex h-8 w-8 items-center justify-center rounded-[8px] bg-white/[0.05] text-[var(--kaptu-text-secondary)]"
            >
              <ScanText size={16} />
            </div>
            <div>
              <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Capture Text (OCR)</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Extract text to clipboard</div>
            </div>
          </div>
          {#if config}
            <span class="kaptu-kbd">{formatShortcut(config.shortcuts.capture_ocr, modifierStyle)}</span>
          {/if}
        </button>

        <button
          type="button"
          onclick={() => triggerAction({ type: "pin_clipboard" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
        >
          <div class="flex items-center gap-3">
            <div
              class="flex h-8 w-8 items-center justify-center rounded-[8px] bg-white/[0.05] text-[var(--kaptu-text-secondary)]"
            >
              <Pin size={16} />
            </div>
            <div>
              <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Pin Clipboard</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Float image on top of desktop</div>
            </div>
          </div>
          {#if config}
            <span class="kaptu-kbd">{formatShortcut(config.shortcuts.pin_clipboard, modifierStyle)}</span>
          {/if}
        </button>
      </div>
    </section>

    <!-- Declarative config.toml Controls -->
    {#if config}
      <section class="flex flex-col gap-4 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
          <SlidersHorizontal size={13} />
          <span>General Preferences (config.toml)</span>
        </div>

        <label class="flex flex-col gap-1.5 text-xs">
          <span class="flex items-center gap-1.5 text-[var(--kaptu-text-secondary)]">
            <FolderOpen size={13} />
            Output Directory
          </span>
          <input
            type="text"
            bind:value={config.general.save_dir}
            class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 px-3 py-2 text-xs text-[var(--kaptu-text-primary)] outline-none transition-colors focus:border-[var(--kaptu-border-accent)]"
          />
        </label>

        <div class="grid grid-cols-3 gap-3">
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.auto_copy} class="accent-[var(--kaptu-accent)]" />
            <span>Auto-copy PNG</span>
          </label>
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.auto_save} class="accent-[var(--kaptu-accent)]" />
            <span>Auto-save PNG</span>
          </label>
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.show_quick_access} class="accent-[var(--kaptu-accent)]" />
            <span>Quick Access card</span>
          </label>
        </div>

        <div class="grid grid-cols-3 gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
          <div class="flex flex-col gap-1.5">
            <span class="text-[11px] text-[var(--kaptu-text-muted)]">Quick Access Corner</span>
            <select
              bind:value={config.general.quick_access_corner}
              class="rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
            >
              {#each CORNERS as opt (opt.value)}
                <option value={opt.value}>{opt.label}</option>
              {/each}
            </select>
          </div>

          <div class="flex flex-col gap-1.5">
            <span class="text-[11px] text-[var(--kaptu-text-muted)]">Default Self-Timer</span>
            <div class="flex gap-1">
              {#each DELAYS as sec (sec)}
                <button
                  type="button"
                  onclick={() => config && (config.general.capture_delay_secs = sec)}
                  class="kaptu-mono-nums flex-1 rounded-[var(--kaptu-radius-sm)] border py-1.5 text-xs transition-colors {config.general.capture_delay_secs === sec
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  {sec}s
                </button>
              {/each}
            </div>
          </div>

          <div class="flex flex-col gap-1.5">
            <span class="text-[11px] text-[var(--kaptu-text-muted)]">Auto-Dismiss Card</span>
            <div class="flex gap-1">
              {#each DISMISS_OPTS as opt (opt.value)}
                <button
                  type="button"
                  onclick={() => config && (config.general.quick_access_auto_dismiss_secs = opt.value)}
                  class="kaptu-mono-nums flex-1 rounded-[var(--kaptu-radius-sm)] border py-1.5 text-[11px] transition-colors {config.general.quick_access_auto_dismiss_secs === opt.value
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  {opt.label}
                </button>
              {/each}
            </div>
          </div>
        </div>

        <div class="flex items-center justify-between border-t border-[var(--kaptu-border-subtle)] pt-3">
          <span class="text-xs text-[var(--kaptu-text-muted)]">
            Beautifier defaults:
            <strong class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">
              {config.background.padding}px
            </strong>
            padding ·
            <strong class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">
              {config.background.corner_radius}px
            </strong>
            radius
          </span>

          <button
            type="button"
            disabled={saving}
            onclick={handleSave}
            class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3.5 py-1.5 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-all hover:opacity-90 active:scale-[0.97] disabled:opacity-50"
          >
            {#if saving}
              <Check size={13} />
              <span>Saving…</span>
            {:else}
              <Save size={13} />
              <span>Save config.toml</span>
            {/if}
          </button>
        </div>
      </section>
    {/if}
  </div>

  <footer class="flex h-8 shrink-0 items-center justify-between border-t border-[var(--kaptu-border-subtle)] px-4 text-[11px] text-[var(--kaptu-text-muted)]">
    <span>{statusMessage}</span>
    <span class="kaptu-mono-nums">v0.1.0 · Milestone 2</span>
  </footer>
</div>
