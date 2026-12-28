import { describe, expect, test } from "bun:test";
import {
  clampAnnotationMove,
  clampPointToBounds,
  computeBeautifierLayout,
  computePreviewBackingSize,
  getItemBounds,
  hitTestItemHandle,
  resizeAnnotationItem,
  translateAnnotationItem,
} from "./annotation-engine";
import { HistoryStack } from "./history";
import type { AnnotationItem, AnnotationScene, BackgroundSpec } from "../lib/types";

describe("annotation-engine", () => {
  test("hitTestItemHandle distinguishes arrow endpoints vs shaft move", () => {
    const arrow: AnnotationItem = {
      kind: "arrow",
      id: "a1",
      start: { x: 10, y: 20 },
      end: { x: 110, y: 20 },
      color: { r: 244, g: 63, b: 94, a: 255 },
      stroke_width: 4,
    };
    expect(hitTestItemHandle(arrow, { x: 12, y: 20 })).toBe("start");
    expect(hitTestItemHandle(arrow, { x: 108, y: 20 })).toBe("end");
    expect(hitTestItemHandle(arrow, { x: 60, y: 22 })).toBe("move");
    expect(hitTestItemHandle(arrow, { x: 60, y: 80 })).toBeNull();
  });

  test("translate and resize keep vector shapes normalized", () => {
    const rect: AnnotationItem = {
      kind: "rectangle",
      id: "r1",
      rect: { x: 50, y: 50, width: 100, height: 80 },
      stroke_color: { r: 56, g: 189, b: 248, a: 255 },
      fill_color: null,
      stroke_width: 3,
      corner_radius: 6,
    };

    const moved = translateAnnotationItem(rect, 20, -10);
    expect(moved.kind === "rectangle" && moved.rect).toEqual({
      x: 70,
      y: 40,
      width: 100,
      height: 80,
    });

    const resized = resizeAnnotationItem(rect, "se", { x: 150, y: 130 }, { x: 20, y: 30 });
    expect(resized.kind === "rectangle" && resized.rect).toEqual({
      x: 20,
      y: 30,
      width: 30,
      height: 20,
    });
  });

  test("computeBeautifierLayout matches Rust aspect-ratio expansion math", () => {
    const bg: BackgroundSpec = {
      enabled: true,
      preset_id: "midnight-aurora",
      fill: { type: "transparent" },
      padding: 20,
      inset: 4,
      corner_radius: 12,
      shadow_blur: 16,
      shadow_opacity: 0.4,
      aspect_ratio: "ratio16x9",
    };

    const layout = computeBeautifierLayout(100, 60, bg);
    // Matches crates/kaptu-core/src/render.rs test: (100+8+40, 60+8+40) -> 16:9 -> 192x108
    expect(layout.canvasW).toBe(192);
    expect(layout.canvasH).toBe(108);
    expect(layout.imgX).toBe(layout.cardX + 4);
  });

  test("HistoryStack supports undo and redo over AnnotationScene", () => {
    const s0: AnnotationScene = { source_width: 100, source_height: 100, crop: null, items: [] };
    const stack = new HistoryStack(s0);
    const s1: AnnotationScene = {
      ...s0,
      items: [
        {
          kind: "counter",
          id: "c1",
          center: { x: 40, y: 40 },
          number: 1,
          color: { r: 244, g: 63, b: 94, a: 255 },
          radius: 14,
        },
      ],
    };

    stack.push(s1);
    expect(stack.current.items.length).toBe(1);
    expect(stack.undo().items.length).toBe(0);
    expect(stack.redo().items.length).toBe(1);
  });

  test("text annotation supports 4-corner hit-test and font_size resizing", () => {
    const textItem: AnnotationItem = {
      kind: "text",
      id: "t1",
      position: { x: 100, y: 100 },
      text: "Hello",
      color: { r: 244, g: 63, b: 94, a: 255 },
      background_color: null,
      font_size: 24,
    };
    const resized = resizeAnnotationItem(textItem, "se", { x: 180, y: 140 }, { x: 180, y: 180 });
    expect(resized.kind === "text" && resized.font_size > 24).toBe(true);
  });

  test("text bounds expand accurately for CJK text and tighten without pill background", () => {
    const shortText: AnnotationItem = {
      kind: "text",
      id: "t-short",
      position: { x: 100, y: 100 },
      text: "你好",
      color: { r: 244, g: 63, b: 94, a: 255 },
      background_color: null,
      font_size: 28,
    };
    const longText: AnnotationItem = {
      ...shortText,
      id: "t-long",
      text: "你好世界测试文本",
    };
    const bShort = getItemBounds(shortText);
    const bLong = getItemBounds(longText);
    expect(bLong.width).toBeGreaterThan(bShort.width * 3);
    expect(bShort.x).toBe(96);
  });

  test("computePreviewBackingSize matches 1:1 physical display pixels and caps deep zoom", () => {
    // 2560x1440 screenshot displayed at 800x450 CSS on 2x HiDPI -> exact 1600x900 backing buffer
    const normal = computePreviewBackingSize(2560, 1440, 800, 450, 2);
    expect(normal.backingW).toBe(1600);
    expect(normal.backingH).toBe(900);
    expect(normal.scaleX).toBeCloseTo(1600 / 2560, 5);
    expect(normal.scaleY).toBeCloseTo(900 / 1440, 5);

    // Extreme 4x zoom on 4K still caps safely within MAX_PREVIEW_PIXELS (8MP)
    const zoomed = computePreviewBackingSize(3840, 2160, 15360, 8640, 2);
    expect(zoomed.backingW * zoomed.backingH).toBeLessThanOrEqual(8_050_000);
  });

  test("clampPointToBounds and clampAnnotationMove keep edge annotations inside image bounds", () => {
    const bounds = { x: 0, y: 0, width: 1000, height: 600 };
    expect(clampPointToBounds({ x: 1045, y: -12 }, bounds)).toEqual({ x: 1000, y: 0 });

    const rect: AnnotationItem = {
      kind: "rectangle",
      id: "r-edge",
      rect: { x: 850, y: 500, width: 120, height: 80 },
      stroke_color: { r: 244, g: 63, b: 94, a: 255 },
      fill_color: null,
      stroke_width: 6,
      corner_radius: 4,
    };
    const moved = clampAnnotationMove(rect, 200, 100, bounds);
    expect(moved.kind === "rectangle" && moved.rect).toEqual({
      x: 880,
      y: 520,
      width: 120,
      height: 80,
    });
  });
});
