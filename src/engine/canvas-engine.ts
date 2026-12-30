import type { AnnotationScene, LogicalPoint, NormalizedRect } from "../lib/types";
import { HistoryStack } from "./history";

export interface SelectionState {
  rect: NormalizedRect | null;
  hoveredRect: NormalizedRect | null;
  hoveredLabel: string | null;
  cursor: LogicalPoint | null;
  isInteracting: boolean;
  showLoupe: boolean;
}

export interface PixelSample {
  r: number;
  g: number;
  b: number;
  hex: string;
  physX: number;
  physY: number;
}

const toHexByte = (v: number): string => v.toString(16).padStart(2, "0").toUpperCase();

/**
 * Pure TypeScript Canvas 2D engine decoupled from Svelte UI components.
 *
 * Strictly uses Canvas 2D (never WebGL) to guarantee consistent rendering and
 * zero driver/compositor artifacts across WebKitGTK, WKWebView, and WebView2.
 */
export class CanvasEngine {
  private canvas: HTMLCanvasElement | null = null;
  private ctx: CanvasRenderingContext2D | null = null;
  private frameImage: HTMLImageElement | null = null;
  private sourceCanvas: HTMLCanvasElement | null = null;
  private sourceCtx: CanvasRenderingContext2D | null = null;
  private rafId: number | null = null;
  private dirty = true;
  private hudExclusionRect: NormalizedRect | null = null;

  public selection: SelectionState = {
    rect: null,
    hoveredRect: null,
    hoveredLabel: null,
    cursor: null,
    isInteracting: false,
    showLoupe: true,
  };

  public readonly history: HistoryStack<AnnotationScene>;

  constructor(initialScene?: AnnotationScene) {
    this.history = new HistoryStack<AnnotationScene>(
      initialScene ?? {
        source_width: 0,
        source_height: 0,
        crop: null,
        items: [],
      },
    );
  }

  attach(canvas: HTMLCanvasElement): void {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d", { alpha: true });
    this.resizeToContainer();
    this.invalidate();
  }

  detach(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.frameImage = null;
    this.sourceCanvas = null;
    this.sourceCtx = null;
    this.ctx = null;
    this.canvas = null;
  }

  setFrameImage(img: HTMLImageElement | null): void {
    this.frameImage = img;
    if (this.sourceCanvas) {
      this.sourceCanvas.width = 0;
      this.sourceCanvas.height = 0;
    }
    if (img && img.complete && img.naturalWidth > 0) {
      const offscreen = document.createElement("canvas");
      offscreen.width = img.naturalWidth;
      offscreen.height = img.naturalHeight;
      const offCtx = offscreen.getContext("2d", { willReadFrequently: true });
      if (offCtx) {
        offCtx.drawImage(img, 0, 0);
        this.sourceCanvas = offscreen;
        this.sourceCtx = offCtx;
      }
    } else {
      this.sourceCanvas = null;
      this.sourceCtx = null;
    }
    this.invalidate();
  }

  /** Shrink display & offscreen canvases back to 1x1 when the overlay hides so WebKit releases 4K backing RAM. */
  releaseIdleBuffers(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.frameImage = null;
    if (this.sourceCanvas) {
      this.sourceCanvas.width = 0;
      this.sourceCanvas.height = 0;
      this.sourceCanvas = null;
      this.sourceCtx = null;
    }
    if (this.canvas) {
      this.canvas.width = 1;
      this.canvas.height = 1;
    }
    this.selection.rect = null;
    this.selection.hoveredRect = null;
    this.selection.hoveredLabel = null;
    this.selection.isInteracting = false;
    this.selection.showLoupe = false;
  }

  resizeToContainer(): void {
    if (!this.canvas || !this.ctx) return;
    const dpr = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.floor(this.canvas.clientWidth));
    const height = Math.max(1, Math.floor(this.canvas.clientHeight));

