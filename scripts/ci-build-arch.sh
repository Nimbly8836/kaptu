#!/usr/bin/env bash
# Executed inside an Arch Linux (x86_64) or Arch Linux ARM (aarch64) container
# by `.github/workflows/release.yml` to build a native `.pkg.tar.zst` package.
set -euo pipefail

: "${PKGVER:?PKGVER must be set}"
: "${ARCH_NAME:?ARCH_NAME must be set}"
: "${ARCH_KEYRING:?ARCH_KEYRING must be set}"
HOST_UID="${HOST_UID:-}"
HOST_GID="${HOST_GID:-}"

restore_host_ownership() {
  if [[ -n "$HOST_UID" && -n "$HOST_GID" ]]; then
    chown -R "${HOST_UID}:${HOST_GID}" /src /out /cargo-cache 2>/dev/null || true
  fi
}
trap restore_host_ownership EXIT

if [[ "$ARCH_KEYRING" == "archlinuxarm" ]]; then
  pacman-key --init
  pacman-key --populate archlinuxarm
fi

# Docker's default seccomp profile blocks Landlock syscalls used by pacman 7's
# download sandbox (archlinux:base-devel already sets DisableSandbox, while
# Arch Linux ARM images may leave it commented out).
if ! grep -q '^DisableSandbox' /etc/pacman.conf; then
  sed -i '/^\[options\]/a DisableSandbox' /etc/pacman.conf
fi

pacman -Syu --noconfirm --needed \
  base-devel \
  git \
  curl \
  unzip \
  zstd \
  rust \
  pkgconf \
  gtk3 \
  gtk-layer-shell \
  webkit2gtk-4.1 \
  libayatana-appindicator

useradd -m builder
mkdir -p /build/pkg
cp /src/packaging/aur/PKGBUILD /build/pkg/PKGBUILD
sed -i "s/^pkgver=.*/pkgver=${PKGVER}/" /build/pkg/PKGBUILD
chown -R builder:builder /src /out /build /cargo-cache

su - builder -c '
  set -euo pipefail
  export CARGO_HOME=/cargo-cache
  curl -fsSL https://bun.sh/install | bash
  export PATH="$HOME/.bun/bin:$PATH"
  cd /build/pkg
  PKGEXT=.pkg.tar.zst KAPTU_SRC_DIR=/src makepkg -d --noconfirm
  pkg_file="$(ls -1 kaptu-*.pkg.tar.zst | head -n1)"
  cp "$pkg_file" "/out/$pkg_file"
  cp "$pkg_file" "/out/kaptu-'"${ARCH_NAME}"'.pkg.tar.zst"
  (
    cd /out
    sha256sum "$pkg_file" "kaptu-'"${ARCH_NAME}"'.pkg.tar.zst" > "kaptu-'"${ARCH_NAME}"'.pkg.tar.zst.sha256"
  )
'
