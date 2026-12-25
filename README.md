<p align="center">
  <img src="packaging/icons/dev.strata.Files.svg" width="84" height="84" alt="Strata Files icon">
</p>

<h1 align="center">Strata Files</h1>

<p align="center">
  A fast, native file manager for the Linux desktop — combining full GNOME Files parity with a Linear-inspired design system, written in Rust with <a href="https://github.com/anomalyco/rune">Rune</a>.
</p>

<p align="center">
  <img src="assets/screenshot.png" alt="Strata Files screenshot" width="100%">
</p>

---

## Overview

**Strata Files** (`dev.strata.Files`) is a keyboard-first, GPU-accelerated native Linux file manager built in Rust on top of the [Rune](https://github.com/anomalyco/rune) UI framework. Every surface, spacing token, typography scale, and interaction model is derived from the Linear design system — documented and bundled as a [FigCraft](https://formulae.brew.sh/formula/figcraft-cli) design file in [`design/linear-design-system.figcraft`](design/linear-design-system.figcraft).

It integrates cleanly with GNOME and Zorin OS desktops: it shares bookmarks, trash, and freedesktop thumbnails with GNOME Files, matches desktop MIME defaults across every file type, supports native Wayland/X11 drag-and-drop with external applications, and consumes **0% CPU when idle**.

---

## Features

### Full GNOME Files Parity
- **Views & navigation**: List and Grid views (`Ctrl+1` / `Ctrl+2`), zoom controls, multi-tab browsing with tab reordering and reopen-closed-tab (`Ctrl+Shift+T`), editable address bar (`Ctrl+L`, `/` or `~`), history (`Alt+Left` / `Alt+Right`), and parent navigation (`Alt+Up`).
- **File operations**: Copy, cut, paste, duplicate, move to, copy to, create folder/file, inline rename (`F2`), batch rename with live preview, symbolic links (`Ctrl+M`), and full undo/redo (`Ctrl+Z` / `Ctrl+Shift+Z`).
- **Smart conflict resolution**: Side-by-side comparison dialog when copying or moving onto an existing filename. Replaced files are sent to Trash so replacements can also be undone.
- **Archives**: Compress (`Ctrl+Shift+A`) and extract (`Ctrl+Shift+E` / Extract to…) across `.zip`, `.tar.gz`, `.tar.xz`, `.tar.zst`, `.7z`, and related formats.
- **Places & desktop integration**: Sidebar with Home, Recent (`recent:`), Starred (`starred:`), Trash (`trash:`) with restore/empty, shared GTK bookmarks (`~/.config/gtk-3.0/bookmarks`), removable drives via `udisks2`/`gvfs`, network servers (`sftp://`, `smb://`, etc.), and native drag-and-drop to and from GNOME Files and other apps (hold `Ctrl` to copy, hover over folders/tabs to spring-open, edge auto-scroll).
- **Metadata & system tools**: Properties and UNIX permissions dialog (`Ctrl+I` / `Alt+Enter`), file templates, freedesktop thumbnail generation (`~/.cache/thumbnails/`), "Open with…" app picker matching `gio` defaults, and Open in Terminal (`Ctrl+.`).

### Beyond GNOME Files
- **Command Palette (`Ctrl+K` / `Ctrl+Shift+P`)**: Fuzzy-search every command, folder, or file from anywhere in the window.
- **Split View (`F3`)**: Side-by-side dual panes with instant pane switching (`F6`) and cross-pane drag-and-drop.
- **Details Inspector (`F4`) & Quick Look (`Space`)**: Live preview for images, video, PDFs, text/code files, and archive contents without leaving the list.
- **In-view filtering & grouping**: Filter bars above every folder view and dynamic grouping by type, modified date, or size.
- **Content Search**: Search not only by filename, type, and date, but also inside file contents directly from the search bar (`Ctrl+F` / `Ctrl+Shift+F`).
- **Coloured Tags & Stars**: Assign colour-coded tags and stars (`Ctrl+Shift+S`) to organize across folders.
- **Checksums & Disk Usage**: Built-in file hash calculation (MD5, SHA-1, SHA-256) and per-folder disk usage breakdown (`Ctrl+U`).
- **Adaptive Dark & Light Themes**: Follows system appearance automatically, with instant manual toggle (`Ctrl+Shift+L`).

---

## Installation (Ubuntu / Zorin OS / Debian)

### Option 1: Install the `.deb` package (Recommended)

Download `strata-files_0.1.0_amd64.deb` from the [GitHub Releases](../../releases) page (or build it locally with `packaging/build-deb.sh`), then install with `apt`:

```sh
sudo apt install ./strata-files_0.1.0_amd64.deb
```

Once installed:
- Search for **Strata Files** (or **Files**) in the Zorin OS / GNOME application menu and click to launch.
- Or launch from the terminal:
  ```sh
  strata-files [folder | file | address ...]
  ```

### Set as Default File Manager (Optional)

To make Strata Files the default handler for opening folders across the desktop:

```sh
xdg-mime default dev.strata.Files.desktop inode/directory
```

To restore GNOME Files as the default:

```sh
xdg-mime default org.gnome.Nautilus.desktop inode/directory
```

### Uninstall

```sh
sudo apt remove strata-files
```

---

## CLI Usage

```text
strata-files [folder | file | address ...]
```

- Passing one or more directories opens each in a tab.
- Passing a file path opens its parent directory.
- Passing no arguments opens your home folder.
- Running `strata-files` while an instance is already open opens a new window in the existing process.

Supported URI schemes:

| Address | Destination |
| --- | --- |
| `file:///path/to/dir` | Local directory or file's parent directory |
| `recent:` | Recently used files |
| `starred:` | Starred items |
| `trash:` | System Trash |

Options:
- `-h`, `--help` — Print usage summary
- `-V`, `--version` — Print version information

---

## Keyboard Shortcuts

Press `Ctrl+?`, `Ctrl+/`, or `F1` inside Strata Files at any time to view the interactive shortcuts reference. Standard GNOME Files shortcuts work out of the box.

### Files

| Action | Shortcut |
| --- | --- |
| Open | `Enter`, `Alt+Down`, `Ctrl+O` |
| Open in new tab | `Ctrl+Enter` |
| Open in new window | `Shift+Enter` |
| Quick look | `Space` |
| Cut / Copy / Paste | `Ctrl+X` / `Ctrl+C` / `Ctrl+V` |
| Paste as symbolic link | `Ctrl+M` |
| Duplicate | `Ctrl+Shift+U` |
| Copy path | `Ctrl+Shift+C` |
| Move to… / Copy to… | `Ctrl+Shift+M` / `Ctrl+Shift+Y` |
| Rename / Batch rename | `F2` |
| Move to trash | `Delete` |
| Delete permanently | `Shift+Delete` |
| Compress… / Extract here | `Ctrl+Shift+A` / `Ctrl+Shift+E` |
| Star / Unstar | `Ctrl+Shift+S` |
| Properties | `Ctrl+I`, `Alt+Enter` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Shift+Z`, `Ctrl+Y` |
| New folder / New file | `Ctrl+Shift+N` / `Ctrl+Alt+N` |

### Navigation & Search

| Action | Shortcut |
| --- | --- |
| Back / Forward | `Alt+Left` (`Backspace`) / `Alt+Right` |
| Parent folder | `Alt+Up` |
| Home | `Alt+Home` |
| Go to location | `Ctrl+L` (or type `/` or `~`) |
| Reload | `F5`, `Ctrl+R` |
| Bookmark folder | `Ctrl+D` |
| Open in terminal | `Ctrl+.` |
| Show disk usage | `Ctrl+U` |
| Search this folder / Search home | `Ctrl+F` / `Ctrl+Shift+F` |

### Selection

| Action | Shortcut |
| --- | --- |
| Select all | `Ctrl+A` |
| Clear selection | `Ctrl+Shift+Space`, `Escape` |
| Invert selection | `Ctrl+Shift+I` |
| Select items matching pattern… | `Ctrl+S` |

### View, Tabs & Application

| Action | Shortcut |
| --- | --- |
| Command palette | `Ctrl+K`, `Ctrl+Shift+P` |
| List view / Grid view | `Ctrl+1` / `Ctrl+2` |
| Zoom in / Zoom out / Reset zoom | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |
| Show hidden files | `Ctrl+H` |
| Toggle sidebar | `F9`, `Ctrl+B` |
| Toggle details inspector | `F4`, `Ctrl+Shift+D` |
| Split view / Switch pane | `F3` / `F6` |
| Switch light & dark theme | `Ctrl+Shift+L` |
| New tab / Close tab / Reopen tab | `Ctrl+T` / `Ctrl+W` / `Ctrl+Shift+T` |
| Next tab / Previous tab | `Ctrl+Tab` (`Ctrl+PageDown`) / `Ctrl+Shift+Tab` (`Ctrl+PageUp`) |
| New window / Close window | `Ctrl+N` / `Ctrl+Q` |
| Settings | `Ctrl+,` |
| Keyboard shortcuts | `Ctrl+?`, `Ctrl+/`, `F1` |

---

## Performance

Strata Files went through three optimization passes, each checked against the test suite (now 100 tests) and a pixel-exact comparison of 46 screens.

### Third pass: before and after

Measured on a laptop with an i5-1235U and an NVMe SSD, with the same benchmark for both versions:

| Benchmark | Before | After |
| --- | --- | --- |
| 60 large photos (12 MP each) as a grid, first time | `6.3–7.0 s` | `2.3–2.6 s` |
| The same photos, every time after that | `6.3–7.0 s` | `0.3 s` |
| Show one changed file in a 100,000-file folder | `732 ms` | `68 ms` |
| Delete 1,000 files from the trash | `5.1 s` | `55 ms` |
| Window frozen while 3,500 of 18,500 files go to the trash | `1.38 s` | `10 ms` |
| Copy a tree of 30,000 small files | `1.24 s` | `0.54 s` |
| Arrow key with the details panel open, list view | `12.8 ms` | `5.1 ms` |
| Redraw a full-screen grid (1920 × 1080) | `5.9 ms` | `2.1 ms` |

What changed:

- **Photos**: a reduced copy of each large picture is kept in this program's own cache, up to 400 MB in all. The oldest go first.
- **Big folders**: when files change, only those files are read again, not the whole folder.
- **Trash**: deleting or restoring an item reads only that item's record, not the whole trash.
- **Copying**: up to four threads work side by side, each with a folder of its own. Large files still go one at a time.
- **Drawing**: rows, tiles and the sidebar are rebuilt only when what they show has changed.

### Earlier passes

Measured on a 100,000-file folder, except the search inside files. The two passes used different build settings, so compare values within a column:

| Benchmark | Pass 1 | Pass 2 |
| --- | --- | --- |
| Open 100,000-file folder | `1275 ms` → `794 ms` | `659 ms` → `360 ms` |
| Sort by type | `590 ms` → `327 ms` | `282 ms` → `63 ms` |
| Toggle hidden files | `114 ms` → `43 ms` | `22 ms` → `2 ms` |
| Search inside files | `637 ms` → `312 ms` | `212 ms` → `85 ms` |
| Idle background wake-ups | `39/min` → `0/min` | `0/min` (0% idle CPU) |

---

## Design System

The complete Linear-inspired design system lives in [`design/`](design/):

- [`design/linear-design-system.figcraft`](design/linear-design-system.figcraft) — Openable directly in [FigCraft](https://formulae.brew.sh/formula/figcraft-cli) with all tokens, typography scales, radii, spacing, elevation shadows, and components.
- [`design/tokens.json`](design/tokens.json) — Source-of-truth design tokens covering dark & light palettes (`bg/*`, `border/*`, `text/*`, `accent/*`, `status/*`), type ramp (`Inter` + `IBM Plex Mono`), radii, sizing, motion timing, and layered shadows.
- [`design/build_figcraft.py`](design/build_figcraft.py), [`design/tokens.py`](design/tokens.py), [`design/icons.py`](design/icons.py) — Generator scripts used to build the `.figcraft` artifact.

---

## Building from Source

### Prerequisites

- Rust toolchain managed by [rustup](https://rustup.rs) (the exact pinned toolchain is specified in [`rust-toolchain.toml`](rust-toolchain.toml)).
- Linux desktop runtime libraries: Wayland (`libwayland-client0`) or X11 (`libx11-6`), `libxkbcommon0`, `libglib2.0-bin`, `xdg-utils`, `tar`.
- Optional recommended tools for full desktop features: `gvfs`, `gvfs-backends`, `udisks2`, `7zip` / `p7zip-full`, `zip`, `unzip`, `xz-utils`, `zstd`, `ffmpeg`, `libgdk-pixbuf2.0-bin`, `poppler-utils`, `bubblewrap`.

### Commands

```sh
# Run in release mode
cargo run --release

# Run the full unit + real-UI integration test suite
cargo test

# Build the Debian package -> dist/strata-files_0.1.0_amd64.deb
# (fully optimized: takes about half an hour and 3 GB of memory)
packaging/build-deb.sh

# Package the last such build without recompiling
packaging/build-deb.sh --no-build
```

### Headless Scene Snapshots

Debug builds include an offscreen scene renderer for visual verification without a live desktop session:

```sh
cargo run -- --scene properties --theme light --settle --snap out.png
```

---

## Repository Structure

```text
.
├── assets/                     # App screenshot and project icon (icon.svg)
├── design/                     # FigCraft Linear design system & token generators
│   ├── linear-design-system.figcraft
│   ├── tokens.json
│   ├── tokens.py
│   ├── icons.py
│   └── build_figcraft.py
├── packaging/                  # Debian packaging, desktop entry, AppStream, man page, icons
│   ├── build-deb.sh
│   ├── control.in
│   ├── copyright
│   ├── dev.strata.Files.desktop
│   ├── dev.strata.Files.metainfo.xml
│   ├── strata-files.1
│   └── icons/                  # Scalable SVG + 16x16 through 512x512 PNG icons
├── src/
│   ├── main.rs                 # Entry point and single-instance handling
│   ├── lib.rs                  # Library root
│   ├── args.rs                 # CLI argument and URI scheme parser
│   ├── fs/                     # Filesystem engine: entries, search, ops, trash, archives,
│   │                           # thumbnails, MIME/apps, hashes, batch rename, places, tags
│   ├── app/                    # Application state, panes, jobs, actions, keyboard routing
│   └── ui/                     # Rune UI views, tokens, dialogs, command palette, scenes
├── tests/
│   └── interface.rs            # End-to-end UI interaction tests against real directories
├── Cargo.toml
├── Cargo.lock
└── rust-toolchain.toml
```

### Shared Desktop Paths

| Path | Purpose |
| --- | --- |
| `~/.config/strata-files/` | Strata Files preferences |
| `~/.config/gtk-3.0/bookmarks` | Sidebar bookmarks (shared with GNOME Files) |
| `~/.cache/thumbnails/` | Freedesktop thumbnails (shared with desktop apps) |
| `~/.cache/strata-files/thumbnails/` | Strata Files' own reduced pictures; safe to delete |
| `~/.local/share/Trash/` | Freedesktop Trash (shared with GNOME Files) |

---

## License

Licensed under the [MIT License](packaging/copyright). Bundled fonts (`Inter` and `IBM Plex Mono`) are licensed under [OFL-1.1](packaging/copyright).

---

Created in [T3 Code](https://t3.codes).
