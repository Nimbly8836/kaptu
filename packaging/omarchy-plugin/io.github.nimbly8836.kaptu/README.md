# Kaptu Bar Widget for Omarchy

An Omarchy top-bar companion plugin (`io.github.nimbly8836.kaptu`) for **[Kaptu](https://github.com/Nimbly8836/kaptu)** — a lightweight screenshot, scrolling capture, screen recording, OCR, vector annotation & 3×3 capture gallery utility for Wayland / Hyprland.

## Features

- **Left-click**: Launch Kaptu All-in-One capture overlay (`kaptu capture`)
- **Right-click**: Open quick menu (All-in-One Capture, Scrolling Capture, Screen Recording, Extract Text OCR, 3×3 Capture Gallery, Pin Clipboard, Settings)
- **Middle-click**: Toggle 3×3 Capture Gallery (`kaptu history`)
- **Live Theme & Language**: Follows the active Omarchy theme and language (`en`, `zh-CN`, `zh-TW`) with zero idle timers or background polling
- **Missing Binary Guide**: If `kaptu` is not installed yet, the icon dims and links directly to the pinned Kaptu `v0.2.1` release page

## Requirements

This plugin invokes the `kaptu` CLI binary. Download the pinned **`v0.2.1`** Arch package from [Kaptu v0.2.1](https://github.com/Nimbly8836/kaptu/releases/tag/v0.2.1), verify its SHA-256 checksum, and then install it with `pacman -U`:

### Arch Linux / Omarchy (`x86_64`)

```bash
curl -fSLO https://github.com/Nimbly8836/kaptu/releases/download/v0.2.1/kaptu-0.2.1-1-x86_64.pkg.tar.zst
echo "4e44723e212683f53f676f9a89c48ea7d775ea0aefdf904f5ee85dc9a9364e18  kaptu-0.2.1-1-x86_64.pkg.tar.zst" | sha256sum -c -
sudo pacman -U ./kaptu-0.2.1-1-x86_64.pkg.tar.zst
```

### Arch Linux / Omarchy (`aarch64` / Apple Silicon Asahi)

```bash
curl -fSLO https://github.com/Nimbly8836/kaptu/releases/download/v0.2.1/kaptu-0.2.1-1-aarch64.pkg.tar.zst
echo "ea4b4eb2fab8c88a7f3e10b76c618a90bf2619aa2694ecaf70c277fb340184ac  kaptu-0.2.1-1-aarch64.pkg.tar.zst" | sha256sum -c -
sudo pacman -U ./kaptu-0.2.1-1-aarch64.pkg.tar.zst
```

Alternatively, you can inspect and build from source at the pinned `v0.2.1` commit (`332187d727cfb677d994345ed5ced48e0a89880d`) in [Nimbly8836/kaptu](https://github.com/Nimbly8836/kaptu/tree/v0.2.1).

Optional OCR packages:

```bash
omarchy pkg add tesseract tesseract-data-eng tesseract-data-chi_sim
```

## Install Plugin

```bash
omarchy plugin add https://github.com/Nimbly8836/omarchy-kaptu --enable
```

## Update Plugin

```bash
omarchy plugin update io.github.nimbly8836.kaptu
```

## Uninstall Plugin

```bash
omarchy plugin remove io.github.nimbly8836.kaptu
```

## Security & Permissions

- Makes **zero network requests** and **never executes downloaded scripts or privileged commands**.
- Only invokes fixed allowlisted local commands (`kaptu <subcommand>`, `command -v kaptu`, `wl-copy`, `xdg-open`).
- Uses `Text.PlainText` on all plugin text elements and runs no background timers while idle.

## License

[MIT](LICENSE)
