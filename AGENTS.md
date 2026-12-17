# AGENTS.md — Kaptu Engineering & Architecture Guide

This document is the authoritative engineering contract for AI coding agents and contributors working on **Kaptu**. Follow every architectural boundary, scope decision, and verification rule here strictly.

---

## 1. Project Identity & Naming

- **Name**: **Kaptu** (from the Esperanto imperative *kaptu*, meaning "Capture!").
- **Positioning**: A lightweight, cross-platform desktop screenshot utility built with **Tauri 2.0**, a **Rust core engine**, and a **unified Web (Canvas 2D) canvas**. By combining a **90% shared core + 10% thin OS shim + self-drawn frameless UI**, Kaptu delivers near-identical aesthetics and behavior across **Omarchy (Hyprland/Wayland)**, **macOS**, and **Windows**.
- **Canonical Identifiers**:
  - CLI binary: `kaptu`
  - Rust workspace crates: `kaptu-core`, `kaptu-linux`, `kaptu-macos`, `kaptu-windows`
  - Tauri custom protocol: `kaptu://` (e.g. `kaptu://frame/current`, `kaptu://history/{id}`)
  - Config path: `~/.config/kaptu/config.toml` (standard OS config dir on macOS/Windows, overridable via `KAPTU_CONFIG`)
  - Local data / history path: `~/.local/share/kaptu/` (overridable via config)

---

## 2. Current Phase Target: CleanShot X "All-in-One" Core Features

The current objective is to deliver the high-frequency static capture and post-processing workflow inspired by **CleanShot X's All-in-One mode**. Complete the static capture loop to production quality before expanding into video or scrolling capture.

### 2.1 In Scope (Current Target)

1. **All-in-One Unified Capture Overlay**
   - Resident background daemon + **pre-warmed transparent overlay window** (eliminates white flash on trigger).
   - Single entry trigger (e.g. `kaptu capture`) immediately freezes the current screen frame and displays a unified floating HUD bar plus interactive selection surface:
     - **Capture Area**: Drag-to-select with live dimension badge, crosshair guides, pixel magnifier loupe, and HEX color picker readout.
     - **Capture Window**: Hover-to-highlight window auto-snapping via `WindowLocator`; click once to capture the window; `Space` toggles between Area and Window modes.
     - **Capture Fullscreen**: One-click active display or full desktop capture.
     - **Capture Text (OCR)**: Uses the same selection overlay, extracts text via `OcrBackend`, copies directly to clipboard, and shows a compact toast confirmation.
     - **Precision & Ergonomics**: Resize selection via edges/corners, drag selection to reposition, arrow keys for `1px` nudging (`Shift + Arrow` for `10px`), `Esc` to cancel, remember/repeat last capture area, and optional capture delay timer (e.g. 3s / 5s).

2. **Quick Access Floating Overlay**
   - After capture, slide in a frameless preview card in the bottom-left corner (configurable corner) without forcefully interrupting the user's workflow; supports stacked queue of multiple recent captures.
   - One-click actions on each card:
     - **Copy** to clipboard
     - **Save** to default output directory (or Save As)
     - **Annotate** (open full Annotation & Background editor)
     - **Pin** (float screenshot on top of desktop)
     - **Close** (plus optional auto-dismiss timer)

3. **Vector Annotation Editor**
   - All annotations live in a **structured, editable vector scene model** (select, move, resize handles, live property edits, delete, unlimited `Undo / Redo`).
   - Core toolset:
     - **Arrow**, **Line**, **Rectangle**, **Ellipse**
     - **Step Counter / Numbered Badge** (auto-increments `1, 2, 3...`, configurable start number & color)
     - **Text** (configurable size, color, optional pill background/stroke for legibility on any image)
     - **Highlighter** & **Freehand Pen**
     - **Redaction / Privacy**: **Pixelate (Mosaic)** and **Gaussian Blur** (fast interactive preview in Canvas 2D; authoritative pixel-exact rendering in Rust on export)
     - **Crop**

