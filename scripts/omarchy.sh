#!/usr/bin/env bash
# Kaptu Omarchy / Arch Linux lifecycle script (install, upgrade, uninstall)
#
# Quick usage:
#   Install:   curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash
#   Upgrade:   curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- upgrade
#   Uninstall: curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall
#   Purge all: curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall --purge

set -euo pipefail

REPO_URL="https://github.com/Nimbly8836/kaptu.git"
CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/kaptu-build"
SRC_CACHE="$CACHE_DIR/src"
PKG_CACHE="$CACHE_DIR/pkg"
PLUGIN_ID="kaptu.capture"
PLUGIN_USER_DIR="$HOME/.config/omarchy/plugins/$PLUGIN_ID"
PLUGIN_SYS_DIR="/usr/share/kaptu/omarchy-plugin/$PLUGIN_ID"
SHELL_JSON="$HOME/.config/omarchy/shell.json"
AUTOSTART_LUA="$HOME/.config/hypr/autostart.lua"
BINDINGS_LUA="$HOME/.config/hypr/bindings.lua"
CONFIG_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/kaptu"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/kaptu"

ACTION="install"
USE_AUR=0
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
  install       Build & install Kaptu + Omarchy bar plugin + autostart (default)
  upgrade       Pull latest Kaptu, rebuild/reinstall, refresh plugin & restart daemon
  uninstall     Stop daemon, remove bar plugin, autostart entry & pacman package

Options:
  --aur           Install or upgrade from AUR (once published: omarchy pkg aur add kaptu)
  --purge         (uninstall) Also delete ~/.config/kaptu and ~/.local/share/kaptu
  --no-autostart  Do not modify ~/.config/hypr/autostart.lua
  --no-bar        Do not add kaptu.capture to the Omarchy top bar
  -h, --help      Show this help message

Examples:
  ./scripts/omarchy.sh install
  ./scripts/omarchy.sh upgrade
  ./scripts/omarchy.sh install --aur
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
      --aur)
        USE_AUR=1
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
  local deps=(gtk3 gtk-layer-shell webkit2gtk-4.1 libayatana-appindicator pkgconf)
  local missing=()
  for pkg in "${deps[@]}"; do
    if ! pacman -Qi "$pkg" >/dev/null 2>&1; then
      missing+=("$pkg")
    fi
  done

  if [[ ${#missing[@]} -eq 0 ]]; then
    return 0
  fi

  info "Installing runtime dependencies: ${missing[*]}"
  if command -v omarchy >/dev/null 2>&1; then
    omarchy pkg add "${missing[@]}"
  else
    sudo pacman -S --needed --noconfirm "${missing[@]}"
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

  rm -rf "$PKG_CACHE"
  mkdir -p "$PKG_CACHE"
  cp "$src_dir/packaging/aur/PKGBUILD" "$PKG_CACHE/PKGBUILD"

  info "Building and installing pacman package (kaptu)..."
  (
    cd "$PKG_CACHE"
    KAPTU_SRC_DIR="$src_dir" makepkg -sfi -d --noconfirm
  )
}

link_omarchy_plugin() {
  local src_dir="${1:-}"
  local plugin_source=""

  if [[ -d "$PLUGIN_SYS_DIR" ]]; then
    plugin_source="$PLUGIN_SYS_DIR"
  elif [[ -n "$src_dir" && -d "$src_dir/packaging/omarchy-plugin/$PLUGIN_ID" ]]; then
    plugin_source="$src_dir/packaging/omarchy-plugin/$PLUGIN_ID"
  else
    warn "Omarchy plugin files not found; skipping plugin setup."
    return 0
  fi

  mkdir -p "$(dirname "$PLUGIN_USER_DIR")"

  if [[ -L "$PLUGIN_USER_DIR" ]]; then
    ln -sfn "$plugin_source" "$PLUGIN_USER_DIR"
  elif [[ -e "$PLUGIN_USER_DIR" ]]; then
    # Replace copied plugin directory with symlink to packaged plugin so future upgrades stay in sync.
    rm -rf "$PLUGIN_USER_DIR"
    ln -s "$plugin_source" "$PLUGIN_USER_DIR"
  else
    ln -s "$plugin_source" "$PLUGIN_USER_DIR"
  fi
  ok "Linked Omarchy bar plugin: $PLUGIN_USER_DIR -> $plugin_source"

  if command -v omarchy-shell >/dev/null 2>&1; then
    omarchy-shell shell rescanPlugins >/dev/null 2>&1 || true
    # Wait briefly for async rescan to register the newly linked plugin.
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
  pkill -x kaptu >/dev/null 2>&1 || true
  rm -f "${XDG_RUNTIME_DIR:-/tmp}/kaptu.sock"
}

start_daemon() {
  stop_daemon
  if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
    warn "No active Wayland session detected; skipped starting kaptu daemon."
    return 0
  fi
  if command -v systemd-run >/dev/null 2>&1 && [[ -x /usr/bin/kaptu ]]; then
    systemd-run --user --no-block --slice=app-graphical.slice --unit=kaptu-daemon.service /usr/bin/kaptu daemon >/dev/null 2>&1 || true
    ok "Started kaptu-daemon.service."
  elif command -v kaptu >/dev/null 2>&1; then
    nohup kaptu daemon >/dev/null 2>&1 &
    ok "Started kaptu daemon in background."
  fi
}

remove_from_shell_json() {
  if [[ ! -f "$SHELL_JSON" ]] || ! grep -q "\"$PLUGIN_ID\"" "$SHELL_JSON"; then
    return 0
  fi
  if ! command -v python3 >/dev/null 2>&1; then
    warn "python3 not found; please remove \"$PLUGIN_ID\" from $SHELL_JSON manually."
    return 0
  fi

  cp "$SHELL_JSON" "${SHELL_JSON}.bak.$(date +%Y%m%d%H%M%S)"
  python3 - "$SHELL_JSON" "$PLUGIN_ID" <<'PY'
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
  ok "Removed $PLUGIN_ID from $SHELL_JSON"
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

  if [[ $USE_AUR -eq 1 ]]; then
    install_from_aur
  else
    prepare_source
    build_and_install_package "$RESOLVED_SRC_DIR"
  fi

  link_omarchy_plugin "$RESOLVED_SRC_DIR"
  configure_autostart
  start_daemon

  echo
  ok "Kaptu ${ACTION} complete!"
  echo "  • Run capture:   kaptu capture  (or left-click the camera icon in the top bar)"
  echo "  • Right-click:   Open full Kaptu menu (Capture / Scroll / Record / OCR / Gallery / Pin)"
  echo "  • Optional OCR:  omarchy pkg add tesseract tesseract-data-eng tesseract-data-chi_sim"
  echo "  • Upgrade:       curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- upgrade"
  echo "  • Uninstall:     curl -fsSL https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh | bash -s -- uninstall"
}

do_uninstall() {
  require_non_root
  info "Uninstalling Kaptu..."

  stop_daemon
  if command -v omarchy >/dev/null 2>&1; then
    omarchy plugin disable "$PLUGIN_ID" >/dev/null 2>&1 || true
  fi
  remove_from_shell_json

  if [[ -L "$PLUGIN_USER_DIR" || -e "$PLUGIN_USER_DIR" ]]; then
    rm -rf "$PLUGIN_USER_DIR"
    ok "Removed Omarchy bar plugin: $PLUGIN_USER_DIR"
  fi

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
