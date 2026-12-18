import type {
  AnnotationItem,
  AnnotationScene,
  AspectRatioPreset,
  BackgroundSpec,
  LogicalPoint,
  NormalizedRect,
} from "../lib/types";
import { rgbaToCss } from "./presets";

export interface BeautifierLayout {
  canvasW: number;
  canvasH: number;
  cardX: number;
  cardY: number;
  cardW: number;
  cardH: number;
  imgX: number;
  imgY: number;
  imgW: number;
  imgH: number;
}

export type ItemHandle = "move" | "start" | "end" | "nw" | "ne" | "se" | "sw";

function aspectRatioValue(preset: AspectRatioPreset): number | null {
  switch (preset) {
    case "auto":
      return null;
    case "ratio16x9":
      return 16 / 9;
    case "ratio4x3":
      return 4 / 3;
    case "ratio1x1":
      return 1;
    case "ratio3x2":
      return 3 / 2;
  }
}

/**
 * Exact layout math mirrored 1-to-1 with `crates/kaptu-core/src/render.rs::compose_background`.
 */
export function computeBeautifierLayout(
  imgW: number,
  imgH: number,
  bg: BackgroundSpec,
): BeautifierLayout {
  if (!bg.enabled) {
    return {
      canvasW: imgW,
      canvasH: imgH,
      cardX: 0,
      cardY: 0,
      cardW: imgW,
      cardH: imgH,
      imgX: 0,
      imgY: 0,
      imgW,
      imgH,
    };
  }

  const inset = Math.max(0, bg.inset);
  const padding = Math.max(0, bg.padding);
  const cardW = imgW + inset * 2;
  const cardH = imgH + inset * 2;

  let canvasW = Math.ceil(cardW + padding * 2);
  let canvasH = Math.ceil(cardH + padding * 2);

  const ratio = aspectRatioValue(bg.aspect_ratio);
  if (ratio !== null) {
    const cur = canvasW / Math.max(1, canvasH);
    if (cur < ratio) {
      canvasW = Math.ceil(canvasH * ratio);
    } else if (cur > ratio) {
      canvasH = Math.ceil(canvasW / ratio);
    }
  }

  const cardX = Math.round((canvasW - cardW) * 0.5);
  const cardY = Math.round((canvasH - cardH) * 0.5);

  return {
    canvasW,
    canvasH,
    cardX,
    cardY,
    cardW,
    cardH,
    imgX: cardX + inset,
    imgY: cardY + inset,
    imgW,
    imgH,
  };
}

function distToSegment(p: LogicalPoint, a: LogicalPoint, b: LogicalPoint): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const lenSq = dx * dx + dy * dy;
  if (lenSq < 1e-4) return Math.hypot(p.x - a.x, p.y - a.y);
  const t = Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / lenSq));
  return Math.hypot(p.x - (a.x + t * dx), p.y - (a.y + t * dy));
}

const TEXT_FONT_FAMILY =
  '"Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", "Noto Sans CJK SC", "PingFang SC", sans-serif';

let textMeasureCtx: CanvasRenderingContext2D | null = null;

/** Measure rendered text width accurately for both Latin & CJK characters. */
export function measureAnnotationTextWidth(text: string, fontSize: number): number {
  const safeSize = Math.max(10, fontSize);
  if (!text) return safeSize * 2;
  if (typeof document !== "undefined") {
    if (!textMeasureCtx) {
      textMeasureCtx = document.createElement("canvas").getContext("2d");
    }
    if (textMeasureCtx) {
      textMeasureCtx.font = `600 ${safeSize}px ${TEXT_FONT_FAMILY}`;
      return Math.max(16, textMeasureCtx.measureText(text).width);
    }
  }
  // Headless fallback (e.g. Bun unit tests): CJK glyphs ~1.0em, Latin ~0.6em.
  let units = 0;
  for (const ch of text) {
    units += (ch.codePointAt(0) ?? 0) > 0x2e80 ? 1.0 : 0.6;
  }
  return Math.max(16, units * safeSize);
}