4. **Background Beautifier (Wallpaper / Padding Tool)**
   - Turn raw screenshots into share-ready compositions with one click:
     - Original curated gradient presets, solid colors, and custom backgrounds (extensible).
     - Controls: **Padding**, **Inset**, **Corner Radius**, **Drop Shadow**, **Aspect Ratio** (`Auto`, `16:9`, `4:3`, `1:1`, `3:2`), and alignment.
     - Frontend preview and Rust exporter share the exact same `BackgroundSpec` / `ExportSpec` DTO so exports match preview pixel-for-pixel across all three OSes.

5. **Pin to Screen**
   - Float any captured screenshot or clipboard image as an always-on-top, frameless window.
   - Supports drag to move, scroll wheel to smoothly scale, opacity adjustment, and double-click / shortcut to copy or close.

6. **Capture Text (OCR)**
   - Area capture routed to `OcrBackend`, writing recognized UTF-8 text to clipboard with concise feedback (character count or clear error message).

7. **Local Capture History & Declarative Config**
   - Lightweight local history for revisiting, re-copying, or re-editing recent captures.
   - Single human-editable `config.toml` storing output path, filename template, default background preset, default annotation styles, key bindings, and UI preferences (dotfiles-friendly).

### 2.2 Out of Scope (Deferred Until Static Core Is Complete)

Do **not** implement these prematurely:
- Screen recording / GIF recording / webcam overlay
- Scrolling capture
- Cloud upload / hosted sharing links / user accounts
- Plugin marketplace or scripting engine

---

## 3. Tech Stack & Frontend Selection

### 3.1 Stack Summary
- **Shell & IPC**: Tauri 2.0
- **Core Engine & Image Pipeline**: Rust (`tiny-skia` + `image` for deterministic cross-platform rendering/export)
- **Frontend UI Framework**: **Svelte 5 (Runes) + TypeScript + Vite + Tailwind CSS v4**
- **Canvas Engine**: Pure TypeScript **Canvas 2D** module (`src/engine/`), decoupled from UI framework components
- **Icons & Typography**: `@lucide/svelte` (inline SVG icons) + bundled **Inter** & **JetBrains Mono** (with system CJK sans-serif fallback)
- **Package Manager**: `bun` (standard `package.json` scripts so `npm` also remains compatible)

### 3.2 Why Svelte 5 + Tailwind CSS v4 + Pure-TS Canvas 2D
- **Performance (Multi-Window Tauri Budget)**: Kaptu runs multiple lightweight WebViews (Overlay, Quick Access, Editor, Pin, Settings). Svelte 5 compiles away the Virtual DOM into minimal direct DOM mutations, yielding tiny bundles, minimal per-window RAM, sub-100ms overlay startup on WebKitGTK/WKWebView/WebView2, and zero GC jank during high-frequency pointer/slider updates.
- **Aesthetics & Motion**: Tailwind CSS v4 + centralized CSS Design Tokens + Svelte's built-in spring/easing transitions (`svelte/transition`, `svelte/motion`) make CleanShot X / Raycast / Linear-grade micro-interactions (Quick Access slide-in, HUD reveal, snapping highlights, smooth zoom) effortless without heavy animation frameworks. Use headless accessible primitives (e.g. `bits-ui`) only where complex popovers/selects/sliders benefit from them.
- **Cross-Platform Consistency**: Standard DOM + CSS + Canvas 2D behaves consistently across WebKitGTK (Linux), WKWebView (macOS), and WebView2 (Windows).

---

## 4. Architectural Hard Rules

### 4.1 Repository Layout

