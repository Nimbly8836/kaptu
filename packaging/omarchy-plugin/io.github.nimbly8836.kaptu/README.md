# Kaptu Bar Widget for Omarchy

An Omarchy top-bar companion plugin (`io.github.nimbly8836.kaptu`) for **[Kaptu](https://github.com/Nimbly8836/kaptu)** — a lightweight screenshot, scrolling capture, screen recording, OCR, vector annotation & 3×3 capture gallery utility for Wayland / Hyprland.

## Features

- **Left-click**: Launch Kaptu All-in-One capture overlay (`kaptu capture`)
- **Right-click**: Open quick menu (All-in-One Capture, Scrolling Capture, Screen Recording, Extract Text OCR, 3×3 Capture Gallery, Pin Clipboard, Settings)
- **Middle-click**: Toggle 3×3 Capture Gallery (`kaptu history`)
- **Live Theme & Language**: Follows the active Omarchy theme and language (`en`, `zh-CN`, `zh-TW`) with zero idle timers or background polling
- **Missing Binary Guide**: If `kaptu` is not installed yet, the icon dims and displays a copyable `pacman -U` install command + link to GitHub Releases

## Requirements

This plugin launches the `kaptu` CLI binary. Install Kaptu on Arch Linux / Omarchy (`x86_64` or `aarch64`):

```bash
sudo pacman -U "https://github.com/Nimbly8836/kaptu/releases/latest/download/kaptu-$(uname -m).pkg.tar.zst"
```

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

- Makes **zero network requests** and **never executes downloaded scripts**.
- Only invokes fixed allowlisted local commands (`kaptu <subcommand>`, `command -v kaptu`, `wl-copy`, `xdg-open`).
- Uses `Text.PlainText` on all plugin text elements and runs no background timers while idle.

## License

[MIT](LICENSE)
