<script lang="ts">
  import { onMount } from "svelte";
  import { Camera, Check, FolderOpen, Pin, Save, ScanText, SlidersHorizontal } from "@lucide/svelte";
  import Titlebar from "../components/Titlebar.svelte";
  import { dispatchAction, formatShortcut, getConfig, getUiPlatformInfo, saveConfig } from "../lib/ipc";
  import type { Action, KaptuConfig, ModifierStyle } from "../lib/types";

  let config: KaptuConfig | null = $state(null);
  let modifierStyle: ModifierStyle = $state("ctrl");
  let configPath = $state("~/.config/kaptu/config.toml");
  let statusMessage = $state("Ready — Milestone 0 contracts loaded");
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
    <!-- Quick Action Bus Strip -->
    <section class="flex flex-col gap-2.5">
      <div class="flex items-center justify-between">
        <h2 class="text-xs font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
          Unified Action Bus
        </h2>
        <span class="kaptu-mono-nums text-[11px] text-[var(--kaptu-text-muted)]">
          {configPath}
        </span>
      </div>

      <div class="grid grid-cols-3 gap-2.5">
        <button
          type="button"
          onclick={() => triggerAction({ type: "capture_all_in_one" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-colors hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <div class="flex items-center gap-2.5">
            <Camera size={16} class="text-[var(--kaptu-accent)]" />
            <div>
              <div class="text-xs font-medium text-[var(--kaptu-text-primary)]">All-in-One</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Area · Window · Screen</div>
            </div>
          </div>
          {#if config}
            <kbd class="kaptu-mono-nums rounded bg-white/5 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-secondary)]">
              {formatShortcut(config.shortcuts.capture_all_in_one, modifierStyle)}
            </kbd>
          {/if}
        </button>

        <button
          type="button"
          onclick={() => triggerAction({ type: "capture_ocr" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-colors hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <div class="flex items-center gap-2.5">
            <ScanText size={16} class="text-[var(--kaptu-accent)]" />
            <div>
              <div class="text-xs font-medium text-[var(--kaptu-text-primary)]">Capture Text</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Native OCR to clipboard</div>
            </div>
          </div>
          {#if config}
            <kbd class="kaptu-mono-nums rounded bg-white/5 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-secondary)]">
              {formatShortcut(config.shortcuts.capture_ocr, modifierStyle)}
            </kbd>
          {/if}
        </button>

        <button
          type="button"
          onclick={() => triggerAction({ type: "pin_clipboard" })}
          class="flex items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-colors hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          <div class="flex items-center gap-2.5">
            <Pin size={16} class="text-[var(--kaptu-accent)]" />
            <div>
              <div class="text-xs font-medium text-[var(--kaptu-text-primary)]">Pin Clipboard</div>
              <div class="text-[11px] text-[var(--kaptu-text-muted)]">Always-on-top float</div>
            </div>
          </div>
          {#if config}
            <kbd class="kaptu-mono-nums rounded bg-white/5 px-1.5 py-0.5 text-[10px] text-[var(--kaptu-text-secondary)]">
              {formatShortcut(config.shortcuts.pin_clipboard, modifierStyle)}
            </kbd>
          {/if}
        </button>
      </div>
    </section>

    <!-- Declarative config.toml Controls -->
    {#if config}
      <section class="flex flex-col gap-3 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex items-center gap-2 text-xs font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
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
            class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/30 px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
          />
        </label>

        <div class="grid grid-cols-3 gap-3 pt-1">
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.auto_copy} class="accent-[var(--kaptu-accent)]" />
            <span>Auto-copy to clipboard</span>
          </label>
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.auto_save} class="accent-[var(--kaptu-accent)]" />
            <span>Auto-save PNG</span>
          </label>
          <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <input type="checkbox" bind:checked={config.general.show_quick_access} class="accent-[var(--kaptu-accent)]" />
            <span>Show Quick Access</span>
          </label>
        </div>

        <div class="flex items-center justify-between border-t border-[var(--kaptu-border-subtle)] pt-3">
          <span class="text-xs text-[var(--kaptu-text-muted)]">
            Default background padding:
            <strong class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">
              {config.background.padding}px
            </strong>
            · Radius:
            <strong class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">
              {config.background.corner_radius}px
            </strong>
          </span>

          <button
            type="button"
            disabled={saving}
            onclick={handleSave}
            class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3 py-1.5 text-xs font-semibold text-slate-950 transition-opacity hover:opacity-90 disabled:opacity-50"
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
    <span class="kaptu-mono-nums">v0.1.0 · Milestone 0</span>
  </footer>
</div>