```text
kaptu/
├── AGENTS.md
├── README.md
├── Cargo.toml                  # Rust workspace root
├── package.json                # Frontend dependencies & scripts
├── crates/
│   ├── kaptu-core/             # 100% OS-agnostic: 5 traits, Action bus, DTOs, state machine, config.toml, history, Rust render/export engine (tiny-skia + image)
│   ├── kaptu-linux/            # Omarchy / Wayland / Hyprland: libwayshot, Hyprland IPC socket, gtk-layer-shell, wl-clipboard-rs, OCR
│   ├── kaptu-macos/            # macOS shim: ScreenCaptureKit, CGWindowList, NSPanel/Overlay, NSPasteboard, Vision OCR
│   └── kaptu-windows/          # Windows shim: Windows.Graphics.Capture, EnumWindows, Overlay, Clipboard, Windows.Media.Ocr
├── src-tauri/                  # Tauri 2.0 host: window lifecycle, single-instance CLI IPC, kaptu:// protocol, commands, tray, platform wiring
└── src/                        # 100% shared cross-platform Svelte 5 frontend
    ├── styles/                 # CSS Design Tokens (colors, radii, shadows, typography)
    ├── engine/                 # Pure TypeScript Canvas 2D selection, magnifier, vector annotation & undo/redo engine
    ├── windows/                # Window entrypoints: overlay / quick-access / editor / pin / settings
    ├── components/             # Shared frameless UI primitives & HUD components
    └── lib/                    # Tauri IPC wrappers & platform modifier keycap formatter (⌘ vs Ctrl only)
```

### 4.2 Five Minimal Rust Traits (Strict OS Isolation)

All OS-specific logic must sit behind exactly 5 traits defined in `kaptu-core`. **Never leak `if (isLinux)` or `#[cfg(target_os = ...)]` business logic into `kaptu-core` business rules, the renderer, or the frontend**:

1. `CaptureBackend`: Capture raw RGBA frame buffer and normalized display geometry for a specific monitor or full desktop.
2. `WindowLocator`: Return normalized visible window rectangles (`id`, `title`, `app_id`, logical rect, z-order) for hover auto-snapping.
3. `OverlaySurface`: Configure full-screen top-most overlay placement (`gtk-layer-shell` `Layer::Overlay` on Linux; transparent always-on-top frameless window on macOS/Windows).
4. `ClipboardBackend`: Read/write PNG/RGBA images and UTF-8 text to the system clipboard.
5. `OcrBackend`: Extract text from a cropped RGBA image (Vision on macOS, `Windows.Media.Ocr` on Windows, Tesseract or ONNX RapidOCR on Linux).

### 4.3 Unified Action Bus

Every trigger path must converge into a single `kaptu_core::Action` enum:

```rust
pub enum Action {
    CaptureAllInOne,
    CaptureArea,
    CaptureWindow,
    CaptureFullscreen,
    CaptureOcr,
    RepeatLastCapture,
    PinClipboard,
    OpenHistory,
    OpenSettings,
}
```

- **Omarchy / Linux**: Do **not** use a global hotkey plugin. Hyprland `bind` invokes single-instance CLI commands (`kaptu capture`, `kaptu ocr`, `kaptu pin`), which forward the corresponding `Action` via local IPC to the resident daemon.
- **macOS / Windows**: Global shortcut callbacks dispatch the exact same `Action` variants into the same internal bus.
- **Tray menu / CLI automation / internal shortcuts**: All dispatch through the same `Action` bus.

### 4.4 Coordinate, Transfer & Rendering Pipeline Rules

1. **Normalized Coordinates**: Rust always packages multi-monitor logical origin, physical pixel size, and `scale_factor` into a canonical DTO (`DisplayFrameMeta`, `NormalizedRect`). The frontend operates strictly in logical coordinates with zero OS-specific DPI hacks.
2. **Zero Base64 Frame Transfer**: Never pass Base64-encoded screenshots through Tauri JSON IPC. Register a custom **`kaptu://`** protocol (e.g. `kaptu://frame/{session_id}`) so `<canvas>` / `<img>` fetches raw/encoded frames directly from Rust memory.
3. **Canvas 2D Only on Frontend**: Never rely on WebGL/WebGPU (avoids WebKitGTK driver/compositor bugs). Selection, magnifier, and vector annotation interaction must use Canvas 2D.
4. **Deterministic Rust Export**: Gaussian blur, pixelate/mosaic, gradient backgrounds, rounded corners, drop shadows, vector flattening, and PNG/JPEG encoding must execute in Rust (`tiny-skia` + `image`). Frontend sends lightweight scene JSON (`AnnotationScene` + `BackgroundSpec`) to Rust so exported pixels are identical across Linux, macOS, and Windows.

### 4.5 Self-Drawn ("De-Native") UI Design System

