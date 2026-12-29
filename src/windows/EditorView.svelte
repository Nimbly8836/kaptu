<script lang="ts">
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import {
    ArrowUpRight,
    Check,
    Circle,
    Copy,
    Crop,
    Download,
    Droplet,
    EyeOff,
    Grid2x2,
    Hash,
    Highlighter,
    Minus,
    MousePointer2,
    Palette,
    PenTool,
    Pin,
    Redo2,
    RotateCcw,
    ScanText,
    ShieldCheck,
    SlidersHorizontal,
    Sparkles,
    Square,
    Trash2,
    Type,
    Undo2,
    X,
    ZoomIn,
    ZoomOut,
  } from "@lucide/svelte";
  import {
    AnnotationCanvasEngine,
    clampAnnotationMove,
    clampPointToBounds,
    getItemBounds,
    hitTestItemHandle,
    resizeAnnotationItem,
    translateAnnotationItem,
    type BeautifierLayout,
    type ItemHandle,
  } from "../engine/annotation-engine";
  import { HistoryStack, clonePlain } from "../engine/history";
  import { computeWheelZoom } from "../lib/zoom";
  import {
    ANNOTATION_SWATCHES,
    BACKGROUND_PRESETS,
    fillToCss,
    hexToRgba,
    rgbaToCss,
    rgbaToHex,
  } from "../engine/presets";
  import {
    copyText,
    editorExportCopy,
    editorExportPin,
    editorExportSave,
    editorOcrFrame,
    frameUrl,
    getConfig,
    getUiPlatformInfo,
  } from "../lib/ipc";
  import type {
    AnnotationItem,
    AnnotationScene,
    AnnotationTool,
    AspectRatioPreset,
    BackgroundSpec,
    ExportFormat,
    ExportSpec,
    LogicalPoint,
    ModifierStyle,
    NormalizedRect,
    OcrResult,
    RgbaColor,
  } from "../lib/types";

  interface EditorDoc {
    frameKey: string;
    history: HistoryStack<AnnotationScene>;
    background: BackgroundSpec;
    counterNext: number;
    selectedId: string | null;
  }

  const ASPECT_RATIOS: { value: AspectRatioPreset; label: string }[] = [
    { value: "auto", label: "Auto" },
    { value: "ratio16x9", label: "16:9" },
    { value: "ratio4x3", label: "4:3" },
    { value: "ratio1x1", label: "1:1" },
    { value: "ratio3x2", label: "3:2" },
  ];

  const params = new URLSearchParams(window.location.search);
  const rawFrames = params.get("frames") ?? params.get("frame") ?? "";
  const frameKeys = rawFrames
    .split(",")
    .map((s) => s.trim())
    .filter(Boolean);

  const defaultBg = (): BackgroundSpec => ({
    enabled: false,
    preset_id: BACKGROUND_PRESETS[0].id,
    fill: clonePlain(BACKGROUND_PRESETS[0].fill),
    padding: 56,
    inset: 0,
    corner_radius: 14,
    shadow_blur: 32,
    shadow_opacity: 0.42,
    aspect_ratio: "auto",
  });

  function createDoc(frameKey: string, initialBg?: BackgroundSpec): EditorDoc {
    return {
      frameKey,
      history: new HistoryStack<AnnotationScene>({
        source_width: 0,
        source_height: 0,
        crop: null,
        items: [],
      }),
      background: initialBg ? clonePlain(initialBg) : defaultBg(),
      counterNext: 1,
      selectedId: null,
    };
  }

  const isTauri = () => typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

  let canvasEl: HTMLCanvasElement | undefined = $state();
  let canvasHitEl: HTMLDivElement | undefined = $state();
  let stageEl: HTMLDivElement | undefined = $state();
  // Plain array so `HistoryStack` instances are never wrapped in Svelte 5 `$state` proxies.
  const docs: EditorDoc[] = frameKeys.map((key) => createDoc(key));
  let activeIndex = $state(0);

  // Active scene state mirrored from active doc for Svelte 5 reactivity
  let scene = $state<AnnotationScene>({ source_width: 0, source_height: 0, crop: null, items: [] });
  let background = $state<BackgroundSpec>(defaultBg());
  let selectedId = $state<string | null>(null);
  let counterNext = $state(1);
  let canUndo = $state(false);
  let canRedo = $state(false);

  // Tool & style state
  let tool = $state<AnnotationTool>("arrow");
  let inspectorTab = $state<"style" | "background">("style");
  let activeColor = $state<RgbaColor>({ r: 244, g: 63, b: 94, a: 255 });
  let strokeWidth = $state(7);
  let fontSize = $state(28);
  let rectCornerRadius = $state(8);

  // Live Text (selectable OCR overlay inside Editor, toggled with `O`)
  let liveTextOpen = $state(false);
  let liveTextLoading = $state(false);
  let liveTextError = $state<string | null>(null);
  let liveTextResult = $state<OcrResult | null>(null);
  let liveTextLayerEl: HTMLDivElement | undefined = $state();
  const ocrCache = new Map<string, OcrResult>();

  async function toggleLiveText() {
    if (liveTextOpen) {
      liveTextOpen = false;
      liveTextError = null;
      return;
    }
    if (!activeFrameKey) return;
    liveTextOpen = true;
    liveTextError = null;
    selectedId = null;
    cropDraft = null;
    redraw();

    const cached = ocrCache.get(activeFrameKey);
    if (cached) {
      liveTextResult = cached;
      return;
    }

    liveTextLoading = true;
    liveTextResult = null;
    const key = activeFrameKey;
    try {
      const res = await editorOcrFrame(key);
      ocrCache.set(key, res);
      if (activeFrameKey === key) {
        liveTextResult = res;
        if (!res.text.trim() && res.lines.length === 0) {
          liveTextError = "No text detected in this screenshot";
        }
      }
    } catch (err) {
      if (activeFrameKey === key) {
        liveTextError = err instanceof Error ? err.message : String(err);
      }
    } finally {
      if (activeFrameKey === key) {
        liveTextLoading = false;
      }
    }
  }

  async function copyLiveTextAll() {
    const text = liveTextResult?.text?.trim();
    if (!text) return;
    await copyText(text);
    showToast(`Copied ${text.length} chars`);
  }

  async function copyLiveTextSelectionOrAll() {
    const sel = window.getSelection()?.toString().trim() ?? "";
    const text = sel || liveTextResult?.text?.trim() || "";
    if (!text) return;
    await copyText(text);
    showToast(sel ? `Copied ${sel.length} selected chars` : `Copied ${text.length} chars`);
  }
  let textPillBg = $state(false);
  let pixelateBlockSize = $state(16);
  let blurRadius = $state(14);
  let redactColor = $state<RgbaColor>({ r: 13, g: 15, b: 20, a: 255 });
  let exportFormat = $state<ExportFormat>("png");
  let jpegQuality = $state(92);
  let modifierStyle = $state<ModifierStyle>("ctrl");
  let modKeycap = $derived(modifierStyle === "meta" ? "⌘" : "Ctrl+");

  // Viewport zoom & interaction state
  let zoom = $state(1);
  let canvasSize = $state({ width: 0, height: 0 });
  let overlayLayout = $state<BeautifierLayout>({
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
  });
  let overlaySelectedItem = $state<AnnotationItem | null>(null);
  let overlayCropRect = $state<NormalizedRect | null>(null);
  let cropDraft = $state<NormalizedRect | null>(null);
  let pendingTextPoint = $state<LogicalPoint | null>(null);
  let pendingTextValue = $state("");
  let editingTextId = $state<string | null>(null);
  let textInputEl: HTMLInputElement | undefined = $state();
  let hoverCanvasCursor = $state<string | null>(null);
  let resizingInlineText = false;
  let inlineResizeStart = { y: 0, fontSize: 28 };
  let justCommittedTextAt = 0;
  let userAdjustedStyle = false;

  // Non-reactive high-frequency drag & rAF render state (eliminates 120Hz Svelte DOM churn on macOS)
  let dragStartImg: LogicalPoint | null = null;
  let dragMode: "none" | "create" | "edit" | "crop" = "none";
  let editHandle: ItemHandle | null = null;
  let editOriginItem: AnnotationItem | null = null;
  let liveDraftItem: AnnotationItem | null = null;
  let liveEditItem: AnnotationItem | null = null;
  let liveCropDraft: NormalizedRect | null = null;
  let cachedCanvasRect: DOMRect | null = null;
  let pendingRafId: number | null = null;

  // Export status
  let exporting = $state(false);
  let statusToast = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;

  const engine = new AnnotationCanvasEngine();

  const isRedactionKind = (kind: AnnotationItem["kind"] | AnnotationTool): boolean =>
    kind === "redact" || kind === "pixelate" || kind === "blur";

  const TOOL_TITLES: Record<AnnotationTool, string> = {
    select: "Select",
    arrow: "Arrow",
    line: "Line",
    rectangle: "Rectangle",
    ellipse: "Ellipse",
    counter: "Step Counter",
    text: "Text",
    highlighter: "Highlighter",
    freehand: "Freehand Pen",
    redact: "Solid Redact",
    pixelate: "Secure Mosaic",
    blur: "Secure Frosted",
    crop: "Crop",
  };

  let activeFrameKey = $derived(docs[activeIndex]?.frameKey ?? null);
  let selectedItem = $derived(scene.items.find((it) => it.id === selectedId) ?? null);
  let inspectorTarget = $derived<AnnotationTool>(selectedItem ? selectedItem.kind : tool);
  let inspectorColor = $derived(inspectorTarget === "redact" ? redactColor : activeColor);
  let showColorControl = $derived(
    inspectorTarget === "arrow" ||
      inspectorTarget === "line" ||
      inspectorTarget === "rectangle" ||
      inspectorTarget === "ellipse" ||
      inspectorTarget === "counter" ||
      inspectorTarget === "text" ||
      inspectorTarget === "highlighter" ||
      inspectorTarget === "freehand" ||
      inspectorTarget === "redact",
  );
  let showStrokeControl = $derived(
    inspectorTarget === "arrow" ||
      inspectorTarget === "line" ||
      inspectorTarget === "rectangle" ||
      inspectorTarget === "ellipse" ||
      inspectorTarget === "highlighter" ||
      inspectorTarget === "freehand",
  );
  let showCornerRadiusControl = $derived(inspectorTarget === "rectangle");
  let showTextControls = $derived(inspectorTarget === "text");
  let showCounterControl = $derived(inspectorTarget === "counter");
  let showRedactionControls = $derived(isRedactionKind(inspectorTarget));

  /**
   * Resolve whether a pointer position should directly move/resize an existing annotation
   * instead of creating a duplicate one on top.
   */
  function findDirectEditHit(pt: LogicalPoint): { item: AnnotationItem; handle: ItemHandle } | null {
    if (tool === "crop" || tool === "freehand" || tool === "highlighter") {
      return null;
    }
    const tol = 12 / Math.max(0.15, zoom);

    if (tool === "select") {
      for (let i = scene.items.length - 1; i >= 0; i--) {
        const item = scene.items[i];
        const handle = hitTestItemHandle(item, pt, tol);
        if (handle) return { item, handle };
      }
      return null;
    }

    // Always allow grabbing resize/endpoint handles of the currently selected item;
    // also allow moving it directly when the active tool matches its family.
    if (selectedItem) {
      const handle = hitTestItemHandle(selectedItem, pt, tol);
      if (handle) {
        const sameFamily =
          selectedItem.kind === tool ||
          (isRedactionKind(tool) && isRedactionKind(selectedItem.kind));
        if (handle !== "move" || sameFamily) {
          return { item: selectedItem, handle };
        }
      }
    }

    // For privacy redaction blocks (mosaic / frosted / solid), text boxes, and step counters,
    // hovering or clicking inside ANY existing one moves/resizes it instead of stacking duplicates.
    if (isRedactionKind(tool) || tool === "text" || tool === "counter") {
      for (let i = scene.items.length - 1; i >= 0; i--) {
        const item = scene.items[i];
        const matchesFamily = isRedactionKind(tool)
          ? isRedactionKind(item.kind)
          : item.kind === tool;
        if (!matchesFamily) continue;
        const handle = hitTestItemHandle(item, pt, tol);
        if (handle) return { item, handle };
      }
    }

    return null;
  }

  function selectTool(nextTool: AnnotationTool) {
    tool = nextTool;
    hoverCanvasCursor = null;
    // Clear incompatible selection when switching tools so the inspector immediately
    // reflects the newly picked tool instead of showing the previous item's settings.
    if (
      selectedItem &&
      nextTool !== "select" &&
      selectedItem.kind !== nextTool &&
      !(isRedactionKind(nextTool) && isRedactionKind(selectedItem.kind))
    ) {
      selectedId = null;
      redraw();
    }
  }

  function showToast(msg: string) {
    statusToast = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      statusToast = null;
    }, 2200);
  }

  function newUuid(): string {
    return crypto.randomUUID();
  }

  function activeImageBounds(): NormalizedRect {
    if (scene.crop) {
      return {
        x: Math.max(0, Math.floor(scene.crop.x)),
        y: Math.max(0, Math.floor(scene.crop.y)),
        width: Math.max(1, Math.round(scene.crop.width)),
        height: Math.max(1, Math.round(scene.crop.height)),
      };
    }
    const layout = engine.getLayout();
    return {
      x: 0,
      y: 0,
      width: Math.max(1, scene.source_width || layout.imgW),
      height: Math.max(1, scene.source_height || layout.imgH),
    };
  }

  function redrawNow() {
    if (pendingRafId !== null) {
      cancelAnimationFrame(pendingRafId);
      pendingRafId = null;
    }
    let items = scene.items;
    if (editingTextId || liveEditItem) {
      items = items
        .filter((i) => i.id !== editingTextId)
        .map((i) => (liveEditItem && i.id === liveEditItem.id ? liveEditItem : i));
    }
    const visibleScene = items === scene.items ? scene : { ...scene, items };
    const activeCrop = liveCropDraft ?? cropDraft;
    engine.render(visibleScene, background, selectedId, liveDraftItem, activeCrop, {
      zoom,
      dpr: typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1,
      externalOverlayChrome: true,
    });
    const layout = engine.getLayout();
    overlayLayout = layout;
    overlayCropRect = activeCrop ? { ...activeCrop } : null;
    overlaySelectedItem = selectedId
      ? visibleScene.items.find((it) => it.id === selectedId) ?? null
      : null;
    if (layout.canvasW > 1 && layout.canvasH > 1) {
      if (canvasSize.width !== layout.canvasW || canvasSize.height !== layout.canvasH) {
        canvasSize = { width: layout.canvasW, height: layout.canvasH };
      }
    }
  }

  function redraw() {
    if (pendingRafId !== null) return;
    pendingRafId = requestAnimationFrame(() => {
      pendingRafId = null;
      redrawNow();
    });
  }

  function syncFromActiveDoc() {
    const doc = docs[activeIndex];
    if (!doc) return;
    scene = clonePlain(doc.history.current);
    background = clonePlain(doc.background);
    selectedId = doc.selectedId;
    counterNext = doc.counterNext;
    canUndo = doc.history.canUndo;
    canRedo = doc.history.canRedo;
  }

  function saveDocMetadata() {
    const doc = docs[activeIndex];
    if (!doc) return;
    doc.background = clonePlain(background);
    doc.selectedId = selectedId;
    doc.counterNext = counterNext;
  }

  function commitScene(nextScene: AnnotationScene) {
    const doc = docs[activeIndex];
    if (!doc) return;
    doc.history.push(nextScene);
    scene = clonePlain(doc.history.current);
    canUndo = doc.history.canUndo;
    canRedo = doc.history.canRedo;
    redraw();
  }

  function undo() {
    const doc = docs[activeIndex];
    if (!doc || !doc.history.canUndo) return;
    doc.history.undo();
    scene = clonePlain(doc.history.current);
    canUndo = doc.history.canUndo;
    canRedo = doc.history.canRedo;
    if (selectedId && !scene.items.some((i) => i.id === selectedId)) {
      selectedId = null;
    }
    redraw();
  }

  function redo() {
    const doc = docs[activeIndex];
    if (!doc || !doc.history.canRedo) return;
    doc.history.redo();
    scene = clonePlain(doc.history.current);
    canUndo = doc.history.canUndo;
    canRedo = doc.history.canRedo;
    redraw();
  }

  function loadActiveImage() {
    const key = activeFrameKey;
    if (!key) return;
    const url = frameUrl(key);
    let objUrl: string | null = null;

    const finishLoad = (src: string, useCors: boolean, allowPlainFallback: boolean) => {
      const img = new Image();
      if (useCors) img.crossOrigin = "anonymous";
      img.onload = () => {
        engine.setSourceImage(img);
        if (objUrl) {
          URL.revokeObjectURL(objUrl);
          objUrl = null;
        }
        const doc = docs[activeIndex];
        if (doc && doc.history.current.source_width === 0) {
          doc.history.current.source_width = img.naturalWidth;
          doc.history.current.source_height = img.naturalHeight;
          scene = clonePlain(doc.history.current);
        }
        // Scale default stroke & text nicely for high-resolution Retina / 4K captures.
        if (!userAdjustedStyle) {
          const maxDim = Math.max(img.naturalWidth, img.naturalHeight);
          if (maxDim >= 2400) {
            strokeWidth = Math.max(strokeWidth, 10);
            fontSize = Math.max(fontSize, 36);
          } else if (maxDim >= 1500) {
            strokeWidth = Math.max(strokeWidth, 7);
            fontSize = Math.max(fontSize, 28);
          }
        }
        redrawNow();
        requestAnimationFrame(() => fitZoomToStage());
      };
      img.onerror = () => {
        if (objUrl) {
          URL.revokeObjectURL(objUrl);
          objUrl = null;
        }
        if (allowPlainFallback) {
          // WKWebView (macOS) rejects crossOrigin="anonymous" on custom schemes;
          // plain <img> always loads cleanly.
          finishLoad(url, false, false);
        }
      };
      img.src = src;
    };

    void fetch(url)
      .then((r) => {
        if (!r.ok) throw new Error(`HTTP ${r.status}`);
        return r.blob();
      })
      .then((blob) => {
        objUrl = URL.createObjectURL(blob);
        finishLoad(objUrl, false, true);
      })
      .catch(() => {
        finishLoad(url, true, true);
      });
  }

  function fitZoomToStage() {
    if (!stageEl) return;
    const layout = engine.getLayout();
    if (layout.canvasW <= 1 || layout.canvasH <= 1) return;
    const availW = Math.max(100, stageEl.clientWidth - 48);
    const availH = Math.max(100, stageEl.clientHeight - 48);
    const isTallScroll = layout.canvasH / Math.max(1, layout.canvasW) > 2.0;
    const fit = isTallScroll
      ? Math.min(availW / layout.canvasW, 1)
      : Math.min(availW / layout.canvasW, availH / layout.canvasH, 1);
    zoom = Math.max(0.1, Math.round(fit * 100) / 100);
    if (isTallScroll) {
      requestAnimationFrame(() => {
        if (stageEl) stageEl.scrollTop = 0;
      });
    }
  }

  function switchDoc(nextIndex: number) {
    if (nextIndex === activeIndex || nextIndex < 0 || nextIndex >= docs.length) return;
    saveDocMetadata();
    pendingTextPoint = null;
    cropDraft = null;
    liveCropDraft = null;
    liveDraftItem = null;
    liveEditItem = null;
    activeIndex = nextIndex;
    syncFromActiveDoc();
    loadActiveImage();
  }

  function buildExportSpec(): ExportSpec {
    return {
      scene: clonePlain(scene),
      background: clonePlain(background),
      format: exportFormat,
      jpeg_quality: jpegQuality,
      scale: 1,
    };
  }

  async function handleExportCopy() {
    if (!activeFrameKey || exporting) return;
    exporting = true;
    try {
      const res = await editorExportCopy(activeFrameKey, buildExportSpec());
      showToast(`Copied ${res.width} × ${res.height} PNG to clipboard`);
    } catch (err) {
      showToast(`Copy failed: ${String(err)}`);
    } finally {
      exporting = false;
    }
  }

  async function handleExportSave() {
    if (!activeFrameKey || exporting) return;
    exporting = true;
    try {
      const res = await editorExportSave(activeFrameKey, buildExportSpec());
      showToast(res.saved_path ? `Saved ${res.saved_path}` : `Saved ${res.width} × ${res.height}`);
    } catch (err) {
      showToast(`Save failed: ${String(err)}`);
    } finally {
      exporting = false;
    }
  }

  async function handleExportPin() {
    if (!activeFrameKey || exporting) return;
    exporting = true;
    try {
      await editorExportPin(activeFrameKey, buildExportSpec());
      showToast("Pinned annotated capture");
    } catch (err) {
      showToast(`Pin failed: ${String(err)}`);
    } finally {
      exporting = false;
    }
  }

  function syncInspectorFromItem(item: AnnotationItem | null) {
    if (!item) return;
    switch (item.kind) {
      case "arrow":
      case "line":
      case "freehand":
        activeColor = { ...item.color };
        strokeWidth = Math.round(item.stroke_width);
        break;
      case "highlighter":
        activeColor = { ...item.color };
        strokeWidth = Math.max(2, Math.round(item.stroke_width / 4));
        break;
      case "rectangle":
        activeColor = { ...item.stroke_color };
        strokeWidth = Math.round(item.stroke_width);
        rectCornerRadius = Math.round(item.corner_radius);
        break;
      case "ellipse":
        activeColor = { ...item.stroke_color };
        strokeWidth = Math.round(item.stroke_width);
        break;
      case "counter":
        activeColor = { ...item.color };
        break;
      case "text":
        activeColor = { ...item.color };
        fontSize = Math.round(item.font_size);
        textPillBg = item.background_color !== null;
        break;
      case "pixelate":
        pixelateBlockSize = Math.round(item.block_size);
        break;
      case "blur":
        blurRadius = Math.round(item.radius);
        break;
      case "redact":
        redactColor = { ...item.color };
        break;
    }
  }

  function updateSelectedLive(
    updater: (item: AnnotationItem) => AnnotationItem,
    commit: boolean,
  ) {
    if (!selectedId) return;
    const nextItems = scene.items.map((item) => (item.id === selectedId ? updater(item) : item));
    const nextScene = { ...scene, items: nextItems };
    if (commit) {
      commitScene(nextScene);
    } else {
      scene = nextScene;
      redraw();
    }
  }

  function applyColorToSelected(color: RgbaColor, commit = true) {
    if (tool === "redact" || selectedItem?.kind === "redact") {
      redactColor = { ...color, a: 255 };
    } else {
      activeColor = { ...color };
    }
    updateSelectedLive((item) => {
      switch (item.kind) {
        case "arrow":
        case "line":
        case "counter":
        case "text":
        case "freehand":
        case "highlighter":
          return { ...item, color: { ...color } };
        case "redact":
          return { ...item, color: { ...color, a: 255 } };
        case "rectangle":
        case "ellipse":
          return { ...item, stroke_color: { ...color } };
        default:
          return item;
      }
    }, commit);
  }

  function applyStrokeToSelected(width: number, commit = false) {
    userAdjustedStyle = true;
    strokeWidth = width;
    updateSelectedLive((item) => {
      if (
        item.kind === "arrow" ||
        item.kind === "line" ||
        item.kind === "rectangle" ||
        item.kind === "ellipse" ||
        item.kind === "freehand"
      ) {
        return { ...item, stroke_width: width };
      }
      if (item.kind === "highlighter") {
        return { ...item, stroke_width: Math.max(14, width * 4) };
      }
      return item;
    }, commit);
  }

  function applyFontSizeToSelected(size: number, commit = false) {
    userAdjustedStyle = true;
    fontSize = size;
    updateSelectedLive(
      (item) => (item.kind === "text" ? { ...item, font_size: size } : item),
      commit,
    );
  }

  function applyTextPillToSelected(enabled: boolean) {
    textPillBg = enabled;
    updateSelectedLive(
      (item) =>
        item.kind === "text"
          ? { ...item, background_color: enabled ? { r: 16, g: 18, b: 24, a: 220 } : null }
          : item,
      true,
    );
  }

  function applyRectCornerRadiusToSelected(radius: number, commit = false) {
    rectCornerRadius = radius;
    updateSelectedLive(
      (item) => (item.kind === "rectangle" ? { ...item, corner_radius: radius } : item),
      commit,
    );
  }

  function applyPixelateBlockToSelected(size: number, commit = false) {
    pixelateBlockSize = size;
    updateSelectedLive(
      (item) => (item.kind === "pixelate" ? { ...item, block_size: size } : item),
      commit,
    );
  }

  function applyBlurRadiusToSelected(radius: number, commit = false) {
    blurRadius = radius;
    updateSelectedLive(
      (item) => (item.kind === "blur" ? { ...item, radius } : item),
      commit,
    );
  }

  function switchRedactionStyle(target: "redact" | "pixelate" | "blur") {
    tool = target;
    if (
      selectedItem &&
      (selectedItem.kind === "redact" ||
        selectedItem.kind === "pixelate" ||
        selectedItem.kind === "blur")
    ) {
      updateSelectedLive((item) => {
        if (item.kind !== "redact" && item.kind !== "pixelate" && item.kind !== "blur") {
          return item;
        }
        if (target === "redact") {
          return {
            kind: "redact",
            id: item.id,
            rect: { ...item.rect },
            color: { ...redactColor, a: 255 },
          };
        }
        if (target === "pixelate") {
          return {
            kind: "pixelate",
            id: item.id,
            rect: { ...item.rect },
            block_size: pixelateBlockSize,
          };
        }
        return {
          kind: "blur",
          id: item.id,
          rect: { ...item.rect },
          radius: blurRadius,
        };
      }, true);
    }
  }

  function duplicateSelected() {
    if (!selectedItem) return;
    const copy = translateAnnotationItem({ ...clonePlain(selectedItem), id: newUuid() }, 20, 20);
    selectedId = copy.id;
    commitScene({ ...scene, items: [...scene.items, copy] });
    showToast("Duplicated annotation");
  }

  function startInlineTextResize(event: PointerEvent) {
    event.preventDefault();
    event.stopPropagation();
    resizingInlineText = true;
    inlineResizeStart = { y: event.clientY, fontSize };
    (event.currentTarget as HTMLElement)?.setPointerCapture(event.pointerId);
  }

  function moveInlineTextResize(event: PointerEvent) {
    if (!resizingInlineText) return;
    event.stopPropagation();
    const dy = (event.clientY - inlineResizeStart.y) / Math.max(0.25, zoom);
    userAdjustedStyle = true;
    fontSize = Math.max(12, Math.min(120, Math.round(inlineResizeStart.fontSize + dy * 0.7)));
  }

  function endInlineTextResize(event: PointerEvent) {
    if (!resizingInlineText) return;
    event.stopPropagation();
    resizingInlineText = false;
    const target = event.currentTarget as HTMLElement | null;
    if (target?.hasPointerCapture(event.pointerId)) {
      target.releasePointerCapture(event.pointerId);
    }
    textInputEl?.focus();
  }

  function deleteSelected() {
    if (!selectedId) return;
    const nextItems = scene.items.filter((i) => i.id !== selectedId);
    selectedId = null;
    commitScene({ ...scene, items: nextItems });
  }

  function applyCropDraft() {
    if (!cropDraft || cropDraft.width < 8 || cropDraft.height < 8) {
      cropDraft = null;
      redraw();
      return;
    }
    const nextCrop: NormalizedRect = {
      x: Math.max(0, Math.round(cropDraft.x)),
      y: Math.max(0, Math.round(cropDraft.y)),
      width: Math.max(8, Math.round(cropDraft.width)),
      height: Math.max(8, Math.round(cropDraft.height)),
    };
    cropDraft = null;
    tool = "select";
    commitScene({ ...scene, crop: nextCrop });
    fitZoomToStage();
  }

  function resetCrop() {
    if (!scene.crop) return;
    commitScene({ ...scene, crop: null });
    fitZoomToStage();
  }

  function commitPendingText() {
    if (!pendingTextPoint) return;
    const trimmed = pendingTextValue.trim();
    if (editingTextId) {
      const targetId = editingTextId;
      editingTextId = null;
      if (trimmed.length > 0) {
        const nextItems = scene.items.map((it) =>
          it.id === targetId && it.kind === "text"
            ? {
                ...it,
                text: trimmed,
                color: { ...activeColor },
                background_color: textPillBg ? { r: 16, g: 18, b: 24, a: 220 } : null,
                font_size: fontSize,
              }
            : it,
        );
        commitScene({ ...scene, items: nextItems });
      } else {
        const nextItems = scene.items.filter((it) => it.id !== targetId);
        selectedId = null;
        commitScene({ ...scene, items: nextItems });
      }
    } else if (trimmed.length > 0) {
      const item: AnnotationItem = {
        kind: "text",
        id: newUuid(),
        position: { ...pendingTextPoint },
        text: trimmed,
        color: { ...activeColor },
        background_color: textPillBg ? { r: 16, g: 18, b: 24, a: 220 } : null,
        font_size: fontSize,
      };
      selectedId = item.id;
      commitScene({ ...scene, items: [...scene.items, item] });
    }
    pendingTextPoint = null;
    pendingTextValue = "";
    justCommittedTextAt = performance.now();
  }

  function handleCanvasDblClick(event: MouseEvent) {
    const pt = engine.clientToImagePoint(event.clientX, event.clientY, scene.crop);
    if (!pt) return;
    for (let i = scene.items.length - 1; i >= 0; i--) {
      const item = scene.items[i];
      if (item.kind === "text" && hitTestItemHandle(item, pt, 14 / Math.max(0.3, zoom))) {
        selectedId = item.id;
        editingTextId = item.id;
        pendingTextPoint = { ...item.position };
        pendingTextValue = item.text;
        activeColor = { ...item.color };
        fontSize = item.font_size;
        textPillBg = item.background_color !== null;
        redraw();
        setTimeout(() => {
          textInputEl?.focus();
          textInputEl?.select();
        }, 0);
        return;
      }
    }
  }

  function handlePointerDown(event: PointerEvent) {
    if (liveTextOpen) return;
    if (event.button !== 0 || !canvasEl) return;
    if (pendingTextPoint) {
      commitPendingText();
      return;
    }

    const rawPt = engine.clientToImagePoint(event.clientX, event.clientY, scene.crop);
    if (!rawPt) return;

    const directHit = findDirectEditHit(rawPt);
    if (directHit) {
      selectedId = directHit.item.id;
      syncInspectorFromItem(directHit.item);
      dragMode = "edit";
      dragStartImg = rawPt;
      editHandle = directHit.handle;
      editOriginItem = clonePlain(directHit.item);
      liveEditItem = editOriginItem;
      cachedCanvasRect = canvasEl.getBoundingClientRect();
      (canvasHitEl ?? canvasEl).setPointerCapture(event.pointerId);
      redraw();
      return;
    }

    if (tool === "select") {
      selectedId = null;
      redraw();
      return;
    }

    const bounds = activeImageBounds();
    const pt = clampPointToBounds(rawPt, bounds);

    if (tool === "counter") {
      const badgeRadius = Math.max(15, Math.round(strokeWidth * 2.5));
      const item: AnnotationItem = {
        kind: "counter",
        id: newUuid(),
        center: pt,
        number: counterNext,
        color: { ...activeColor },
        radius: badgeRadius,
      };
      counterNext += 1;
      selectedId = item.id;
      commitScene({ ...scene, items: [...scene.items, item] });
      return;
    }

    if (tool === "text") {
      // Avoid spawning a surprise new text box on the same click that just blurred/committed one.
      if (performance.now() - justCommittedTextAt < 140) {
        return;
      }
      editingTextId = null;
      pendingTextPoint = pt;
      pendingTextValue = "";
      setTimeout(() => textInputEl?.focus(), 0);
      return;
    }

    if (tool === "crop") {
      dragMode = "crop";
      dragStartImg = pt;
      liveCropDraft = { x: pt.x, y: pt.y, width: 0, height: 0 };
      cropDraft = null;
      cachedCanvasRect = canvasEl.getBoundingClientRect();
      (canvasHitEl ?? canvasEl).setPointerCapture(event.pointerId);
      redraw();
      return;
    }

    // Drag-created vector/redaction tools
    dragMode = "create";
    dragStartImg = pt;
    selectedId = null;
    cachedCanvasRect = canvasEl.getBoundingClientRect();
    const id = newUuid();

    switch (tool) {
      case "arrow":
        liveDraftItem = { kind: "arrow", id, start: pt, end: pt, color: { ...activeColor }, stroke_width: strokeWidth };
        break;
      case "line":
        liveDraftItem = { kind: "line", id, start: pt, end: pt, color: { ...activeColor }, stroke_width: strokeWidth };
        break;
      case "rectangle":
        liveDraftItem = {
          kind: "rectangle",
          id,
          rect: { x: pt.x, y: pt.y, width: 0, height: 0 },
          stroke_color: { ...activeColor },
          fill_color: null,
          stroke_width: strokeWidth,
          corner_radius: rectCornerRadius,
        };
        break;
      case "ellipse":
        liveDraftItem = {
          kind: "ellipse",
          id,
          rect: { x: pt.x, y: pt.y, width: 0, height: 0 },
          stroke_color: { ...activeColor },
          fill_color: null,
          stroke_width: strokeWidth,
        };
        break;
      case "freehand":
        liveDraftItem = { kind: "freehand", id, points: [pt], color: { ...activeColor }, stroke_width: strokeWidth };
        break;
      case "highlighter":
        liveDraftItem = {
          kind: "highlighter",
          id,
          points: [pt],
          color: { ...activeColor },
          stroke_width: Math.max(14, strokeWidth * 4),
        };
        break;
      case "redact":
        liveDraftItem = {
          kind: "redact",
          id,
          rect: { x: pt.x, y: pt.y, width: 0, height: 0 },
          color: { ...redactColor, a: 255 },
        };
        break;
      case "pixelate":
        liveDraftItem = {
          kind: "pixelate",
          id,
          rect: { x: pt.x, y: pt.y, width: 0, height: 0 },
          block_size: pixelateBlockSize,
        };
        break;
      case "blur":
        liveDraftItem = {
          kind: "blur",
          id,
          rect: { x: pt.x, y: pt.y, width: 0, height: 0 },
          radius: blurRadius,
        };
        break;
    }

    (canvasHitEl ?? canvasEl).setPointerCapture(event.pointerId);
    redraw();
  }

  function handlePointerMove(event: PointerEvent) {
    if (dragMode === "none" || !dragStartImg) {
      if (!pendingTextPoint && scene.items.length > 0 && tool !== "crop") {
        const hoverPt = engine.clientToImagePoint(event.clientX, event.clientY, scene.crop);
        if (hoverPt) {
          const hit = findDirectEditHit(hoverPt);
          const nextCursor = hit
            ? hit.handle === "move"
              ? "move"
              : hit.handle === "nw" || hit.handle === "se"
                ? "nwse-resize"
                : hit.handle === "ne" || hit.handle === "sw"
                  ? "nesw-resize"
                  : "grab"
            : null;
          if (hoverCanvasCursor !== nextCursor) {
            hoverCanvasCursor = nextCursor;
          }
        }
      } else if (hoverCanvasCursor !== null) {
        hoverCanvasCursor = null;
      }
      return;
    }
    const rawPt = engine.clientToImagePoint(event.clientX, event.clientY, scene.crop, cachedCanvasRect);
    if (!rawPt) return;

    const bounds = activeImageBounds();

    if (dragMode === "crop") {
      const pt = clampPointToBounds(rawPt, bounds);
      liveCropDraft = {
        x: Math.min(dragStartImg.x, pt.x),
        y: Math.min(dragStartImg.y, pt.y),
        width: Math.abs(pt.x - dragStartImg.x),
        height: Math.abs(pt.y - dragStartImg.y),
      };
      redraw();
      return;
    }

    if (dragMode === "edit" && editOriginItem && editHandle) {
      if (editHandle === "move") {
        liveEditItem = clampAnnotationMove(
          editOriginItem,
          rawPt.x - dragStartImg.x,
          rawPt.y - dragStartImg.y,
          bounds,
        );
      } else {
        const pt = clampPointToBounds(rawPt, bounds);
        liveEditItem = resizeAnnotationItem(editOriginItem, editHandle, dragStartImg, pt);
      }
      redraw();
      return;
    }

    if (dragMode === "create" && liveDraftItem) {
      const pt = clampPointToBounds(rawPt, bounds);
      let targetPt = pt;
      if (event.shiftKey && (liveDraftItem.kind === "arrow" || liveDraftItem.kind === "line")) {
        // Snap angle to nearest 45° increment for crisp horizontal, vertical, or diagonal pointers.
        const dx = pt.x - dragStartImg.x;
        const dy = pt.y - dragStartImg.y;
        const len = Math.hypot(dx, dy);
        const snappedAngle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
        targetPt = clampPointToBounds(
          {
            x: dragStartImg.x + Math.cos(snappedAngle) * len,
            y: dragStartImg.y + Math.sin(snappedAngle) * len,
          },
          bounds,
        );
      }

      let bx = Math.min(dragStartImg.x, targetPt.x);
      let by = Math.min(dragStartImg.y, targetPt.y);
      let bw = Math.abs(targetPt.x - dragStartImg.x);
      let bh = Math.abs(targetPt.y - dragStartImg.y);
      if (
        event.shiftKey &&
        (liveDraftItem.kind === "rectangle" || liveDraftItem.kind === "ellipse")
      ) {
        const side = Math.max(bw, bh);
        bw = side;
        bh = side;
        bx = targetPt.x < dragStartImg.x ? dragStartImg.x - side : dragStartImg.x;
        by = targetPt.y < dragStartImg.y ? dragStartImg.y - side : dragStartImg.y;
      }
      const box: NormalizedRect = { x: bx, y: by, width: bw, height: bh };

      switch (liveDraftItem.kind) {
        case "arrow":
        case "line":
          liveDraftItem.end = targetPt;
          break;
        case "rectangle":
        case "ellipse":
        case "redact":
        case "pixelate":
        case "blur":
          liveDraftItem.rect = box;
          break;
        case "freehand":
        case "highlighter": {
          const pts = liveDraftItem.points;
          const prev = pts[pts.length - 1];
          if (!prev || Math.hypot(pt.x - prev.x, pt.y - prev.y) >= 1.5) {
            pts.push(pt);
          }
          break;
        }
      }
      redraw();
    }
  }

  function handlePointerUp(event: PointerEvent) {
    if (dragMode === "none") return;
    const captureTarget = canvasHitEl ?? canvasEl;
    if (captureTarget?.hasPointerCapture(event.pointerId)) {
      captureTarget.releasePointerCapture(event.pointerId);
    }

    if (dragMode === "crop") {
      cropDraft = liveCropDraft ? { ...liveCropDraft } : null;
      liveCropDraft = null;
      redraw();
    } else if (dragMode === "edit" && editOriginItem && liveEditItem) {
      const finished = liveEditItem;
      liveEditItem = null;
      commitScene({
        ...scene,
        items: scene.items.map((it) => (it.id === finished.id ? finished : it)),
      });
    } else if (dragMode === "create" && liveDraftItem) {
      const item = liveDraftItem;
      liveDraftItem = null;
      const valid =
        item.kind === "arrow" || item.kind === "line"
          ? Math.hypot(item.end.x - item.start.x, item.end.y - item.start.y) >= 4
          : item.kind === "rectangle" ||
              item.kind === "ellipse" ||
              item.kind === "redact" ||
              item.kind === "pixelate" ||
              item.kind === "blur"
            ? item.rect.width >= 4 && item.rect.height >= 4
            : item.kind === "freehand" || item.kind === "highlighter"
              ? item.points.length >= 2
              : true;

      if (valid) {
        selectedId = item.id;
        commitScene({ ...scene, items: [...scene.items, item] });
      } else {
        redraw();
      }
    }

    dragMode = "none";
    dragStartImg = null;
    editHandle = null;
    editOriginItem = null;
    liveEditItem = null;
    cachedCanvasRect = null;
  }

  function handleKeyDown(event: KeyboardEvent) {
    if (pendingTextPoint) {
      if (event.key === "Escape") {
        event.preventDefault();
        pendingTextPoint = null;
        pendingTextValue = "";
        editingTextId = null;
        redraw();
      } else if (event.key === "Enter") {
        event.preventDefault();
        commitPendingText();
      }
      return;
    }

    const mod = event.ctrlKey || event.metaKey;
    if (mod && event.key.toLowerCase() === "z") {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
      return;
    }
    if (mod && event.key.toLowerCase() === "y") {
      event.preventDefault();
      redo();
      return;
    }
    if (mod && event.key.toLowerCase() === "c") {
      event.preventDefault();
      if (liveTextOpen) {
        void copyLiveTextSelectionOrAll();
        return;
      }
      void handleExportCopy();
      return;
    }
    if (mod && event.key.toLowerCase() === "a" && liveTextOpen && liveTextLayerEl) {
      event.preventDefault();
      const range = document.createRange();
      range.selectNodeContents(liveTextLayerEl);
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
      return;
    }
    if (mod && event.key.toLowerCase() === "s") {
      event.preventDefault();
      void handleExportSave();
      return;
    }
    if (mod && event.key.toLowerCase() === "d" && selectedId) {
      event.preventDefault();
      duplicateSelected();
      return;
    }
    if (mod && event.key.toLowerCase() === "w") {
      event.preventDefault();
      void closeWindow();
      return;
    }
    if (mod && (event.key === "=" || event.key === "+")) {
      event.preventDefault();
      zoom = Math.min(4, Math.round(zoom * 1.2 * 100) / 100);
      return;
    }
    if (mod && event.key === "-") {
      event.preventDefault();
      zoom = Math.max(0.15, Math.round((zoom / 1.2) * 100) / 100);
      return;
    }
    if (mod && event.key === "0") {
      event.preventDefault();
      fitZoomToStage();
      return;
    }

    if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement) {
      return;
    }

    if (selectedItem && event.key.startsWith("Arrow")) {
      event.preventDefault();
      const step = event.shiftKey ? 10 : 1;
      const dx = event.key === "ArrowLeft" ? -step : event.key === "ArrowRight" ? step : 0;
      const dy = event.key === "ArrowUp" ? -step : event.key === "ArrowDown" ? step : 0;
      const moved = clampAnnotationMove(selectedItem, dx, dy, activeImageBounds());
      commitScene({
        ...scene,
        items: scene.items.map((it) => (it.id === moved.id ? moved : it)),
      });
      return;
    }

    if ((event.key === "Delete" || event.key === "Backspace") && selectedId) {
      event.preventDefault();
      deleteSelected();
      return;
    }
    if (event.key === "Enter" && cropDraft) {
      event.preventDefault();
      applyCropDraft();
      return;
    }
    if (event.key === "Escape") {
      if (liveTextOpen) {
        liveTextOpen = false;
        liveTextError = null;
        return;
      }
      if (cropDraft) {
        cropDraft = null;
        redraw();
      } else if (selectedId) {
        selectedId = null;
        redraw();
      }
      return;
    }

    if (event.key.toLowerCase() === "o") {
      event.preventDefault();
      void toggleLiveText();
      return;
    }

    if (liveTextOpen) {
      return;
    }

    const keyToolMap: Record<string, AnnotationTool> = {
      v: "select",
      a: "arrow",
      l: "line",
      r: "rectangle",
      e: "ellipse",
      n: "counter",
      t: "text",
      h: "highlighter",
      d: "freehand",
      x: "redact",
      p: "pixelate",
      b: "blur",
      c: "crop",
    };
    const nextTool = keyToolMap[event.key.toLowerCase()];
    if (nextTool) {
      event.preventDefault();
      selectTool(nextTool);
    }
  }

  async function minimizeWindow() {
    if (!isTauri()) return;
    await getCurrentWindow().minimize();
  }

  async function closeWindow() {
    if (!isTauri()) return;
    await getCurrentWindow().close();
  }

  // Live reactive redraw whenever background beautifier controls or zoom change
  $effect(() => {
    void background.enabled;
    void background.preset_id;
    void background.padding;
    void background.inset;
    void background.corner_radius;
    void background.shadow_blur;
    void background.shadow_opacity;
    void background.aspect_ratio;
    void background.fill;
    void zoom;
    redraw();
  });

  onMount(() => {
    if (canvasEl) {
      engine.attach(canvasEl);
    }

    window.addEventListener("keydown", handleKeyDown);
    const onResize = () => fitZoomToStage();
    window.addEventListener("resize", onResize);
    // Prevent macOS WKWebView native page pinch-zoom so canvas zoom stays smooth & crisp.
    const preventNativeGesture = (e: Event) => e.preventDefault();
    window.addEventListener("gesturestart", preventNativeGesture, { passive: false });
    window.addEventListener("gesturechange", preventNativeGesture, { passive: false });

    void Promise.all([getConfig(), getUiPlatformInfo()]).then(([cfg, info]) => {
      modifierStyle = info.modifier_style;
      activeColor = { ...cfg.annotation.color };
      strokeWidth = Math.max(6, cfg.annotation.stroke_width);
      fontSize = Math.max(24, cfg.annotation.font_size);
      pixelateBlockSize = cfg.annotation.pixelate_block_size;
      blurRadius = cfg.annotation.blur_radius;
      counterNext = cfg.annotation.counter_start;
      for (const doc of docs) {
        doc.background = clonePlain(cfg.background);
        doc.counterNext = cfg.annotation.counter_start;
      }
      syncFromActiveDoc();
      loadActiveImage();
    });

    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", onResize);
      window.removeEventListener("gesturestart", preventNativeGesture);
      window.removeEventListener("gesturechange", preventNativeGesture);
      if (toastTimer) clearTimeout(toastTimer);
      if (pendingRafId !== null) cancelAnimationFrame(pendingRafId);
      engine.detach();
    };
  });

  const TOOLS: { id: AnnotationTool; label: string; key: string }[] = [
    { id: "select", label: "Select", key: "V" },
    { id: "arrow", label: "Arrow", key: "A" },
    { id: "line", label: "Line", key: "L" },
    { id: "rectangle", label: "Rect", key: "R" },
    { id: "ellipse", label: "Ellipse", key: "E" },
    { id: "counter", label: "Step", key: "N" },
    { id: "text", label: "Text", key: "T" },
    { id: "highlighter", label: "Highlight", key: "H" },
    { id: "freehand", label: "Pen", key: "D" },
    { id: "redact", label: "Solid Redact (Uncrackable)", key: "X" },
    { id: "pixelate", label: "Secure Mosaic (Uncrackable)", key: "P" },
    { id: "blur", label: "Secure Frosted (Uncrackable)", key: "B" },
    { id: "crop", label: "Crop", key: "C" },
  ];