export function getItemBounds(item: AnnotationItem): NormalizedRect {
  switch (item.kind) {
    case "arrow":
    case "line": {
      const x = Math.min(item.start.x, item.end.x);
      const y = Math.min(item.start.y, item.end.y);
      return {
        x,
        y,
        width: Math.abs(item.end.x - item.start.x),
        height: Math.abs(item.end.y - item.start.y),
      };
    }
    case "rectangle":
    case "ellipse":
    case "pixelate":
    case "blur":
      return item.rect;
    case "counter":
      return {
        x: item.center.x - item.radius,
        y: item.center.y - item.radius,
        width: item.radius * 2,
        height: item.radius * 2,
      };
    case "text": {
      const hasPill = item.background_color !== null;
      const padX = hasPill ? 9 : 4;
      const padY = hasPill ? 5 : 2;
      const tw = measureAnnotationTextWidth(item.text, item.font_size);
      const th = item.font_size * 1.22;
      return {
        x: item.position.x - padX,
        y: item.position.y - padY,
        width: tw + padX * 2,
        height: th + padY * 2,
      };
    }
    case "freehand":
    case "highlighter": {
      if (item.points.length === 0) return { x: 0, y: 0, width: 0, height: 0 };
      let minX = item.points[0].x;
      let maxX = item.points[0].x;
      let minY = item.points[0].y;
      let maxY = item.points[0].y;
      for (const pt of item.points) {
        if (pt.x < minX) minX = pt.x;
        if (pt.x > maxX) maxX = pt.x;
        if (pt.y < minY) minY = pt.y;
        if (pt.y > maxY) maxY = pt.y;
      }
      return { x: minX, y: minY, width: maxX - minX, height: maxY - minY };
    }
  }
}

export function hitTestItemHandle(
  item: AnnotationItem,
  point: LogicalPoint,
  tolerance = 10,
): ItemHandle | null {
  if (item.kind === "arrow" || item.kind === "line") {
    if (Math.hypot(point.x - item.start.x, point.y - item.start.y) <= tolerance) return "start";
    if (Math.hypot(point.x - item.end.x, point.y - item.end.y) <= tolerance) return "end";
    if (distToSegment(point, item.start, item.end) <= Math.max(tolerance, item.stroke_width)) {
      return "move";
    }
    return null;
  }

  if (
    item.kind === "rectangle" ||
    item.kind === "ellipse" ||
    item.kind === "pixelate" ||
    item.kind === "blur"
  ) {
    const r = item.rect;
    if (Math.hypot(point.x - r.x, point.y - r.y) <= tolerance) return "nw";
    if (Math.hypot(point.x - (r.x + r.width), point.y - r.y) <= tolerance) return "ne";
    if (Math.hypot(point.x - (r.x + r.width), point.y - (r.y + r.height)) <= tolerance) return "se";
    if (Math.hypot(point.x - r.x, point.y - (r.y + r.height)) <= tolerance) return "sw";
    if (
      point.x >= r.x - 4 &&
      point.x <= r.x + r.width + 4 &&
      point.y >= r.y - 4 &&
      point.y <= r.y + r.height + 4
    ) {
      return "move";
    }
    return null;
  }

  if (item.kind === "counter") {
    return Math.hypot(point.x - item.center.x, point.y - item.center.y) <= item.radius + 6
      ? "move"
      : null;
  }

  if (item.kind === "text") {
    const b = getItemBounds(item);
    if (Math.hypot(point.x - b.x, point.y - b.y) <= tolerance) return "nw";
    if (Math.hypot(point.x - (b.x + b.width), point.y - b.y) <= tolerance) return "ne";
    if (Math.hypot(point.x - (b.x + b.width), point.y - (b.y + b.height)) <= tolerance) return "se";
    if (Math.hypot(point.x - b.x, point.y - (b.y + b.height)) <= tolerance) return "sw";
    return point.x >= b.x &&
      point.x <= b.x + b.width &&
      point.y >= b.y &&
      point.y <= b.y + b.height
      ? "move"
      : null;
  }

  const pts = item.points;
  const hitTol = Math.max(tolerance, item.stroke_width * 0.6);
  for (let i = 1; i < pts.length; i++) {
    if (distToSegment(point, pts[i - 1], pts[i]) <= hitTol) {
      return "move";
    }
  }
  return null;
}

export function translateAnnotationItem(
  item: AnnotationItem,
  dx: number,
  dy: number,
): AnnotationItem {
  switch (item.kind) {
    case "arrow":
    case "line":
      return {
        ...item,
        start: { x: item.start.x + dx, y: item.start.y + dy },
        end: { x: item.end.x + dx, y: item.end.y + dy },
      };
    case "rectangle":
    case "ellipse":
    case "pixelate":
    case "blur":
      return {
        ...item,
        rect: { ...item.rect, x: item.rect.x + dx, y: item.rect.y + dy },
      };
    case "counter":
      return { ...item, center: { x: item.center.x + dx, y: item.center.y + dy } };
    case "text":
      return { ...item, position: { x: item.position.x + dx, y: item.position.y + dy } };
    case "freehand":
    case "highlighter":
      return {
        ...item,
        points: item.points.map((p) => ({ x: p.x + dx, y: p.y + dy })),
      };
  }
}