- **Frameless Everywhere**: Set `decorations: false` on every window. Draw custom minimal headers, drag handles (`data-tauri-drag-region`), and floating toolbars in the frontend.
- **No Native Blur / Vibrancy Dependency**: Avoid relying on Windows Mica/Acrylic, macOS Vibrancy, or Hyprland Blur (prone to WebKitGTK artifacts/black edges). Use a consistent **semi-transparent solid surface + `1px` subtle highlight border + crisp soft shadow** driven by CSS Design Tokens (e.g. dark surface `#161618E6` with `1px solid rgba(255, 255, 255, 0.1)`).
- **Consistent Icons & Typography**: Use `@lucide/svelte` everywhere; never mix SF Symbols or Segoe Fluent Icons. Enforce `font-variant-numeric: tabular-nums` on dimension pills, coordinates, and HEX readouts.
- **Single Allowed UI Platform Shim**: Formatting modifier keycaps (`⌘` on macOS vs `Ctrl` on Linux/Windows) in `src/lib/`.

---

## 5. Omarchy / Linux First-Class Requirements

Primary local development and testing runs on **Omarchy (Arch Linux + Hyprland / Wayland)**:

- **Frame Capture**: Use `libwayshot` (`zwlr_screencopy_v1`) for prompt-free, low-latency frame capture.
- **Window Snapping**: Query the Hyprland IPC socket (`HYPRLAND_INSTANCE_SIGNATURE` -> `j/clients`, `j/monitors`, `j/activeworkspace`) for accurate active-workspace window geometry and stacking order.
- **Overlay Surface**: Use `gtk-layer-shell` with `Layer::Overlay`, anchored to all 4 edges with exclusive keyboard interactivity, preventing Hyprland tiling rules from interfering with the overlay.
- **Clipboard**: Use `wl-clipboard-rs` for `image/png` and `text/plain;charset=utf-8` (the resident background daemon naturally keeps Wayland clipboard ownership alive).
- **Single-Instance CLI**: Invoking `kaptu capture` (or other subcommands) immediately signals the running resident instance over local IPC (or boots the daemon if not yet running and executes the action).
- **Packaging**: Distribute on Arch/Omarchy via AUR `PKGBUILD` (not AppImage).

---

## 6. Legal, Branding & License Red Lines

1. **Originality**: Brand (`Kaptu`), source code, icons, gradient/wallpaper presets, and UI layouts must be 100% original. Inspiration from proven UX workflows is fine; copying proprietary assets or layouts verbatim is strictly prohibited.
2. **License Restrictions**:
   - **No AGPL dependencies** (e.g. `gifski`).
   - **No statically linked GPL dependencies** (e.g. default GPL builds of `FFmpeg`).
   - Prefer permissive licenses (**MIT / Apache-2.0 / BSD-2/3-Clause / MPL-2.0 / ISC**) and native OS APIs.
   - Verify license compatibility before adding any new crate or npm package.

---

## 7. Phased Implementation Roadmap

Build incrementally; every milestone must compile cleanly and be verifiable end-to-end:

### Milestone 0 — Workspace Skeleton & Contracts ✅
- Initialize Git repository, Cargo workspace (`kaptu-core`, `kaptu-linux`, `kaptu-macos`, `kaptu-windows`, `src-tauri`), and Svelte 5 + TypeScript + Vite + Tailwind CSS v4 frontend.
- Implement the 5 traits, `Action` enum, capture/window/annotation/background DTOs, and `config.toml` loader/saver in `kaptu-core`.

### Milestone 1 — Omarchy Fast Capture Loop (MVP) ✅
- Implement `kaptu-linux` backends: `CaptureBackend` (`libwayshot`), `WindowLocator` (Hyprland IPC), `OverlaySurface` (`gtk-layer-shell`), `ClipboardBackend` (`wl-clipboard-rs`).
- Wire Tauri 2.0 resident daemon + single-instance CLI (`kaptu capture`) + pre-warmed transparent overlay window + `kaptu://frame/{id}` zero-copy protocol.

