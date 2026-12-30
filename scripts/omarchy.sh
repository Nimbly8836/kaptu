#!/usr/bin/env bash
# Kaptu Omarchy / Arch Linux lifecycle script (install, upgrade, uninstall)
#
# Quick usage:
#   Install:   curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash
#   Upgrade:   kaptu update
#   Uninstall: curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall
#   Purge all: curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall --purge

set -euo pipefail

REPO_URL="https://github.com/Nimbly8836/kaptu.git"
RELEASE_BASE_URL="https://github.com/Nimbly8836/kaptu/releases/latest/download"
CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/kaptu-build"
SRC_CACHE="$CACHE_DIR/src"
PKG_CACHE="$CACHE_DIR/pkg"
PLUGIN_ID="io.github.nimbly8836.kaptu"
LEGACY_PLUGIN_ID="kaptu.capture"
PLUGIN_USER_DIR="$HOME/.config/omarchy/plugins/$PLUGIN_ID"
LEGACY_PLUGIN_USER_DIR="$HOME/.config/omarchy/plugins/$LEGACY_PLUGIN_ID"
PLUGIN_SYS_DIR="/usr/share/kaptu/omarchy-plugin/$PLUGIN_ID"
SHELL_JSON="$HOME/.config/omarchy/shell.json"
AUTOSTART_LUA="$HOME/.config/hypr/autostart.lua"
BINDINGS_LUA="$HOME/.config/hypr/bindings.lua"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/kaptu"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/kaptu"

ACTION="install"
INSTALL_MODE="auto" # auto | prebuilt | source | aur
PURGE=0
SETUP_AUTOSTART=1
SETUP_BAR=1

# Ensure user-level toolchains (rustup, mise/bun) are discoverable in non-login shells.
for p in "$HOME/.cargo/bin" "$HOME/.local/share/mise/shims" "$HOME/.bun/bin" "$HOME/.local/bin"; do
  if [[ -d "$p" && ":$PATH:" != *":$p:"* ]]; then
    export PATH="$p:$PATH"
  fi
done

info()  { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
ok()    { printf '\033[1;32m==>\033[0m %s\n' "$*"; }
warn()  { printf '\033[1;33m==>\033[0m %s\n' "$*"; }
error() { printf '\033[1;31mERROR:\033[0m %s\n' "$*" >&2; }

usage() {
  cat <<'EOF'
Kaptu Omarchy / Arch Linux installer & manager

Usage:
  omarchy.sh [install|upgrade|uninstall] [options]

Commands:
  install       Install Kaptu + Omarchy bar plugin + autostart (default)
  upgrade       Upgrade Kaptu, sync bar plugin & restart daemon
  uninstall     Stop daemon, remove bar plugin, autostart entry & pacman package

Options:
  --prebuilt      Install or upgrade prebuilt .pkg.tar.zst from GitHub Releases (fast, no compile)
  --source        Build and install from latest main source via makepkg
  --aur           Install or upgrade from AUR (once published: omarchy pkg aur add kaptu)
  --purge         (uninstall) Also delete ~/.config/kaptu and ~/.local/share/kaptu
  --no-autostart  Do not modify ~/.config/hypr/autostart.lua
  --no-bar        Do not add io.github.nimbly8836.kaptu to the Omarchy top bar
  -h, --help      Show this help message

Default behavior (auto):
  - When invoked inside a local git checkout of kaptu, builds from that checkout.
  - Otherwise tries the prebuilt GitHub Release package (kaptu-<arch>.pkg.tar.zst)
    first via `pacman -U`, and falls back to building from `main` if no release
    asset exists yet for the current architecture.

Examples:
  ./scripts/omarchy.sh install
  ./scripts/omarchy.sh install --prebuilt
  ./scripts/omarchy.sh upgrade --source
  ./scripts/omarchy.sh uninstall
  ./scripts/omarchy.sh uninstall --purge
EOF
}

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      install|upgrade|uninstall)
        ACTION="$1"
        shift
        ;;
      --prebuilt)
        INSTALL_MODE="prebuilt"
        shift
        ;;
      --source)
        INSTALL_MODE="source"
        shift
        ;;
      --aur)
        INSTALL_MODE="aur"
        shift
        ;;
      --purge)
        PURGE=1
        shift
        ;;
      --no-autostart)
        SETUP_AUTOSTART=0
        shift
        ;;
      --no-bar)
        SETUP_BAR=0
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        error "Unknown argument: $1"
        usage
        exit 1
        ;;
    esac
  done
}

