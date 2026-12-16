import type { LogicalPoint, NormalizedRect } from "../lib/types";

export type SelectionHandle =
  | "nw"
  | "n"
  | "ne"
  | "e"
  | "se"
  | "s"
  | "sw"
  | "w"
  | "move"
  | "create";

export interface ViewportBounds {
  width: number;
  height: number;
}

const clamp = (value: number, min: number, max: number): number =>
  Math.max(min, Math.min(max, value));

/**
 * Hit-test the 8 resize handles (4 corners + 4 edges) and interior move area
 * of an existing selection rectangle.
 */
export function hitTestSelection(
  rect: NormalizedRect | null,
  point: LogicalPoint,
  cornerRadius = 9,
  edgeMargin = 6,
): SelectionHandle {
  if (!rect || rect.width < 2 || rect.height < 2) {
    return "create";
  }

  const left = rect.x;
  const right = rect.x + rect.width;
  const top = rect.y;
  const bottom = rect.y + rect.height;

  const nearLeft = Math.abs(point.x - left) <= cornerRadius;
  const nearRight = Math.abs(point.x - right) <= cornerRadius;
  const nearTop = Math.abs(point.y - top) <= cornerRadius;
  const nearBottom = Math.abs(point.y - bottom) <= cornerRadius;

  if (nearLeft && nearTop) return "nw";
  if (nearRight && nearTop) return "ne";
  if (nearRight && nearBottom) return "se";
  if (nearLeft && nearBottom) return "sw";

  const withinX = point.x >= left - edgeMargin && point.x <= right + edgeMargin;
  const withinY = point.y >= top - edgeMargin && point.y <= bottom + edgeMargin;

  if (withinX && Math.abs(point.y - top) <= edgeMargin) return "n";
  if (withinX && Math.abs(point.y - bottom) <= edgeMargin) return "s";
  if (withinY && Math.abs(point.x - left) <= edgeMargin) return "w";
  if (withinY && Math.abs(point.x - right) <= edgeMargin) return "e";

  if (point.x >= left && point.x <= right && point.y >= top && point.y <= bottom) {
    return "move";
  }

  return "create";
}

export function cursorForHandle(handle: SelectionHandle, windowMode: boolean): string {
  switch (handle) {
    case "nw":
    case "se":
      return "nwse-resize";
    case "ne":
    case "sw":
      return "nesw-resize";
    case "n":
    case "s":
      return "ns-resize";
    case "e":
    case "w":
      return "ew-resize";
    case "move":
      return "move";
    case "create":
      return windowMode ? "pointer" : "crosshair";
  }
}

/**
 * Compute updated selection geometry for a drag operation (`create`, `move`, or 8-way resize),
 * clamped cleanly inside the display viewport.
 */
export function applySelectionDrag(
  handle: SelectionHandle,
  origin: NormalizedRect,
  startPoint: LogicalPoint,
  currentPoint: LogicalPoint,
  bounds: ViewportBounds,
): NormalizedRect {
  const cx = clamp(currentPoint.x, 0, bounds.width);
  const cy = clamp(currentPoint.y, 0, bounds.height);

  if (handle === "create") {
    const sx = clamp(startPoint.x, 0, bounds.width);
    const sy = clamp(startPoint.y, 0, bounds.height);
    return {
      x: Math.min(sx, cx),
      y: Math.min(sy, cy),
      width: Math.abs(cx - sx),
      height: Math.abs(cy - sy),
    };
  }

  if (handle === "move") {
    const dx = currentPoint.x - startPoint.x;
    const dy = currentPoint.y - startPoint.y;
    const maxX = Math.max(0, bounds.width - origin.width);
    const maxY = Math.max(0, bounds.height - origin.height);
    return {
      x: clamp(origin.x + dx, 0, maxX),
      y: clamp(origin.y + dy, 0, maxY),
      width: origin.width,
      height: origin.height,
    };
  }

  let left = origin.x;
  let right = origin.x + origin.width;
  let top = origin.y;
  let bottom = origin.y + origin.height;

  if (handle.includes("w")) left = cx;
  if (handle.includes("e")) right = cx;
  if (handle.includes("n")) top = cy;
  if (handle.includes("s")) bottom = cy;

  const x0 = clamp(Math.min(left, right), 0, bounds.width);
  const x1 = clamp(Math.max(left, right), 0, bounds.width);
  const y0 = clamp(Math.min(top, bottom), 0, bounds.height);
  const y1 = clamp(Math.max(top, bottom), 0, bounds.height);

  return {
    x: x0,
    y: y0,
    width: x1 - x0,
    height: y1 - y0,
  };
}

/**
 * Keyboard precision nudge (Arrow = 1px, Shift+Arrow = 10px; Alt+Arrow resizes).
 */
export function nudgeSelection(
  rect: NormalizedRect,
  dx: number,
  dy: number,
  resize: boolean,
  bounds: ViewportBounds,
): NormalizedRect {
  if (!resize) {
    const maxX = Math.max(0, bounds.width - rect.width);
    const maxY = Math.max(0, bounds.height - rect.height);
    return {
      x: clamp(rect.x + dx, 0, maxX),
      y: clamp(rect.y + dy, 0, maxY),
      width: rect.width,
      height: rect.height,
    };
  }

  const nextWidth = clamp(rect.width + dx, 2, bounds.width - rect.x);
  const nextHeight = clamp(rect.height + dy, 2, bounds.height - rect.y);
  return {
    x: rect.x,
    y: rect.y,
    width: nextWidth,
    height: nextHeight,
  };
}
