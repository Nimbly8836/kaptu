import type { AnnotationScene, LogicalPoint, NormalizedRect } from "../lib/types";
import { HistoryStack } from "./history";

export interface SelectionState {
  rect: NormalizedRect | null;
  hoveredRect: NormalizedRect | null;
  hoveredLabel: string | null;
  cursor: LogicalPoint | null;
  isDragging: boolean;
}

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
  private rafId: number | null = null;
  private dirty = true;

  public selection: SelectionState = {
    rect: null,
    hoveredRect: null,
    hoveredLabel: null,
    cursor: null,
    isDragging: false,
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
    this.ctx = null;
    this.canvas = null;
  }

  setFrameImage(img: HTMLImageElement | null): void {
    this.frameImage = img;
    this.invalidate();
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

    // 1. Draw the frozen screen frame loaded from `kaptu://frame/{id}` (zero Base64).
    if (this.frameImage && this.frameImage.complete && this.frameImage.naturalWidth > 0) {
      ctx.drawImage(this.frameImage, 0, 0, width, height);
    }

    // 2. Dim the desktop outside the active selection or hovered window.
    const highlight =
      this.selection.rect && this.selection.rect.width > 0 && this.selection.rect.height > 0
        ? this.selection.rect
        : this.selection.hoveredRect;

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

    // 3. Draw active selection border + crisp corner handles, or hovered window outline.
    const sel = this.selection.rect;
    if (sel && sel.width > 0 && sel.height > 0) {
      ctx.strokeStyle = "#38bdf8";
      ctx.lineWidth = 1.5;
      ctx.strokeRect(sel.x + 0.5, sel.y + 0.5, sel.width - 1, sel.height - 1);

      // Corner handles
      const handleSize = 6;
      const half = handleSize / 2;
      const corners = [
        [sel.x, sel.y],
        [sel.x + sel.width, sel.y],
        [sel.x, sel.y + sel.height],
        [sel.x + sel.width, sel.y + sel.height],
      ];
      ctx.fillStyle = "#f4f4f7";
      ctx.strokeStyle = "#0ea5e9";
      ctx.lineWidth = 1.25;
      for (const [cx, cy] of corners) {
        ctx.fillRect(cx - half, cy - half, handleSize, handleSize);
        ctx.strokeRect(cx - half, cy - half, handleSize, handleSize);
      }
    } else if (this.selection.hoveredRect) {
      const h = this.selection.hoveredRect;
      ctx.save();
      ctx.strokeStyle = "rgba(56, 189, 248, 0.9)";
      ctx.lineWidth = 2;
      ctx.strokeRect(h.x + 1, h.y + 1, Math.max(0, h.width - 2), Math.max(0, h.height - 2));
      ctx.restore();
    }

    // 4. Subtle crosshair guides before dragging begins.
    const cursor = this.selection.cursor;
    if (cursor && !this.selection.isDragging && !sel) {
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
  }
}