export function resizeAnnotationItem(
  origin: AnnotationItem,
  handle: ItemHandle,
  startPoint: LogicalPoint,
  currentPoint: LogicalPoint,
): AnnotationItem {
  if (handle === "move") {
    return translateAnnotationItem(
      origin,
      currentPoint.x - startPoint.x,
      currentPoint.y - startPoint.y,
    );
  }

  if (origin.kind === "arrow" || origin.kind === "line") {
    if (handle === "start") return { ...origin, start: { ...currentPoint } };
    if (handle === "end") return { ...origin, end: { ...currentPoint } };
    return origin;
  }

  if (
    origin.kind === "rectangle" ||
    origin.kind === "ellipse" ||
    origin.kind === "pixelate" ||
    origin.kind === "blur"
  ) {
    let left = origin.rect.x;
    let right = origin.rect.x + origin.rect.width;
    let top = origin.rect.y;
    let bottom = origin.rect.y + origin.rect.height;

    if (handle.includes("w")) left = currentPoint.x;
    if (handle.includes("e")) right = currentPoint.x;
    if (handle.includes("n")) top = currentPoint.y;
    if (handle.includes("s")) bottom = currentPoint.y;

    return {
      ...origin,
      rect: {
        x: Math.min(left, right),
        y: Math.min(top, bottom),
        width: Math.max(4, Math.abs(right - left)),
        height: Math.max(4, Math.abs(bottom - top)),
      },
    };
  }

  if (origin.kind === "text") {
    const b = getItemBounds(origin);
    const dy = handle.includes("n") ? startPoint.y - currentPoint.y : currentPoint.y - startPoint.y;
    const dx = handle.includes("w") ? startPoint.x - currentPoint.x : currentPoint.x - startPoint.x;
    const scaleDelta =
      Math.abs(dy) >= Math.abs(dx) ? dy / Math.max(20, b.height) : dx / Math.max(40, b.width);
    const nextFont = Math.max(10, Math.min(120, Math.round(origin.font_size * (1 + scaleDelta))));
    const nextPos = {
      x: handle.includes("w")
        ? origin.position.x - (nextFont - origin.font_size) * 0.5
        : origin.position.x,
      y: handle.includes("n")
        ? origin.position.y - (nextFont - origin.font_size) * 1.2
        : origin.position.y,
    };
    return { ...origin, position: nextPos, font_size: nextFont };
  }

  return origin;
}

/**
 * Pure TypeScript Canvas 2D renderer for the Annotation Editor & Background Beautifier.
 *
 * Uses strictly Canvas 2D (zero WebGL) and mirrors `crates/kaptu-core/src/render.rs`
 * so live interactive previews match Rust exports pixel-for-pixel.
 */
// Cap interactive Canvas 2D backing store by total pixel area (~8MP) + WebKit 16384px axis limit
// instead of a single max-axis cap, so tall scrolling screenshots stay razor-sharp and readable!
const MAX_PREVIEW_PIXELS = 8_000_000;
const MAX_CANVAS_AXIS = 16_384;

export class AnnotationCanvasEngine {
  private canvas: HTMLCanvasElement | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private sourceImage: HTMLImageElement | null = null;
  private sourceVersion = 0;
  private baseCacheCanvas: HTMLCanvasElement | null = null;
  private baseCacheCtx: CanvasRenderingContext2D | null = null;
  private baseCacheKey = "";
  private fxCanvas: HTMLCanvasElement | null = null;
  private fxCtx: CanvasRenderingContext2D | null = null;
  private edgeColor = "rgb(24, 26, 34)";
  private layout: BeautifierLayout = {
    canvasW: 1,
    canvasH: 1,
    cardX: 0,
    cardY: 0,
    cardW: 1,
    cardH: 1,
    imgX: 0,
    imgY: 0,
    imgW: 1,
    imgH: 1,
  };

  attach(canvas: HTMLCanvasElement): void {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d", { alpha: true });
    this.baseCacheKey = "";
  }

  detach(): void {
    this.canvas = null;
    this.ctx = null;
    this.sourceImage = null;
    this.baseCacheCanvas = null;
    this.baseCacheCtx = null;
    this.baseCacheKey = "";
    this.fxCanvas = null;
    this.fxCtx = null;
  }

  setSourceImage(img: HTMLImageElement): void {
    this.sourceImage = img;
    this.sourceVersion += 1;
    this.baseCacheKey = "";
    this.edgeColor = "rgb(24, 26, 34)";

    // Sample only a 1x1 pixel in a tiny throwaway canvas so the full-resolution
    // source image remains GPU-resident (never forced into CPU software RAM on WKWebView).
    try {
      const sample = document.createElement("canvas");
      sample.width = 1;
      sample.height = 1;
      const sctx = sample.getContext("2d");
      if (sctx) {
        sctx.drawImage(img, 0, 0, 1, 1, 0, 0, 1, 1);
        const px = sctx.getImageData(0, 0, 1, 1).data;
        if ((px[3] ?? 0) > 200) {
          this.edgeColor = `rgb(${px[0]}, ${px[1]}, ${px[2]})`;
        }
      }
    } catch {
      this.edgeColor = "rgb(24, 26, 34)";
    }
  }

