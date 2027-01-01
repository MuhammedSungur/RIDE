<div align="center">

<img src="assets/ride-logo.svg" alt="R.Ide/ Logo" width="460" />

### A native, GPU-accelerated code editor and IDE written in Rust

Built from the ground up with **`wgpu`**, **`glyphon`**, **`winit`**, and **Tree-sitter** — combining low-latency rendering, incremental AST intelligence, built-in LSP/DAP, PTY terminal, Git, and remote SSH workspaces.

<p>
  <a href="https://github.com/MuhammedSungur/RIDE/releases/latest"><img src="https://img.shields.io/github/v/release/MuhammedSungur/RIDE?style=for-the-badge&color=FF6B1A&label=Download" alt="Latest Release" /></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-Edition%202024-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust Edition 2024" /></a>
  <img src="https://img.shields.io/badge/GPU-wgpu%2024%20%2B%20glyphon-171A22?style=for-the-badge&logo=webgpu&logoColor=FF8A3D" alt="wgpu + glyphon" />
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/License-MIT-232836?style=for-the-badge" alt="MIT License" /></a>
</p>

<p>
  <a href="#download--install">Download</a> •
  <a href="#features">Features</a> •
  <a href="#architecture">Architecture</a> •
  <a href="#languages--toolchains">Languages & Toolchains</a> •
  <a href="#keyboard-shortcuts">Shortcuts</a> •
  <a href="#building-and-running">Build & Run</a> •
  <a href="#plugins">Plugins</a>
</p>

<br />

<img src="assets/screenshots/ride-main.png" alt="RIDE — GPU-accelerated Rust IDE with Explorer, Editor, Minimap, and Integrated Terminal" width="100%" />

<sub><i>RIDE v0.3 running the built-in Obsidian &amp; Orange theme with Explorer, Minimap, Git status, and integrated PTY terminal.</i></sub>

</div>

---

## Download & Install

