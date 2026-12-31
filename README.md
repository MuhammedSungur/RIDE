# RIDE

RIDE is a native, GPU-accelerated code editor and IDE written in Rust using `wgpu` and `glyphon`.

Repository: [github.com/MuhammedSungur/RIDE](https://github.com/MuhammedSungur/RIDE)

## Architecture

RIDE is organized as a Cargo workspace with five crates:

| Crate | Responsibility |
| --- | --- |
| `ride-core` | Rope-backed text buffers (`ropey`) with multi-cursor, folding, and large-file handling; configuration and themes; file tree; Git service; `.gitignore`-aware regex workspace search and replace; DAP client; plugin manager and registry; LSP/DAP toolchain manager; SSH remote workspace. |
| `ride-syntax` | Tree-sitter AST engine providing incremental parsing, syntax highlighting, code folding ranges, structural AST selection, and document outlines. |
| `ride-lsp` | JSON-RPC Language Server Protocol client supporting incremental and full document sync, completions, hover, go-to-definition, references, rename, code actions, symbols, signature help, formatting, and inlay hints. |
| `ride-render` | GPU-accelerated 2D renderer built on `wgpu` and `glyphon` with custom WGSL shaders for UI quads, text glyphs, and media textures. |
| `ride-app` | `winit` desktop application (`ride` binary) integrating the editor, split panes, command palette, sidebar panels, multi-tab PTY terminal, settings UI, and media preview. |

## Features

- **Tree-sitter AST**: Incremental syntax highlighting, structural selection expansion/shrinking, code folding, and document symbol outlines across Rust, Python, JavaScript, TypeScript, JSON, C, HTML, and CSS.
- **Language Server Protocol (LSP)**: Incremental and full document synchronization, autocomplete, hover documentation, go-to-definition, find references, symbol rename, code actions, document and workspace symbols, signature help, inlay hints, and document formatting.
- **Git Integration**: Stage/unstage files, stage all, commit staged changes, view inline file diffs, inspect blame, discard changes, and switch branches.
- **Workspace Search & Replace**: Ripgrep-style `.gitignore`-respecting search and replace across the workspace with regex, case-sensitivity, and whole-word toggles.
- **Editing & Navigation**: Multi-cursor editing (next occurrence, cursors above/below), split panes (vertical and horizontal), quick file open, command palette, and large-file mode.
- **Integrated Terminal**: Multi-tab PTY terminal emulator (`portable-pty` + `vt100`) with shell sessions, tab switching, and direct file run/test actions.
- **Debugger (DAP)**: Debug Adapter Protocol client supporting breakpoints, start/continue, step over/into/out, and session control.
- **Toolchain Manager**: Automatic detection and installation support for LSP servers and debug adapters (`rust-analyzer`, `pyright-langserver`, `typescript-language-server`, `clangd`, `gopls`, `codelldb`, `debugpy`).
- **Remote SSH Workspace**: Browse directories, read/write files, check Git branches, and execute commands over SSH (`ssh://user@host:port/path` or `user@host:/path`).
- **Plugin Ecosystem**: Manifest-driven plugins (`ride-plugin.toml`) with custom commands, keybindings, LSP server overrides, themes, and language associations. See [docs/PLUGINS.md](docs/PLUGINS.md).

## Keyboard Shortcuts

Global shortcuts use physical key codes so they work consistently across keyboard layouts.

| Action | Shortcut |
| --- | --- |
| Command Palette | `Ctrl+Shift+P` |
| Quick Open File | `Ctrl+P` |
| Open Folder | `Ctrl+K` |
| New File / New Window | `Ctrl+N` / `Ctrl+Shift+N` |
| Save / Close Tab | `Ctrl+S` / `Ctrl+W` |
| Find / Replace in File | `Ctrl+F` / `Ctrl+H` |
| Find in Workspace | `Ctrl+Shift+F` |
| Toggle Sidebar | `Ctrl+B` |
| Split Editor Vertically | `Ctrl+\` |
| Toggle Word Wrap | `Alt+Z` |
| Open Settings | `Ctrl+,` |
| Trigger Autocomplete | `Ctrl+Space` |
| Signature Help | `Ctrl+Shift+Space` |
| Show Hover Documentation | `Ctrl+Shift+H` |
| Go to Definition / Find References | `F12` / `Shift+F12` |
| Rename Symbol | `F2` |
| Code Actions / Quick Fix | `Ctrl+.` |
| Document / Workspace Symbols | `Ctrl+Shift+O` / `Ctrl+T` |
| Format Document | `Ctrl+Shift+I` |
| Add Next Occurrence | `Ctrl+D` |
| Add Cursor Above / Below | `Ctrl+Alt+Up` / `Ctrl+Alt+Down` |
| Clear Secondary Cursors | `Esc` |
| Expand / Shrink AST Selection | `Alt+Shift+Right` / `Alt+Shift+Left` |
| Toggle Terminal | ``Ctrl+` `` |
| New Terminal Tab | `Ctrl+Shift+T` |
| Debug Start / Continue | `F5` |
| Toggle Breakpoint | `F9` |
| Step Over / Into / Out | `F10` / `F11` / `Shift+F11` |
| Increase / Decrease Font Size | `Ctrl+=` / `Ctrl+-` |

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

## Plugins

RIDE supports extending commands, keybindings, LSP servers, themes, and language associations via local or Git-installed plugins. Read the plugin authoring guide in [docs/PLUGINS.md](docs/PLUGINS.md).

## License

Licensed under the MIT License.
