<script lang="ts">
  import { onMount } from "svelte";
  import {
    Camera,
    Check,
    Copy,
    FolderOpen,
    Grid3x3,
    Keyboard,
    Pin,
    Save,
    ScanText,
    SlidersHorizontal,
    Terminal,
  } from "@lucide/svelte";
  import Titlebar from "../components/Titlebar.svelte";
  import {
    copyText,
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

  const CLI_COMMANDS: { cmd: string; desc: string }[] = [
    { cmd: "kaptu capture", desc: "All-in-One capture overlay (Area / Window / Fullscreen / Color)" },
    { cmd: "kaptu history", desc: "Open 3×3 Capture Gallery (browse, multi-edit, ZIP, collage)" },
    { cmd: "kaptu area", desc: "Capture custom screen region directly" },
    { cmd: "kaptu window", desc: "Hover-snap and capture a single window" },
    { cmd: "kaptu fullscreen", desc: "Capture active display immediately" },
    { cmd: "kaptu daemon", desc: "Start resident background daemon (recommended at login)" },
  ];

  const MACOS_LINK_CMD = "sudo ln -sf /Applications/Kaptu.app/Contents/MacOS/kaptu /usr/local/bin/kaptu";
  const MACOS_SKHD_SNIPPET = `# ~/.skhdrc (or Raycast Script / macOS Shortcuts App)
cmd + shift - 5 : /Applications/Kaptu.app/Contents/MacOS/kaptu capture
cmd + shift - h : /Applications/Kaptu.app/Contents/MacOS/kaptu history`;

  const HYPRLAND_SNIPPET = `# ~/.config/hypr/bindings.conf (or bindings.lua)
bind = SUPER SHIFT, 5, exec, kaptu capture
bind = SUPER SHIFT, H, exec, kaptu history
bind = SUPER SHIFT, 3, exec, kaptu fullscreen

# ~/.config/hypr/autostart.conf
exec-once = kaptu daemon`;

  const WINDOWS_AHK_SNIPPET = `; AutoHotkey v2 — Global Shortcuts for Kaptu
^+5::Run("kaptu.exe capture")
^+h::Run("kaptu.exe history")
^+3::Run("kaptu.exe fullscreen")`;

  let activeTab = $state<"general" | "shortcuts">("general");
  let guideOs = $state<"macos" | "linux" | "windows">("linux");
  let config = $state<KaptuConfig | null>(null);
  let modifierStyle = $state<ModifierStyle>("ctrl");
  let configPath = $state("~/.config/kaptu/config.toml");
  let statusMessage = $state("Ready");
  let saving = $state(false);
  let copiedKey = $state<string | null>(null);

  onMount(async () => {
    try {
      const [platform, loadedConfig] = await Promise.all([getUiPlatformInfo(), getConfig()]);
      modifierStyle = platform.modifier_style;
      configPath = platform.config_path;
      config = loadedConfig;
      if (platform.modifier_style === "meta") {
        guideOs = "macos";
      } else if (platform.config_path.includes(":\\")) {
        guideOs = "windows";
      } else {
        guideOs = "linux";
      }
    } catch (err) {
      statusMessage = `Failed to initialize: ${String(err)}`;
    }
  });

  async function copySnippet(key: string, text: string) {
    try {
      await copyText(text);
      copiedKey = key;
      statusMessage = `Copied to clipboard`;
      setTimeout(() => {
        if (copiedKey === key) copiedKey = null;
      }, 1400);
    } catch (err) {
      statusMessage = `Copy failed: ${String(err)}`;
    }
  }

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

  <!-- Top Navigation Tabs -->
  <nav class="flex shrink-0 items-center justify-between border-b border-[var(--kaptu-border-subtle)] bg-black/20 px-5 py-2">
    <div class="flex items-center gap-1">
      <button
        type="button"
        onclick={() => (activeTab = "general")}
        class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-3 py-1.5 text-xs font-medium transition-colors {activeTab === 'general'
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <SlidersHorizontal size={13} />
        <span>General</span>
      </button>
      <button
        type="button"
        onclick={() => (activeTab = "shortcuts")}
        class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-3 py-1.5 text-xs font-medium transition-colors {activeTab === 'shortcuts'
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <Keyboard size={13} />
        <span>CLI &amp; Shortcuts</span>
      </button>
    </div>

    <span class="kaptu-mono-nums text-[11px] text-[var(--kaptu-text-muted)]">
      {configPath}
    </span>
  </nav>

  <div class="flex flex-1 flex-col gap-4 overflow-y-auto p-5">
    {#if activeTab === "general"}
      <!-- Quick Actions -->
      <section class="flex flex-col gap-2.5">
        <div class="flex items-center justify-between">
          <h2 class="text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
            Quick Actions
          </h2>
          <button
            type="button"
            onclick={() => (activeTab = "shortcuts")}
            class="flex items-center gap-1 text-[11px] text-[var(--kaptu-accent)] hover:underline"
          >
            <Terminal size={11} />
            <span>How to bind global shortcuts →</span>
          </button>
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

          <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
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
            <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <input type="checkbox" bind:checked={config.general.freeze_screen} class="accent-[var(--kaptu-accent)]" />
              <span>Freeze screen</span>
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

          <!-- Quick Access Pin & Edge Offsets -->
          <div class="grid grid-cols-3 items-center gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Edge Offset X</span>
                <span class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">{config.general.quick_access_margin_x}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="240"
                step="4"
                bind:value={config.general.quick_access_margin_x}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Edge Offset Y</span>
                <span class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">{config.general.quick_access_margin_y}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="240"
                step="4"
                bind:value={config.general.quick_access_margin_y}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>

            <label class="flex cursor-pointer items-center gap-2 pt-3 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.quick_access_always_on_top}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Pin card on top</span>
            </label>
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
    {:else}
      <!-- Tab 2: CLI Commands & Global Shortcut Binding Guide -->
      <section class="flex flex-col gap-2.5 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
            <Terminal size={13} />
            <span>CLI Commands (Single-Instance Fast IPC)</span>
          </div>
          <span class="text-[11px] text-[var(--kaptu-text-muted)]">
            Wakes resident daemon in &lt;2ms
          </span>
        </div>

        <div class="grid grid-cols-1 gap-1.5">
          {#each CLI_COMMANDS as item (item.cmd)}
            <div class="flex items-center justify-between rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/30 px-3 py-2">
              <div class="flex items-center gap-3">
                <code class="kaptu-mono-nums text-xs font-medium text-[var(--kaptu-accent)]">{item.cmd}</code>
                <span class="text-[11px] text-[var(--kaptu-text-secondary)]">{item.desc}</span>
              </div>
              <button
                type="button"
                onclick={() => void copySnippet(item.cmd, item.cmd)}
                class="flex items-center gap-1 rounded px-2 py-1 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                {#if copiedKey === item.cmd}
                  <Check size={12} class="text-[var(--kaptu-success)]" />
                  <span class="text-[var(--kaptu-success)]">Copied</span>
                {:else}
                  <Copy size={12} />
                  <span>Copy</span>
                {/if}
              </button>
            </div>
          {/each}
        </div>
      </section>

      <!-- OS-Specific Global Shortcut Guide -->
      <section class="flex flex-col gap-3 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
            <Keyboard size={13} />
            <span>Global Shortcut Setup Guide</span>
          </div>

          <div class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 p-0.5">
            <button
              type="button"
              onclick={() => (guideOs = "macos")}
              class="rounded-[5px] px-2.5 py-1 text-[11px] font-medium transition-colors {guideOs === 'macos'
                ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
                : 'text-[var(--kaptu-text-secondary)] hover:text-[var(--kaptu-text-primary)]'}"
            >
              macOS
            </button>
            <button
              type="button"
              onclick={() => (guideOs = "linux")}
              class="rounded-[5px] px-2.5 py-1 text-[11px] font-medium transition-colors {guideOs === 'linux'
                ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
                : 'text-[var(--kaptu-text-secondary)] hover:text-[var(--kaptu-text-primary)]'}"
            >
              Omarchy / Hyprland
            </button>
            <button
              type="button"
              onclick={() => (guideOs = "windows")}
              class="rounded-[5px] px-2.5 py-1 text-[11px] font-medium transition-colors {guideOs === 'windows'
                ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
                : 'text-[var(--kaptu-text-secondary)] hover:text-[var(--kaptu-text-primary)]'}"
            >
              Windows
            </button>
          </div>
        </div>

        {#if guideOs === "macos"}
          <div class="flex flex-col gap-2.5 text-xs text-[var(--kaptu-text-secondary)]">
            <p>
              <strong class="text-[var(--kaptu-text-primary)]">Option A — Built-in macOS Shortcuts App (No third-party tools):</strong>
              Open <em>Shortcuts.app</em> → New Shortcut → add <strong>Run Shell Script</strong> with
              <code class="kaptu-mono-nums text-[var(--kaptu-accent)]">/Applications/Kaptu.app/Contents/MacOS/kaptu capture</code>
              → click <strong>Details (ⓘ)</strong> → <strong>Add Keyboard Shortcut</strong> (e.g. <span class="kaptu-kbd">⌘⇧5</span>).
            </p>

            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Optional: Expose `kaptu` CLI in Terminal</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("mac-link", MACOS_LINK_CMD)}
                  class="flex items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "mac-link" ? "Copied!" : "Copy"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{MACOS_LINK_CMD}</pre>
            </div>

            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Option B — skhd / Raycast / Karabiner</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("mac-skhd", MACOS_SKHD_SNIPPET)}
                  class="flex items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "mac-skhd" ? "Copied!" : "Copy"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{MACOS_SKHD_SNIPPET}</pre>
            </div>

            <p class="text-[11px] text-[var(--kaptu-text-muted)]">
              Tip: Enable <strong>System Settings → Privacy &amp; Security → Screen Recording → Kaptu</strong> so captures show desktop windows. Built-in native global shortcuts arrive in Milestone 5.
            </p>
          </div>
        {:else if guideOs === "linux"}
          <div class="flex flex-col gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <p>
              On Omarchy / Hyprland, bind Kaptu CLI commands directly in your compositor config for zero-latency Wayland triggers:
            </p>
            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Hyprland Keybindings &amp; Autostart</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("hypr", HYPRLAND_SNIPPET)}
                  class="flex items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "hypr" ? "Copied!" : "Copy"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{HYPRLAND_SNIPPET}</pre>
            </div>
          </div>
        {:else}
          <div class="flex flex-col gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <p>
              Bind Kaptu CLI triggers via AutoHotkey v2, Windows Shortcut keys, or PowerToys Keyboard Manager:
            </p>
            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>AutoHotkey v2 Snippet</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("win-ahk", WINDOWS_AHK_SNIPPET)}
                  class="flex items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "win-ahk" ? "Copied!" : "Copy"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{WINDOWS_AHK_SNIPPET}</pre>
            </div>
          </div>
        {/if}
      </section>
    {/if}
  </div>

  <footer class="flex h-8 shrink-0 items-center justify-between border-t border-[var(--kaptu-border-subtle)] px-4 text-[11px] text-[var(--kaptu-text-muted)]">
    <span>{statusMessage}</span>
    <span class="kaptu-mono-nums">v0.1.0</span>
  </footer>
</div>
