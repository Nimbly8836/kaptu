# Kaptu

轻量、高速、全平台统一的桌面截图、长截图、录屏、矢量标注、无泄露打码与 OCR 工具，支持 **Omarchy / Arch Linux (Hyprland/Wayland)**、**macOS** 与 **Windows**。

## 核心功能

- **全功能截图（All-in-One）**：区域框选、窗口悬停自动吸附、全屏截图、延迟定时截图、重复上次区域、取色器（HEX）与放大镜。
- **滚动长截图（Scrolling Capture）**：自动垂直拼接长页面，自动避开吸顶导航栏与底部悬浮条。
- **屏幕录制（Screen Recording）**：支持 MP4 / MOV（硬件编码）与内置 GIF 录制，可选键鼠可视化 HUD（按键胶囊 + 点击涟漪）。
- **矢量标注与不可逆打码**：箭头、线段、矩形、椭圆、自增序号、自由画笔、荧光笔、文字、裁剪，以及防 AI 还原的彻底打码。
- **背景美化套壳**：内置多套原创渐变预设，支持自定义内边距、圆角、阴影与画幅比例（`Auto` / `16:9` / `4:3` / `1:1` / `3:2`）。
- **文字识别（OCR）**：框选区域直接提取文字并复制到剪贴板（macOS Vision / Windows.Media.Ocr / Linux Tesseract）。
- **快捷浮窗 & 3×3 历史画廊**：截图后角落轻预览（支持自定义四角位置），3×3 画廊支持多选打包 ZIP、拼图、多图联编与一键贴图（Pin）。

---

## 安装指南

