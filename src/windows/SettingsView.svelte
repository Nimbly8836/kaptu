<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import {
    AlertTriangle,
    Camera,
    Check,
    Copy,
    Download,
    ExternalLink,
    FolderOpen,
    Grid3x3,
    Keyboard,
    Pin,
    RefreshCw,
    RotateCcw,
    ScanText,
    Shield,
    SlidersHorizontal,
    Terminal,
    X,
  } from "@lucide/svelte";
  import Titlebar from "../components/Titlebar.svelte";
  import {
    checkForUpdates,
    copyText,
    dispatchAction,
    formatShortcut,
    getConfig,
    getShortcutStatuses,
    getSystemPermissions,
    getUiPlatformInfo,
    installAppUpdate,
    openExternalUrl,
    quickAccessPreviewPlacement,
    requestSystemPermission,
    saveConfig,
    setGlobalShortcutsPaused,
  } from "../lib/ipc";
  import type {
    Action,
    KaptuConfig,
    ModifierStyle,
    ScreenCorner,
    ShortcutBindingStatus,
    ShortcutConfig,
    SystemPermissionKind,
    SystemPermissions,
    UpdateCheckResult,
  } from "../lib/types";

  type ShortcutField = Exclude<keyof ShortcutConfig, "enabled">;

  const CORNERS: { value: ScreenCorner; label: string }[] = [
    { value: "top_left", label: "↖ Top Left" },
    { value: "top_right", label: "↗ Top Right" },
    { value: "bottom_left", label: "↙ Bottom Left" },
    { value: "bottom_right", label: "↘ Bottom Right" },
  ];

  const DELAYS = [0, 3, 5] as const;
  const DISMISS_OPTS = [
    { value: 0, label: "Manual" },
    { value: 5, label: "5s" },
    { value: 10, label: "10s" },
    { value: 20, label: "20s" },
  ] as const;

  const IDLE_REAP_OPTS = [
    { value: 0, label: "Always Warm" },
    { value: 60, label: "1m" },
    { value: 300, label: "5m" },
    { value: 900, label: "15m" },
  ] as const;

  const SHORTCUT_SLOTS: { key: ShortcutField; label: string; desc: string }[] = [
    { key: "capture_all_in_one", label: "All-in-One Capture", desc: "Area · Window · Screen · Scroll · Record" },
    { key: "open_history", label: "3×3 Capture Gallery", desc: "Toggle recent screenshots & collage/ZIP tools" },
    { key: "capture_ocr", label: "Extract Text (OCR)", desc: "Select region and copy text to clipboard" },
    { key: "pin_clipboard", label: "Pin Clipboard", desc: "Float clipboard image on top of desktop" },
    { key: "capture_area", label: "Capture Area", desc: "Start directly in area selection mode" },
    { key: "capture_window", label: "Capture Window", desc: "Start directly in window auto-snap mode" },
    { key: "capture_fullscreen", label: "Capture Fullscreen", desc: "Snap active display immediately" },
    { key: "capture_scrolling", label: "Scrolling Capture", desc: "Start interactive long scrolling capture" },
    { key: "capture_record", label: "Screen Recording", desc: "Start MP4 / GIF recording selection" },
  ];

  const DEFAULT_SHORTCUTS: ShortcutConfig = {
    enabled: true,
    capture_all_in_one: "Alt+Shift+S",
    capture_area: "",
    capture_window: "",
    capture_fullscreen: "",
    capture_scrolling: "",
    capture_record: "",
    capture_ocr: "",
    open_history: "Alt+Shift+H",
    pin_clipboard: "",
  };

  const CLI_COMMANDS: { cmd: string; desc: string }[] = [
    { cmd: "kaptu capture", desc: "All-in-One capture overlay (Area / Window / Fullscreen / Color)" },
    { cmd: "kaptu history", desc: "Open 3×3 Capture Gallery (browse, multi-edit, ZIP, collage)" },
    { cmd: "kaptu scroll", desc: "Start interactive scrolling long capture" },
    { cmd: "kaptu record", desc: "Start screen recording (MP4 / GIF + keystroke HUD)" },
    { cmd: "kaptu ocr", desc: "Capture region and extract text to clipboard" },
    { cmd: "kaptu area", desc: "Capture custom screen region directly" },
    { cmd: "kaptu window", desc: "Hover-snap and capture a single window" },
    { cmd: "kaptu fullscreen", desc: "Capture active display immediately" },
    { cmd: "kaptu daemon", desc: "Start resident background daemon (recommended at login)" },
    { cmd: "kaptu update", desc: "Update Kaptu to the latest version and restart daemon" },
  ];

  const MACOS_LINK_CMD = "sudo ln -sf /Applications/Kaptu.app/Contents/MacOS/kaptu /usr/local/bin/kaptu";
  const MACOS_SKHD_SNIPPET = `# Optional: ~/.skhdrc (or Raycast Script / macOS Shortcuts App)
alt + shift - s : /Applications/Kaptu.app/Contents/MacOS/kaptu capture
alt + shift - h : /Applications/Kaptu.app/Contents/MacOS/kaptu history`;

  const HYPRLAND_SNIPPET = `-- ~/.config/hypr/bindings.lua
o.bind("ALT + SHIFT + S", "Kaptu Capture", "kaptu capture")
o.bind("ALT + SHIFT + H", "Kaptu Gallery", "kaptu history")

-- Optional additional triggers (uncomment as needed):
-- o.bind("ALT + SHIFT + O", "Kaptu OCR", "kaptu ocr")
-- o.bind("ALT + SHIFT + R", "Kaptu Record", "kaptu record")
-- o.bind("ALT + SHIFT + P", "Kaptu Pin", "kaptu pin")

-- ~/.config/hypr/autostart.lua
o.launch_on_start("kaptu daemon")`;

  const WINDOWS_AHK_SNIPPET = `; Optional: AutoHotkey v2 — External Triggers for Kaptu
!+s::Run("kaptu.exe capture")
!+h::Run("kaptu.exe history")`;

  let activeTab = $state<"general" | "shortcuts">("general");
  let guideOs = $state<"macos" | "linux" | "windows">("linux");
  let modifierStyle = $state<ModifierStyle>("ctrl");
  let supportsGlobalShortcuts = $state(false);
  let appVersion = $state("0.2.5");
  let config = $state<KaptuConfig | null>(null);
  let configPath = $state("~/.config/kaptu/config.toml");
  let statusMessage = $state("Auto-saved");
  let saving = $state(false);
  let autoSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let copiedKey = $state<string | null>(null);
  let shortcutStatuses = $state<Record<string, ShortcutBindingStatus>>({});
  let recordingKey = $state<ShortcutField | null>(null);
  let updateChecking = $state(false);
  let updateInstalling = $state(false);
  let updateInfo = $state<UpdateCheckResult | null>(null);
  let updateError = $state<string | null>(null);
  let permissions = $state<SystemPermissions | null>(null);

  const PERMISSION_ITEMS: { key: SystemPermissionKind; label: string; desc: string }[] = [
    {
      key: "screen_recording",
      label: "Screen Recording",
      desc: "Required for screenshots, scrolling capture, and screen recording",
    },
    {
      key: "input_monitoring",
      label: "Input Monitoring",
      desc: "Required for live keystroke & mouse-click HUD during recording",
    },
    {
      key: "accessibility",
      label: "Accessibility",
      desc: "Recommended for global shortcuts & fallback input capture",
    },
  ];

  async function refreshPermissions() {
    try {
      permissions = await getSystemPermissions();
    } catch {
      // Ignore outside desktop runtime
    }
  }

  async function handleRequestPermission(kind: SystemPermissionKind) {
    try {
      permissions = await requestSystemPermission(kind);
      statusMessage = "Opened macOS Privacy & Security settings — reopen Kaptu if prompted";
    } catch (err) {
      statusMessage = `Permission request failed: ${String(err)}`;
    }
  }

  function indexStatuses(list: ShortcutBindingStatus[]): Record<string, ShortcutBindingStatus> {
    const map: Record<string, ShortcutBindingStatus> = {};
    for (const item of list) {
      map[item.key] = item;
    }
    return map;
  }

  function activeBadgeFor(key: ShortcutField): string | null {
    if (!supportsGlobalShortcuts || !config?.shortcuts.enabled) return null;
    const status = shortcutStatuses[key];
    if (!status?.active || !status.shortcut) return null;
    return formatShortcut(status.shortcut, modifierStyle);
  }

  async function refreshShortcutStatuses() {
    if (!supportsGlobalShortcuts) return;
    try {
      const list = await getShortcutStatuses();
      shortcutStatuses = indexStatuses(list);
    } catch {
      // Ignore in browser preview mode
    }
  }

  onMount(() => {
    const onFocus = () => {
      if (permissions?.supported) {
        void refreshPermissions();
      }
    };
    window.addEventListener("focus", onFocus);

    void (async () => {
      try {
        const [platform, loadedConfig, perms] = await Promise.all([
          getUiPlatformInfo(),
          getConfig(),
          getSystemPermissions(),
        ]);
        configPath = platform.config_path;
        modifierStyle = platform.modifier_style;
        supportsGlobalShortcuts = platform.supports_global_shortcuts;
        appVersion = platform.app_version;
        config = loadedConfig;
        permissions = perms;
        if (platform.modifier_style === "meta") {
          guideOs = "macos";
        } else if (platform.config_path.includes(":\\")) {
          guideOs = "windows";
        } else {
          guideOs = "linux";
        }
        await refreshShortcutStatuses();
      } catch (err) {
        statusMessage = `Failed to initialize: ${String(err)}`;
      }
    })();

    return () => {
      window.removeEventListener("focus", onFocus);
    };
  });

  onDestroy(() => {
    if (autoSaveTimer) clearTimeout(autoSaveTimer);
    if (recordingKey !== null) {
      void setGlobalShortcutsPaused(false);
    }
  });

  function scheduleAutoSave(delayMs = 350) {
    if (autoSaveTimer) clearTimeout(autoSaveTimer);
    autoSaveTimer = setTimeout(() => {
      autoSaveTimer = null;
      void handleSave();
    }, delayMs);
  }

  async function copySnippet(key: string, text: string) {
    try {
      await copyText(text);
      copiedKey = key;
      statusMessage = "Copied to clipboard";
      setTimeout(() => {
        if (copiedKey === key) copiedKey = null;
      }, 1400);
    } catch (err) {
      statusMessage = `Copy failed: ${String(err)}`;
    }
  }

  async function handleSave() {
    if (!config) return;
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    saving = true;
    try {
      await saveConfig(config);
      await refreshShortcutStatuses();
      statusMessage = "Auto-saved";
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

  async function startRecordingShortcut(key: ShortcutField) {
    if (recordingKey === key) {
      await cancelRecordingShortcut();
      return;
    }
    recordingKey = key;
    statusMessage = "Press a shortcut combination (Esc to cancel, Backspace to clear)…";
    await setGlobalShortcutsPaused(true);
  }

  async function cancelRecordingShortcut() {
    if (recordingKey === null) return;
    recordingKey = null;
    await setGlobalShortcutsPaused(false);
    await refreshShortcutStatuses();
    statusMessage = "Shortcut recording cancelled";
  }

  function eventCodeToKeyToken(code: string): string | null {
    if (/^Key[A-Z]$/.test(code)) return code.slice(3);
    if (/^Digit[0-9]$/.test(code)) return code.slice(5);
    if (/^F([1-9]|1[0-9]|2[0-4])$/.test(code)) return code;
    switch (code) {
      case "Space":
      case "Enter":
      case "Tab":
      case "Home":
      case "End":
      case "PageUp":
      case "PageDown":
      case "Insert":
      case "PrintScreen":
      case "ArrowUp":
      case "ArrowDown":
      case "ArrowLeft":
      case "ArrowRight":
        return code;
      case "Backquote":
        return "`";
      case "Minus":
        return "-";
      case "Equal":
        return "=";
      case "BracketLeft":
        return "[";
      case "BracketRight":
        return "]";
      case "Backslash":
        return "\\";
      case "Semicolon":
        return ";";
      case "Quote":
        return "'";
      case "Comma":
        return ",";
      case "Period":
        return ".";
      case "Slash":
        return "/";
      default:
        return null;
    }
  }

  async function handleRecorderKeyDown(event: KeyboardEvent) {
    if (recordingKey === null || !config) return;
    event.preventDefault();
    event.stopPropagation();

    if (
      event.key === "Control" ||
      event.key === "Shift" ||
      event.key === "Alt" ||
      event.key === "Meta"
    ) {
      return;
    }

    const hasMods = event.ctrlKey || event.altKey || event.shiftKey || event.metaKey;
    if (event.code === "Escape" && !hasMods) {
      await cancelRecordingShortcut();
      return;
    }

    const targetKey = recordingKey;
    if ((event.code === "Backspace" || event.code === "Delete") && !hasMods) {
      config.shortcuts[targetKey] = "";
      recordingKey = null;
      await setGlobalShortcutsPaused(false);
      await handleSave();
      return;
    }

    const primary = eventCodeToKeyToken(event.code);
    if (!primary) {
      statusMessage = `Unsupported key: ${event.code}`;
      return;
    }

    const isStandaloneOk = primary === "PrintScreen" || /^F([1-9]|1[0-9]|2[0-4])$/.test(primary);
    if (!hasMods && !isStandaloneOk) {
      statusMessage = "Include at least one modifier key (Ctrl / Alt / Shift / Cmd)";
      return;
    }

    const parts: string[] = [];
    if (event.ctrlKey) parts.push("Ctrl");
    if (event.altKey) parts.push("Alt");
    if (event.shiftKey) parts.push("Shift");
    if (event.metaKey) parts.push(modifierStyle === "meta" ? "Cmd" : "Super");
    parts.push(primary);

    config.shortcuts[targetKey] = parts.join("+");
    recordingKey = null;
    await setGlobalShortcutsPaused(false);
    await handleSave();
  }

  async function clearShortcut(key: ShortcutField) {
    if (!config) return;
    if (recordingKey === key) {
      recordingKey = null;
      await setGlobalShortcutsPaused(false);
    }
    config.shortcuts[key] = "";
    await handleSave();
  }

  async function resetDefaultShortcuts() {
    if (!config) return;
    if (recordingKey !== null) {
      recordingKey = null;
      await setGlobalShortcutsPaused(false);
    }
    config.shortcuts = { ...DEFAULT_SHORTCUTS };
    await handleSave();
  }

  async function handleCheckUpdates() {
    if (updateChecking) return;
    updateChecking = true;
    updateError = null;
    statusMessage = "Checking GitHub Releases for updates…";
    try {
      const info = await checkForUpdates();
      updateInfo = info;
      statusMessage = info.update_available
        ? `Update available: v${info.latest_version} (current v${info.current_version})`
        : `Kaptu v${info.current_version} is up to date`;
    } catch (err) {
      updateError = String(err);
      statusMessage = `Update check failed: ${String(err)}`;
    } finally {
      updateChecking = false;
    }
  }

  async function handleInstallUpdate() {
    if (updateInstalling) return;
    updateInstalling = true;
    updateError = null;
    statusMessage =
      guideOs === "linux"
        ? "Opening terminal to run `kaptu update`…"
        : "Downloading update installer…";
    try {
      const res = await installAppUpdate({
        downloadUrl: updateInfo?.download_url ?? null,
        assetName: updateInfo?.asset_name ?? null,
        releaseUrl: updateInfo?.release_url ?? null,
      });
      statusMessage = res.message;
    } catch (err) {
      updateError = String(err);
      statusMessage = `Update failed: ${String(err)}`;
    } finally {
      updateInstalling = false;
    }
  }
</script>

<svelte:window onkeydown={handleRecorderKeyDown} />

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
        <span>{supportsGlobalShortcuts ? "Shortcuts & CLI" : "CLI & Shortcuts"}</span>
      </button>
    </div>

    <span class="kaptu-mono-nums kaptu-selectable text-[11px] text-[var(--kaptu-text-muted)]">
      {configPath}
    </span>
  </nav>

  <div class="flex flex-1 flex-col gap-4 overflow-y-auto p-5">
    {#if activeTab === "general"}
      {#if permissions?.supported}
        {@const allGranted =
          permissions.screen_recording &&
          permissions.input_monitoring &&
          permissions.accessibility}
        {#if allGranted}
          <div
            class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-md)] border border-emerald-400/20 bg-emerald-500/[0.06] px-3.5 py-2 text-xs"
          >
            <div class="flex items-center gap-2 text-emerald-300">
              <Shield size={13} />
              <span>macOS Permissions granted (Screen Recording · Input Monitoring · Accessibility)</span>
            </div>
            <button
              type="button"
              onclick={() => void refreshPermissions()}
              title="Re-check macOS permissions"
              class="flex h-6 w-6 items-center justify-center rounded text-[var(--kaptu-text-muted)] transition-colors hover:bg-white/10 hover:text-[var(--kaptu-text-primary)]"
            >
              <RefreshCw size={11} />
            </button>
          </div>
        {:else}
          <section
            class="flex flex-col gap-2.5 rounded-[var(--kaptu-radius-md)] border border-amber-400/30 bg-amber-500/[0.07] p-3.5"
          >
            <div class="flex items-center justify-between gap-2">
              <div class="flex items-center gap-2 text-xs font-semibold text-amber-200">
                <AlertTriangle size={14} class="text-amber-400" />
                <span>macOS Permissions Required</span>
              </div>
              <button
                type="button"
                onclick={() => void refreshPermissions()}
                class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-white/10 bg-black/25 px-2 py-1 text-[11px] text-[var(--kaptu-text-secondary)] transition-colors hover:text-[var(--kaptu-text-primary)]"
              >
                <RefreshCw size={11} />
                <span>Refresh</span>
              </button>
            </div>

            <div class="flex flex-col divide-y divide-white/[0.06]">
              {#each PERMISSION_ITEMS as item (item.key)}
                {@const granted = permissions[item.key]}
                <div class="flex items-center justify-between gap-3 py-2 first:pt-0.5 last:pb-0.5">
                  <div class="min-w-0">
                    <div class="flex items-center gap-2 text-xs font-medium text-[var(--kaptu-text-primary)]">
                      <span>{item.label}</span>
                      {#if granted}
                        <span class="inline-flex items-center gap-0.5 rounded-full bg-emerald-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-emerald-300">
                          <Check size={10} /> Granted
                        </span>
                      {:else}
                        <span class="rounded-full bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300">
                          Not Granted
                        </span>
                      {/if}
                    </div>
                    <div class="text-[11px] text-[var(--kaptu-text-muted)]">{item.desc}</div>
                  </div>
                  {#if !granted}
                    <button
                      type="button"
                      onclick={() => void handleRequestPermission(item.key)}
                      class="shrink-0 rounded-[var(--kaptu-radius-sm)] border border-amber-400/35 bg-amber-500/20 px-2.5 py-1 text-[11px] font-semibold text-amber-100 transition-colors hover:bg-amber-500/30"
                    >
                      Grant…
                    </button>
                  {/if}
                </div>
              {/each}
            </div>

            <p class="text-[11px] text-[var(--kaptu-text-muted)]">
              After enabling Screen Recording or Input Monitoring in System Settings, macOS may require quitting and reopening Kaptu for the change to take effect.
            </p>
          </section>
        {/if}
      {/if}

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
            {#if supportsGlobalShortcuts}
              <Keyboard size={11} />
              <span>Customize global shortcuts →</span>
            {:else}
              <Terminal size={11} />
              <span>How to bind global shortcuts →</span>
            {/if}
          </button>
        </div>

        <div class="grid grid-cols-2 gap-2.5">
          <button
            type="button"
            onclick={() => triggerAction({ type: "capture_all_in_one" })}
            class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
          >
            <div class="flex min-w-0 items-center gap-3">
              <div
                class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
              >
                <Camera size={16} />
              </div>
              <div class="min-w-0">
                <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">All-in-One Capture</div>
                <div class="text-[11px] text-[var(--kaptu-text-muted)]">Area · Window · Screen · Color</div>
              </div>
            </div>
            {#if activeBadgeFor("capture_all_in_one")}
              <span class="kaptu-kbd shrink-0">{activeBadgeFor("capture_all_in_one")}</span>
            {/if}
          </button>

          <button
            type="button"
            onclick={() => triggerAction({ type: "open_history" })}
            class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
          >
            <div class="flex min-w-0 items-center gap-3">
              <div
                class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]"
              >
                <Grid3x3 size={16} />
              </div>
              <div class="min-w-0">
                <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Capture Gallery (3×3)</div>
                <div class="text-[11px] text-[var(--kaptu-text-muted)]">Browse · Multi-Edit · ZIP · Collage</div>
              </div>
            </div>
            {#if activeBadgeFor("open_history")}
              <span class="kaptu-kbd shrink-0">{activeBadgeFor("open_history")}</span>
            {/if}
          </button>

          <button
            type="button"
            onclick={() => triggerAction({ type: "capture_ocr" })}
            class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
          >
            <div class="flex min-w-0 items-center gap-3">
              <div
                class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] bg-white/[0.05] text-[var(--kaptu-text-secondary)]"
              >
                <ScanText size={16} />
              </div>
              <div class="min-w-0">
                <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Capture Text (OCR)</div>
                <div class="text-[11px] text-[var(--kaptu-text-muted)]">Extract text to clipboard</div>
              </div>
            </div>
            {#if activeBadgeFor("capture_ocr")}
              <span class="kaptu-kbd shrink-0">{activeBadgeFor("capture_ocr")}</span>
            {/if}
          </button>

          <button
            type="button"
            onclick={() => triggerAction({ type: "pin_clipboard" })}
            class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] px-3.5 py-3 text-left transition-all hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.98]"
          >
            <div class="flex min-w-0 items-center gap-3">
              <div
                class="flex h-8 w-8 shrink-0 items-center justify-center rounded-[8px] bg-white/[0.05] text-[var(--kaptu-text-secondary)]"
              >
                <Pin size={16} />
              </div>
              <div class="min-w-0">
                <div class="text-xs font-semibold text-[var(--kaptu-text-primary)]">Pin Clipboard</div>
                <div class="text-[11px] text-[var(--kaptu-text-muted)]">Float image on top of desktop</div>
              </div>
            </div>
            {#if activeBadgeFor("pin_clipboard")}
              <span class="kaptu-kbd shrink-0">{activeBadgeFor("pin_clipboard")}</span>
            {/if}
          </button>
        </div>
      </section>

      <!-- Declarative config.toml Controls (auto-saves immediately on every change) -->
      {#if config}
        <section class="flex flex-col gap-4 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
              <SlidersHorizontal size={13} />
              <span>General Preferences</span>
            </div>
            <span class="flex items-center gap-1 text-[11px] {saving ? 'text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-muted)]'}">
              <Check size={11} class={saving ? "opacity-60" : "text-[var(--kaptu-success)]"} />
              <span>{saving ? "Saving…" : "Auto-saved"}</span>
            </span>
          </div>

          <label class="flex flex-col gap-1.5 text-xs">
            <span class="flex items-center gap-1.5 text-[var(--kaptu-text-secondary)]">
              <FolderOpen size={13} />
              Output Directory
            </span>
            <input
              type="text"
              bind:value={config.general.save_dir}
              oninput={() => scheduleAutoSave(450)}
              onblur={() => void handleSave()}
              class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 px-3 py-2 text-xs text-[var(--kaptu-text-primary)] outline-none transition-colors focus:border-[var(--kaptu-border-accent)]"
            />
          </label>

          <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
            <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.auto_copy}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Auto-copy PNG</span>
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.auto_save}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Auto-save PNG</span>
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.show_quick_access}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Quick Access card</span>
            </label>
            <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.freeze_screen}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Freeze screen</span>
            </label>
          </div>

          <div class="grid grid-cols-3 gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <div class="flex flex-col gap-1.5">
              <span class="text-[11px] text-[var(--kaptu-text-muted)]">Quick Access Corner</span>
              <div class="grid grid-cols-2 gap-1">
                {#each CORNERS as opt (opt.value)}
                  <button
                    type="button"
                    onclick={() => {
                      if (!config) return;
                      config.general.quick_access_corner = opt.value;
                      void handleSave().then(() => quickAccessPreviewPlacement());
                    }}
                    class="rounded-[var(--kaptu-radius-sm)] border px-2 py-1 text-[11px] transition-colors {config.general.quick_access_corner === opt.value
                      ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                      : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                  >
                    {opt.label}
                  </button>
                {/each}
              </div>
            </div>

            <div class="flex flex-col gap-1.5">
              <span class="text-[11px] text-[var(--kaptu-text-muted)]">Default Self-Timer</span>
              <div class="flex gap-1">
                {#each DELAYS as sec (sec)}
                  <button
                    type="button"
                    onclick={() => {
                      if (!config) return;
                      config.general.capture_delay_secs = sec;
                      void handleSave();
                    }}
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
                    onclick={() => {
                      if (!config) return;
                      config.general.quick_access_auto_dismiss_secs = opt.value;
                      void handleSave();
                    }}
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

          <!-- Quick Access Edge Margin (Live-Gliding Preview) & Always-on-Top -->
          <div class="grid grid-cols-3 items-center gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Edge Margin X</span>
                <span class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">{config.general.quick_access_margin_x}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="320"
                step="2"
                bind:value={config.general.quick_access_margin_x}
                onpointerdown={() => void quickAccessPreviewPlacement()}
                oninput={() => scheduleAutoSave(80)}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Edge Margin Y</span>
                <span class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">{config.general.quick_access_margin_y}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="320"
                step="2"
                bind:value={config.general.quick_access_margin_y}
                onpointerdown={() => void quickAccessPreviewPlacement()}
                oninput={() => scheduleAutoSave(80)}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>

            <div class="flex flex-col gap-1.5 pt-1">
              <label class="flex cursor-pointer items-center gap-2 text-xs text-[var(--kaptu-text-secondary)]">
                <input
                  type="checkbox"
                  bind:checked={config.general.quick_access_always_on_top}
                  onchange={() => void handleSave()}
                  class="accent-[var(--kaptu-accent)]"
                />
                <span>Pin card on top</span>
              </label>
              <button
                type="button"
                onclick={() => void quickAccessPreviewPlacement()}
                class="self-start text-[11px] text-[var(--kaptu-accent)] hover:underline"
              >
                Preview corner position
              </button>
            </div>
          </div>

          <!-- Recording Keystroke & Cursor HUD Preferences -->
          <div class="grid grid-cols-2 items-center gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <div class="flex flex-col gap-1.5">
              <span class="text-[11px] text-[var(--kaptu-text-muted)]">Recording Keystroke HUD</span>
              <div class="grid grid-cols-2 gap-1">
                <button
                  type="button"
                  onclick={() => {
                    if (!config) return;
                    config.general.recording_keystroke_mode = "shortcuts_only";
                    void handleSave();
                  }}
                  class="rounded-[var(--kaptu-radius-sm)] border px-2 py-1 text-[11px] transition-colors {config.general.recording_keystroke_mode === 'shortcuts_only'
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  Shortcuts Only
                </button>
                <button
                  type="button"
                  onclick={() => {
                    if (!config) return;
                    config.general.recording_keystroke_mode = "all_keys";
                    void handleSave();
                  }}
                  class="rounded-[var(--kaptu-radius-sm)] border px-2 py-1 text-[11px] transition-colors {config.general.recording_keystroke_mode === 'all_keys'
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  All Keys
                </button>
              </div>
            </div>

            <label class="flex cursor-pointer items-center gap-2 pt-4 text-xs text-[var(--kaptu-text-secondary)]">
              <input
                type="checkbox"
                bind:checked={config.general.recording_cursor_halo}
                onchange={() => void handleSave()}
                class="accent-[var(--kaptu-accent)]"
              />
              <span>Cursor spotlight halo &amp; motion trail</span>
            </label>
          </div>

          <!-- Idle Overlay Auto-Reap (Low-Memory Daemon Mode) -->
          <div class="flex items-center justify-between gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <div class="flex flex-col gap-0.5">
              <span class="text-[11px] text-[var(--kaptu-text-muted)]">Overlay Idle Memory Release</span>
              <span class="text-[11px] text-[var(--kaptu-text-secondary)]">
                Reclaim WebKit memory when idle; cold trigger plays a 0ms native fade-in curtain.
              </span>
            </div>
            <div class="flex shrink-0 gap-1">
              {#each IDLE_REAP_OPTS as opt (opt.value)}
                <button
                  type="button"
                  onclick={() => {
                    if (!config) return;
                    config.general.overlay_idle_reap_secs = opt.value;
                    void handleSave();
                  }}
                  class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border px-2 py-1 text-[11px] transition-colors {config.general.overlay_idle_reap_secs === opt.value
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  {opt.label}
                </button>
              {/each}
            </div>
          </div>

          <!-- OCR Engine Preferences (Built-in OS OCR vs Custom HTTP OCR API) -->
          <div class="flex flex-col gap-2.5 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <div class="flex items-center justify-between gap-3">
              <div class="flex flex-col gap-0.5">
                <span class="text-[11px] text-[var(--kaptu-text-muted)]">OCR Engine (Capture Text &amp; Editor Live Text)</span>
                <span class="text-[11px] text-[var(--kaptu-text-secondary)]">
                  Auto uses Apple Vision / Windows OCR / local Tesseract; or point to a PaddleOCR HTTP endpoint.
                </span>
              </div>
              <div class="grid shrink-0 grid-cols-2 gap-1">
                <button
                  type="button"
                  onclick={() => {
                    if (!config) return;
                    config.ocr.engine = "auto";
                    void handleSave();
                  }}
                  class="rounded-[var(--kaptu-radius-sm)] border px-2.5 py-1 text-[11px] transition-colors {config.ocr.engine === 'auto'
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  Built-in (Auto)
                </button>
                <button
                  type="button"
                  onclick={() => {
                    if (!config) return;
                    config.ocr.engine = "http_api";
                    void handleSave();
                  }}
                  class="rounded-[var(--kaptu-radius-sm)] border px-2.5 py-1 text-[11px] transition-colors {config.ocr.engine === 'http_api'
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  HTTP API
                </button>
              </div>
            </div>

            {#if config.ocr.engine === "http_api"}
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <label class="flex flex-col gap-1 text-[11px] text-[var(--kaptu-text-muted)]">
                  <span>OCR Endpoint URL</span>
                  <input
                    type="url"
                    placeholder="http://127.0.0.1:8008/ocr"
                    bind:value={config.ocr.api_url}
                    oninput={() => scheduleAutoSave(450)}
                    onblur={() => void handleSave()}
                    class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
                  />
                </label>
                <label class="flex flex-col gap-1 text-[11px] text-[var(--kaptu-text-muted)]">
                  <span>API Key (optional)</span>
                  <input
                    type="password"
                    placeholder="Bearer / X-API-Key"
                    bind:value={config.ocr.api_key}
                    oninput={() => scheduleAutoSave(450)}
                    onblur={() => void handleSave()}
                    class="kaptu-mono-nums rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/35 px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] outline-none focus:border-[var(--kaptu-border-accent)]"
                  />
                </label>
              </div>
            {/if}
          </div>
        </section>
      {/if}

      <!-- Software Updates -->
      <section class="flex flex-col gap-2.5 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div class="flex flex-col gap-0.5">
            <div class="flex items-center gap-2">
              <span class="text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
                Software Updates
              </span>
              <span class="kaptu-mono-nums rounded-full border border-[var(--kaptu-border-subtle)] bg-black/30 px-2 py-0.5 text-[10.5px] text-[var(--kaptu-text-secondary)]">
                v{appVersion}
              </span>
              {#if updateInfo?.update_available}
                <span class="kaptu-mono-nums rounded-full border border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--kaptu-accent)]">
                  v{updateInfo.latest_version} available
                </span>
              {:else if updateInfo && !updateError}
                <span class="rounded-full border border-emerald-500/30 bg-emerald-500/15 px-2 py-0.5 text-[10.5px] font-medium text-emerald-300">
                  Up to date
                </span>
              {/if}
            </div>
            <p class="text-[11px] text-[var(--kaptu-text-muted)]">
              {#if updateError}
                <span class="text-amber-300/90">{updateError}</span>
              {:else if updateInfo?.update_available}
                {guideOs === "linux"
                  ? "Click Update Now to launch `kaptu update` in your terminal."
                  : `Ready to download ${updateInfo.asset_name ?? `v${updateInfo.latest_version}`} and launch installer.`}
              {:else}
                Check GitHub Releases for newer builds across Linux, macOS &amp; Windows.
              {/if}
            </p>
          </div>

          <div class="flex items-center gap-2">
            <button
              type="button"
              disabled={updateChecking || updateInstalling}
              onclick={() => void handleCheckUpdates()}
              class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/30 px-3 py-1.5 text-xs font-medium text-[var(--kaptu-text-primary)] transition-colors hover:border-[var(--kaptu-border-accent)] hover:bg-[var(--kaptu-surface-hover)] disabled:opacity-50"
            >
              <RefreshCw size={12} class={updateChecking ? "animate-spin" : ""} />
              <span>{updateChecking ? "Checking…" : "Check for Updates"}</span>
            </button>

            {#if updateInfo?.update_available || guideOs === "linux"}
              <button
                type="button"
                disabled={updateChecking || updateInstalling}
                onclick={() => void handleInstallUpdate()}
                class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] px-3 py-1.5 text-xs font-semibold transition-all active:scale-[0.97] disabled:opacity-50 {updateInfo?.update_available
                  ? 'bg-[var(--kaptu-accent)] text-slate-950 shadow-[var(--kaptu-accent-glow)] hover:opacity-90'
                  : 'border border-[var(--kaptu-border-subtle)] bg-white/[0.06] text-[var(--kaptu-text-primary)] hover:bg-white/[0.12]'}"
              >
                <Download size={12} />
                <span>{updateInstalling ? "Updating…" : "Update Now"}</span>
              </button>
            {/if}

            {#if updateInfo?.release_url}
              <button
                type="button"
                title="Open GitHub Release page"
                onclick={() => updateInfo && void openExternalUrl(updateInfo.release_url)}
                class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                <ExternalLink size={12} />
              </button>
            {/if}
          </div>
        </div>
      </section>
    {:else}
      <!-- Tab 2: Built-in Native Global Shortcuts (macOS & Windows only) -->
      {#if supportsGlobalShortcuts && config}
        <section class="flex flex-col gap-3 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
              <Keyboard size={13} />
              <span>Built-in Global Shortcuts</span>
            </div>

            <div class="flex items-center gap-3">
              <label class="flex cursor-pointer items-center gap-1.5 text-xs text-[var(--kaptu-text-secondary)]">
                <input
                  type="checkbox"
                  checked={config.shortcuts.enabled}
                  onchange={(e) => {
                    if (!config) return;
                    config.shortcuts.enabled = (e.currentTarget as HTMLInputElement).checked;
                    void handleSave();
                  }}
                  class="accent-[var(--kaptu-accent)]"
                />
                <span>Enabled</span>
              </label>

              <button
                type="button"
                onclick={() => void resetDefaultShortcuts()}
                class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/25 px-2.5 py-1 text-[11px] text-[var(--kaptu-text-secondary)] transition-colors hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
              >
                <RotateCcw size={11} />
                <span>Reset Defaults</span>
              </button>
            </div>
          </div>

          <p class="text-[11px] text-[var(--kaptu-text-muted)]">
            Click any shortcut field and press a key combination to rebind immediately. Saved to
            <code class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">[shortcuts]</code> in
            <code class="kaptu-mono-nums text-[var(--kaptu-text-secondary)]">config.toml</code>.
          </p>

          <div class="flex flex-col gap-1.5">
            {#each SHORTCUT_SLOTS as slot (slot.key)}
              {@const rawVal = config.shortcuts[slot.key]}
              {@const st = shortcutStatuses[slot.key]}
              {@const isRec = recordingKey === slot.key}
              <div class="flex flex-col gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/30 px-3 py-2">
                <div class="flex items-center justify-between gap-2">
                  <div class="min-w-0">
                    <div class="flex items-center gap-2">
                      <span class="text-xs font-medium text-[var(--kaptu-text-primary)]">{slot.label}</span>
                      {#if st?.active}
                        <span class="h-1.5 w-1.5 rounded-full bg-emerald-400" title="Registered and active"></span>
                      {:else if st?.error}
                        <AlertTriangle size={12} class="text-amber-400" />
                      {/if}
                    </div>
                    <div class="text-[11px] text-[var(--kaptu-text-muted)]">{slot.desc}</div>
                  </div>

                  <div class="flex shrink-0 items-center gap-1.5">
                    <button
                      type="button"
                      disabled={!config.shortcuts.enabled && !isRec}
                      onclick={() => void startRecordingShortcut(slot.key)}
                      class="kaptu-mono-nums min-w-[126px] rounded-[var(--kaptu-radius-sm)] border px-2.5 py-1 text-center text-xs transition-colors disabled:opacity-45 {isRec
                        ? 'border-[var(--kaptu-accent)] bg-[var(--kaptu-accent-soft)] font-semibold text-[var(--kaptu-accent)]'
                        : rawVal
                          ? 'border-[var(--kaptu-border-subtle)] bg-white/[0.06] text-[var(--kaptu-text-primary)] hover:border-[var(--kaptu-border-accent)]'
                          : 'border-dashed border-[var(--kaptu-border-subtle)] bg-black/20 text-[var(--kaptu-text-muted)] hover:border-[var(--kaptu-border-accent)] hover:text-[var(--kaptu-text-secondary)]'}"
                    >
                      {#if isRec}
                        Press keys…
                      {:else if rawVal}
                        {formatShortcut(rawVal, modifierStyle)}
                      {:else}
                        Click to bind
                      {/if}
                    </button>

                    {#if rawVal}
                      <button
                        type="button"
                        title="Clear shortcut"
                        onclick={() => void clearShortcut(slot.key)}
                        class="flex h-6 w-6 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] transition-colors hover:bg-white/[0.08] hover:text-[var(--kaptu-text-primary)]"
                      >
                        <X size={12} />
                      </button>
                    {:else}
                      <span class="w-6"></span>
                    {/if}
                  </div>
                </div>

                {#if st?.error}
                  <div class="text-[11px] text-amber-300/90">{st.error}</div>
                {/if}
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <!-- CLI Commands -->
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
            <div class="flex items-center justify-between gap-2 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/30 px-3 py-2">
              <div class="kaptu-selectable flex min-w-0 flex-wrap items-center gap-3">
                <code class="kaptu-mono-nums text-xs font-medium text-[var(--kaptu-accent)]">{item.cmd}</code>
                <span class="text-[11px] text-[var(--kaptu-text-secondary)]">{item.desc}</span>
              </div>
              <button
                type="button"
                onclick={() => void copySnippet(item.cmd, item.cmd)}
                class="flex shrink-0 select-none items-center gap-1 rounded px-2 py-1 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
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

      <!-- OS-Specific External Trigger & Compositor Guide -->
      <section class="flex flex-col gap-3 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-[var(--kaptu-surface-elevated)] p-4">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-[var(--kaptu-text-muted)]">
            <Keyboard size={13} />
            <span>External &amp; Compositor Shortcut Guide</span>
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
            <p class="kaptu-selectable">
              <strong class="text-[var(--kaptu-text-primary)]">Built-in Hotkeys Active:</strong>
              Use the interactive recorder above to bind any global shortcut (default: <span class="kaptu-kbd">⌃⇧5</span> for All-in-One Capture, <span class="kaptu-kbd">⌃⇧2</span> for OCR, <span class="kaptu-kbd">⌃⇧H</span> for Gallery). To use <span class="kaptu-kbd">⌘⇧5</span> instead, disable macOS's built-in screenshot shortcut in <em>System Settings → Keyboard → Keyboard Shortcuts → Screenshots</em>.
            </p>

            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Optional: Expose `kaptu` CLI in Terminal</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("mac-link", MACOS_LINK_CMD)}
                  class="flex select-none items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "mac-link" ? "Copied!" : "Copy All"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums kaptu-selectable overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{MACOS_LINK_CMD}</pre>
            </div>

            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Optional: skhd / Raycast / Karabiner</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("mac-skhd", MACOS_SKHD_SNIPPET)}
                  class="flex select-none items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "mac-skhd" ? "Copied!" : "Copy All"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums kaptu-selectable overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{MACOS_SKHD_SNIPPET}</pre>
            </div>

            <p class="kaptu-selectable text-[11px] text-[var(--kaptu-text-muted)]">
              Tip: Enable <strong>System Settings → Privacy &amp; Security → Screen Recording → Kaptu</strong> so captures show desktop windows.
            </p>
          </div>
        {:else if guideOs === "linux"}
          <div class="flex flex-col gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <p class="kaptu-selectable">
              On Omarchy / Hyprland, bind Kaptu CLI commands directly in your compositor config for zero-latency Wayland triggers:
            </p>
            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Hyprland Keybindings &amp; Autostart</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("hypr", HYPRLAND_SNIPPET)}
                  class="flex select-none items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "hypr" ? "Copied!" : "Copy All"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums kaptu-selectable overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{HYPRLAND_SNIPPET}</pre>
            </div>
          </div>
        {:else}
          <div class="flex flex-col gap-2 text-xs text-[var(--kaptu-text-secondary)]">
            <p class="kaptu-selectable">
              <strong class="text-[var(--kaptu-text-primary)]">Built-in Hotkeys Active:</strong>
              Use the interactive recorder above to bind any global shortcut (default: <span class="kaptu-kbd">Ctrl + Shift + 5</span> for All-in-One Capture, <span class="kaptu-kbd">Ctrl + Shift + 2</span> for OCR, <span class="kaptu-kbd">Ctrl + Shift + H</span> for Gallery, <span class="kaptu-kbd">Ctrl + Shift + P</span> for Pin).
            </p>
            <div class="flex flex-col gap-1">
              <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-muted)]">
                <span>Optional: AutoHotkey v2 Snippet</span>
                <button
                  type="button"
                  onclick={() => void copySnippet("win-ahk", WINDOWS_AHK_SNIPPET)}
                  class="flex select-none items-center gap-1 text-[var(--kaptu-accent)] hover:underline"
                >
                  <Copy size={11} />
                  <span>{copiedKey === "win-ahk" ? "Copied!" : "Copy All"}</span>
                </button>
              </div>
              <pre class="kaptu-mono-nums kaptu-selectable overflow-x-auto rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-black/45 p-2.5 text-[11px] text-[var(--kaptu-text-primary)]">{WINDOWS_AHK_SNIPPET}</pre>
            </div>
          </div>
        {/if}
      </section>
    {/if}
  </div>

  <footer class="flex h-8 shrink-0 items-center justify-between border-t border-[var(--kaptu-border-subtle)] px-4 text-[11px] text-[var(--kaptu-text-muted)]">
    <span class="truncate pr-3">{statusMessage}</span>
    <div class="flex shrink-0 items-center gap-3">
      <button
        type="button"
        disabled={updateChecking}
        onclick={() => {
          activeTab = "general";
          void handleCheckUpdates();
        }}
        class="text-[var(--kaptu-accent)] hover:underline disabled:opacity-50"
      >
        {updateChecking ? "Checking…" : "Check updates"}
      </button>
      <span class="kaptu-mono-nums">v{appVersion}</span>
    </div>
  </footer>
</div>
