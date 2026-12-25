<script lang="ts">
  import { onMount } from "svelte";
  import { fade, fly } from "svelte/transition";
  import { listen } from "@tauri-apps/api/event";
  import { getInputHudConfig, getUiPlatformInfo, type InputHudConfig } from "../lib/ipc";
  import type { InputEvent, ModifierStyle, MouseButton, NormalizedRect } from "../lib/types";

  interface KeyBubble {
    id: number;
    tokens: string[];
    signature: string;
    count: number;
  }

  interface ClickRipple {
    id: number;
    x: number;
    y: number;
    button: MouseButton;
  }

  let modifierStyle = $state<ModifierStyle>("ctrl");
  let showKeystrokes = $state(true);
  let showMouseClicks = $state(true);
  let displayOrigin = $state({ x: 0, y: 0 });
  let displayLogicalSize = $state({ w: 0, h: 0 });
  let viewportCssSize = $state({ w: window.innerWidth || 1, h: window.innerHeight || 1 });
  let borderRect = $state<NormalizedRect | null>(null);
  let borderColor = $state("#f43f5e");

  function logicalToCssScale(): { sx: number; sy: number } {
    if (displayLogicalSize.w <= 0 || displayLogicalSize.h <= 0) {
      return { sx: 1, sy: 1 };
    }
    return {
      sx: displayLogicalSize.w / Math.max(1, viewportCssSize.w),
      sy: displayLogicalSize.h / Math.max(1, viewportCssSize.h),
    };
  }

  let keyBubbles = $state<KeyBubble[]>([]);
  let ripples = $state<ClickRipple[]>([]);

  let seq = 1;
  const bubbleTimers = new Map<number, ReturnType<typeof setTimeout>>();
  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  function formatKeycap(token: string, style: ModifierStyle): string {
    const isMeta = style === "meta";
    switch (token) {
      case "Mod":
        return isMeta ? "⌘" : "Ctrl";
      case "Ctrl":
        return isMeta ? "⌃" : "Ctrl";
      case "Shift":
        return isMeta ? "⇧" : "Shift";
      case "Alt":
        return isMeta ? "⌥" : "Alt";
      case "Super":
        return isMeta ? "⌘" : "Super";
      case "Enter":
        return "↵";
      case "Backspace":
        return "⌫";
      case "Tab":
        return "⇥";
      case "Esc":
        return "⎋";
      case "Space":
        return "␣";
      case "Up":
        return "↑";
      case "Down":
        return "↓";
      case "Left":
        return "←";
      case "Right":
        return "→";
      default:
        return token;
    }
  }

  function pushKeystroke(modifiers: string[], key: string) {
    if (!showKeystrokes) return;
    const tokens = [...modifiers, key].map((t) => formatKeycap(t, modifierStyle));
    const signature = tokens.join("+");
    const last = keyBubbles[keyBubbles.length - 1];

    if (last && last.signature === signature) {
      last.count += 1;
      keyBubbles = [...keyBubbles];
      const existingTimer = bubbleTimers.get(last.id);
      if (existingTimer) clearTimeout(existingTimer);
      scheduleBubbleRemoval(last.id);
      return;
    }

    const id = seq++;
    const next: KeyBubble = { id, tokens, signature, count: 1 };
    const trimmed = keyBubbles.length >= 3 ? keyBubbles.slice(1) : keyBubbles;
    keyBubbles = [...trimmed, next];
    scheduleBubbleRemoval(id);
  }

  function scheduleBubbleRemoval(id: number) {
    const timer = setTimeout(() => {
      keyBubbles = keyBubbles.filter((b) => b.id !== id);
      bubbleTimers.delete(id);
    }, 1500);
    bubbleTimers.set(id, timer);
  }

  function pushRipple(button: MouseButton, globalX: number, globalY: number) {
    if (!showMouseClicks) return;
    const id = seq++;
    const { sx, sy } = logicalToCssScale();
    const x = (globalX - displayOrigin.x) / sx;
    const y = (globalY - displayOrigin.y) / sy;
    ripples = [...ripples, { id, x, y, button }];
    setTimeout(() => {
      ripples = ripples.filter((r) => r.id !== id);
    }, 450);
  }

  function rippleColor(button: MouseButton): string {
    if (button === "right") return "#fbbf24";
    if (button === "middle") return "#a78bfa";
    return "#38bdf8";
  }

  function applyHudConfig(cfg: InputHudConfig) {
    showKeystrokes = cfg.show_keystrokes;
    showMouseClicks = cfg.show_mouse_clicks;
    displayOrigin = { x: cfg.display_x, y: cfg.display_y };
    displayLogicalSize = { w: cfg.display_width, h: cfg.display_height };
    borderRect = cfg.border_rect;
    borderColor = cfg.border_color || "#f43f5e";
  }

  onMount(() => {
    let unlistenEvents: (() => void) | null = null;
    let unlistenConfig: (() => void) | null = null;
    const onResize = () => {
      viewportCssSize = { w: window.innerWidth || 1, h: window.innerHeight || 1 };
    };
    window.addEventListener("resize", onResize);

    void (async () => {
      const [info, initialCfg] = await Promise.all([getUiPlatformInfo(), getInputHudConfig()]);
      modifierStyle = info.modifier_style;
      if (initialCfg) {
        applyHudConfig(initialCfg);
      }

      if (isTauri()) {
        unlistenConfig = await listen<InputHudConfig>("kaptu://input-hud-config", (event) => {
          applyHudConfig(event.payload);
        });

        unlistenEvents = await listen<InputEvent>("kaptu://input-event", (event) => {
          const ev = event.payload;
          if (ev.type === "key_down") {
            pushKeystroke(ev.modifiers, ev.key);
          } else if (ev.type === "mouse_click") {
            pushRipple(ev.button, ev.x, ev.y);
          }
        });
      }
    })();

    return () => {
      window.removeEventListener("resize", onResize);
      if (unlistenEvents) unlistenEvents();
      if (unlistenConfig) unlistenConfig();
      for (const timer of bubbleTimers.values()) clearTimeout(timer);
      bubbleTimers.clear();
    };
  });