  getLayout(): BeautifierLayout {
    return this.layout;
  }

  /**
   * Convert a canvas DOM event point into source-image pixel coordinates
   * (accounting for display scaling, background padding/inset, and active crop).
   */
  clientToImagePoint(
    clientX: number,
    clientY: number,
    crop: NormalizedRect | null,
    cachedRect?: DOMRect | null,
  ): LogicalPoint | null {
    if (!this.canvas) return null;
    const rect = cachedRect ?? this.canvas.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;

    const canvasX = ((clientX - rect.left) / rect.width) * this.layout.canvasW;
    const canvasY = ((clientY - rect.top) / rect.height) * this.layout.canvasH;
    const ox = crop ? crop.x : 0;
    const oy = crop ? crop.y : 0;
    return {
      x: canvasX - this.layout.imgX + ox,
      y: canvasY - this.layout.imgY + oy,
    };
  }

  private ensureBaseCache(
    cropX: number,
    cropY: number,
    imgW: number,
    imgH: number,
    layout: BeautifierLayout,
    bg: BackgroundSpec,
    backingW: number,
    backingH: number,
    scale: number,
  ): void {
    if (!this.sourceImage) return;
    const fillKey =
      bg.fill.type === "solid"
        ? `s:${bg.fill.color.r},${bg.fill.color.g},${bg.fill.color.b},${bg.fill.color.a}`
        : bg.fill.type === "linear_gradient"
          ? `g:${bg.fill.angle_deg}:${bg.fill.stops.map((s) => `${s.offset},${s.color.r},${s.color.g},${s.color.b}`).join("|")}`
          : "t";
    const key = `${this.sourceVersion}|${cropX},${cropY},${imgW},${imgH}|${backingW}x${backingH}|${bg.enabled}|${bg.padding}|${bg.inset}|${bg.corner_radius}|${bg.shadow_blur}|${bg.shadow_opacity}|${bg.aspect_ratio}|${fillKey}`;
    if (this.baseCacheKey === key && this.baseCacheCanvas) {
      return;
    }

    if (!this.baseCacheCanvas) {
      this.baseCacheCanvas = document.createElement("canvas");
      this.baseCacheCtx = this.baseCacheCanvas.getContext("2d", { alpha: true });
    }
    const bCanvas = this.baseCacheCanvas;
    const bCtx = this.baseCacheCtx;
    if (!bCtx) return;

    if (bCanvas.width !== backingW || bCanvas.height !== backingH) {
      bCanvas.width = backingW;
      bCanvas.height = backingH;
    }

    bCtx.setTransform(scale, 0, 0, scale, 0, 0);
    bCtx.clearRect(0, 0, layout.canvasW, layout.canvasH);

    // 1. Background fill & drop shadow (cached offscreen so annotation drags never re-blur shadows!)
    if (bg.enabled) {
      this.drawBackgroundFill(bCtx, layout.canvasW, layout.canvasH, bg);
      this.drawDropShadowAndInset(bCtx, layout, bg);
    }

    // 2. Clipped base screenshot
    bCtx.save();
    const cornerR = bg.enabled
      ? bg.inset > 0.5
        ? Math.max(0, bg.corner_radius - bg.inset * 0.6)
        : Math.max(0, bg.corner_radius)
      : 0;
    bCtx.beginPath();
    if (cornerR > 0.5) {
      bCtx.roundRect(layout.imgX, layout.imgY, imgW, imgH, cornerR);
    } else {
      bCtx.rect(layout.imgX, layout.imgY, imgW, imgH);
    }
    bCtx.clip();
    bCtx.drawImage(
      this.sourceImage,
      cropX,
      cropY,
      imgW,
      imgH,
      layout.imgX,
      layout.imgY,
      imgW,
      imgH,
    );
    bCtx.restore();

    this.baseCacheKey = key;
  }

  private getFxContext(w: number, h: number): CanvasRenderingContext2D | null {
    if (!this.fxCanvas) {
      this.fxCanvas = document.createElement("canvas");
      this.fxCtx = this.fxCanvas.getContext("2d", { alpha: true });
    }
    if (!this.fxCanvas || !this.fxCtx) return null;
    if (this.fxCanvas.width !== w || this.fxCanvas.height !== h) {
      this.fxCanvas.width = w;
      this.fxCanvas.height = h;
    }
    return this.fxCtx;
  }