require_non_root() {
  if [[ "${EUID:-$(id -u)}" -eq 0 ]]; then
    error "Do not run this script as root. Run it as your normal user (sudo/pacman will prompt when needed)."
    exit 1
  fi
}

detect_local_repo() {
  local script_path="${BASH_SOURCE[0]:-}"
  if [[ -n "$script_path" && -f "$script_path" ]]; then
    local candidate
    candidate="$(cd "$(dirname "$script_path")/.." && pwd)"
    if [[ -f "$candidate/packaging/aur/PKGBUILD" && -f "$candidate/Cargo.toml" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  fi
  return 1
}

ensure_runtime_deps() {
  local deps=(gtk3 gtk-layer-shell webkit2gtk-4.1 libayatana-appindicator)
  local missing=()
  for pkg in "${deps[@]}"; do
    if ! pacman -Qi "$pkg" >/dev/null 2>&1; then
      missing+=("$pkg")
    fi
  done

  if [[ ${#missing[@]} -gt 0 ]]; then
    info "Installing runtime dependencies: ${missing[*]}"
    if command -v omarchy >/dev/null 2>&1; then
      omarchy pkg add "${missing[@]}"
    else
      sudo pacman -S --needed --noconfirm "${missing[@]}"
    fi
  fi

  # Best-effort install of GStreamer plugins needed for inline MP4 playback in 3x3 Gallery.
  # Non-fatal so a slightly out-of-sync GStreamer repo version never blocks installing Kaptu itself.
  local media_deps=(gst-plugins-good gst-libav)
  local missing_media=()
  for pkg in "${media_deps[@]}"; do
    if ! pacman -Qi "$pkg" >/dev/null 2>&1; then
      missing_media+=("$pkg")
    fi
  done

  if [[ ${#missing_media[@]} -gt 0 ]]; then
    info "Installing optional GStreamer media plugins for Gallery MP4 playback: ${missing_media[*]}"
    if ! sudo pacman -S --needed --noconfirm "${missing_media[@]}"; then
      warn "Could not auto-install ${missing_media[*]} (usually because system gstreamer packages need a full sync)."
      warn "Run 'sudo pacman -Syu ${missing_media[*]}' to upgrade GStreamer together and enable inline Gallery MP4 playback."
    fi
  fi
}

check_build_tools() {
  local missing=0
  if ! command -v cargo >/dev/null 2>&1; then
    error "Rust toolchain (cargo) not found."
    echo "  Install on Omarchy:  omarchy install dev-env rust"
    echo "  Or via pacman:       sudo pacman -S rustup && rustup default stable"
    missing=1
  fi
  if ! command -v bun >/dev/null 2>&1; then
    error "Bun runtime (bun) not found."
    echo "  Install via mise:    mise use -g bun"
    echo "  Or directly:         curl -fsSL https://bun.sh/install | bash"
    missing=1
  fi
  if ! command -v git >/dev/null 2>&1; then
    error "git not found. Install with: sudo pacman -S git"
    missing=1
  fi
  if [[ $missing -ne 0 ]]; then
    exit 1
  fi
}

try_install_prebuilt() {
  local strict="${1:-0}"
  local arch latest_url tag ver pkg_name pkg_url sha_url tmp_dir pkg_path sha_path expected_sha actual_sha installed_ver
  arch="$(uname -m)"

  if ! command -v curl >/dev/null 2>&1; then
    if [[ "$strict" -eq 1 ]]; then
      error "curl not found; cannot download prebuilt package."
      exit 1
    fi
    return 1
  fi

  info "Checking latest prebuilt Arch package for ${arch}..."
  latest_url="$(curl -fsSLI -o /dev/null -w '%{url_effective}' --connect-timeout 8 --max-time 20 "https://github.com/Nimbly8836/kaptu/releases/latest" 2>/dev/null || true)"
  tag="${latest_url##*/}"
  ver="${tag#v}"

  if [[ -n "$ver" && "$ver" != "latest" && "$tag" == v* ]]; then
    pkg_name="kaptu-${ver}-1-${arch}.pkg.tar.zst"
    pkg_url="https://github.com/Nimbly8836/kaptu/releases/download/${tag}/${pkg_name}"
    sha_url="https://github.com/Nimbly8836/kaptu/releases/download/${tag}/kaptu-${arch}.pkg.tar.zst.sha256"

    installed_ver="$(pacman -Q kaptu 2>/dev/null | awk '{print $2}' || true)"
    if [[ "$ACTION" == "upgrade" && "$installed_ver" == "${ver}-1" ]]; then
      ok "Kaptu is already up to date (${installed_ver})."
      return 0
    fi

    if ! curl -fsIL --connect-timeout 8 --max-time 20 "$pkg_url" >/dev/null 2>&1; then
      pkg_name="kaptu-${arch}.pkg.tar.zst"
      pkg_url="${RELEASE_BASE_URL}/${pkg_name}"
      sha_url="${RELEASE_BASE_URL}/kaptu-${arch}.pkg.tar.zst.sha256"
    fi
  else
    pkg_name="kaptu-${arch}.pkg.tar.zst"
    pkg_url="${RELEASE_BASE_URL}/${pkg_name}"
    sha_url="${RELEASE_BASE_URL}/kaptu-${arch}.pkg.tar.zst.sha256"
  fi

  if ! curl -fsIL --connect-timeout 8 --max-time 20 "$pkg_url" >/dev/null 2>&1; then
    if [[ "$strict" -eq 1 ]]; then
      error "No prebuilt package found at: $pkg_url"
      echo "  Build from source instead: $0 $ACTION --source" >&2
      exit 1
    fi
    warn "No prebuilt GitHub Release package available for ${arch} yet; falling back to source build."
    return 1
  fi

  ensure_runtime_deps

  # Download locally into a fresh temp directory instead of passing the remote URL directly
  # to `pacman -U`: avoids stale `/var/cache/pacman/pkg/kaptu-<arch>.pkg.tar.zst` collisions
  # and eliminates spurious `.pkg.tar.zst.sig` 404 errors from GitHub Releases.
  tmp_dir="$(mktemp -d)"
  pkg_path="${tmp_dir}/${pkg_name}"
  sha_path="${tmp_dir}/package.sha256"

  info "Downloading ${pkg_name}..."
  if ! curl -fSL --connect-timeout 10 --max-time 180 -o "$pkg_path" "$pkg_url"; then
    rm -rf "$tmp_dir"
    error "Failed to download ${pkg_url}"
    return 1
  fi

  if curl -fsSL --connect-timeout 8 --max-time 20 -o "$sha_path" "$sha_url" 2>/dev/null; then
    expected_sha="$(awk 'NR==1 {print $1; exit}' "$sha_path" | tr -d '\r\n')"
    actual_sha="$(sha256sum "$pkg_path" | awk '{print $1}')"
    if [[ -n "$expected_sha" && "$expected_sha" != "$actual_sha" ]]; then
      rm -rf "$tmp_dir"
      error "SHA-256 checksum mismatch for ${pkg_name} (expected ${expected_sha}, got ${actual_sha})."
      exit 1
    fi
    ok "Verified SHA-256 checksum for ${pkg_name}."
  fi

  info "Installing ${pkg_name} via pacman..."
  if ! sudo pacman -U --noconfirm "$pkg_path"; then
    rm -rf "$tmp_dir"
    return 1
  fi
  rm -rf "$tmp_dir"
  return 0
}

RESOLVED_SRC_DIR=""

prepare_source() {
  local local_repo=""
  if local_repo="$(detect_local_repo)"; then
    info "Using local repository: $local_repo"
    if [[ "$ACTION" == "upgrade" && -d "$local_repo/.git" ]]; then
      if [[ -z "$(git -C "$local_repo" status --porcelain)" ]]; then
        info "Pulling latest changes from origin..."
        git -C "$local_repo" pull --ff-only || warn "git pull skipped (branch may be ahead or detached); building current checkout."
      else
        warn "Local checkout has uncommitted changes; building current working tree as-is."
      fi
    fi
    RESOLVED_SRC_DIR="$local_repo"
    return 0
  fi

  mkdir -p "$CACHE_DIR"
  if [[ -d "$SRC_CACHE/.git" ]]; then
    info "Updating Kaptu source cache ($SRC_CACHE)..."
    git -C "$SRC_CACHE" fetch --depth 1 origin main
    git -C "$SRC_CACHE" reset --hard origin/main
  else
    info "Cloning Kaptu source into $SRC_CACHE..."
    rm -rf "$SRC_CACHE"
    git clone --depth 1 "$REPO_URL" "$SRC_CACHE"
  fi
  RESOLVED_SRC_DIR="$SRC_CACHE"
}

install_from_aur() {
  info "Installing/upgrading Kaptu from AUR..."
  if command -v omarchy >/dev/null 2>&1; then
    omarchy pkg aur add kaptu
  elif command -v yay >/dev/null 2>&1; then
    yay -S --needed kaptu
  elif command -v paru >/dev/null 2>&1; then
    paru -S --needed kaptu
  else
    error "No AUR helper found (tried: omarchy, yay, paru)."
    exit 1
  fi
}

build_and_install_package() {
  local src_dir="$1"
  check_build_tools
  ensure_runtime_deps
  if ! pacman -Qi pkgconf >/dev/null 2>&1; then
    if command -v omarchy >/dev/null 2>&1; then
      omarchy pkg add pkgconf
    else
      sudo pacman -S --needed --noconfirm pkgconf
    fi
  fi

  rm -rf "$PKG_CACHE"
  mkdir -p "$PKG_CACHE"
  cp "$src_dir/packaging/aur/PKGBUILD" "$PKG_CACHE/PKGBUILD"

  info "Building and installing pacman package (kaptu)..."
  (
    cd "$PKG_CACHE"
    PKGEXT='.pkg.tar.zst' KAPTU_SRC_DIR="$src_dir" makepkg -sfi -d --noconfirm
  )
}

remove_plugin_from_shell_json() {
  local target_id="$1"
  if [[ ! -f "$SHELL_JSON" ]] || ! grep -q "\"$target_id\"" "$SHELL_JSON"; then
    return 0
  fi
  if ! command -v python3 >/dev/null 2>&1; then
    warn "python3 not found; please remove \"$target_id\" from $SHELL_JSON manually."
    return 0
  fi

  cp "$SHELL_JSON" "${SHELL_JSON}.bak.$(date +%Y%m%d%H%M%S)"
  python3 - "$SHELL_JSON" "$target_id" <<'PY'
import json
import sys
from pathlib import Path

path = Path(sys.argv[1])
plugin_id = sys.argv[2]
data = json.loads(path.read_text(encoding="utf-8"))
changed = False

bar = data.get("bar")
if isinstance(bar, dict):
    layout = bar.get("layout")
    if isinstance(layout, dict):
        for section, items in list(layout.items()):
            if isinstance(items, list):
                filtered = [
                    item for item in items
                    if not (isinstance(item, dict) and item.get("id") == plugin_id)
                ]
                if len(filtered) != len(items):
                    layout[section] = filtered
                    changed = True

plugins = data.get("plugins")
if isinstance(plugins, list):
    filtered = [
        item for item in plugins
        if not (isinstance(item, dict) and item.get("id") == plugin_id)
    ]
    if len(filtered) != len(plugins):
        data["plugins"] = filtered
        changed = True

if changed:
    path.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
PY
  ok "Removed $target_id from $SHELL_JSON"
}

cleanup_legacy_plugin() {
  if [[ -L "$LEGACY_PLUGIN_USER_DIR" || -e "$LEGACY_PLUGIN_USER_DIR" ]]; then
    if command -v omarchy >/dev/null 2>&1; then
      omarchy plugin disable "$LEGACY_PLUGIN_ID" >/dev/null 2>&1 || true
    fi
    remove_plugin_from_shell_json "$LEGACY_PLUGIN_ID"
    rm -rf "$LEGACY_PLUGIN_USER_DIR"
    ok "Migrated legacy plugin $LEGACY_PLUGIN_ID -> $PLUGIN_ID"
  elif [[ -f "$SHELL_JSON" ]] && grep -q "\"$LEGACY_PLUGIN_ID\"" "$SHELL_JSON"; then
    remove_plugin_from_shell_json "$LEGACY_PLUGIN_ID"
  fi
}

link_omarchy_plugin() {
  local src_dir="${1:-}"
  local plugin_source=""

  cleanup_legacy_plugin

  if [[ -d "$PLUGIN_SYS_DIR" ]]; then
    plugin_source="$PLUGIN_SYS_DIR"
  elif [[ -n "$src_dir" && -d "$src_dir/packaging/omarchy-plugin/$PLUGIN_ID" ]]; then
    plugin_source="$src_dir/packaging/omarchy-plugin/$PLUGIN_ID"
  else
    warn "Omarchy plugin files not found; skipping plugin setup."
    return 0
  fi

  mkdir -p "$(dirname "$PLUGIN_USER_DIR")"

  if [[ -d "$PLUGIN_USER_DIR/.git" ]]; then
    info "Detected git-managed Omarchy plugin at $PLUGIN_USER_DIR (installed via omarchy plugin add); keeping it intact."
  elif [[ -L "$PLUGIN_USER_DIR" ]]; then
    ln -sfn "$plugin_source" "$PLUGIN_USER_DIR"
    ok "Linked Omarchy bar plugin: $PLUGIN_USER_DIR -> $plugin_source"
  elif [[ -e "$PLUGIN_USER_DIR" ]]; then
    rm -rf "$PLUGIN_USER_DIR"
    ln -s "$plugin_source" "$PLUGIN_USER_DIR"
    ok "Linked Omarchy bar plugin: $PLUGIN_USER_DIR -> $plugin_source"
  else
    ln -s "$plugin_source" "$PLUGIN_USER_DIR"
    ok "Linked Omarchy bar plugin: $PLUGIN_USER_DIR -> $plugin_source"
  fi

  if command -v omarchy-shell >/dev/null 2>&1; then
    omarchy-shell shell rescanPlugins >/dev/null 2>&1 || true
    if command -v omarchy >/dev/null 2>&1; then
      for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
        if omarchy plugin list 2>/dev/null | grep -q "^$PLUGIN_ID[[:space:]]"; then
          break
        fi
        sleep 0.2
      done
    fi
  fi

  if [[ $SETUP_BAR -eq 1 ]] && command -v omarchy >/dev/null 2>&1; then
    if [[ ! -f "$SHELL_JSON" ]] || ! grep -q "\"$PLUGIN_ID\"" "$SHELL_JSON"; then
      info "Enabling and placing $PLUGIN_ID on Omarchy top bar (right section)..."
      omarchy plugin enable "$PLUGIN_ID" --section right \
        || omarchy bar put "$PLUGIN_ID" --section right \
        || warn "Could not enable $PLUGIN_ID on bar automatically. Run: omarchy-shell shell rescanPlugins && omarchy plugin enable $PLUGIN_ID --section right"
    fi
  fi

  if command -v omarchy-shell >/dev/null 2>&1; then
    omarchy-shell shell reloadPlugins >/dev/null 2>&1 || true
    ok "Reloaded Omarchy shell plugins."
  fi
}

configure_autostart() {
  if [[ $SETUP_AUTOSTART -eq 0 ]]; then
    return 0
  fi
  if [[ ! -f "$AUTOSTART_LUA" ]]; then
    warn "$AUTOSTART_LUA not found; skipping Hyprland autostart setup."
    return 0
  fi
  if grep -q 'kaptu daemon' "$AUTOSTART_LUA"; then
    return 0
  fi

  cp "$AUTOSTART_LUA" "${AUTOSTART_LUA}.bak.$(date +%Y%m%d%H%M%S)"
  printf '\n-- Kaptu resident screenshot daemon\no.launch_on_start("kaptu daemon")\n' >> "$AUTOSTART_LUA"
  ok "Added kaptu daemon to $AUTOSTART_LUA"
}

stop_daemon() {
  if command -v systemctl >/dev/null 2>&1; then
    systemctl --user stop kaptu-daemon.service >/dev/null 2>&1 || true
    systemctl --user reset-failed kaptu-daemon.service >/dev/null 2>&1 || true
  fi
  # Stop stray kaptu daemon/GUI processes without killing an active `kaptu update` parent process.
  local pid cmdline
  for pid in $(pgrep -x kaptu 2>/dev/null || true); do
    if [[ "$pid" == "$$" || "$pid" == "$PPID" ]]; then
      continue
    fi
    cmdline="$(tr '\0' ' ' < "/proc/${pid}/cmdline" 2>/dev/null || true)"
    if [[ "$cmdline" == *" update"* || "$cmdline" == *" upgrade"* ]]; then
      continue
    fi
    kill "$pid" >/dev/null 2>&1 || true
  done
  rm -f "${XDG_RUNTIME_DIR:-/tmp}/kaptu.sock"
}

start_daemon() {
  stop_daemon
  if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
    warn "No active Wayland session detected; skipped starting kaptu daemon."
    return 0
  fi
  if command -v systemd-run >/dev/null 2>&1 && [[ -x /usr/bin/kaptu ]]; then
    systemd-run --user --no-block --slice=app-graphical.slice --unit=kaptu-daemon.service --setenv=MALLOC_ARENA_MAX=2 /usr/bin/kaptu daemon >/dev/null 2>&1 || true
    ok "Started kaptu-daemon.service."
  elif command -v kaptu >/dev/null 2>&1; then
    nohup kaptu daemon >/dev/null 2>&1 &
    ok "Started kaptu daemon in background."
  fi
}

remove_autostart_entry() {
  if [[ ! -f "$AUTOSTART_LUA" ]] || ! grep -q 'kaptu daemon' "$AUTOSTART_LUA"; then
    return 0
  fi
  cp "$AUTOSTART_LUA" "${AUTOSTART_LUA}.bak.$(date +%Y%m%d%H%M%S)"
  python3 - "$AUTOSTART_LUA" <<'PY'
import sys
from pathlib import Path

path = Path(sys.argv[1])
lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
out = []
for line in lines:
    stripped = line.strip()
    if stripped == "-- Kaptu resident screenshot daemon":
        continue
    if 'kaptu daemon' in stripped and 'launch_on_start' in stripped:
        continue
    out.append(line)
path.write_text("".join(out), encoding="utf-8")
PY
  ok "Removed kaptu daemon autostart from $AUTOSTART_LUA"
}

do_install_or_upgrade() {
  require_non_root
  RESOLVED_SRC_DIR=""

  case "$INSTALL_MODE" in
    aur)
      install_from_aur
      ;;
    prebuilt)
      try_install_prebuilt 1
      ;;
    source)
      prepare_source
      build_and_install_package "$RESOLVED_SRC_DIR"
      ;;
    auto)
      if detect_local_repo >/dev/null 2>&1; then
        prepare_source
        build_and_install_package "$RESOLVED_SRC_DIR"
      else
        if ! try_install_prebuilt 0; then
          prepare_source
          build_and_install_package "$RESOLVED_SRC_DIR"
        fi
      fi
      ;;
  esac

  # Ensure the persistent recording state file exists BEFORE reloading Omarchy shell plugins
  # so Quickshell's `FileView { watchChanges: true }` attaches cleanly to its inode immediately.
  local state_dir="${XDG_STATE_HOME:-$HOME/.local/state}/kaptu"
  mkdir -p "$state_dir"
  chmod 700 "$state_dir" 2>/dev/null || true
  if [[ ! -f "${state_dir}/recording.json" ]]; then
    printf '{"recording":false,"paused":false,"elapsed_ms":0,"format":null,"width":0,"height":0,"output":null}\n' > "${state_dir}/recording.json"
    chmod 600 "${state_dir}/recording.json" 2>/dev/null || true
  fi

  configure_autostart
  start_daemon
  link_omarchy_plugin "$RESOLVED_SRC_DIR"

  echo
  local active_pkg
  active_pkg="$(pacman -Q kaptu 2>/dev/null || true)"
  ok "Kaptu ${ACTION} complete!${active_pkg:+ (${active_pkg})}"
  echo "  • Run capture:   kaptu capture  (or left-click the camera icon in the top bar)"
  echo "  • Right-click:   Open full Kaptu menu (Capture / Scroll / Record / OCR / Gallery / Pin)"
  echo "  • Gallery MP4:   sudo pacman -Syu gst-plugins-good gst-libav"
  echo "  • MP4 Record:    omarchy pkg add gpu-screen-recorder wf-recorder ffmpeg"
  echo "  • Optional OCR:  omarchy pkg add tesseract tesseract-data-eng tesseract-data-chi_sim"
  echo "  • Upgrade:       kaptu update  (or: kaptu update --source / --prebuilt / --aur)"
  echo "  • Uninstall:     curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall"
}

do_uninstall() {
  require_non_root
  info "Uninstalling Kaptu..."

  stop_daemon
  if command -v omarchy >/dev/null 2>&1; then
    omarchy plugin disable "$PLUGIN_ID" >/dev/null 2>&1 || true
    omarchy plugin disable "$LEGACY_PLUGIN_ID" >/dev/null 2>&1 || true
  fi
  remove_plugin_from_shell_json "$PLUGIN_ID"
  remove_plugin_from_shell_json "$LEGACY_PLUGIN_ID"

  for dir in "$PLUGIN_USER_DIR" "$LEGACY_PLUGIN_USER_DIR"; do
    if [[ -L "$dir" || -e "$dir" ]]; then
      rm -rf "$dir"
      ok "Removed Omarchy bar plugin: $dir"
    fi
  done

  if command -v omarchy-shell >/dev/null 2>&1; then
    omarchy-shell shell rescanPlugins >/dev/null 2>&1 || true
    omarchy-shell shell reloadPlugins >/dev/null 2>&1 || true
  fi

  remove_autostart_entry

  if pacman -Qi kaptu >/dev/null 2>&1; then
    info "Removing pacman package kaptu..."
    if command -v omarchy >/dev/null 2>&1; then
      omarchy pkg drop kaptu
    else
      sudo pacman -Rs --noconfirm kaptu
    fi
  else
    warn "pacman package 'kaptu' is not installed; skipping package removal."
  fi

  if [[ -d "$CACHE_DIR" ]]; then
    rm -rf "$CACHE_DIR"
    ok "Cleaned build cache: $CACHE_DIR"
  fi

  if [[ $PURGE -eq 1 ]]; then
    rm -rf "$CONFIG_DIR" "$DATA_DIR"
    ok "Purged user config ($CONFIG_DIR) and history ($DATA_DIR)."
  else
    info "Kept user config ($CONFIG_DIR) and screenshot history ($DATA_DIR)."
    echo "  Re-run with --purge (or remove those directories manually) to wipe all user data."
  fi

  if [[ -f "$BINDINGS_LUA" ]] && grep -q 'kaptu' "$BINDINGS_LUA"; then
    warn "Custom Kaptu keybindings still exist in $BINDINGS_LUA — remove them manually if no longer needed."
  fi

  echo
  ok "Kaptu uninstall complete."
}

main() {
  parse_args "$@"
  case "$ACTION" in
    install|upgrade)
      do_install_or_upgrade
      ;;
    uninstall)
      do_uninstall
      ;;
  esac
}

main "$@"
