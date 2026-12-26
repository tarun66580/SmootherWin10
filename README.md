<h1 align="center">SmootherWin10</h1>
<p align="center">A fast, 100% offline floating taskbar, Start menu, and desktop shell for <strong>Windows 10 &amp; Windows 11</strong> — written in Rust by <a href="https://github.com/tarun66580">tarun66580</a> (forked from <a href="https://github.com/fursonek/smooth">fursonek/smooth</a>).</p>

SmootherWin10 replaces the Windows taskbar, Start menu, Alt+Tab switcher, clipboard history, and quick settings with a native DirectComposition / Direct2D interface. No Electron, no background service, and **zero outbound network requests**.

> **Safe trial mode:** `SmootherWin10.exe --try` runs beside your existing Windows taskbar without hiding it or taking global hotkeys.

---

## What Makes SmootherWin10 Different

- **Built for Windows 10 (1803+) &amp; Windows 11:**
  - Automatically uses `Segoe MDL2 Assets` and `Segoe UI` on Windows 10, with inked bounding-box icon centering so every system glyph aligns cleanly.
  - Uses blurred-wallpaper glass on Windows 10 and live behind-window blur on Windows 11.
- **3-Zone Floating Bar:**
  - **Left cluster:** System stats pills (Storage, RAM, and CPU with a centered live sparkline) separated by clean `15px` gaps.
  - **Center app dock:** Dynamically grows and shrinks as apps are opened or closed, with padded active/running indicators.
  - **Right system tray:** Dedicated clickable triggers for **Wi-Fi**, **Volume**, **Battery**, **Notification Bell**, and **Date/Time** (Calendar &amp; To-do).
- **Accurate Popup Anchoring:** Every popup (Start menu, Notifications, Wi-Fi, Volume, Quick Settings, Calendar) opens and animates directly from its own trigger button.
- **One-Click Windows Pin Import:**
  - *Settings → Bar → Import pinned apps from Windows* imports apps pinned to your Windows taskbar.
  - *Settings → Start and search → Import pinned apps from Windows* imports your Windows 10 Start menu pinned tiles in grid order.
- **Flexible Bar Reordering:**
  - Drag apps and islands directly on the bar, use **Move left / Move right** in the app right-click menu, use the `←` / `→` buttons and **Reset** in *Settings → Bar*, or enable **Lock bar order** to prevent accidental drags.
- **100% Offline &amp; Private:** All background network services (update checks, weather, remote calendars, GitHub contributions, and remote URLs) are disabled—nothing leaves your device.
- **Fast Cold Start &amp; Smooth Scrolling:** Pre-warms wallpaper, stats, and app icons on startup and caches scrolled strips for smooth Start menu scrolling.

---

## Shortcuts

| Keys | Action |
|---|---|
| <kbd>Win</kbd> | Open Start &amp; search |
| <kbd>Win</kbd>+<kbd>1</kbd>…<kbd>9</kbd> | Focus or launch app on the bar (with <kbd>Shift</kbd> for a new window) |
| <kbd>Win</kbd>+<kbd>A</kbd> | Quick settings |
| <kbd>Win</kbd>+<kbd>B</kbd> | Focus notification-area tray icons in Quick settings |
| <kbd>Win</kbd>+<kbd>V</kbd> | Clipboard history (text, links, colors, files, images) |
| <kbd>Alt</kbd>+<kbd>Tab</kbd> | Live window switcher |
| Right-click on app | Pin/unpin, Move left/right, Run as administrator, End task |

Each shortcut can be handed back to Windows in *Settings → Shortcuts*.

---

## Taskbar Safety

- Before hiding the Windows taskbar, SmootherWin10 saves its state to disk.
- A lightweight detached guard process (`--watch`) restores the Windows taskbar automatically if SmootherWin10 exits, crashes, or is terminated.
- If needed at any time, run `SmootherWin10.exe --restore`.

---

## Installation &amp; CLI

Download the latest release directly:
- **[Download `SmootherWin10.exe` (Latest Release)](https://github.com/tarun66580/SmootherWin10/releases/latest/download/SmootherWin10.exe)** · [All Releases](https://github.com/tarun66580/SmootherWin10/releases)

Then run:

```powershell
SmootherWin10.exe --try        # Run beside the Windows taskbar (safe test mode)
SmootherWin10.exe              # Run normally
SmootherWin10.exe --install    # Install to %LOCALAPPDATA%\Programs\SmootherWin10 with Start shortcut
SmootherWin10.exe --quit       # Quit running instance and restore taskbar
SmootherWin10.exe --restore    # Restore the Windows taskbar
SmootherWin10.exe --uninstall  # Uninstall
```

---

## Building from Source

Requires **Windows 10 (1803+) or Windows 11 (x64)**, [Rust](https://rustup.rs) (`1.90+`), and Visual Studio C++ Build Tools:

```powershell
cargo test --workspace --locked
cargo build --release --locked -p smooth-shell
```

The compiled executable is output to `target\release\SmootherWin10.exe`.

---

## Code Structure

| Crate | Purpose |
|---|---|
| [`crates/motion`](crates/motion) | Interruptible spring physics |
| [`crates/shapes`](crates/shapes) | Colors, wallpaper palettes, geometry |
| [`crates/compose`](crates/compose) | Direct2D, DirectWrite, and Windows Composition glass/effects |
| [`crates/core`](crates/core) | Core logic, config, layout, search, and unit tests |
| [`crates/platform`](crates/platform) | Win32/WinRT integration (taskbar, tray, audio, net, power, apps) |
| [`crates/shell`](crates/shell) | SmootherWin10 shell executable |

---

## License &amp; Credits

Licensed under the [GNU GPL, version 3](LICENSE) (`motion`, `shapes`, and `compose` are dual-licensed MIT / Apache-2.0).
Modified and maintained for Windows 10 &amp; 11 by **tarun66580**, based on [fursonek/smooth](https://github.com/fursonek/smooth).