  render(
    scene: AnnotationScene,
    bg: BackgroundSpec,
    selectedId: string | null,
    draftItem: AnnotationItem | null,
    cropDraft: NormalizedRect | null,
  ): void {
    if (!this.canvas || !this.ctx || !this.sourceImage) return;

    const srcW = this.sourceImage.naturalWidth;
    const srcH = this.sourceImage.naturalHeight;
    if (srcW <= 0 || srcH <= 0) return;

    const crop = scene.crop;
    const cropX = crop ? Math.max(0, Math.floor(crop.x)) : 0;
    const cropY = crop ? Math.max(0, Math.floor(crop.y)) : 0;
    const imgW = crop ? Math.max(1, Math.min(srcW - cropX, Math.round(crop.width))) : srcW;
    const imgH = crop ? Math.max(1, Math.min(srcH - cropY, Math.round(crop.height))) : srcH;

    const layout = computeBeautifierLayout(imgW, imgH, bg);
    this.layout = layout;

    const area = layout.canvasW * layout.canvasH;
    const areaScale = area > MAX_PREVIEW_PIXELS ? Math.sqrt(MAX_PREVIEW_PIXELS / area) : 1;
    const axisScale = Math.min(1, MAX_CANVAS_AXIS / Math.max(layout.canvasW, layout.canvasH));
    const scale = Math.min(1, areaScale, axisScale);

    const backingW = Math.max(1, Math.round(layout.canvasW * scale));
    const backingH = Math.max(1, Math.round(layout.canvasH * scale));

    if (this.canvas.width !== backingW || this.canvas.height !== backingH) {
      this.canvas.width = backingW;
      this.canvas.height = backingH;
    }

    this.ensureBaseCache(cropX, cropY, imgW, imgH, layout, bg, backingW, backingH, scale);

    const ctx = this.ctx;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, backingW, backingH);

    // 1. Single GPU blit of cached background + shadow + base screenshot
    if (this.baseCacheCanvas) {
      ctx.drawImage(this.baseCacheCanvas, 0, 0);
    }

    ctx.setTransform(scale, 0, 0, scale, 0, 0);

    // 2. Clipped Redactions + Vector Annotations
    const allItems = draftItem ? [...scene.items, draftItem] : scene.items;
    const hasOverlay =
      allItems.length > 0 || Boolean(cropDraft && cropDraft.width > 0 && cropDraft.height > 0);
    const offsetX = layout.imgX - cropX;
    const offsetY = layout.imgY - cropY;

    if (hasOverlay) {
      ctx.save();
      const cornerR = bg.enabled
        ? bg.inset > 0.5
          ? Math.max(0, bg.corner_radius - bg.inset * 0.6)
          : Math.max(0, bg.corner_radius)
        : 0;

      ctx.beginPath();
      if (cornerR > 0.5) {
        ctx.roundRect(layout.imgX, layout.imgY, imgW, imgH, cornerR);
      } else {
        ctx.rect(layout.imgX, layout.imgY, imgW, imgH);
      }
      ctx.clip();

      // 2a. Redactions (Pixelate & Blur)
      for (const item of allItems) {
        if (item.kind === "pixelate") {
          this.drawPixelatePreview(ctx, item.rect, item.block_size, offsetX, offsetY);
        } else if (item.kind === "blur") {
          this.drawBlurPreview(ctx, item.rect, item.radius, offsetX, offsetY);
        }
      }

      // 2b. Vector Annotations
      for (const item of allItems) {
        this.drawVectorItem(ctx, item, offsetX, offsetY);
      }

      // 2c. Clean crop guide frame (no dark dimming mask while editing)
      if (cropDraft && cropDraft.width > 0 && cropDraft.height > 0) {
        const cx = cropDraft.x + offsetX;
        const cy = cropDraft.y + offsetY;
        const right = cx + cropDraft.width;
        const bottom = cy + cropDraft.height;
        const arm = Math.min(14, Math.max(6, Math.min(cropDraft.width, cropDraft.height) * 0.25));
        ctx.save();
        ctx.strokeStyle = "rgba(56, 189, 248, 0.9)";
        ctx.lineWidth = 1.5;
        ctx.setLineDash([5, 4]);
        ctx.strokeRect(cx + 0.5, cy + 0.5, cropDraft.width - 1, cropDraft.height - 1);
        ctx.setLineDash([]);
        ctx.strokeStyle = "#ffffff";
        ctx.lineWidth = 2.5;
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.beginPath();
        ctx.moveTo(cx, cy + arm);
        ctx.lineTo(cx, cy);
        ctx.lineTo(cx + arm, cy);
        ctx.moveTo(right - arm, cy);
        ctx.lineTo(right, cy);
        ctx.lineTo(right, cy + arm);
        ctx.moveTo(right, bottom - arm);
        ctx.lineTo(right, bottom);
        ctx.lineTo(right - arm, bottom);
        ctx.moveTo(cx + arm, bottom);
        ctx.lineTo(cx, bottom);
        ctx.lineTo(cx, bottom - arm);
        ctx.stroke();
        ctx.restore();
      }

      ctx.restore();
    }

