/**
 * Compute a smooth, trackpad-friendly next zoom level from a DOM `WheelEvent`.
 *
 * macOS trackpads fire 60-120Hz `wheel` events with tiny fractional `deltaY` values
 * (and `ctrlKey: true` for two-finger pinch gestures), whereas discrete mouse wheels
 * fire ~40-120px per notch. Multiplying by a fixed step per event causes trackpad
 * gestures to slam into min/max zoom instantly; exponential scaling proportional to
 * normalized `deltaY` keeps both trackpad pinch/scroll and mouse wheels natural.
 */
export function computeWheelZoom(
  currentZoom: number,
  event: WheelEvent,
  options: {
    minZoom: number;
    maxZoom: number;
    /** Whether the gesture is a pinch (`ctrlKey` on trackpad) or regular wheel zoom. */
    mode?: "editor" | "gallery";
  },
): number {
  const { minZoom, maxZoom, mode = "editor" } = options;

  // Normalize deltaMode (0 = px, 1 = lines, 2 = pages) into CSS pixels.
  const rawDy =
    event.deltaMode === 1
      ? event.deltaY * 16
      : event.deltaMode === 2
        ? event.deltaY * 120
        : event.deltaY;

  if (!Number.isFinite(rawDy) || rawDy === 0) {
    return currentZoom;
  }

  // Clamp single-event spikes so a fast flick never teleports across the full range.
  const dy = Math.max(-56, Math.min(56, rawDy));

  // Trackpad pinch gestures emit `ctrlKey === true`, `metaKey === false`, `deltaMode === 0`
  // with continuous small deltas (~1-8px per frame, summing ~80-140px over a full pinch).
  const isTrackpadPinch =
    event.ctrlKey && !event.metaKey && event.deltaMode === 0 && Math.abs(rawDy) < 40;

  let sensitivity: number;
  if (isTrackpadPinch) {
    sensitivity = 0.0052;
  } else if (mode === "gallery") {
    // Unmodified two-finger swipe on macOS trackpad emits large momentum sums;
    // keep sensitivity gentle while still giving ~9-10% per discrete mouse wheel notch.
    sensitivity = 0.0018;
  } else {
    // Editor Cmd/Ctrl + wheel (mouse wheel or smooth trackpad scroll with modifier).
    sensitivity = 0.0024;
  }

  const factor = Math.exp(-dy * sensitivity);
  const next = currentZoom * factor;
  const clamped = Math.max(minZoom, Math.min(maxZoom, next));
  // Preserve 4 decimal places so tiny slow-pinch deltas never get rounded away to 0.
  return Math.round(clamped * 10000) / 10000;
}