</script>

<div class="kaptu-surface flex h-full w-full flex-col overflow-hidden rounded-[var(--kaptu-radius-lg)]">
  <!-- Unified Frameless Top Toolbar -->
  <header
    data-tauri-drag-region
    class="flex h-12 shrink-0 items-center justify-between gap-3 border-b border-[var(--kaptu-border-subtle)] bg-[rgba(15,16,20,0.92)] px-3"
  >
    <!-- Left: Undo / Redo & Capture Index -->
    <div data-tauri-drag-region class="flex items-center gap-1.5">
      <span class="mx-1 h-2.5 w-2.5 rounded-full bg-[var(--kaptu-accent)] shadow-[var(--kaptu-accent-glow)]"></span>
      <button
        type="button"
        disabled={!canUndo}
        onclick={undo}
        title={`Undo (${modKeycap}Z)`}
        aria-label="Undo"
        class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] disabled:opacity-30"
      >
        <Undo2 size={14} />
      </button>
      <button
        type="button"
        disabled={!canRedo}
        onclick={redo}
        title={`Redo (${modKeycap}Shift+Z)`}
        aria-label="Redo"
        class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] disabled:opacity-30"
      >
        <Redo2 size={14} />
      </button>
      {#if scene.crop}
        <button
          type="button"
          onclick={resetCrop}
          title="Reset Crop"
          class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] px-2 py-1 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <RotateCcw size={11} />
          <span>Uncrop</span>
        </button>
      {/if}
    </div>

    <!-- Center: 12-Tool Vector Annotation Strip -->
    <div class="flex items-center gap-0.5 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-black/35 p-1">
      {#each TOOLS as t (t.id)}
        <button
          type="button"
          onclick={() => {
            liveTextOpen = false;
            selectTool(t.id);
          }}
          title={`${t.label} (${t.key})`}
          aria-label={t.label}
          class="flex h-7 w-7 items-center justify-center rounded-[6px] transition-colors {!liveTextOpen && tool === t.id
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          {#if t.id === "select"}<MousePointer2 size={14} />
          {:else if t.id === "arrow"}<ArrowUpRight size={15} />
          {:else if t.id === "line"}<Minus size={14} class="-rotate-45" />
          {:else if t.id === "rectangle"}<Square size={14} />
          {:else if t.id === "ellipse"}<Circle size={14} />
          {:else if t.id === "counter"}<Hash size={14} />
          {:else if t.id === "text"}<Type size={14} />
          {:else if t.id === "highlighter"}<Highlighter size={14} />
          {:else if t.id === "freehand"}<PenTool size={14} />
          {:else if t.id === "redact"}<EyeOff size={14} />
          {:else if t.id === "pixelate"}<Grid2x2 size={14} />
          {:else if t.id === "blur"}<Droplet size={14} />
          {:else if t.id === "crop"}<Crop size={14} />
          {/if}
        </button>
      {/each}

      <span class="mx-0.5 h-4 w-px bg-[var(--kaptu-border-subtle)]"></span>

      <button
        type="button"
        disabled={!activeFrameKey}
        onclick={() => void toggleLiveText()}
        title="Live Text OCR — Select & copy text directly on image (O)"
        aria-label="Live Text OCR"
        class="flex h-7 items-center gap-1 rounded-[6px] px-2 text-[11px] font-medium transition-colors {liveTextOpen
          ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
          : 'text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]'}"
      >
        <ScanText size={14} />
        <span>Text</span>
      </button>
    </div>

    <!-- Right: Deterministic Rust Export Actions + Window Controls -->
    <div class="flex items-center gap-1.5">
      <button
        type="button"
        disabled={exporting || !activeFrameKey}
        onclick={() => void handleExportCopy()}
        title={`Render in Rust & Copy PNG (${modKeycap}C)`}
        class="flex items-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3 py-1.5 text-xs font-semibold text-slate-950 shadow-[var(--kaptu-accent-glow)] transition-opacity hover:opacity-90 active:scale-[0.97] disabled:opacity-40"
      >
        <Copy size={13} />
        <span>Copy</span>
      </button>
      <button
        type="button"
        disabled={exporting || !activeFrameKey}
        onclick={() => void handleExportSave()}
        title={`Render in Rust & Save (${modKeycap}S)`}
        class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.02] px-2.5 py-1.5 text-xs text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)] active:scale-[0.97] disabled:opacity-40"
      >
        <Download size={13} />
        <span>Save</span>
      </button>
      <button
        type="button"
        disabled={exporting || !activeFrameKey}
        onclick={() => void handleExportPin()}
        title="Render & Pin to Screen"
        aria-label="Pin annotated screenshot"
        class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)] disabled:opacity-40"
      >
        <Pin size={13} />
      </button>

      <span class="mx-0.5 h-4 w-px bg-[var(--kaptu-border-subtle)]"></span>

      <button
        type="button"
        onclick={minimizeWindow}
        aria-label="Minimize editor"
        class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
      >
        <Minus size={13} />
      </button>
      <button
        type="button"
        onclick={closeWindow}
        aria-label="Close editor"
        class="flex h-7 w-7 items-center justify-center rounded-[var(--kaptu-radius-sm)] text-[var(--kaptu-text-muted)] hover:bg-[rgba(244,63,94,0.18)] hover:text-[var(--kaptu-danger)]"
      >
        <X size={14} />
      </button>
    </div>
  </header>

  <!-- Main Workspace: Canvas 2D Stage + Right Inspector -->
  <div class="flex flex-1 overflow-hidden">
    <!-- Center Canvas Stage -->
    <div
      bind:this={stageEl}
      onwheel={(e) => {
        if (e.ctrlKey || e.metaKey) {
          e.preventDefault();
          const prevZoom = zoom;
          const nextZoom = computeWheelZoom(prevZoom, e, {
            minZoom: 0.15,
            maxZoom: 4,
            mode: "editor",
          });
          if (nextZoom === prevZoom) return;
          const stage = stageEl;
          let targetLeft: number | null = null;
          let targetTop: number | null = null;
          if (stage) {
            const rect = stage.getBoundingClientRect();
            const cursorX = e.clientX - rect.left;
            const cursorY = e.clientY - rect.top;
            const ratio = nextZoom / prevZoom;
            targetLeft = (stage.scrollLeft + cursorX) * ratio - cursorX;
            targetTop = (stage.scrollTop + cursorY) * ratio - cursorY;
          }
          zoom = nextZoom;
          if (stage && targetLeft !== null && targetTop !== null) {
            const sl = targetLeft;
            const st = targetTop;
            requestAnimationFrame(() => {
              stage.scrollLeft = sl;
              stage.scrollTop = st;
            });
          }
        }
      }}
      class="relative flex flex-1 overflow-auto bg-[#0d0f14] p-2"
    >
      {#if activeFrameKey}
        {@const layout = overlayLayout}
        {@const cropX = scene.crop ? Math.max(0, Math.floor(scene.crop.x)) : 0}
        {@const cropY = scene.crop ? Math.max(0, Math.floor(scene.crop.y)) : 0}
        {@const displayW = canvasSize.width > 0 ? Math.max(1, Math.round(canvasSize.width * zoom)) : 0}
        {@const displayH = canvasSize.height > 0 ? Math.max(1, Math.round(canvasSize.height * zoom)) : 0}
        {@const scaleX = layout.canvasW > 0 ? displayW / layout.canvasW : zoom}
        {@const scaleY = layout.canvasH > 0 ? displayH / layout.canvasH : zoom}
        <!-- 16px interactive edge apron so handles sitting flush on any image border remain easy to grab -->
        <div
          bind:this={canvasHitEl}
          role="application"
          aria-label="Annotation canvas"
          onpointerdown={handlePointerDown}
          onpointermove={handlePointerMove}
          onpointerup={handlePointerUp}
          ondblclick={handleCanvasDblClick}
          style="cursor: {hoverCanvasCursor ?? (tool === 'select' ? 'default' : tool === 'text' ? 'text' : 'crosshair')};"
          class="relative m-auto inline-block shrink-0 p-4"
        >
          <div class="relative shadow-2xl">
            <canvas
              bind:this={canvasEl}
              style="width: {displayW}px; height: {displayH}px; transform: translateZ(0);"
              class="block"
            ></canvas>

            <!-- Crisp, screen-pixel, unclipped SVG selection chrome & crop frame (never cut off at image edges) -->
            {#if displayW > 0 && displayH > 0 && (overlaySelectedItem || (overlayCropRect && overlayCropRect.width > 0 && overlayCropRect.height > 0))}
              <svg
                width={displayW}
                height={displayH}
                viewBox={`0 0 ${displayW} ${displayH}`}
                class="pointer-events-none absolute inset-0 overflow-visible"
              >
                {#if overlayCropRect && overlayCropRect.width > 0 && overlayCropRect.height > 0}
                  {@const cx = (overlayCropRect.x - cropX + layout.imgX) * scaleX}
                  {@const cy = (overlayCropRect.y - cropY + layout.imgY) * scaleY}
                  {@const cw = overlayCropRect.width * scaleX}
                  {@const ch = overlayCropRect.height * scaleY}
                  {@const arm = Math.min(16, Math.max(6, Math.min(cw, ch) * 0.25))}
                  <rect
                    x={cx}
                    y={cy}
                    width={cw}
                    height={ch}
                    fill="none"
                    stroke="rgba(15, 23, 42, 0.7)"
                    stroke-width="2.5"
                  />
                  <rect
                    x={cx}
                    y={cy}
                    width={cw}
                    height={ch}
                    fill="none"
                    stroke="#38bdf8"
                    stroke-width="1.5"
                    stroke-dasharray="5 4"
                  />
                  <path
                    d={`M ${cx} ${cy + arm} L ${cx} ${cy} L ${cx + arm} ${cy} M ${cx + cw - arm} ${cy} L ${cx + cw} ${cy} L ${cx + cw} ${cy + arm} M ${cx + cw} ${cy + ch - arm} L ${cx + cw} ${cy + ch} L ${cx + cw - arm} ${cy + ch} M ${cx + arm} ${cy + ch} L ${cx} ${cy + ch} L ${cx} ${cy + ch - arm}`}
                    fill="none"
                    stroke="#ffffff"
                    stroke-width="2.5"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  />
                {/if}

                {#if overlaySelectedItem}
                  {#if overlaySelectedItem.kind === "arrow" || overlaySelectedItem.kind === "line"}
                    {@const sx = (overlaySelectedItem.start.x - cropX + layout.imgX) * scaleX}
                    {@const sy = (overlaySelectedItem.start.y - cropY + layout.imgY) * scaleY}
                    {@const ex = (overlaySelectedItem.end.x - cropX + layout.imgX) * scaleX}
                    {@const ey = (overlaySelectedItem.end.y - cropY + layout.imgY) * scaleY}
                    <line
                      x1={sx}
                      y1={sy}
                      x2={ex}
                      y2={ey}
                      stroke="rgba(56, 189, 248, 0.45)"
                      stroke-width="1.25"
                      stroke-dasharray="4 3"
                    />
                    <circle cx={sx} cy={sy} r="5.5" fill="#f8fafc" stroke="#0284c7" stroke-width="2" />
                    <circle cx={ex} cy={ey} r="5.5" fill="#f8fafc" stroke="#0284c7" stroke-width="2" />
                  {:else}
                    {@const b = getItemBounds(overlaySelectedItem)}
                    {@const bx = (b.x - cropX + layout.imgX) * scaleX}
                    {@const by = (b.y - cropY + layout.imgY) * scaleY}
                    {@const bw = b.width * scaleX}
                    {@const bh = b.height * scaleY}
                    {@const hasCorners =
                      overlaySelectedItem.kind === "rectangle" ||
                      overlaySelectedItem.kind === "ellipse" ||
                      overlaySelectedItem.kind === "pixelate" ||
                      overlaySelectedItem.kind === "blur" ||
                      overlaySelectedItem.kind === "redact" ||
                      overlaySelectedItem.kind === "text"}
                    <rect
                      x={bx - 3}
                      y={by - 3}
                      width={bw + 6}
                      height={bh + 6}
                      fill="none"
                      stroke="rgba(15, 23, 42, 0.72)"
                      stroke-width="2.5"
                    />
                    <rect
                      x={bx - 3}
                      y={by - 3}
                      width={bw + 6}
                      height={bh + 6}
                      fill="none"
                      stroke="#38bdf8"
                      stroke-width="1.5"
                      stroke-dasharray="5 3.5"
                    />
                    {#if hasCorners}
                      <circle cx={bx} cy={by} r="5" fill="#f8fafc" stroke="#0284c7" stroke-width="1.75" />
                      <circle cx={bx + bw} cy={by} r="5" fill="#f8fafc" stroke="#0284c7" stroke-width="1.75" />
                      <circle cx={bx + bw} cy={by + bh} r="5" fill="#f8fafc" stroke="#0284c7" stroke-width="1.75" />
                      <circle cx={bx} cy={by + bh} r="5" fill="#f8fafc" stroke="#0284c7" stroke-width="1.75" />
                    {/if}
                  {/if}
                {/if}
              </svg>
            {/if}

            <!-- Direct On-Image Auto-Growing Resizable Inline Text Box -->
            {#if pendingTextPoint}
              {@const tx = (pendingTextPoint.x - cropX + layout.imgX) * scaleX}
              {@const ty = (pendingTextPoint.y - cropY + layout.imgY) * scaleY}
              {@const scaledFont = Math.max(11, fontSize * scaleY)}
              {@const padX = textPillBg ? Math.max(4, Math.round(9 * scaleX)) : Math.max(2, Math.round(4 * scaleX))}
              {@const padY = textPillBg ? Math.max(2, Math.round(5 * scaleY)) : Math.max(1, Math.round(2 * scaleY))}
              <div
                style="left: {Math.round(tx - padX)}px; top: {Math.round(ty - padY)}px; background: {textPillBg ? 'rgba(16, 18, 24, 0.88)' : 'transparent'};"
                class="absolute z-20 inline-grid items-center rounded-[7px] {textPillBg
                  ? 'border border-[var(--kaptu-border-accent)] shadow-lg'
                  : 'border border-dashed border-[var(--kaptu-border-accent)]'}"
              >
                <!-- Invisible mirror span dynamically expands/shrinks border to exact Latin & CJK text width -->
                <span
                  aria-hidden="true"
                  style="font-size: {scaledFont.toFixed(1)}px; line-height: 1.22; padding: {padY}px {padX}px;"
                  class="pointer-events-none invisible col-start-1 row-start-1 min-w-[28px] whitespace-pre font-semibold"
                >{pendingTextValue || "Type…"}</span>
                <input
                  bind:this={textInputEl}
                  bind:value={pendingTextValue}
                  type="text"
                  placeholder="Type…"
                  onpointerdown={(e) => e.stopPropagation()}
                  onblur={() => {
                    if (!resizingInlineText) commitPendingText();
                  }}
                  style="font-size: {scaledFont.toFixed(1)}px; line-height: 1.22; color: {rgbaToCss(activeColor)}; padding: {padY}px {padX}px;"
                  class="col-start-1 row-start-1 w-full min-w-0 bg-transparent font-semibold outline-none"
                />
                <!-- Bottom-right drag handle to resize text size directly on the image -->
                <button
                  type="button"
                  aria-label="Drag to resize text"
                  title="Drag to resize text"
                  onpointerdown={startInlineTextResize}
                  onpointermove={moveInlineTextResize}
                  onpointerup={endInlineTextResize}
                  class="absolute -right-1.5 -bottom-1.5 h-3.5 w-3.5 cursor-nwse-resize rounded-full border-2 border-[var(--kaptu-accent)] bg-white shadow"
                ></button>
              </div>
            {/if}
            <!-- Live Text Selectable OCR Overlay (aligned 1:1 over physical image pixels) -->
            {#if liveTextOpen && displayW > 0 && displayH > 0}
              <div
                role="region"
                aria-label="Live Text OCR overlay"
                onpointerdown={(e) => e.stopPropagation()}
                class="absolute inset-0 z-20 overflow-hidden"
              >
                {#if liveTextLoading}
                  <div class="pointer-events-none absolute inset-0 bg-sky-500/[0.06]">
                    <div
                      class="kaptu-ocr-sweep absolute inset-x-0 h-16 bg-gradient-to-b from-transparent via-sky-400/30 to-transparent"
                    ></div>
                  </div>
                {:else if liveTextResult && liveTextResult.lines.length > 0}
                  <div
                    bind:this={liveTextLayerEl}
                    class="kaptu-live-text-layer absolute inset-0 select-text"
                  >
                    {#each liveTextResult.lines as line, idx (`${idx}-${line.rect.x}-${line.rect.y}`)}
                      {#if line.rect.width > 0 && line.rect.height > 0}
                        {@const lx = (line.rect.x - cropX + layout.imgX) * scaleX}
                        {@const ly = (line.rect.y - cropY + layout.imgY) * scaleY}
                        {@const lw = Math.max(10, line.rect.width * scaleX)}
                        {@const lh = Math.max(10, line.rect.height * scaleY)}
                        <span
                          style="left:{lx.toFixed(1)}px;top:{ly.toFixed(1)}px;width:{lw.toFixed(1)}px;height:{lh.toFixed(1)}px;font-size:{Math.max(8, lh * 0.82).toFixed(1)}px;line-height:{lh.toFixed(1)}px;"
                          class="kaptu-ocr-box absolute cursor-text overflow-hidden whitespace-pre rounded-[3px] border border-sky-400/35 bg-sky-400/[0.08] text-transparent transition-colors hover:border-sky-300/80 hover:bg-sky-400/[0.18]"
                          >{line.text}{"\n"}</span
                        >
                      {/if}
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}
          </div>
        </div>
      {:else}
        <p class="text-sm text-[var(--kaptu-text-muted)]">No capture loaded.</p>
      {/if}

      <!-- Live Text Floating Action Pill -->
      {#if liveTextOpen}
        <div
          class="kaptu-hud absolute bottom-4 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-[var(--kaptu-radius-pill)] border-[var(--kaptu-border-accent)] px-3.5 py-1.5 shadow-xl"
        >
          <ScanText size={13} class="text-[var(--kaptu-accent)]" />
          {#if liveTextLoading}
            <span class="text-xs text-[var(--kaptu-text-secondary)]">Recognizing text…</span>
          {:else if liveTextError}
            <span class="max-w-[280px] truncate text-xs text-rose-300">{liveTextError}</span>
          {:else if liveTextResult}
            <span class="kaptu-mono-nums text-xs text-[var(--kaptu-text-secondary)]">
              Live Text · {liveTextResult.lines.length} lines · Drag to select
            </span>
            <button
              type="button"
              onclick={() => void copyLiveTextAll()}
              class="flex items-center gap-1 rounded-full bg-[var(--kaptu-accent)] px-2.5 py-0.5 text-[11px] font-semibold text-slate-950 hover:opacity-90"
            >
              <Copy size={11} />
              <span>Copy All</span>
            </button>
          {/if}
          <button
            type="button"
            onclick={() => {
              liveTextOpen = false;
              liveTextError = null;
            }}
            class="rounded-full px-2 py-0.5 text-[11px] text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
          >
            Done
          </button>
        </div>
      {/if}

      <!-- Crop Confirmation Bar -->
      {#if cropDraft && cropDraft.width >= 8 && cropDraft.height >= 8}
        <div
          class="kaptu-hud absolute bottom-4 left-1/2 flex -translate-x-1/2 items-center gap-2 rounded-[var(--kaptu-radius-pill)] px-3 py-1.5"
        >
          <span class="kaptu-mono-nums text-xs text-[var(--kaptu-text-secondary)]">
            Crop {Math.round(cropDraft.width)} × {Math.round(cropDraft.height)}
          </span>
          <button
            type="button"
            onclick={applyCropDraft}
            class="flex items-center gap-1 rounded-full bg-[var(--kaptu-accent)] px-3 py-1 text-xs font-semibold text-slate-950"
          >
            <Check size={12} />
            <span>Apply</span>
          </button>
          <button
            type="button"
            onclick={() => {
              cropDraft = null;
              redraw();
            }}
            class="rounded-full px-2 py-1 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]"
          >
            Cancel
          </button>
        </div>
      {/if}

      <!-- Bottom-Right Zoom Pill -->
      <div
        class="kaptu-hud absolute right-4 bottom-4 flex items-center gap-0.5 rounded-[var(--kaptu-radius-pill)] p-1"
      >
        <button
          type="button"
          onclick={() => (zoom = Math.max(0.15, Math.round((zoom / 1.2) * 100) / 100))}
          aria-label="Zoom out"
          class="flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <ZoomOut size={12} />
        </button>
        <button
          type="button"
          onclick={fitZoomToStage}
          title="Fit to canvas"
          class="kaptu-mono-nums min-w-[44px] rounded-full px-1.5 py-0.5 text-[11px] text-[var(--kaptu-text-primary)] hover:bg-[var(--kaptu-surface-hover)]"
        >
          {Math.round(zoom * 100)}%
        </button>
        <button
          type="button"
          onclick={() => (zoom = Math.min(4, Math.round(zoom * 1.2 * 100) / 100))}
          aria-label="Zoom in"
          class="flex h-6 w-6 items-center justify-center rounded-full text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
        >
          <ZoomIn size={12} />
        </button>
      </div>

      <!-- Status Toast -->
      {#if statusToast}
        <div
          class="kaptu-hud kaptu-mono-nums pointer-events-none absolute top-4 left-1/2 -translate-x-1/2 rounded-[var(--kaptu-radius-pill)] border-[var(--kaptu-border-accent)] px-4 py-1.5 text-xs text-[var(--kaptu-text-primary)]"
        >
          {statusToast}
        </div>
      {/if}
    </div>

    <!-- Right Inspector Sidebar (Style & Background Beautifier) -->
    <aside
      class="flex w-72 shrink-0 flex-col border-l border-[var(--kaptu-border-subtle)] bg-[rgba(15,16,20,0.92)]"
    >
      <!-- Inspector Tabs -->
      <div class="grid grid-cols-2 border-b border-[var(--kaptu-border-subtle)] p-1.5">
        <button
          type="button"
          onclick={() => (inspectorTab = "style")}
          class="flex items-center justify-center gap-1.5 rounded-[var(--kaptu-radius-sm)] py-1.5 text-xs font-medium transition-colors {inspectorTab === 'style'
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-secondary)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          <SlidersHorizontal size={13} />
          <span>Annotate</span>
        </button>
        <button
          type="button"
          onclick={() => (inspectorTab = "background")}
          class="flex items-center justify-center gap-1.5 rounded-[var(--kaptu-radius-sm)] py-1.5 text-xs font-medium transition-colors {inspectorTab === 'background'
            ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]'
            : 'text-[var(--kaptu-text-secondary)] hover:text-[var(--kaptu-text-primary)]'}"
        >
          <Sparkles size={13} />
          <span>Background</span>
        </button>
      </div>

      <div class="flex flex-1 flex-col gap-4 overflow-y-auto p-4">
        {#if inspectorTab === "style"}
          <!-- Active Tool / Selection Context Header -->
          <div class="flex items-center justify-between rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.03] px-2.5 py-1.5">
            <span class="text-[11px] font-semibold text-[var(--kaptu-text-primary)]">
              {TOOL_TITLES[inspectorTarget]}
            </span>
            <span class="rounded bg-white/[0.06] px-1.5 py-0.5 text-[10px] font-medium text-[var(--kaptu-text-muted)]">
              {selectedItem ? "Selected" : "Tool"}
            </span>
          </div>

          {#if inspectorTarget === "select"}
            <p class="rounded-[var(--kaptu-radius-md)] border border-dashed border-[var(--kaptu-border-subtle)] bg-black/20 p-3 text-[11.5px] leading-relaxed text-[var(--kaptu-text-muted)]">
              Click any annotation on the canvas to select and adjust its style, drag to move, drag corners to resize, or press <span class="kaptu-kbd">Del</span> to remove.
            </p>
          {:else if inspectorTarget === "crop"}
            <div class="flex flex-col gap-2.5 rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-black/20 p-3">
              <p class="text-[11.5px] leading-relaxed text-[var(--kaptu-text-secondary)]">
                Drag directly on the image to choose the crop area, then press <span class="kaptu-kbd">Enter</span> or click <strong>Apply</strong>.
              </p>
              {#if cropDraft && cropDraft.width >= 8 && cropDraft.height >= 8}
                <button
                  type="button"
                  onclick={applyCropDraft}
                  class="flex items-center justify-center gap-1.5 rounded-[var(--kaptu-radius-sm)] bg-[var(--kaptu-accent)] px-3 py-1.5 text-xs font-semibold text-slate-950"
                >
                  <Check size={13} />
                  <span>Apply Crop ({Math.round(cropDraft.width)} × {Math.round(cropDraft.height)})</span>
                </button>
              {/if}
              {#if scene.crop}
                <button
                  type="button"
                  onclick={resetCrop}
                  class="flex items-center justify-center gap-1.5 rounded-[var(--kaptu-radius-sm)] border border-[var(--kaptu-border-subtle)] bg-white/[0.04] px-3 py-1.5 text-xs text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)] hover:text-[var(--kaptu-text-primary)]"
                >
                  <RotateCcw size={12} />
                  <span>Reset Crop</span>
                </button>
              {/if}
            </div>
          {/if}

          <!-- Irreversible Zero-Leakage Privacy Redaction Controls (ONLY for Redact / Mosaic / Frosted) -->
          {#if showRedactionControls}
            <div class="flex flex-col gap-2.5 rounded-[var(--kaptu-radius-md)] border border-emerald-400/20 bg-emerald-500/[0.05] p-2.5">
              <div class="flex items-center justify-between">
                <span class="flex items-center gap-1.5 text-[11px] font-semibold text-emerald-300">
                  <ShieldCheck size={13} />
                  <span>Irreversible Redact</span>
                </span>
                <span class="rounded bg-emerald-500/15 px-1.5 py-0.5 text-[9.5px] font-medium text-emerald-300">
                  0-Leak
                </span>
              </div>

              <div class="grid grid-cols-3 gap-1">
                <button
                  type="button"
                  onclick={() => switchRedactionStyle("redact")}
                  class="rounded-[6px] py-1 text-[11px] font-medium transition-colors {inspectorTarget === 'redact'
                    ? 'bg-emerald-400/20 text-emerald-200 ring-1 ring-emerald-400/40'
                    : 'bg-white/[0.04] text-[var(--kaptu-text-secondary)] hover:bg-white/[0.08]'}"
                >
                  Solid
                </button>
                <button
                  type="button"
                  onclick={() => switchRedactionStyle("pixelate")}
                  class="rounded-[6px] py-1 text-[11px] font-medium transition-colors {inspectorTarget === 'pixelate'
                    ? 'bg-emerald-400/20 text-emerald-200 ring-1 ring-emerald-400/40'
                    : 'bg-white/[0.04] text-[var(--kaptu-text-secondary)] hover:bg-white/[0.08]'}"
                >
                  Mosaic
                </button>
                <button
                  type="button"
                  onclick={() => switchRedactionStyle("blur")}
                  class="rounded-[6px] py-1 text-[11px] font-medium transition-colors {inspectorTarget === 'blur'
                    ? 'bg-emerald-400/20 text-emerald-200 ring-1 ring-emerald-400/40'
                    : 'bg-white/[0.04] text-[var(--kaptu-text-secondary)] hover:bg-white/[0.08]'}"
                >
                  Frosted
                </button>
              </div>

              {#if inspectorTarget === "pixelate"}
                <label class="flex flex-col gap-1 text-xs">
                  <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                    <span>Mosaic Tile Size</span>
                    <span class="kaptu-mono-nums">{pixelateBlockSize}px</span>
                  </div>
                  <input
                    type="range"
                    min="6"
                    max="32"
                    step="2"
                    value={pixelateBlockSize}
                    oninput={(e) => applyPixelateBlockToSelected(Number((e.currentTarget as HTMLInputElement).value), false)}
                    onchange={(e) => applyPixelateBlockToSelected(Number((e.currentTarget as HTMLInputElement).value), true)}
                    class="accent-emerald-400"
                  />
                </label>
              {:else if inspectorTarget === "blur"}
                <label class="flex flex-col gap-1 text-xs">
                  <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                    <span>Frosted Texture</span>
                    <span class="kaptu-mono-nums">{blurRadius}px</span>
                  </div>
                  <input
                    type="range"
                    min="4"
                    max="32"
                    step="1"
                    value={blurRadius}
                    oninput={(e) => applyBlurRadiusToSelected(Number((e.currentTarget as HTMLInputElement).value), false)}
                    onchange={(e) => applyBlurRadiusToSelected(Number((e.currentTarget as HTMLInputElement).value), true)}
                    class="accent-emerald-400"
                  />
                </label>
              {/if}

              <p class="text-[10.5px] leading-snug text-emerald-200/70">
                Drag inside an existing block to move it, or drag corners to resize.
              </p>
            </div>
          {/if}

          <!-- Color Swatches (ONLY for tools that use a color) -->
          {#if showColorControl}
            <div class="flex flex-col gap-2">
              <div class="flex items-center justify-between text-[11px] font-medium text-[var(--kaptu-text-secondary)]">
                <span class="flex items-center gap-1.5">
                  <Palette size={12} />
                  {inspectorTarget === "redact" ? "Fill Color" : "Color"}
                </span>
                <input
                  type="color"
                  value={rgbaToHex(inspectorColor)}
                  oninput={(e) => applyColorToSelected(hexToRgba((e.currentTarget as HTMLInputElement).value), false)}
                  onchange={(e) => applyColorToSelected(hexToRgba((e.currentTarget as HTMLInputElement).value), true)}
                  class="h-5 w-6 cursor-pointer rounded border-0 bg-transparent"
                />
              </div>
              <div class="grid grid-cols-8 gap-1.5">
                {#each ANNOTATION_SWATCHES as sw (sw.name)}
                  {@const active = rgbaToHex(inspectorColor) === rgbaToHex(sw.color)}
                  <button
                    type="button"
                    title={sw.name}
                    onclick={() => applyColorToSelected(sw.color)}
                    style="background: {rgbaToCss(sw.color)};"
                    class="h-6 w-6 rounded-full border transition-transform hover:scale-110 {active
                      ? 'scale-110 border-white ring-2 ring-[var(--kaptu-accent)]'
                      : 'border-white/25'}"
                  ></button>
                {/each}
              </div>
            </div>
          {/if}

          <!-- Stroke Width (ONLY for stroke-based tools) -->
          {#if showStrokeControl}
            <label class="flex flex-col gap-1.5 text-xs">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Stroke Width</span>
                <span class="kaptu-mono-nums">{strokeWidth}px</span>
              </div>
              <input
                type="range"
                min="2"
                max="28"
                step="1"
                value={strokeWidth}
                oninput={(e) => applyStrokeToSelected(Number((e.currentTarget as HTMLInputElement).value), false)}
                onchange={(e) => applyStrokeToSelected(Number((e.currentTarget as HTMLInputElement).value), true)}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>
          {/if}

          <!-- Rectangle Corner Radius (ONLY for Rectangle) -->
          {#if showCornerRadiusControl}
            <label class="flex flex-col gap-1.5 text-xs">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Corner Radius</span>
                <span class="kaptu-mono-nums">{rectCornerRadius}px</span>
              </div>
              <input
                type="range"
                min="0"
                max="36"
                step="1"
                value={rectCornerRadius}
                oninput={(e) => applyRectCornerRadiusToSelected(Number((e.currentTarget as HTMLInputElement).value), false)}
                onchange={(e) => applyRectCornerRadiusToSelected(Number((e.currentTarget as HTMLInputElement).value), true)}
                class="accent-[var(--kaptu-accent)]"
              />
            </label>
          {/if}

          <!-- Font Size & Pill Toggle (ONLY for Text) -->
          {#if showTextControls}
            <div class="flex flex-col gap-2.5">
              <label class="flex flex-col gap-1.5 text-xs">
                <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                  <span>Text Size</span>
                  <span class="kaptu-mono-nums">{fontSize}px</span>
                </div>
                <input
                  type="range"
                  min="12"
                  max="120"
                  step="1"
                  value={fontSize}
                  oninput={(e) => applyFontSizeToSelected(Number((e.currentTarget as HTMLInputElement).value), false)}
                  onchange={(e) => applyFontSizeToSelected(Number((e.currentTarget as HTMLInputElement).value), true)}
                  class="accent-[var(--kaptu-accent)]"
                />
              </label>
              <label class="flex cursor-pointer items-center justify-between text-xs text-[var(--kaptu-text-secondary)]">
                <span>Text pill background</span>
                <input
                  type="checkbox"
                  checked={textPillBg}
                  onchange={(e) => applyTextPillToSelected((e.currentTarget as HTMLInputElement).checked)}
                  class="accent-[var(--kaptu-accent)]"
                />
              </label>
            </div>
          {/if}

          <!-- Step Counter (ONLY for Step #) -->
          {#if showCounterControl}
            <div class="flex items-center justify-between text-xs">
              <span class="text-[var(--kaptu-text-secondary)]">Next Step #</span>
              <div class="flex items-center gap-1">
                <button
                  type="button"
                  onclick={() => (counterNext = Math.max(1, counterNext - 1))}
                  class="h-6 w-6 rounded border border-[var(--kaptu-border-subtle)] text-xs hover:bg-[var(--kaptu-surface-hover)]"
                >-</button>
                <span class="kaptu-mono-nums min-w-[28px] text-center font-medium">{counterNext}</span>
                <button
                  type="button"
                  onclick={() => (counterNext += 1)}
                  class="h-6 w-6 rounded border border-[var(--kaptu-border-subtle)] text-xs hover:bg-[var(--kaptu-surface-hover)]"
                >+</button>
              </div>
            </div>
          {/if}

          <!-- Selected Item Actions -->
          {#if selectedItem}
            <div class="mt-auto flex items-center justify-between border-t border-[var(--kaptu-border-subtle)] pt-3">
              <span class="text-[11px] text-[var(--kaptu-text-muted)]">
                {TOOL_TITLES[selectedItem.kind]}
              </span>
              <button
                type="button"
                onclick={deleteSelected}
                class="flex items-center gap-1 rounded-[var(--kaptu-radius-sm)] bg-[rgba(244,63,94,0.16)] px-2.5 py-1 text-xs font-medium text-[var(--kaptu-danger)] hover:bg-[rgba(244,63,94,0.24)]"
              >
                <Trash2 size={12} />
                <span>Delete</span>
              </button>
            </div>
          {/if}
        {:else}
          <!-- Background Beautifier Tab -->
          <label class="flex cursor-pointer items-center justify-between rounded-[var(--kaptu-radius-md)] border border-[var(--kaptu-border-subtle)] bg-white/[0.03] px-3 py-2.5 text-xs font-medium">
            <span>Enable Background</span>
            <input
              type="checkbox"
              bind:checked={background.enabled}
              onchange={() => fitZoomToStage()}
              class="accent-[var(--kaptu-accent)]"
            />
          </label>

          <!-- Original Curated Gradient & Solid Presets -->
          <div class="flex flex-col gap-2">
            <span class="text-[11px] font-medium text-[var(--kaptu-text-secondary)]">Presets</span>
            <div class="grid grid-cols-5 gap-1.5">
              {#each BACKGROUND_PRESETS as preset (preset.id)}
                {@const active = background.enabled && background.preset_id === preset.id}
                <button
                  type="button"
                  title={preset.name}
                  onclick={() => {
                    background.enabled = true;
                    background.preset_id = preset.id;
                    background.fill = clonePlain(preset.fill);
                    fitZoomToStage();
                  }}
                  style="background: {fillToCss(preset.fill)};"
                  class="h-9 rounded-[7px] border transition-all hover:scale-105 {active
                    ? 'border-white ring-2 ring-[var(--kaptu-accent)]'
                    : 'border-white/15'}"
                ></button>
              {/each}
            </div>
          </div>

          <!-- Beautifier Geometry Sliders -->
          <div class="flex flex-col gap-3 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Padding</span>
                <span class="kaptu-mono-nums">{background.padding}px</span>
              </div>
              <input type="range" min="0" max="160" step="4" bind:value={background.padding} class="accent-[var(--kaptu-accent)]" />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Inset</span>
                <span class="kaptu-mono-nums">{background.inset}px</span>
              </div>
              <input type="range" min="0" max="32" step="2" bind:value={background.inset} class="accent-[var(--kaptu-accent)]" />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Corner Radius</span>
                <span class="kaptu-mono-nums">{background.corner_radius}px</span>
              </div>
              <input type="range" min="0" max="36" step="2" bind:value={background.corner_radius} class="accent-[var(--kaptu-accent)]" />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Drop Shadow</span>
                <span class="kaptu-mono-nums">{background.shadow_blur}px</span>
              </div>
              <input type="range" min="0" max="64" step="2" bind:value={background.shadow_blur} class="accent-[var(--kaptu-accent)]" />
            </label>

            <label class="flex flex-col gap-1">
              <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                <span>Shadow Opacity</span>
                <span class="kaptu-mono-nums">{Math.round(background.shadow_opacity * 100)}%</span>
              </div>
              <input type="range" min="0" max="0.85" step="0.05" bind:value={background.shadow_opacity} class="accent-[var(--kaptu-accent)]" />
            </label>
          </div>

          <!-- Aspect Ratio -->
          <div class="flex flex-col gap-1.5 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <span class="text-[11px] text-[var(--kaptu-text-secondary)]">Aspect Ratio</span>
            <div class="grid grid-cols-5 gap-1">
              {#each ASPECT_RATIOS as ratio (ratio.value)}
                <button
                  type="button"
                  onclick={() => {
                    background.enabled = true;
                    background.aspect_ratio = ratio.value;
                    fitZoomToStage();
                  }}
                  class="kaptu-mono-nums rounded-[6px] border py-1 text-[10.5px] transition-colors {background.aspect_ratio === ratio.value
                    ? 'border-[var(--kaptu-border-accent)] bg-[var(--kaptu-accent-soft)] font-medium text-[var(--kaptu-accent)]'
                    : 'border-[var(--kaptu-border-subtle)] bg-black/25 text-[var(--kaptu-text-secondary)] hover:bg-[var(--kaptu-surface-hover)]'}"
                >
                  {ratio.label}
                </button>
              {/each}
            </div>
          </div>

          <!-- Export Format -->
          <div class="flex flex-col gap-2 border-t border-[var(--kaptu-border-subtle)] pt-3">
            <div class="flex items-center justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
              <span>Save Format</span>
              <div class="flex gap-1">
                <button
                  type="button"
                  onclick={() => (exportFormat = "png")}
                  class="rounded px-2 py-0.5 text-[10.5px] {exportFormat === 'png' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-muted)]'}"
                >PNG</button>
                <button
                  type="button"
                  onclick={() => (exportFormat = "jpeg")}
                  class="rounded px-2 py-0.5 text-[10.5px] {exportFormat === 'jpeg' ? 'bg-[var(--kaptu-accent-soft)] text-[var(--kaptu-accent)]' : 'text-[var(--kaptu-text-muted)]'}"
                >JPEG</button>
              </div>
            </div>
            {#if exportFormat === "jpeg"}
              <label class="flex flex-col gap-1">
                <div class="flex justify-between text-[11px] text-[var(--kaptu-text-secondary)]">
                  <span>JPEG Quality</span>
                  <span class="kaptu-mono-nums">{jpegQuality}%</span>
                </div>
                <input type="range" min="50" max="100" step="2" bind:value={jpegQuality} class="accent-[var(--kaptu-accent)]" />
              </label>
            {/if}
          </div>
        {/if}
      </div>
    </aside>
  </div>

  <!-- Multi-Capture Filmstrip (when opened with multiple screenshots from 3×3 Gallery) -->
  {#if docs.length > 1}
    <footer
      class="flex h-20 shrink-0 items-center gap-2 overflow-x-auto border-t border-[var(--kaptu-border-subtle)] bg-[rgba(13,14,18,0.96)] px-4"
    >
      {#each docs as doc, idx (doc.frameKey)}
        <button
          type="button"
          onclick={() => switchDoc(idx)}
          class="relative flex h-14 w-24 shrink-0 items-center justify-center overflow-hidden rounded-[var(--kaptu-radius-sm)] border bg-[#141720] transition-all {idx === activeIndex
            ? 'border-[var(--kaptu-accent)] ring-2 ring-[rgba(56,189,248,0.4)]'
            : 'border-[var(--kaptu-border-subtle)] opacity-65 hover:opacity-100'}"
        >
          <img
            src={frameUrl(doc.frameKey)}
            alt={`Capture ${idx + 1}`}
            class="max-h-full max-w-full object-contain"
          />
          <span
            class="kaptu-mono-nums absolute right-1 bottom-1 rounded bg-black/75 px-1 text-[9px] text-[var(--kaptu-text-primary)]"
          >
            {idx + 1}
          </span>
        </button>
      {/each}
    </footer>
  {/if}
</div>

<style>
  @keyframes kaptu-ocr-sweep {
    0% {
      transform: translateY(-100%);
    }
    100% {
      transform: translateY(1000%);
    }
  }

  .kaptu-ocr-sweep {
    animation: kaptu-ocr-sweep 1.35s ease-in-out infinite;
  }

  .kaptu-ocr-box::selection {
    background: rgba(56, 189, 248, 0.42);
    color: transparent;
  }
</style>