    // 3. Selection handles (rendered unclipped on top so handles remain clearly visible)
    if (selectedId) {
      const selected = allItems.find((it) => it.id === selectedId);
      if (selected) {
        this.drawSelectionChrome(ctx, selected, offsetX, offsetY);
      }
    }
  }

  private drawBackgroundFill(
    ctx: CanvasRenderingContext2D,
    w: number,
    h: number,
    bg: BackgroundSpec,
  ): void {
    const fill = bg.fill;
    if (fill.type === "transparent") return;
    if (fill.type === "solid") {
      ctx.fillStyle = rgbaToCss(fill.color);
      ctx.fillRect(0, 0, w, h);
      return;
    }
    if (fill.stops.length >= 2) {
      const rad = ((fill.angle_deg - 90) * Math.PI) / 180;
      const dx = Math.cos(rad);
      const dy = Math.sin(rad);
      const halfDiag = (Math.abs(w * dx) + Math.abs(h * dy)) * 0.5;
      const cx = w * 0.5;
      const cy = h * 0.5;
      const grad = ctx.createLinearGradient(
        cx - dx * halfDiag,
        cy - dy * halfDiag,
        cx + dx * halfDiag,
        cy + dy * halfDiag,
      );
      for (const stop of fill.stops) {
        grad.addColorStop(Math.max(0, Math.min(1, stop.offset)), rgbaToCss(stop.color));
      }
      ctx.fillStyle = grad;
      ctx.fillRect(0, 0, w, h);
    }
  }

  private drawDropShadowAndInset(
    ctx: CanvasRenderingContext2D,
    layout: BeautifierLayout,
    bg: BackgroundSpec,
  ): void {
    ctx.save();
    if (bg.shadow_blur > 0.5 && bg.shadow_opacity > 0.01) {
      ctx.shadowColor = `rgba(0, 0, 0, ${bg.shadow_opacity})`;
      ctx.shadowBlur = bg.shadow_blur;
      ctx.shadowOffsetY = Math.round(bg.shadow_blur * 0.28);
    }
    ctx.fillStyle = bg.inset > 0.5 ? this.edgeColor : "rgba(0, 0, 0, 1)";
    ctx.beginPath();
    ctx.roundRect(
      layout.cardX,
      layout.cardY,
      layout.cardW,
      layout.cardH,
      Math.max(0, bg.corner_radius),
    );
    ctx.fill();
    ctx.restore();
  }

  private drawPixelatePreview(
    ctx: CanvasRenderingContext2D,
    rect: NormalizedRect,
    blockSize: number,
    ox: number,
    oy: number,
  ): void {
    if (!this.sourceImage) return;
    const x0 = Math.max(0, Math.floor(rect.x));
    const y0 = Math.max(0, Math.floor(rect.y));
    const rw = Math.min(this.sourceImage.naturalWidth - x0, Math.ceil(rect.width));
    const rh = Math.min(this.sourceImage.naturalHeight - y0, Math.ceil(rect.height));
    if (rw <= 0 || rh <= 0) return;

    const block = Math.max(2, Math.round(blockSize));
    const cols = Math.max(1, Math.round(rw / block));
    const rows = Math.max(1, Math.round(rh / block));
    const fxCtx = this.getFxContext(cols, rows);
    if (!fxCtx || !this.fxCanvas) return;

    // GPU-accelerated downscale + nearest-neighbor upscale (100x faster than JS getImageData loops).
    fxCtx.filter = "none";
    fxCtx.imageSmoothingEnabled = true;
    fxCtx.clearRect(0, 0, cols, rows);
    fxCtx.drawImage(this.sourceImage, x0, y0, rw, rh, 0, 0, cols, rows);

    ctx.save();
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(this.fxCanvas, 0, 0, cols, rows, x0 + ox, y0 + oy, rw, rh);
    ctx.restore();
  }

  private drawBlurPreview(
    ctx: CanvasRenderingContext2D,
    rect: NormalizedRect,
    radius: number,
    ox: number,
    oy: number,
  ): void {
    if (!this.sourceImage || rect.width <= 1 || rect.height <= 1) return;
    const srcW = this.sourceImage.naturalWidth;
    const srcH = this.sourceImage.naturalHeight;
    const pad = Math.ceil(Math.max(4, radius * 2));
    const sx = Math.max(0, Math.floor(rect.x - pad));
    const sy = Math.max(0, Math.floor(rect.y - pad));
    const sx2 = Math.min(srcW, Math.ceil(rect.x + rect.width + pad));
    const sy2 = Math.min(srcH, Math.ceil(rect.y + rect.height + pad));
    const sw = sx2 - sx;
    const sh = sy2 - sy;
    if (sw <= 1 || sh <= 1) return;

    // Blur only the small cropped patch at half-resolution (30-50x faster on macOS WKWebView).
    const patchScale = Math.min(0.5, 512 / Math.max(sw, sh));
    const pw = Math.max(2, Math.round(sw * patchScale));
    const ph = Math.max(2, Math.round(sh * patchScale));
    const fxCtx = this.getFxContext(pw, ph);
    if (!fxCtx || !this.fxCanvas) return;

    fxCtx.clearRect(0, 0, pw, ph);
    fxCtx.imageSmoothingEnabled = true;
    fxCtx.filter = `blur(${Math.max(1, radius * 0.75 * patchScale).toFixed(2)}px)`;
    fxCtx.drawImage(this.sourceImage, sx, sy, sw, sh, 0, 0, pw, ph);
    fxCtx.filter = "none";

    ctx.save();
    ctx.beginPath();
    ctx.rect(rect.x + ox, rect.y + oy, rect.width, rect.height);
    ctx.clip();
    ctx.drawImage(this.fxCanvas, 0, 0, pw, ph, sx + ox, sy + oy, sw, sh);
    ctx.restore();
  }

  private drawVectorItem(
    ctx: CanvasRenderingContext2D,
    item: AnnotationItem,
    ox: number,
    oy: number,
  ): void {
    ctx.save();
    switch (item.kind) {
      case "line":
        ctx.strokeStyle = rgbaToCss(item.color);
        ctx.lineWidth = Math.max(1, item.stroke_width);
        ctx.lineCap = "round";
        ctx.beginPath();
        ctx.moveTo(item.start.x + ox, item.start.y + oy);
        ctx.lineTo(item.end.x + ox, item.end.y + oy);
        ctx.stroke();
        break;

      case "arrow": {
        const sx = item.start.x + ox;
        const sy = item.start.y + oy;
        const ex = item.end.x + ox;
        const ey = item.end.y + oy;
        const dx = ex - sx;
        const dy = ey - sy;
        const len = Math.hypot(dx, dy);
        if (len < 2) break;

        const ux = dx / len;
        const uy = dy / len;
        const px = -uy;
        const py = ux;

        // Bold CleanShot-inspired tapered arrow with swept concave wings & rounded tail
        const headLen = Math.min(len * 0.56, Math.max(26, Math.min(76, item.stroke_width * 6.8)));
        const wingHalf = headLen * 0.48;
        const neckHalf = Math.min(wingHalf * 0.46, Math.max(4, item.stroke_width * 1.15));
        const tailHalf = Math.max(2, neckHalf * 0.4);
        const neckDist = headLen * 0.78;

        const wingBaseX = ex - ux * headLen;
        const wingBaseY = ey - uy * headLen;
        const neckX = ex - ux * neckDist;
        const neckY = ey - uy * neckDist;

        ctx.shadowColor = "rgba(0, 0, 0, 0.32)";
        ctx.shadowBlur = 5;
        ctx.shadowOffsetY = 1.5;
        ctx.fillStyle = rgbaToCss(item.color);

        ctx.beginPath();
        ctx.moveTo(ex, ey);
        ctx.lineTo(wingBaseX + px * wingHalf, wingBaseY + py * wingHalf);
        ctx.lineTo(neckX + px * neckHalf, neckY + py * neckHalf);
        ctx.lineTo(sx + px * tailHalf, sy + py * tailHalf);
        ctx.quadraticCurveTo(
          sx - ux * tailHalf * 1.1,
          sy - uy * tailHalf * 1.1,
          sx - px * tailHalf,
          sy - py * tailHalf,
        );
        ctx.lineTo(neckX - px * neckHalf, neckY - py * neckHalf);
        ctx.lineTo(wingBaseX - px * wingHalf, wingBaseY - py * wingHalf);
        ctx.closePath();
        ctx.fill();
        break;
      }

      case "rectangle":
        ctx.beginPath();
        ctx.roundRect(
          item.rect.x + ox,
          item.rect.y + oy,
          item.rect.width,
          item.rect.height,
          Math.max(0, item.corner_radius),
        );
        if (item.fill_color) {
          ctx.fillStyle = rgbaToCss(item.fill_color);
          ctx.fill();
        }
        if (item.stroke_width > 0) {
          ctx.strokeStyle = rgbaToCss(item.stroke_color);
          ctx.lineWidth = item.stroke_width;
          ctx.stroke();
        }
        break;

      case "ellipse": {
        const cx = item.rect.x + item.rect.width * 0.5 + ox;
        const cy = item.rect.y + item.rect.height * 0.5 + oy;
        ctx.beginPath();
        ctx.ellipse(
          cx,
          cy,
          Math.max(0.5, item.rect.width * 0.5),
          Math.max(0.5, item.rect.height * 0.5),
          0,
          0,
          Math.PI * 2,
        );
        if (item.fill_color) {
          ctx.fillStyle = rgbaToCss(item.fill_color);
          ctx.fill();
        }
        if (item.stroke_width > 0) {
          ctx.strokeStyle = rgbaToCss(item.stroke_color);
          ctx.lineWidth = item.stroke_width;
          ctx.stroke();
        }
        break;
      }

      case "freehand":
      case "highlighter": {
        if (item.points.length === 0) break;
        const c =
          item.kind === "highlighter"
            ? { ...item.color, a: 96 }
            : item.color;
        ctx.strokeStyle = rgbaToCss(c);
        ctx.lineWidth =
          item.kind === "highlighter"
            ? Math.max(10, item.stroke_width)
            : Math.max(1, item.stroke_width);
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.beginPath();
        ctx.moveTo(item.points[0].x + ox, item.points[0].y + oy);
        for (let i = 1; i < item.points.length; i++) {
          ctx.lineTo(item.points[i].x + ox, item.points[i].y + oy);
        }
        ctx.stroke();
        break;
      }

      case "counter": {
        const cx = item.center.x + ox;
        const cy = item.center.y + oy;
        const r = Math.max(10, item.radius);
        ctx.shadowColor = "rgba(0, 0, 0, 0.36)";
        ctx.shadowBlur = 6;
        ctx.shadowOffsetY = 2;
        ctx.fillStyle = rgbaToCss(item.color);
        ctx.beginPath();
        ctx.arc(cx, cy, r, 0, Math.PI * 2);
        ctx.fill();

        ctx.shadowColor = "transparent";
        ctx.strokeStyle = "#ffffff";
        ctx.lineWidth = 2;
        ctx.stroke();

        ctx.fillStyle = "#ffffff";
        ctx.font = `700 ${Math.round(r * 1.15)}px "Inter", sans-serif`;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(String(item.number), cx, cy + 0.5);
        break;
      }

      case "text": {
        if (!item.text) break;
        const x = item.position.x + ox;
        const y = item.position.y + oy;
        ctx.font = `600 ${Math.max(10, item.font_size)}px ${TEXT_FONT_FAMILY}`;
        ctx.textBaseline = "top";
        const tw = ctx.measureText(item.text).width;
        const th = item.font_size * 1.22;
        if (item.background_color) {
          ctx.fillStyle = rgbaToCss(item.background_color);
          ctx.beginPath();
          ctx.roundRect(x - 9, y - 5, tw + 18, th + 10, 7);
          ctx.fill();
        }
        ctx.fillStyle = rgbaToCss(item.color);
        ctx.fillText(item.text, x, y);
        break;
      }

      case "pixelate":
      case "blur":
        break;
    }
    ctx.restore();
  }

  private drawSelectionChrome(
    ctx: CanvasRenderingContext2D,
    item: AnnotationItem,
    ox: number,
    oy: number,
  ): void {
    ctx.save();
    ctx.strokeStyle = "#38bdf8";
    ctx.lineWidth = 1.5;

    const drawHandle = (hx: number, hy: number) => {
      ctx.fillStyle = "#f8fafc";
      ctx.strokeStyle = "#0ea5e9";
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.arc(hx, hy, 5, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    };

    if (item.kind === "arrow" || item.kind === "line") {
      drawHandle(item.start.x + ox, item.start.y + oy);
      drawHandle(item.end.x + ox, item.end.y + oy);
    } else {
      const b = getItemBounds(item);
      ctx.setLineDash([4, 3]);
      ctx.strokeRect(b.x + ox - 3, b.y + oy - 3, b.width + 6, b.height + 6);
      ctx.setLineDash([]);
      if (
        item.kind === "rectangle" ||
        item.kind === "ellipse" ||
        item.kind === "pixelate" ||
        item.kind === "blur" ||
        item.kind === "text"
      ) {
        drawHandle(b.x + ox, b.y + oy);
        drawHandle(b.x + b.width + ox, b.y + oy);
        drawHandle(b.x + b.width + ox, b.y + b.height + oy);
        drawHandle(b.x + ox, b.y + b.height + oy);
      }
    }
    ctx.restore();
  }
}