    this.canvas.width = Math.floor(width * dpr);
    this.canvas.height = Math.floor(height * dpr);
    this.ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    this.invalidate();
  }

  /** Shrink the pre-warmed overlay `<canvas>` backing store down to 1×1 and drop any decoded
   *  4K frame bitmap when hidden so WebKitGTK frees ~33–66 MB of Skia/GPU surface RAM at idle. */
  releaseBackingStore(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.dirty = false;
    this.frameImage = null;
    if (this.sourceCanvas) {
      this.sourceCanvas.width = 1;
      this.sourceCanvas.height = 1;
      this.sourceCanvas = null;
      this.sourceCtx = null;
    }
    this.selection.rect = null;
    this.selection.hoveredRect = null;
    this.selection.hoveredLabel = null;
    this.selection.isInteracting = false;
    this.selection.showLoupe = false;
    if (this.canvas) {
      this.canvas.width = 1;
      this.canvas.height = 1;
    }
  }

  setSelection(rect: NormalizedRect | null): void {
    this.selection.rect = rect;
    this.invalidate();
  }

  setHoveredWindow(rect: NormalizedRect | null, label: string | null): void {
    this.selection.hoveredRect = rect;
    this.selection.hoveredLabel = label;
    this.invalidate();
  }

  setCursor(point: LogicalPoint | null): void {
    this.selection.cursor = point;
    this.invalidate();
  }

  setShowLoupe(show: boolean): void {
    if (this.selection.showLoupe === show) return;
    this.selection.showLoupe = show;
    this.invalidate();
  }

  setHudExclusionRect(rect: NormalizedRect | null): void {
    this.hudExclusionRect = rect;
  }

  /** Sample the exact physical RGB & HEX color under a logical viewport point. */
  samplePixelAt(logicalPoint: LogicalPoint): PixelSample | null {
    if (!this.canvas || !this.sourceCanvas || !this.sourceCtx) return null;
    const vw = Math.max(1, this.canvas.clientWidth);
    const vh = Math.max(1, this.canvas.clientHeight);
    const sx = this.sourceCanvas.width / vw;
    const sy = this.sourceCanvas.height / vh;

    const physX = Math.max(
      0,
      Math.min(this.sourceCanvas.width - 1, Math.floor(logicalPoint.x * sx)),
    );
    const physY = Math.max(
      0,
      Math.min(this.sourceCanvas.height - 1, Math.floor(logicalPoint.y * sy)),
    );

    try {
      const data = this.sourceCtx.getImageData(physX, physY, 1, 1).data;
      const r = data[0] ?? 0;
      const g = data[1] ?? 0;
      const b = data[2] ?? 0;
      return {
        r,
        g,
        b,
        hex: `#${toHexByte(r)}${toHexByte(g)}${toHexByte(b)}`,
        physX,
        physY,
      };
    } catch {
      // Never suppress the magnifier grid if a platform WebView restricts getImageData.
      return {
        r: 0,
        g: 0,
        b: 0,
        hex: "------",
        physX,
        physY,
      };
    }
  }

  /** Synchronous immediate render used before revealing the overlay (zero flash). */
  renderNow(): void {
    this.dirty = false;
    this.render();
  }

  invalidate(): void {
    this.dirty = true;
    if (this.rafId === null) {
      this.rafId = requestAnimationFrame(() => {
        this.rafId = null;
        if (this.dirty) {
          this.dirty = false;
          this.render();
        }
      });
    }
  }

  private render(): void {
    if (!this.canvas || !this.ctx) return;
    const ctx = this.ctx;
    const width = this.canvas.clientWidth;
    const height = this.canvas.clientHeight;

    ctx.clearRect(0, 0, width, height);

    if (this.frameImage && this.frameImage.complete && this.frameImage.naturalWidth > 0) {
      ctx.drawImage(this.frameImage, 0, 0, width, height);
    }

    this.renderScrim(ctx, width, height);
    this.renderSelectionOrHover(ctx);
    this.renderCrosshairs(ctx, width, height);
    this.renderMagnifier(ctx, width, height);
  }

  private renderScrim(ctx: CanvasRenderingContext2D, width: number, height: number): void {
    const sel = this.selection.rect;
    const highlight =
      sel && sel.width > 0 && sel.height > 0 ? sel : this.selection.hoveredRect;

    ctx.fillStyle = "rgba(8, 10, 16, 0.44)";
    if (highlight && highlight.width > 0 && highlight.height > 0) {
      ctx.save();
      ctx.beginPath();
      ctx.rect(0, 0, width, height);
      ctx.rect(highlight.x, highlight.y, highlight.width, highlight.height);
      ctx.fill("evenodd");
      ctx.restore();
    } else {
      ctx.fillRect(0, 0, width, height);
    }
  }

  private renderSelectionOrHover(ctx: CanvasRenderingContext2D): void {
    const sel = this.selection.rect;
    if (sel && sel.width > 0 && sel.height > 0) {
      const left = sel.x;
      const top = sel.y;
      const right = sel.x + sel.width;
      const bottom = sel.y + sel.height;

      // Subtle crisp perimeter hairline
      ctx.save();
      ctx.strokeStyle = "rgba(0, 0, 0, 0.35)";
      ctx.lineWidth = 2;
      ctx.strokeRect(left + 0.5, top + 0.5, sel.width - 1, sel.height - 1);

      ctx.strokeStyle = "rgba(255, 255, 255, 0.32)";
      ctx.lineWidth = 1;
      ctx.strokeRect(left + 0.5, top + 0.5, sel.width - 1, sel.height - 1);
      ctx.restore();

      // Subtle rule-of-thirds guides while actively dragging/resizing
      if (this.selection.isInteracting && sel.width >= 90 && sel.height >= 90) {
        ctx.save();
        ctx.strokeStyle = "rgba(255, 255, 255, 0.18)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        for (const frac of [1 / 3, 2 / 3]) {
          const gx = Math.round(left + sel.width * frac) + 0.5;
          const gy = Math.round(top + sel.height * frac) + 0.5;
          ctx.moveTo(gx, top + 1);
          ctx.lineTo(gx, bottom - 1);
          ctx.moveTo(left + 1, gy);
          ctx.lineTo(right - 1, gy);
        }
        ctx.stroke();
        ctx.restore();
      }

      // Crisp white L-shaped corner brackets & pill-shaped edge ticks
      const arm = Math.min(13, Math.max(6, Math.min(sel.width, sel.height) * 0.25));
      const tickHalf = Math.min(7, Math.max(4, Math.min(sel.width, sel.height) * 0.12));
      const mx = left + sel.width * 0.5;
      const my = top + sel.height * 0.5;

      ctx.save();
      ctx.strokeStyle = "#ffffff";
      ctx.lineWidth = 2.75;
      ctx.lineCap = "round";
      ctx.lineJoin = "round";
      ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
      ctx.shadowBlur = 4;

      ctx.beginPath();
      // Top-left L bracket
      ctx.moveTo(left, top + arm);
      ctx.lineTo(left, top);
      ctx.lineTo(left + arm, top);
      // Top-right L bracket
      ctx.moveTo(right - arm, top);
      ctx.lineTo(right, top);
      ctx.lineTo(right, top + arm);
      // Bottom-right L bracket
      ctx.moveTo(right, bottom - arm);
      ctx.lineTo(right, bottom);
      ctx.lineTo(right - arm, bottom);
      // Bottom-left L bracket
      ctx.moveTo(left + arm, bottom);
      ctx.lineTo(left, bottom);
      ctx.lineTo(left, bottom - arm);

      // Edge midpoint pill ticks (only when edge is wide enough to avoid crowding corners)
      if (sel.width >= 56) {
        ctx.moveTo(mx - tickHalf, top);
        ctx.lineTo(mx + tickHalf, top);
        ctx.moveTo(mx - tickHalf, bottom);
        ctx.lineTo(mx + tickHalf, bottom);
      }
      if (sel.height >= 56) {
        ctx.moveTo(left, my - tickHalf);
        ctx.lineTo(left, my + tickHalf);
        ctx.moveTo(right, my - tickHalf);
        ctx.lineTo(right, my + tickHalf);
      }
      ctx.stroke();
      ctx.restore();

      // Compact floating W × H badge anchored cleanly above top-left of selection
      // (flips inside top-left when selection touches top screen edge).
      if (sel.width >= 16 && sel.height >= 16) {
        const label = `${Math.round(sel.width)} × ${Math.round(sel.height)}`;
        ctx.save();
        ctx.font = '600 11px "JetBrains Mono", ui-monospace, monospace';
        const textW = ctx.measureText(label).width;
        const pillW = Math.ceil(textW + 14);
        const pillH = 22;
        const px = Math.max(8, Math.min((this.canvas?.clientWidth || right) - pillW - 8, left));
        const py = top >= pillH + 10 ? top - pillH - 6 : top + 8;

        ctx.fillStyle = "rgba(15, 16, 21, 0.88)";
        ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.roundRect(px, py, pillW, pillH, 6);
        ctx.fill();
        ctx.stroke();

        ctx.fillStyle = "#f5f6fa";
        ctx.textBaseline = "middle";
        ctx.fillText(label, px + 7, py + pillH * 0.5 + 0.5);
        ctx.restore();
      }
      return;
    }

    if (this.selection.hoveredRect) {
      const h = this.selection.hoveredRect;
      ctx.save();
      // Keep the hovered window interior 100% pure true-color (no blue tint fill);
      // the dimmed outside scrim + crisp white border already highlights it clearly.
      ctx.strokeStyle = "rgba(255, 255, 255, 0.9)";
      ctx.lineWidth = 2;
      ctx.strokeRect(h.x + 1, h.y + 1, Math.max(0, h.width - 2), Math.max(0, h.height - 2));
      ctx.restore();
    }
  }

  private renderCrosshairs(ctx: CanvasRenderingContext2D, width: number, height: number): void {
    const cursor = this.selection.cursor;
    if (!cursor || this.selection.isInteracting || this.selection.rect) return;

    ctx.save();
    ctx.strokeStyle = "rgba(244, 244, 247, 0.28)";
    ctx.lineWidth = 1;
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(Math.floor(cursor.x) + 0.5, 0);
    ctx.lineTo(Math.floor(cursor.x) + 0.5, height);
    ctx.moveTo(0, Math.floor(cursor.y) + 0.5);
    ctx.lineTo(width, Math.floor(cursor.y) + 0.5);
    ctx.stroke();
    ctx.restore();
  }

  private renderMagnifier(ctx: CanvasRenderingContext2D, width: number, height: number): void {
    const cursor = this.selection.cursor;
    if (!cursor || !this.selection.showLoupe || !this.sourceCanvas) return;

    const sample = this.samplePixelAt(cursor);
    if (!sample) return;

    const gridCells = 11;
    const cellSize = 10;
    const gridPx = gridCells * cellSize; // 110px
    const footerH = 40;
    const boxW = gridPx;
    const boxH = gridPx + footerH;
    const offset = 22;

    let bx = cursor.x + offset;
    let by = cursor.y + offset;
    if (bx + boxW > width - 12) bx = cursor.x - boxW - offset;
    if (by + boxH > height - 16) by = cursor.y - boxH - offset;
    bx = Math.max(12, Math.min(width - boxW - 12, bx));
    by = Math.max(12, Math.min(height - boxH - 12, by));

    // Avoid overlapping the active HUD toolbar when magnifier is visible.
    const hud = this.hudExclusionRect;
    if (
      hud &&
      bx < hud.x + hud.width + 6 &&
      bx + boxW > hud.x - 6 &&
      by < hud.y + hud.height + 6 &&
      by + boxH > hud.y - 6
    ) {
      const aboveHud = hud.y - boxH - 10;
      const belowHud = hud.y + hud.height + 10;
      if (aboveHud >= 12) {
        by = aboveHud;
      } else if (belowHud + boxH <= height - 12) {
        by = belowHud;
      }
    }

    const halfGrid = Math.floor(gridCells / 2);
    const srcX = sample.physX - halfGrid;
    const srcY = sample.physY - halfGrid;

    ctx.save();
    // Outer loupe card
    ctx.shadowColor = "rgba(0, 0, 0, 0.52)";
    ctx.shadowBlur = 18;
    ctx.shadowOffsetY = 6;
    ctx.fillStyle = "rgba(20, 20, 23, 0.94)";
    ctx.beginPath();
    ctx.roundRect(bx, by, boxW, boxH, 10);
    ctx.fill();
    ctx.shadowColor = "transparent";

    // Clip zoomed pixel grid inside top region
    ctx.save();
    ctx.beginPath();
    ctx.roundRect(bx, by, boxW, gridPx, [10, 10, 0, 0]);
    ctx.clip();
    ctx.fillStyle = "#090a0f";
    ctx.fillRect(bx, by, boxW, gridPx);
    ctx.imageSmoothingEnabled = false;
    ctx.drawImage(
      this.sourceCanvas,
      srcX,
      srcY,
      gridCells,
      gridCells,
      bx,
      by,
      gridPx,
      gridPx,
    );

    // Subtle pixel grid lines
    ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (let i = 1; i < gridCells; i++) {
      const gx = bx + i * cellSize + 0.5;
      const gy = by + i * cellSize + 0.5;
      ctx.moveTo(gx, by);
      ctx.lineTo(gx, by + gridPx);
      ctx.moveTo(bx, gy);
      ctx.lineTo(bx + gridPx, gy);
    }
    ctx.stroke();

    // Center pixel highlight box
    const cx = bx + halfGrid * cellSize;
    const cy = by + halfGrid * cellSize;
    ctx.strokeStyle = "#38bdf8";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(cx + 0.5, cy + 0.5, cellSize - 1, cellSize - 1);
    ctx.restore();

    // Footer readout: coordinates + HEX swatch
    ctx.fillStyle = "rgba(20, 20, 23, 0.96)";
    ctx.beginPath();
    ctx.roundRect(bx, by + gridPx, boxW, footerH, [0, 0, 10, 10]);
    ctx.fill();

    ctx.fillStyle = sample.hex;
    ctx.strokeStyle = "rgba(255, 255, 255, 0.25)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(bx + 8, by + gridPx + 8, 12, 12, 3);
    ctx.fill();
    ctx.stroke();

    ctx.font = '600 10.5px "JetBrains Mono", ui-monospace, monospace';
    ctx.fillStyle = "#f4f4f7";
    ctx.textBaseline = "middle";
    ctx.fillText(sample.hex, bx + 25, by + gridPx + 14);

    ctx.font = '500 9.5px "JetBrains Mono", ui-monospace, monospace';
    ctx.fillStyle = "#a1a1ad";
    ctx.fillText(
      `${Math.round(cursor.x)}, ${Math.round(cursor.y)} · C`,
      bx + 8,
      by + gridPx + 30,
    );

    // Outer 1px highlight border
    ctx.strokeStyle = "rgba(255, 255, 255, 0.16)";
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(bx + 0.5, by + 0.5, boxW - 1, boxH - 1, 10);
    ctx.stroke();
    ctx.restore();
  }
}