### Milestone 2 — All-in-One Overlay UX, 3×3 Capture Gallery & Quick Access ✅
- Complete interactive overlay: live transparent mode + optional freeze (`F`), window hover snapping, crosshairs, explicit Color Picker (`C`), 8-way selection resize/move, keyboard nudging, repeat last area, fullscreen capture, delay timer, and selection-following dual-pill HUD.
- Implement compact hover-reveal **Quick Access** corner card and centered **3×3 Capture Gallery** (`kaptu history`) with multi-select, zoomable lightbox preview, Pack ZIP, Stitch Collage, and Multi-Edit.

### Milestone 3 — Vector Annotation Editor, Background Beautifier & Rust Exporter ✅
- Build pure-TS Canvas 2D vector engine (`src/engine/`) with selection, transforms, styling inspector, direct on-image resizable text, tapered arrows, and undo/redo.
- Build Background Beautifier panel (10 original presets, padding, inset, corner radius, shadow, aspect ratio).
- Implement unified Rust rendering/export pipeline (`tiny-skia` + `fontdue` + `image`) in `kaptu-core` matching Canvas 2D preview.
- Complete macOS (`xcap` + `arboard` + `objc2-app-kit` `NSWindow`) & Windows (`xcap` + `arboard`) backends, AUR `PKGBUILD`, and multi-platform GitHub Actions release pipeline.

### Milestone 4 — Scrolling Capture ✅
- Implemented OS-agnostic pure-Rust incremental vertical stitching engine (`kaptu-core::scroll`) resilient to sticky headers/footers.
- Added click-through hollow border overlay (`scroll-frame`) + floating live `W × H` / `Done` / `Cancel` control bar, wired directly into Quick Access, 3×3 Gallery, and Annotation Editor.

### Milestone 5 — Screen Recording & Keystroke / Mouse Click Visualization HUD ✅
- Added `InputMonitor` trait (macOS `CGEventTap`, Windows Win32 `GetAsyncKeyState`/`GetCursorPos`, Linux `evdev` + Hyprland `cursorpos`) driving a self-drawn click-through Keystroke Pill + Mouse Click Ripple overlay (`InputHudView.svelte`).
- Added license-compliant screen recording (`record_flow.rs`): built-in MIT animated GIF encoder (`GifStreamWriter` via `gif` crate) + external hardware MP4/MOV recorders (`wl-screenrec` / `wf-recorder` / external `ffmpeg` VideoToolbox/x264 / macOS native `screencapture -v`), with live recording timer & HUD toggles.

### Milestone 6 — Capture Text (OCR), Pin Polish & Native Global Hotkeys
- Implement `OcrBackend` (macOS Vision, Windows `Windows.Media.Ocr`, Linux Tesseract / ONNX RapidOCR) and wire `Capture Text` end-to-end.
- Upgrade frameless **Pin** windows with scroll-zoom, opacity adjustment, and clipboard pinning (`kaptu pin`).
- Add built-in global hotkeys for macOS and Windows.

---

## 8. Agent Workflow & Verification Standards

- **Contract First**: When adding cross-boundary features, update Rust DTOs in `kaptu-core` first, then mirror exact TypeScript types in `src/lib/`.
- **Mandatory Checks** before reporting work complete (as applicable to changed files):
  - Rust: `cargo fmt --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`
  - Frontend: `bun run check` (`svelte-check` / `tsc --noEmit`) and `bun run build`
- **Unit Test Priorities**:
  - `kaptu-core`: coordinate normalization, multi-monitor crop math, `config.toml` defaults/round-trip, and Rust render/export pipeline tests against in-memory RGBA buffers.
  - `kaptu-linux`: fixture-based tests for Hyprland JSON parsing (do not require a live desktop session to run unit tests).
- **Performance & Memory Discipline**:
  - Target **< 100ms** from CLI trigger to interactive frozen overlay.
  - Release large raw RGBA frame buffers promptly once an overlay session closes or completes to keep resident memory low.
- **Decision Escalation**: Before making irreversible choices on ambiguous trade-offs (e.g. Linux OCR engine Tesseract vs ONNX RapidOCR, or Hyprland compositor workarounds), present concise options and confirm with the user.
- **Keep `AGENTS.md` Current**: Update this file whenever workspace layout, commands, or completed milestones change.
