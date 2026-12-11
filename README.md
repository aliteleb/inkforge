# InkForge

An endless whiteboard for Windows: draw with a pen or mouse, add sticky notes, text, shapes, arrows, tables, charts and pictures, and start from ready-made templates.

InkForge is written in Rust with a [Slint](https://slint.dev) interface. It is a rewrite of DWS Whiteboard: it opens its `.wboard` files and brings its boards over on first run.

- **Drawing** — pen with pressure (and the pen's eraser end), highlighter, eraser, lasso, laser pointer, and ink that turns into clean shapes.
- **Board items** — sticky notes, text, rectangles, ellipses, diamonds and more, lines and arrows, frames, tables, charts (bars, horizontal, lines, pie), pictures and stamps.
- **Templates** — brainstorm, kanban, SWOT, retro, timeline and others.
- **Export** — PNG, JPG, PDF, copy as a picture, or save as a `.inkb` board file.
- **Fast** — only the part of the board that changes is redrawn, panning reuses the last picture, and big redraws are split across CPU cores.
- **Arabic and English** — the whole window mirrors for Arabic; text in Arabic is laid out right to left on the board.
- **Light and dark** — for the window and for the board.

## Install

Download `InkForge.Setup.exe` from [Releases](https://github.com/aliteleb/inkforge/releases) and run it. It installs for your user only (no admin), adds a Start menu shortcut and opens `.inkb` and `.wboard` files. InkForge checks for updates once a day and can install them itself.

To uninstall, use Windows Settings → Apps. You can choose to keep your boards or delete them.

## Where your data lives

`%LOCALAPPDATA%\InkForge` — `boards\` (one JSON file per board, plus a `.bak` copy), `thumbs\`, `settings.json`. Deleted boards go to the Recycle Bin.

## Shortcuts

| Key | Tool |
|---|---|
| V | Select |
| H | Pan |
| P | Pen |
| I | Highlighter |
| E | Eraser |
| L | Lasso |
| R | Shape |
| A | Line / arrow |
| N | Sticky note |
| T | Text |
| K | Laser |

Ctrl+Z / Ctrl+Y undo and redo, Ctrl+C / Ctrl+V / Ctrl+D copy, paste and duplicate, Ctrl+S save, Ctrl+E export, Ctrl + wheel zoom, Space + drag pans, `?` shows every shortcut.

## Building from source

Needs Rust (stable, 2024 edition) on Windows.

```powershell
cargo build --release
```

`scripts\package.ps1` builds `dist\InkForge Setup.exe` (the setup is the app itself under a name with "setup" in it). `scripts\dev.ps1` runs a debug build.

For checks without touching the screen: `inkforge.exe --shot <page> <out.png> [ar] [template]` saves a picture of a page, and `inkforge.exe --bench [strokes]` times drawing.