Prebuilt installers and binaries for **Windows**, **Linux**, and **macOS** are available on the **[GitHub Releases](https://github.com/MuhammedSungur/RIDE/releases/latest)** page — no Rust toolchain required.

| Platform | Installer / Package | Notes |
| --- | --- | --- |
| **Windows (x86_64)** | `ride-*-x86_64-windows-setup.exe` | Standard Windows installer (Start Menu &amp; Desktop shortcuts) |
| **Windows (Portable)** | `ride-*-x86_64-windows-portable.zip` | Extract and run `ride.exe` |
| **Linux (Debian / Ubuntu)** | `ride-*-x86_64-linux.deb` | Install with `sudo dpkg -i ride-*-x86_64-linux.deb` |
| **Linux (Universal)** | `ride-*-x86_64-linux.AppImage` | `chmod +x ride-*.AppImage && ./ride-*.AppImage` |
| **Linux (Tarball)** | `ride-*-x86_64-linux.tar.gz` | Standalone binary + `.desktop` entry |
| **macOS (Apple Silicon)** | `ride-*-arm64-macos.dmg` | Drag `RIDE.app` into `Applications` |
| **macOS (Intel)** | `ride-*-x86_64-macos.dmg` | Drag `RIDE.app` into `Applications` |

> **macOS note:** Since the `.app` is not notarized with an Apple Developer certificate yet, on first launch you may need to right-click `RIDE.app` → **Open**, or run `xattr -cr /Applications/RIDE.app`.

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>⚡ GPU-Accelerated Core</h3>
      <ul>
        <li><strong>Custom <code>wgpu</code> + <code>glyphon</code> Renderer</strong>: Custom WGSL shaders for UI quads, crisp text glyphs, and media textures.</li>
        <li><strong>Rope-Backed Text Buffers</strong>: Powered by <code>ropey</code> with multi-cursor editing, code folding, split panes, and large-file mode.</li>
        <li><strong>Zero-Latency Editing</strong>: Physical key-code shortcuts, command palette, quick file open, and minimap navigation.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>🧠 AST &amp; Language Intelligence</h3>
      <ul>
        <li><strong>Tree-sitter AST Engine</strong>: Incremental syntax highlighting, structural AST selection expand/shrink, folding ranges, and document outlines.</li>
        <li><strong>Full LSP Client</strong>: Autocomplete, hover docs, go-to-definition, references, rename, code actions, signature help, inlay hints, and formatting.</li>
        <li><strong>Toolchain Manager</strong>: Auto-detects and installs LSP servers and DAP debuggers.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>🛠️ Integrated Dev Workflow</h3>
      <ul>
        <li><strong>Built-in PTY Terminal</strong>: Multi-tab terminal emulator (<code>portable-pty</code> + <code>vt100</code>) with direct file run/test actions.</li>
        <li><strong>Git Integration</strong>: Stage/unstage, stage all, commit, inline file diffs, blame inspection, discard changes, and branch switching.</li>
        <li><strong>DAP Debugger</strong>: Breakpoints, start/continue, step over/into/out, and session control.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>🌐 Search, Remote &amp; Plugins</h3>
      <ul>
        <li><strong>Workspace Search &amp; Replace</strong>: Ripgrep-style <code>.gitignore</code>-aware regex search with case and whole-word toggles.</li>
        <li><strong>Remote SSH Workspaces</strong>: Browse directories, read/write files, check Git branches, and run commands over SSH (<code>ssh://user@host:port/path</code>).</li>
        <li><strong>Plugin Ecosystem</strong>: Manifest-driven plugins (<code>ride-plugin.toml</code>) for custom commands, keybindings, themes, and LSP overrides.</li>
      </ul>
    </td>
  </tr>
</table>

---

## Architecture

RIDE is organized as a modular Cargo workspace with five specialized crates:

```mermaid
flowchart TB
    App["ride-app<br/>(winit Desktop Shell, UI, Panes, Settings)"]
    Render["ride-render<br/>(wgpu + glyphon GPU Renderer & WGSL Shaders)"]
    Core["ride-core<br/>(Ropey Buffers, Git, Search, PTY, DAP, SSH, Plugins)"]
    Syntax["ride-syntax<br/>(Tree-sitter AST, Highlighting, Folding, Outlines)"]
    LSP["ride-lsp<br/>(JSON-RPC Client, Completions, Diagnostics, Actions)"]

    App --> Render
    App --> Core
    App --> Syntax
    App --> LSP
    LSP -. "Language Metadata" .-> Syntax
    Core -. "Themes & Config" .-> Render
```

| Crate | Responsibility |
| --- | --- |
| `ride-core` | Rope-backed text buffers (`ropey`) with multi-cursor, folding, and large-file handling; configuration and themes; file tree; Git service; `.gitignore`-aware regex workspace search and replace; DAP client; plugin manager and registry; LSP/DAP toolchain manager; SSH remote workspace. |
| `ride-syntax` | Tree-sitter AST engine providing incremental parsing, syntax highlighting, code folding ranges, structural AST selection, and document outlines. |
| `ride-lsp` | JSON-RPC Language Server Protocol client supporting incremental and full document sync, completions, hover, go-to-definition, references, rename, code actions, symbols, signature help, formatting, and inlay hints. |
| `ride-render` | GPU-accelerated 2D renderer built on `wgpu` and `glyphon` with custom WGSL shaders for UI quads, text glyphs, and media textures. |
| `ride-app` | `winit` desktop application (`ride` binary) integrating the editor, split panes, command palette, sidebar panels, multi-tab PTY terminal, settings UI, and media preview. |

---

## Languages & Toolchains

RIDE pairs built-in **Tree-sitter** grammars with automatic **LSP** and **DAP** toolchain detection:

| Language | Tree-sitter AST | Language Server (LSP) | Debugger (DAP) |
| --- | :---: | --- | :---: |
| **Rust** | ✅ | `rust-analyzer` | `codelldb` |
| **Python** | ✅ | `pyright-langserver` / `basedpyright-langserver` | `debugpy` |
| **TypeScript / JavaScript** | ✅ | `typescript-language-server` | — |
| **C / C++** | ✅ *(C grammar)* | `clangd` | `codelldb` |
| **Go** | — | `gopls` | — |
| **HTML / CSS / JSON** | ✅ | — | — |

---

## Keyboard Shortcuts

Global shortcuts use physical key codes so they work consistently across keyboard layouts.

| Action | Shortcut | Action | Shortcut |
| --- | --- | --- | --- |
| Command Palette | `Ctrl+Shift+P` | Trigger Autocomplete | `Ctrl+Space` |
| Quick Open File | `Ctrl+P` | Signature Help | `Ctrl+Shift+Space` |
| Open Folder | `Ctrl+K` | Show Hover Documentation | `Ctrl+Shift+H` |
| New File / New Window | `Ctrl+N` / `Ctrl+Shift+N` | Go to Definition / References | `F12` / `Shift+F12` |
| Save / Close Tab | `Ctrl+S` / `Ctrl+W` | Rename Symbol | `F2` |
| Find / Replace in File | `Ctrl+F` / `Ctrl+H` | Code Actions / Quick Fix | `Ctrl+.` |
| Find in Workspace | `Ctrl+Shift+F` | Document / Workspace Symbols | `Ctrl+Shift+O` / `Ctrl+T` |
| Toggle Sidebar | `Ctrl+B` | Format Document | `Ctrl+Shift+I` |
| Split Editor Vertically | `Ctrl+\` | Add Next Occurrence | `Ctrl+D` |
| Toggle Word Wrap | `Alt+Z` | Add Cursor Above / Below | `Ctrl+Alt+Up` / `Ctrl+Alt+Down` |
| Open Settings | `Ctrl+,` | Clear Secondary Cursors | `Esc` |
| Toggle Terminal | ``Ctrl+` `` | Expand / Shrink AST Selection | `Alt+Shift+Right` / `Alt+Shift+Left` |
| New Terminal Tab | `Ctrl+Shift+T` | Debug Start / Continue | `F5` |
| Toggle Breakpoint | `F9` | Step Over / Into / Out | `F10` / `F11` / `Shift+F11` |
| Increase / Decrease Font Size | `Ctrl+=` / `Ctrl+-` | | |

---

## Building and Running

### Prerequisites

- Rust toolchain supporting **Edition 2024** (Rust 1.85+).
- On Linux (Debian/Ubuntu), install the native windowing, audio, and build dependencies:

```bash
sudo apt-get update
sudo apt-get install -y \
  pkg-config \
  libasound2-dev \
  libxkbcommon-dev \
  libwayland-dev \
  libx11-dev \
  libxcursor-dev \
  libxi-dev \
  libxrandr-dev
```

### Build & Run

```bash
cargo run --release
```

### Test

```bash
cargo test --workspace
```

---

## Plugins

RIDE supports extending commands, keybindings, LSP servers, themes, and language associations via local or Git-installed plugins (`ride-plugin.toml`).

Read the full plugin authoring guide in **[docs/PLUGINS.md](docs/PLUGINS.md)**.

---

## License

Licensed under the [MIT License](Cargo.toml).
