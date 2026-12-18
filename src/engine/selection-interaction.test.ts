import { describe, expect, test } from "bun:test";
import {
  applySelectionDrag,
  hitTestSelection,
  nudgeSelection,
} from "./selection-interaction";

const bounds = { width: 1920, height: 1080 };

describe("selection-interaction", () => {
  test("hitTestSelection detects corners, edges, move interior, and outside create", () => {
    const rect = { x: 100, y: 200, width: 300, height: 200 };
    expect(hitTestSelection(rect, { x: 100, y: 200 })).toBe("nw");
    expect(hitTestSelection(rect, { x: 400, y: 200 })).toBe("ne");
    expect(hitTestSelection(rect, { x: 400, y: 400 })).toBe("se");
    expect(hitTestSelection(rect, { x: 100, y: 400 })).toBe("sw");
    expect(hitTestSelection(rect, { x: 250, y: 200 })).toBe("n");
    expect(hitTestSelection(rect, { x: 250, y: 400 })).toBe("s");
    expect(hitTestSelection(rect, { x: 100, y: 300 })).toBe("w");
    expect(hitTestSelection(rect, { x: 400, y: 300 })).toBe("e");
    expect(hitTestSelection(rect, { x: 250, y: 300 })).toBe("move");
    expect(hitTestSelection(rect, { x: 20, y: 20 })).toBe("create");
  });

  test("applySelectionDrag moves and clamps within viewport bounds", () => {
    const origin = { x: 100, y: 100, width: 200, height: 150 };
    const moved = applySelectionDrag(
      "move",
      origin,
      { x: 150, y: 150 },
      { x: 2500, y: -200 },
      bounds,
    );
    expect(moved).toEqual({ x: 1720, y: 0, width: 200, height: 150 });
  });

  test("applySelectionDrag resizes corners and normalizes flipped edges", () => {
    const origin = { x: 200, y: 200, width: 100, height: 100 };
    const resized = applySelectionDrag(
      "se",
      origin,
      { x: 300, y: 300 },
      { x: 120, y: 150 },
      bounds,
    );
    expect(resized).toEqual({ x: 120, y: 150, width: 80, height: 50 });
  });

  test("nudgeSelection shifts by 1px/10px and resizes when alt/resize=true", () => {
    const origin = { x: 100, y: 100, width: 200, height: 100 };
    expect(nudgeSelection(origin, 10, -1, false, bounds)).toEqual({
      x: 110,
      y: 99,
      width: 200,
      height: 100,
    });
    expect(nudgeSelection(origin, 10, -5, true, bounds)).toEqual({
      x: 100,
      y: 100,
      width: 210,
      height: 95,
    });
  });

  test("applySelectionDrag supports Shift square lock and Alt center expansion", () => {
    const origin = { x: 200, y: 200, width: 0, height: 0 };
    const square = applySelectionDrag(
      "create",
      origin,
      { x: 200, y: 200 },
      { x: 340, y: 260 },
      bounds,
      { lockSquare: true },
    );
    expect(square).toEqual({ x: 200, y: 200, width: 140, height: 140 });

    const centered = applySelectionDrag(
      "create",
      origin,
      { x: 400, y: 300 },
      { x: 460, y: 340 },
      bounds,
      { fromCenter: true },
    );
    expect(centered).toEqual({ x: 340, y: 260, width: 120, height: 80 });
  });
});
