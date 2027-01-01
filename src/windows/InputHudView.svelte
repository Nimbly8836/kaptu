<script lang="ts">
  import { onMount } from "svelte";
  import { fade, scale as popScale } from "svelte/transition";
  import { backOut } from "svelte/easing";
  import { listen } from "@tauri-apps/api/event";
  import { getInputHudConfig, getUiPlatformInfo, type InputHudConfig } from "../lib/ipc";
  import type {
    InputEvent,
    KaptuConfig,
    KeystrokeDisplayMode,
    ModifierStyle,
    MouseButton,
    NormalizedRect,
  } from "../lib/types";

  interface KeyBubble {
    id: number;
    tokens: string[];
    signature: string;
    count: number;
    isCombo: boolean;
    pulseSeq: number;
  }

  interface ClickRipple {
    id: number;
    x: number;
    y: number;
    button: MouseButton;
  }

  interface TrailDot {
    id: number;
    x: number;
    y: number;
  }

  let modifierStyle = $state<ModifierStyle>("ctrl");
  let showKeystrokes = $state(true);
  let showMouseClicks = $state(true);
  let keystrokeMode = $state<KeystrokeDisplayMode>("shortcuts_only");
  let cursorHaloEnabled = $state(false);
  let displayOrigin = $state({ x: 0, y: 0 });
  let displayLogicalSize = $state({ w: 0, h: 0 });
  let viewportCssSize = $state({ w: window.innerWidth || 1, h: window.innerHeight || 1 });
  let borderRect = $state<NormalizedRect | null>(null);
  let borderColor = $state("#f43f5e");

  // Live cursor spotlight + press/drag hold state + lightweight motion trail
  let cursorPos = $state<{ x: number; y: number } | null>(null);
  let cursorVisible = $state(false);
  let pressedButton = $state<MouseButton | null>(null);
  let trailDots = $state<TrailDot[]>([]);
  let cursorIdleTimer: ReturnType<typeof setTimeout> | null = null;
  let lastTrailPos: { x: number; y: number; at: number } | null = null;

  function logicalToCssScale(): { sx: number; sy: number } {
    if (displayLogicalSize.w <= 0 || displayLogicalSize.h <= 0) {
      return { sx: 1, sy: 1 };
    }
    return {
      sx: displayLogicalSize.w / Math.max(1, viewportCssSize.w),
      sy: displayLogicalSize.h / Math.max(1, viewportCssSize.h),
    };
  }

  function toCssPoint(globalX: number, globalY: number): { x: number; y: number } {
    const { sx, sy } = logicalToCssScale();
    return {
      x: (globalX - displayOrigin.x) / sx,
      y: (globalY - displayOrigin.y) / sy,
    };
  }

  function isInsideRecordedArea(globalX: number, globalY: number): boolean {
    if (!borderRect || borderRect.width <= 0 || borderRect.height <= 0) return true;
    const pad = 12;
    return (
      globalX >= borderRect.x - pad &&
      globalX <= borderRect.x + borderRect.width + pad &&
      globalY >= borderRect.y - pad &&
      globalY <= borderRect.y + borderRect.height + pad
    );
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

  function isShortcutEvent(modifiers: string[], key: string): boolean {
    const hasCommandModifier = modifiers.some((m) => m !== "Shift");
    if (hasCommandModifier) return true;
    if (modifiers.length > 0 && key.length > 1) return true;
    return key === "Esc" || (key.startsWith("F") && key.length >= 2 && key.length <= 3);
  }

  function pushKeystroke(modifiers: string[], key: string) {
    if (!showKeystrokes) return;
    if (keystrokeMode === "shortcuts_only" && !isShortcutEvent(modifiers, key)) {
      return;
    }
    const tokens = [...modifiers, key].map((t) => formatKeycap(t, modifierStyle));
    const signature = tokens.join("+");
    const isCombo = modifiers.length > 0;
    const last = keyBubbles[keyBubbles.length - 1];

    if (last && last.signature === signature) {
      last.count += 1;
      last.pulseSeq += 1;
      keyBubbles = [...keyBubbles];
      const existingTimer = bubbleTimers.get(last.id);
      if (existingTimer) clearTimeout(existingTimer);
      scheduleBubbleRemoval(last.id);
      return;
    }

    const id = seq++;
    const next: KeyBubble = { id, tokens, signature, count: 1, isCombo, pulseSeq: 0 };
    const trimmed = keyBubbles.length >= 3 ? keyBubbles.slice(1) : keyBubbles;
    keyBubbles = [...trimmed, next];
    scheduleBubbleRemoval(id);
  }

  function scheduleBubbleRemoval(id: number) {
    const timer = setTimeout(() => {
      keyBubbles = keyBubbles.filter((b) => b.id !== id);
      bubbleTimers.delete(id);
    }, 1350);
    bubbleTimers.set(id, timer);
  }

  function updateCursor(globalX: number, globalY: number, emitTrail: boolean) {
    if (!showMouseClicks || !cursorHaloEnabled) {
      cursorVisible = false;
      return;
    }
    const inside = isInsideRecordedArea(globalX, globalY);
    if (!inside) {
      cursorVisible = false;
      return;
    }
    const pt = toCssPoint(globalX, globalY);
    cursorPos = pt;
    cursorVisible = true;
    if (cursorIdleTimer) clearTimeout(cursorIdleTimer);
    cursorIdleTimer = setTimeout(() => {
      if (!pressedButton) cursorVisible = false;
    }, 2400);

    if (emitTrail) {
      const now = performance.now();
      const dist = lastTrailPos ? Math.hypot(pt.x - lastTrailPos.x, pt.y - lastTrailPos.y) : 999;
      if (dist >= 22 && (!lastTrailPos || now - lastTrailPos.at >= 26)) {
        lastTrailPos = { x: pt.x, y: pt.y, at: now };
        const id = seq++;
        trailDots = [...trailDots.slice(-6), { id, x: pt.x, y: pt.y }];
        setTimeout(() => {
          trailDots = trailDots.filter((d) => d.id !== id);
        }, 260);
      }
    }
  }

  function pushRipple(button: MouseButton, globalX: number, globalY: number) {
    if (!showMouseClicks) return;
    pressedButton = button;
    updateCursor(globalX, globalY, false);
    if (!isInsideRecordedArea(globalX, globalY)) return;
    const id = seq++;
    const { x, y } = toCssPoint(globalX, globalY);
    ripples = [...ripples, { id, x, y, button }];
    setTimeout(() => {
      ripples = ripples.filter((r) => r.id !== id);
    }, 460);
  }

  function handleMouseUp(button: MouseButton, globalX: number, globalY: number) {
    if (pressedButton === button) {
      pressedButton = null;
    }
    updateCursor(globalX, globalY, false);
  }

  function rippleColor(button: MouseButton): string {
    if (button === "right") return "#fbbf24";
    if (button === "middle") return "#a78bfa";
    return "#38bdf8";
  }

  function applyHudConfig(cfg: InputHudConfig) {
    viewportCssSize = { w: window.innerWidth || 1, h: window.innerHeight || 1 };
    showKeystrokes = cfg.show_keystrokes;
    showMouseClicks = cfg.show_mouse_clicks;
    keystrokeMode = cfg.keystroke_mode ?? "all_keys";
    cursorHaloEnabled = cfg.cursor_halo ?? false;
    displayOrigin = { x: cfg.display_x, y: cfg.display_y };
    displayLogicalSize = { w: cfg.display_width, h: cfg.display_height };
    borderRect = cfg.border_rect;
    borderColor = cfg.border_color || "#f43f5e";
    if (!showMouseClicks || !cursorHaloEnabled) {
      cursorVisible = false;
      pressedButton = null;
    }
  }

  onMount(() => {
    let unlistenEvents: (() => void) | null = null;
    let unlistenConfig: (() => void) | null = null;
    let unlistenAppConfig: (() => void) | null = null;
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

        unlistenAppConfig = await listen<KaptuConfig>("kaptu://config-updated", (event) => {
          keystrokeMode = event.payload.general.recording_keystroke_mode;
          cursorHaloEnabled = event.payload.general.recording_cursor_halo;
        });

        unlistenEvents = await listen<InputEvent>("kaptu://input-event", (event) => {
          const ev = event.payload;
          if (ev.type === "key_down") {
            pushKeystroke(ev.modifiers, ev.key);
          } else if (ev.type === "mouse_click") {
            pushRipple(ev.button, ev.x, ev.y);
          } else if (ev.type === "mouse_up") {
            handleMouseUp(ev.button, ev.x, ev.y);
          } else if (ev.type === "mouse_move") {
            updateCursor(ev.x, ev.y, true);
          }
        });
      }
    })();

    return () => {
      window.removeEventListener("resize", onResize);
      if (unlistenEvents) unlistenEvents();
      if (unlistenConfig) unlistenConfig();
      if (unlistenAppConfig) unlistenAppConfig();
      if (cursorIdleTimer) clearTimeout(cursorIdleTimer);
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

  <!-- Subtle Cursor Motion Trail Dots -->
  {#if showMouseClicks && cursorHaloEnabled}
    {#each trailDots as dot (dot.id)}
      <span
        style="left: {dot.x}px; top: {dot.y}px;"
        class="kaptu-trail-dot pointer-events-none fixed"
      ></span>
    {/each}
  {/if}

  <!-- Continuous Soft Cursor Spotlight Halo & Active Hold/Drag Ring -->
  {#if showMouseClicks && cursorHaloEnabled && cursorVisible && cursorPos}
    {@const haloColor = pressedButton ? rippleColor(pressedButton) : "#38bdf8"}
    <div
      style="transform: translate3d({cursorPos.x}px, {cursorPos.y}px, 0); --halo-color: {haloColor};"
      class="kaptu-cursor-halo pointer-events-none fixed top-0 left-0 {pressedButton ? 'is-pressed' : ''}"
    ></div>
  {/if}

  <!-- Animated Dual-Wave Mouse Click Ripples -->
  {#each ripples as r (r.id)}
    {@const color = rippleColor(r.button)}
    <div
      style="left: {r.x}px; top: {r.y}px; --ripple-color: {color};"
      class="kaptu-click-ripple pointer-events-none fixed"
    >
      <span class="kaptu-click-ring"></span>
      <span class="kaptu-click-ring-outer"></span>
      <span class="kaptu-click-dot"></span>
      {#if r.button === "right"}
        <span class="kaptu-click-tag">RMB</span>
      {:else if r.button === "middle"}
        <span class="kaptu-click-tag">MMB</span>
      {/if}
    </div>
  {/each}

  <!-- Snappy Spring Keystroke Pill Stack (anchored cleanly inside bottom of recorded region) -->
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
      class="pointer-events-none fixed flex -translate-x-1/2 items-center gap-2"
    >
      {#each keyBubbles as bubble (bubble.id)}
        <div
          in:popScale={{ start: 0.78, duration: 120, easing: backOut }}
          out:fade={{ duration: 150 }}
          class="kaptu-hud flex items-center gap-1.5 rounded-[13px] px-2.5 py-1.5 shadow-2xl {bubble.isCombo
            ? 'border-[var(--kaptu-border-accent)] shadow-[0_8px_26px_rgba(56,189,248,0.22)]'
            : ''}"
        >
          {#each bubble.tokens as token, idx (`${bubble.id}-${idx}`)}
            <kbd
              class="kaptu-mono-nums flex min-w-[28px] items-center justify-center rounded-[7px] border border-white/18 border-b-2 bg-white/[0.1] px-2 py-0.5 text-sm font-semibold text-[var(--kaptu-text-primary)] shadow-inner"
            >
              {token}
            </kbd>
          {/each}

          {#if bubble.count > 1}
            <span
              class="kaptu-mono-nums ml-0.5 rounded-full bg-[var(--kaptu-accent-soft)] px-1.5 py-0.5 text-xs font-bold text-[var(--kaptu-accent)]"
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
  .kaptu-cursor-halo {
    width: 34px;
    height: 34px;
    margin-left: -17px;
    margin-top: -17px;
    border-radius: 9999px;
    background: radial-gradient(circle, color-mix(in srgb, var(--halo-color) 28%, transparent) 0%, transparent 72%);
    border: 1.5px solid color-mix(in srgb, var(--halo-color) 55%, transparent);
    transition: width 110ms ease-out, height 110ms ease-out, margin 110ms ease-out, border-color 110ms ease-out, box-shadow 110ms ease-out;
    will-change: transform;
  }

  .kaptu-cursor-halo.is-pressed {
    width: 24px;
    height: 24px;
    margin-left: -12px;
    margin-top: -12px;
    border-width: 2px;
    border-color: var(--halo-color);
    box-shadow: 0 0 14px color-mix(in srgb, var(--halo-color) 70%, transparent);
  }

  .kaptu-trail-dot {
    width: 10px;
    height: 10px;
    border-radius: 9999px;
    background: rgba(56, 189, 248, 0.34);
    transform: translate(-50%, -50%);
    animation: kaptu-trail-fade 250ms ease-out forwards;
  }

  @keyframes kaptu-trail-fade {
    0% {
      transform: translate(-50%, -50%) scale(1);
      opacity: 0.7;
    }
    100% {
      transform: translate(-50%, -50%) scale(0.2);
      opacity: 0;
    }
  }

  .kaptu-click-ripple {
    transform: translate(-50%, -50%);
    width: 66px;
    height: 66px;
  }

  .kaptu-click-ring {
    position: absolute;
    inset: 0;
    border-radius: 9999px;
    border: 2.5px solid var(--ripple-color);
    box-shadow: 0 0 16px var(--ripple-color);
    animation: kaptu-ripple-expand 380ms cubic-bezier(0.16, 1, 0.3, 1) forwards;
  }

  .kaptu-click-ring-outer {
    position: absolute;
    inset: -8px;
    border-radius: 9999px;
    border: 1.5px solid var(--ripple-color);
    animation: kaptu-ripple-outer 440ms cubic-bezier(0.16, 1, 0.3, 1) forwards;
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
    animation: kaptu-ripple-dot 360ms ease-out forwards;
  }

  .kaptu-click-tag {
    position: absolute;
    left: 50%;
    top: -12px;
    transform: translateX(-50%);
    padding: 1px 5px;
    border-radius: 9999px;
    background: rgba(15, 17, 23, 0.88);
    border: 1px solid var(--ripple-color);
    color: var(--ripple-color);
    font-size: 9px;
    font-weight: 700;
    letter-spacing: 0.04em;
    animation: kaptu-tag-rise 440ms ease-out forwards;
  }

  @keyframes kaptu-ripple-expand {
    0% {
      transform: scale(0.24);
      opacity: 0.98;
    }
    100% {
      transform: scale(1.12);
      opacity: 0;
    }
  }

  @keyframes kaptu-ripple-outer {
    0% {
      transform: scale(0.35);
      opacity: 0.65;
    }
    100% {
      transform: scale(1.28);
      opacity: 0;
    }
  }

  @keyframes kaptu-ripple-dot {
    0% {
      transform: translate(-50%, -50%) scale(1.05);
      opacity: 0.92;
    }
    100% {
      transform: translate(-50%, -50%) scale(0.35);
      opacity: 0;
    }
  }

  @keyframes kaptu-tag-rise {
    0% {
      transform: translate(-50%, 4px);
      opacity: 0.95;
    }
    100% {
      transform: translate(-50%, -8px);
      opacity: 0;
    }
  }
</style>