</script>

<main class="pointer-events-none relative h-full w-full overflow-hidden">
  <!-- Hollow Dashed Capture/Recording Border (drawn 6px OUTSIDE selection, zero inward shadow bleed) -->
  {#if borderRect && borderRect.width > 0 && borderRect.height > 0}
    {@const pad = 6}
    {@const scale = logicalToCssScale()}
    {@const bx = (borderRect.x - displayOrigin.x) / scale.sx - pad}
    {@const by = (borderRect.y - displayOrigin.y) / scale.sy - pad}
    {@const bw = borderRect.width / scale.sx + pad * 2}
    {@const bh = borderRect.height / scale.sy + pad * 2}
    <div
      style="left: {Math.round(bx)}px; top: {Math.round(by)}px; width: {Math.round(bw)}px; height: {Math.round(bh)}px; border-color: {borderColor};"
      class="pointer-events-none fixed rounded-[6px] border-2 border-dashed"
    ></div>
  {/if}

  <!-- Animated Mouse Click Ripples -->
  {#each ripples as r (r.id)}
    {@const color = rippleColor(r.button)}
    <div
      style="left: {r.x}px; top: {r.y}px; --ripple-color: {color};"
      class="kaptu-click-ripple pointer-events-none fixed"
    >
      <span class="kaptu-click-ring"></span>
      <span class="kaptu-click-dot"></span>
    </div>
  {/each}

  <!-- CleanShot X-style Floating Keystroke Pill Stack (anchored inside recorded region when set) -->
  {#if showKeystrokes && keyBubbles.length > 0}
    {@const scale = logicalToCssScale()}
    {@const cssBorderW = borderRect ? borderRect.width / scale.sx : 0}
    {@const cssBorderH = borderRect ? borderRect.height / scale.sy : 0}
    {@const keyStyle =
      borderRect && cssBorderW > 80 && cssBorderH > 80
        ? `left: ${Math.round((borderRect.x - displayOrigin.x) / scale.sx + cssBorderW * 0.5)}px; top: ${Math.round(Math.max(24, (borderRect.y - displayOrigin.y) / scale.sy + cssBorderH - 64))}px;`
        : "left: 50%; bottom: 48px;"}
    <div
      style={keyStyle}
      class="pointer-events-none fixed flex -translate-x-1/2 items-center gap-2.5"
    >
      {#each keyBubbles as bubble (bubble.id)}
        <div
          in:fly={{ y: 14, duration: 150 }}
          out:fade={{ duration: 180 }}
          class="kaptu-hud flex items-center gap-1.5 rounded-[14px] px-3 py-2 shadow-2xl"
        >
          {#each bubble.tokens as token, idx (`${bubble.id}-${idx}`)}
            <kbd
              class="kaptu-mono-nums flex min-w-[30px] items-center justify-center rounded-[8px] border border-white/18 border-b-2 bg-white/[0.09] px-2 py-1 text-sm font-semibold text-[var(--kaptu-text-primary)] shadow-inner"
            >
              {token}
            </kbd>
          {/each}

          {#if bubble.count > 1}
            <span
              class="kaptu-mono-nums ml-1 rounded-full bg-[var(--kaptu-accent-soft)] px-2 py-0.5 text-xs font-bold text-[var(--kaptu-accent)]"
            >
              ×{bubble.count}
            </span>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</main>

<style>
  .kaptu-click-ripple {
    transform: translate(-50%, -50%);
    width: 60px;
    height: 60px;
  }

  .kaptu-click-ring {
    position: absolute;
    inset: 0;
    border-radius: 9999px;
    border: 2.5px solid var(--ripple-color);
    box-shadow: 0 0 14px var(--ripple-color);
    animation: kaptu-ripple-expand 420ms cubic-bezier(0.16, 1, 0.3, 1) forwards;
  }

  .kaptu-click-dot {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 12px;
    height: 12px;
    border-radius: 9999px;
    background: var(--ripple-color);
    transform: translate(-50%, -50%);
    animation: kaptu-ripple-dot 420ms ease-out forwards;
  }

  @keyframes kaptu-ripple-expand {
    0% {
      transform: scale(0.28);
      opacity: 0.95;
    }
    100% {
      transform: scale(1.15);
      opacity: 0;
    }
  }

  @keyframes kaptu-ripple-dot {
    0% {
      transform: translate(-50%, -50%) scale(1);
      opacity: 0.9;
    }
    100% {
      transform: translate(-50%, -50%) scale(0.4);
      opacity: 0;
    }
  }
</style>