所有平台的预编译安装包均发布于 **[GitHub Releases](https://github.com/Nimbly8836/kaptu/releases/latest)**：

| 平台 | 安装方式 / 安装包 | 支持架构 |
| --- | --- | --- |
| **Omarchy / Arch Linux** | 预编译 `.pkg.tar.zst`（`pacman -U`）或一键脚本 | `x86_64` · `aarch64` (Asahi ARM) |
| **macOS** | 下载 `.dmg`，将 `Kaptu.app` 拖入 `Applications` | Apple Silicon (`aarch64`) · Intel (`x86_64`) |
| **Windows** | 下载 `.msi` 或 `.exe` (NSIS) 安装程序 | `x86_64` · `ARM64 (aarch64)` |
| **Debian / Ubuntu / Fedora** | 下载 `.deb` 或 `.rpm` 安装包 | `x86_64` |

### Omarchy / Arch Linux

#### 方式一：预编译包直装（推荐，免编译，pacman 原生纳管）

```bash
sudo pacman -U "https://github.com/Nimbly8836/kaptu/releases/latest/download/kaptu-$(uname -m).pkg.tar.zst"
```

#### 方式二：一键全自动安装（本体 + Omarchy 顶栏插件 + Hyprland 自启 + 守护进程）

```bash
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash
```

> 默认优先安装 GitHub Releases 预编译 `.pkg.tar.zst`；若当前架构尚无预编译资产，则自动回退到从 `main` 源码构建。本地仓库内可直接运行 `./scripts/omarchy.sh install`。

#### 安装 Omarchy 顶栏插件（可选，独立安装）

```bash
omarchy plugin add https://github.com/Nimbly8836/omarchy-kaptu --enable
```

- **左键**：直接启动全功能截图
- **右键**：展开菜单（全功能截图 / 滚动长截图 / 录屏 / OCR / 3×3 画廊 / 贴图 / 设置）
- **中键**：打开 / 关闭 3×3 历史画廊

#### 运行依赖与功能依赖清单（Omarchy / Arch Linux）

| 分类 | 软件包 | 用途与说明 |
| --- | --- | --- |
| **必装运行依赖**（`pacman -U` / 一键脚本自动安装，仅 2 个） | `webkit2gtk-4.1` `gtk-layer-shell` | WebView UI 与 Wayland `layer-shell` 置顶选区浮层（`gtk3` 由其自动带入） |
| **画廊内嵌 MP4 播放**（推荐） | `gst-plugins-good` `gst-libav` | `gst-plugins-good` 提供 `autoaudiosink` / `qtdemux`（MP4 解复用与音频输出），`gst-libav` 提供 H.264/AAC 解码。未安装时画廊会自动安全降级为封面预览 +「调用系统播放器打开」 |
| **MP4 录屏与混音**（按需安装，不装也支持内置 GIF 录制） | `gpu-screen-recorder`（x86_64 优先，60fps 零拷贝硬件录制）<br>`wf-recorder`（ARM / Apple Silicon 推荐，同时作通用回退）<br>`wl-screenrec`（可选轻量硬件录制）<br>`ffmpeg`（可选：双声道系统音+麦克风混音及兜底编码） | Kaptu 会按设备能力自动探测并依次回退（`gpu-screen-recorder` → `wf-recorder` → `wl-screenrec` → `ffmpeg`） |
| **离线 OCR 文字识别**（可选） | `tesseract` `tesseract-data-eng` `tesseract-data-chi_sim` | 框选直接识别中英文并复制，亦可在画廊/标注器使用 Live Text（也可在设置中改用自定义 HTTP OCR API） |
| **源码编译依赖**（仅 `--source` 时需要） | `cargo` `bun` `pkgconf` `git` | 仅从源码构建时使用；预编译 `.pkg.tar.zst` 无需安装 |

```bash
# 1. 画廊内嵌 MP4 视频播放（必须用 -Syu 与本机 gstreamer / gst-plugins-*-libs 同步升级，避免 Arch 部分升级报错）
sudo pacman -Syu gst-plugins-good gst-libav

# 2. MP4 硬件录屏与混音（x86_64 推荐装 gpu-screen-recorder；ARM / Apple Silicon 推荐装 wf-recorder + ffmpeg）
omarchy pkg add gpu-screen-recorder wf-recorder ffmpeg

# 3. 中英文离线 OCR 文字识别
omarchy pkg add tesseract tesseract-data-eng tesseract-data-chi_sim

# 4. 录屏键鼠可视化 HUD（可选：赋予读取 /dev/input 权限，重新登录后生效）
sudo usermod -aG input "$USER"
```

### macOS

1. 前往 [GitHub Releases](https://github.com/Nimbly8836/kaptu/releases/latest) 下载对应架构的 `.dmg`（Apple Silicon 选 `aarch64`，Intel 选 `x64`）。
2. 将 `Kaptu.app` 拖入「应用程序（Applications）」。
3. **首次启动（Apple Silicon 必看）**：由于安装包尚未经 Apple 付费公证，Safari 下载后若弹窗提示 `“Kaptu” is damaged and can't be opened`（文件并未损坏），请点击 **Cancel**，然后在终端执行以下命令清除下载隔离标记即可正常打开：
   ```bash
   xattr -cr /Applications/Kaptu.app
   ```
   （如仍提示签名异常，补执行 `codesign --force --deep --sign - /Applications/Kaptu.app`。）
4. 打开 Kaptu 后，可在设置页顶部的 **macOS Permissions** 面板一键授予以下权限（授权后如系统提示请重启 Kaptu 生效）：
   - **Screen Recording（屏幕录制）**：截图、长截图与录屏必需。
   - **Input Monitoring（输入监控）**：录屏键鼠可视化 HUD（按键胶囊与点击涟漪）必需。
   - **Accessibility（辅助功能）**：全局快捷键与输入监听回退推荐开启。
5. 内置默认全局快捷键开箱即用（`⌥⇧S` 全功能截图、`⌥⇧H` 3×3 画廊），可在 **Settings → Shortcuts & CLI** 点击任意槽位直接录制修改或追加更多快捷键。
6. **依赖说明**：截图、标注、画廊内嵌视频播放与 Vision OCR 均调用系统原生能力，零额外依赖；如需支持暂停/继续的 MP4 录屏，可选安装 `brew install ffmpeg`（未安装时支持系统 `screencapture` 及内置 GIF 录制）。

### Windows

1. 前往 [GitHub Releases](https://github.com/Nimbly8836/kaptu/releases/latest) 下载对应架构（`x64` 或 `arm64`）的 `.msi` / `.exe` 安装包并运行。
2. 内置默认全局快捷键开箱即用（`Alt+Shift+S` 全功能截图、`Alt+Shift+H` 3×3 画廊），可在 **Settings → Shortcuts & CLI** 随时录制自定义、追加其他功能或暂停。
3. **依赖说明**：截图、画廊内嵌 MP4 播放及 `Windows.Media.Ocr` 均使用系统内置 WebView2 与 WinRT 能力（如需中文 OCR，可在 Windows「语言设置」中添加简体中文语言包）；如需 MP4 录屏，可选安装 `winget install Gyan.FFmpeg`（未安装时支持内置 GIF 录制）。

---

## 使用说明

### 常用 CLI 命令

```bash
kaptu capture      # 打开全功能截图选区（最常用）
kaptu area         # 区域截图
kaptu window       # 窗口悬停截图
kaptu fullscreen   # 全屏截图
kaptu scroll       # 滚动长截图
kaptu record       # 屏幕录制（MP4 / GIF + 可选键鼠 HUD）
kaptu ocr          # 框选提取文字到剪贴板
kaptu repeat       # 重复上次截图区域
kaptu pin          # 将剪贴板图片置顶贴图到桌面
kaptu history      # 打开 / 关闭 3×3 历史画廊
kaptu settings     # 打开偏好设置
kaptu daemon       # 启动常驻后台守护进程（秒开选区）
kaptu update       # 一键升级 Kaptu
kaptu --version    # 查看当前版本
```

### Hyprland / Omarchy 快捷键与自启配置

在 `~/.config/hypr/autostart.lua` 中添加常驻后台（使用 `scripts/omarchy.sh` 时会自动配置）：

```lua
o.launch_on_start("kaptu daemon")
```

在 `~/.config/hypr/bindings.lua` 中按需绑定快捷键（也可在 Kaptu 设置页 → `CLI & Shortcuts` 一键复制）：

```lua
o.bind("ALT + SHIFT + S", "Kaptu Capture", "kaptu capture")
o.bind("ALT + SHIFT + H", "Kaptu Gallery", "kaptu history")

-- 其余功能按需取消注释：
-- o.bind("ALT + SHIFT + O", "Kaptu OCR", "kaptu ocr")
-- o.bind("ALT + SHIFT + R", "Kaptu Record", "kaptu record")
-- o.bind("ALT + SHIFT + P", "Kaptu Pin", "kaptu pin")
```

### 截图选区快捷键

| 按键 | 功能 |
| --- | --- |
| `拖拽` / `边缘控点` | 创建、移动或 8 方向微调选区 |
| `方向键` / `Shift + 方向键` | `1px` / `10px` 精确微调选区 |
| `Space` | 在区域模式与窗口吸附模式间切换 |
| `F` | 冻结 / 解冻当前画面 |
| `C` | 取色器模式（复制 HEX 色值） |
| `Enter` | 确认截图并复制 |
| `Esc` | 取消退出 |

### 配置文件与数据目录

- **配置文件**：`~/.config/kaptu/config.toml`（macOS / Windows 为系统标准配置目录，支持环境变量 `KAPTU_CONFIG` 覆盖）
- **历史记录目录**：`~/.local/share/kaptu/`（可在设置中修改保存路径与保留上限）

---

## 升级与卸载

### 升级

```bash
# Omarchy / Arch Linux（默认优先拉取最新预编译 .pkg.tar.zst）
kaptu update

# 强制从最新 main 源码构建升级
kaptu update --source

# macOS / Windows（自动打开最新 Releases 下载页）
kaptu update
```

### 卸载（Omarchy / Arch Linux）

```bash
# 标准卸载（停止后台、移除顶栏插件与自启、卸载 pacman 包，保留配置与截图历史）
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall

# 彻底卸载（同时清除 ~/.config/kaptu 与 ~/.local/share/kaptu）
curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall --purge
```

---

## 许可证

本项目采用 **MIT OR Apache-2.0** 双许可协议，Omarchy 顶栏插件采用 **MIT** 许可协议。
