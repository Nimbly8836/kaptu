**Kaptu** 的核心定位可以收敛为一句话：**一套以 Tauri 2.0 为壳、Rust 为核心引擎、Web 为统一画布的轻量化全平台截图工具，通过“薄系统适配层 + 厚共享内核 + 全自绘无边框 UI”，将 macOS、Windows 与 Omarchy (Hyprland/Wayland) 的开发和界面差异压缩到最低。**

---

## 全平台下载与安装

所有平台的预编译安装包均随每个 Release 自动构建并发布至 **[GitHub Releases](https://github.com/Nimbly8836/kaptu/releases/latest)**：

| 平台 | 安装包 / 安装方式 | 架构支持 |
| --- | --- | --- |
| **macOS** | `.dmg`（拖拽 `Kaptu.app` 至 `Applications`） | Apple Silicon (`aarch64`) · Intel (`x86_64`) |
| **Windows** | `.msi` / `.exe` (NSIS) 安装程序 | `x86_64` |
| **Omarchy / Arch Linux** | 预编译 `.pkg.tar.zst`（`pacman -U`）或 `scripts/omarchy.sh` | `x86_64` · `aarch64` (Asahi ARM) |
| **Debian / Ubuntu / Fedora** | `.deb` · `.rpm` | `x86_64` |

> macOS / Windows 也可直接运行 `kaptu update` 快速打开最新 Releases 页面；macOS 首次启动如遇未公证提示，可在「系统设置 → 隐私与安全性」中点击允许并授予「屏幕录制 / 辅助功能」权限。

---

## 快速安装（Omarchy / Arch Linux）

Kaptu 无需等待 AUR 即可通过 **GitHub Releases 预编译 `.pkg.tar.zst`** 或一键脚本 [`scripts/omarchy.sh`](scripts/omarchy.sh) 安装，完整支持 `x86_64` 与 `aarch64`（如 Apple Silicon Asahi / Omarchy ARM），并由 `pacman` 原生纳管。

### 方式一：预编译包直装（免编译，pacman 原生纳管）

```bash
# 安装 / 升级预编译 Arch 包（自动适配 x86_64 与 aarch64）
sudo pacman -U "https://github.com/Nimbly8836/kaptu/releases/latest/download/kaptu-$(uname -m).pkg.tar.zst"
```

### 方式二：一键全自动安装（本体 + Omarchy 顶栏插件 + 自启 + 守护进程）

```bash
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash
```

> 默认优先安装 GitHub Releases 预编译 `.pkg.tar.zst`（秒装免编译）；若当前架构尚无预编译资产，则自动回退到从 `main` 分支源码构建（需 `cargo` 与 `bun`）。
> 若在本地仓库内执行，可直接运行 `./scripts/omarchy.sh install`。

### 一键升级

```bash
kaptu update             # 优先拉取最新预编译包，无预编译包时回退源码构建
kaptu update --source    # 强制拉取最新 main 分支源码编译升级
kaptu update --prebuilt  # 仅使用 GitHub Releases 预编译包升级
```

### 一键卸载

```bash
# 标准卸载（停止后台、移除顶栏插件与自启、卸载 pacman 包，保留 ~/.config/kaptu 与历史截图）
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall

# 彻底卸载（同时清除 ~/.config/kaptu 与 ~/.local/share/kaptu 全部配置和截图历史）
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall --purge
```

### Omarchy 顶栏伴生插件（`io.github.nimbly8836.kaptu`）

- **独立插件仓库**：支持通过 `omarchy plugin add https://github.com/Nimbly8836/omarchy-kaptu --enable` 独立安装（遵循 `plugins.omarchy.org` 规范，零远程脚本执行）。
- **功能**：左键直接截图，右键展开菜单（全功能截图 / 滚动长截图 / 屏幕录制 / OCR / 3×3 画廊 / 贴图 / 设置），中键直接打开 3×3 历史画廊。
- **缺失检测与安装引导**：若仅安装了插件而尚未安装 `kaptu` 本体，顶栏图标会自动暗显并在点击时弹出引导面板，支持**一键复制 `pacman -U` 安装命令、打开 GitHub Releases 页面、重新检测**。
- **可选 OCR 中文语言包**：`omarchy pkg add tesseract tesseract-data-eng tesseract-data-chi_sim`

---

## 一、前期讨论核心结论复盘

| 维度 | 核心决策与关键结论 |
| --- | --- |
| **技术栈** | **Tauri 2.0（Rust + Web）**。兼顾极小包体、低后台内存、原生系统 API 调用能力与现代标注 UI 开发效率。 |
| **核心能力** | 后台常驻进程 + 预热透明选区窗（防白屏闪烁）+ 矢量标注（箭头/序号/马赛克）+ 渐变圆角美化套壳 + 贴图（Pin）+ 系统原生 OCR + 后续扩展录屏/GIF/长截图。 |
| **Omarchy / Linux 专项** | 放弃全局快捷键插件，改用**单实例 CLI 唤起**对接 Hyprland `bind`；用 **`gtk-layer-shell`（`Layer::Overlay`）** 接管全屏选区；用 **`libwayshot` + Hyprland Socket** 实现免弹窗抓帧与悬停识窗；用 **`wl-clipboard-rs`** 写入剪贴板；通过 **AUR `PKGBUILD**` 分发而非 AppImage。 |
| **合规与风险红线** | 功能思路和交互范式可放心对标，但**品牌名（Kaptu）、源码、图标壁纸、UI 布局必须原创**；避开 AGPL（如 `gifski`）与 GPL 静态链接（如默认 `FFmpeg`），录屏编码与 OCR 优先调用系统原生能力。 |

---

## 二、开发层统一：90% 共享内核 + 10% 薄平台垫片

要在三端维持极低的维护成本，关键不是“写一堆 `if (isLinux)`”，而是把平台差异锁死在极窄的边界内，其余逻辑三端 100% 共享。

### 1. 用 5 个极简 Rust Trait 隔离全部系统差异

在 `kaptu-core` 中定义 5 个最小接口，每个平台（`kaptu-linux` / `kaptu-macos` / `kaptu-windows`）只负责填这 5 个空，禁止将平台逻辑泄露到业务层或前端：

* `CaptureBackend`：抓取指定显示器或全屏原始像素帧（RGBA Buffer）。
* `WindowLocator`：返回当前可见窗口的归一化矩形列表（用于鼠标悬停自动吸附）。
* `OverlaySurface`：控制选区窗如何置顶全屏铺开（Linux 走 `gtk-layer-shell`，macOS/Windows 走透明置顶无边框窗）。
* `ClipboardBackend`：写入图片/文字到系统剪贴板。
* `OcrBackend`：调用原生 OCR（Vision / Windows.Media.Ocr / Tesseract 或统一 ONNX RapidOCR）。

### 2. 统一指令总线（CLI / IPC 驱动一切）

不要为 Windows/macOS 写一套热键回调逻辑，又为 Hyprland 写另一套 CLI 逻辑。

* **所有触发入口全部收口为同一套 `Action` 枚举**（如 `Action::CaptureRegion`、`Action::CaptureOcr`、`Action::PinClipboard`）。
* 在 Omarchy 上，Hyprland 执行 `kaptu capture`，通过单实例 IPC 发送 `Action::CaptureRegion`。
* 在 macOS / Windows 上，全局快捷键监听触发后，直接向同一条内部总线下发 `Action::CaptureRegion`。后续扩展托盘菜单、命令行脚本甚至第三方自动化调用，全平台行为完全一致。

### 3. 统一坐标与图像流水线（规避 WebView 渲染分裂）

macOS（WKWebView）、Windows（WebView2）和 Linux（WebKitGTK）在 WebGL、CSS 滤镜和混合 DPI 下的表现差异极大。

* **坐标归一化**：Rust 抓帧时将多显示器的逻辑坐标、物理像素尺寸和缩放因子统一封装成标准 DTO 下发，前端永远只按统一坐标系画选区，不写任何平台 DPI 补丁。
* **渲染分工**：前端只用 **Canvas 2D** 做交互选区与矢量标注编辑（避开 WebKitGTK 的 WebGL 坑）；**高斯模糊、马赛克、渐变背景套壳、圆角阴影合成与高分导出全部下沉到 Rust**（`tiny-skia` + `image`），确保三端导出图片像素级一致。
* **零 Base64 传输**：统一注册 Tauri 自定义协议（如 `kaptu://frame/current`），前端 `<canvas>` 或 `<img>` 直接拉取 Rust 内存中的原始帧数据。

### 4. 单一声明式配置（Dotfiles 友好）

全平台统一使用同一套配置文件格式（如 `config.toml`）保存主题、套壳预设、导出路径、标注默认样式和快捷键映射。三端配置可无损跨机同步，也契合 Linux / macOS 开发者的配置管理习惯。

---

## 三、界面层统一：去原生化自绘设计体系

如果追求“在 macOS 像原生 macOS、在 Windows 像 Fluent Design、在 Linux 像 GTK”，不仅开发量翻三倍，还极易显得割裂。参考 Raycast、Linear、Figma 的思路，**建立 Kaptu 自己的独立视觉语言**是全平台统一的最优解。

### 1. 全面无边框自绘（`decorations: false`）

所有窗口（选区工具栏、左下角快捷预览浮窗、标注编辑器、悬浮贴图、设置面板）全部关闭系统原生标题栏，由 Web 前端统一绘制极简顶部栏、拖拽区（`data-tauri-drag-region`）和悬浮工具条。这彻底消除了三端标题栏高度、阴影和窗口边框不统一的问题。

### 2. 放弃系统级毛玻璃，改用跨端一致的半透明质感

Windows Mica/Acrylic、macOS Vibrancy 和 Hyprland Blur 的底层机制完全不同，且在 WebKitGTK 上极易出现拖影或黑边。

* **统一替代方案**：使用高质感**半透明纯色底 + 1px 细腻微亮描边 + 轻阴影**（例如深色模式 `#161618E6` 配 `1px solid rgba(255,255,255,0.1)`），通过 CSS Design Tokens 统一管理颜色、圆角、字号和间距。三端视觉观感 99% 一致，且渲染性能极稳。

### 3. 统一字体与图标集

* 图标全部使用同一套内联 SVG 图标库（如 Lucide / Tabler），禁止混用 SF Symbols 或 Segoe Fluent Icons。
* 界面字体打包轻量现代无衬线 + 等宽字体（如 Inter + JetBrains Mono，中文回退系统无衬线），保证工具栏尺寸、像素标尺读数和标注文字在三端排版不跑偏。

---

## 四、统一与妥协的清晰边界

为了不陷入“强行统一导致体验变差”的陷阱，明确以下分工边界：

| 模块 | 策略 | 具体做法 |
| --- | --- | --- |
| **选区交互 / 标注器 / 套壳预览 / 设置页** | **100% 统一** | 同一套前端组件、CSS Token、Canvas 2D 引擎与 Rust 图像合成管线。 |
| **核心状态机 / 历史记录 / 配置文件** | **100% 统一** | 全部收敛在 `kaptu-core` 中，三端无分支代码。 |
| **快捷键显示与修饰键** | **极轻量适配** | 前端维护一层按键映射（macOS 显示 `⌘`，Win/Linux 显示 `Ctrl`），逻辑键位一致。 |
| **热键唤起与窗口置顶机制** | **必须原生** | macOS/Win 走插件热键与普通透明窗；Omarchy 走 CLI IPC 与 `gtk-layer-shell`。 |
| **抓屏、窗口坐标与 OCR 引擎** | **必须原生** | 藏在 Rust 5 个 Trait 后面，向上输出完全一致的数据结构。 |
| **分发安装包** | **原生生态** | macOS 走签名 `.dmg`，Windows 走 `.msi`，Arch/Omarchy 走 AUR `PKGBUILD`。 |

照这个边界推进，你在开发完核心功能后，90% 的日常迭代（加标注工具、调套壳模板、改 UI 细节、修导出算法）都是**改一次代码，三端同步生效且界面完全一致**。

