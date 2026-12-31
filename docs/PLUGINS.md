# RIDE Plugin Author Guide

RIDE plugins extend the editor with custom commands, keybindings, LSP server overrides, themes, and language associations using a declarative `ride-plugin.toml` manifest and a language-agnostic JSON stdin/stdout command protocol.

## Plugin Directories

RIDE discovers plugins from two locations, in order:

1. **Global**: `~/.config/ride/plugins/<plugin-dir>/`
2. **Workspace**: `<workspace>/.ride/plugins/<plugin-dir>/`

Each plugin lives in its own subdirectory containing a `ride-plugin.toml` file. If a workspace plugin declares the same `id` as a global plugin, the workspace plugin takes precedence.

## Manifest Schema (`ride-plugin.toml`)

```toml
# Required metadata
id = "example-plugin"
name = "Example Plugin"
version = "0.1.0"

# Optional metadata
description = "Short summary of what the plugin does."
enabled = true # defaults to true

# Custom commands exposed in the Command Palette and Plugins sidebar
[[commands]]
id = "example.hello"
title = "Example: Run Hello"
executable = "./run.py"   # relative paths (./ or containing /) resolve against the plugin directory; otherwise resolved via PATH
args = ["--json"]         # optional, defaults to []

# Custom keybindings
[[keybindings]]
key = "Ctrl+Alt+H"
command = "example.hello"
when = "editorFocus"      # optional

# LSP server overrides or additions
[[lsp_servers]]
language = "rust"
command = "rust-analyzer"
args = []                 # optional, defaults to []
root_markers = ["Cargo.toml"] # optional, defaults to []

# Custom themes (path is resolved relative to the plugin directory)
[[themes]]
name = "Example Dark"
path = "themes/example-dark.toml"

# Custom language associations
[[languages]]
name = "MyDSL"
extensions = ["mydsl", "dsl"] # optional, defaults to []
comment_prefix = "#"          # optional
```

### Field Reference

| Section | Field | Required | Default | Description |
| --- | --- | --- | --- | --- |
| Root | `id` | Yes | — | Unique plugin identifier (used for overrides, enable/disable, and uninstall). |
| Root | `name` | Yes | — | Human-readable display name. |
| Root | `version` | Yes | — | SemVer version string. |
| Root | `description` | No | `""` | Short description shown in the Plugins sidebar. |
| Root | `enabled` | No | `true` | Whether the plugin is enabled on load. |
| `[[commands]]` | `id` | Yes | — | Unique command identifier. |
| `[[commands]]` | `title` | Yes | — | Label shown in the Command Palette. |
| `[[commands]]` | `executable` | Yes | — | Script or binary to execute. |
| `[[commands]]` | `args` | No | `[]` | Command-line arguments passed to `executable`. |
| `[[keybindings]]` | `key` | Yes | — | Key chord string. |
| `[[keybindings]]` | `command` | Yes | — | Target command ID. |
| `[[keybindings]]` | `when` | No | `None` | Optional context condition. |
| `[[lsp_servers]]` | `language` | Yes | — | Language name handled by the server. |
| `[[lsp_servers]]` | `command` | Yes | — | Language server binary name or path. |
| `[[lsp_servers]]` | `args` | No | `[]` | Arguments passed to the language server. |
| `[[lsp_servers]]` | `root_markers` | No | `[]` | Filenames/directories used to detect workspace root. |
| `[[themes]]` | `name` | Yes | — | Theme display name. |
| `[[themes]]` | `path` | Yes | — | Path to the theme file, relative to the plugin directory. |
| `[[languages]]` | `name` | Yes | — | Language name. |
| `[[languages]]` | `extensions` | No | `[]` | File extensions without leading dots. |
| `[[languages]]` | `comment_prefix` | No | `None` | Line-comment prefix for toggle-comment support. |

## JSON Command Protocol

When RIDE executes a plugin command:

1. RIDE spawns `executable` with `args` and sets the process working directory to the plugin's root directory.
2. RIDE writes a JSON context object to `stdin` and closes `stdin`:
   ```json
   {
     "workspace": "/path/to/workspace",
     "file": "/path/to/workspace/src/main.rs"
   }
   ```
   `file` is `null` if no file-backed tab is active.
3. The plugin writes its result to `stdout` and exits with status `0`.
   - If `stdout` is valid JSON, RIDE parses it into `CommandOutput.json` alongside the raw `stdout` string.
   - If the process exits with a non-zero exit code, RIDE reports an error containing the exit code and trimmed `stderr`.

### Concrete Example

Directory layout:

```text
~/.config/ride/plugins/word-count/
├── ride-plugin.toml
└── run.py
```

`ride-plugin.toml`:

```toml
id = "word-count"
name = "Word Count"
version = "0.1.0"
description = "Counts lines and words in the active file."

[[commands]]
id = "word-count.active-file"
title = "Word Count: Active File"
executable = "./run.py"
```

`run.py` (`chmod +x run.py`):

```python
#!/usr/bin/env python3
import json
import sys
from pathlib import Path

ctx = json.load(sys.stdin)
file_path = ctx.get("file")
if not file_path:
    print(json.dumps({"error": "No active file"}))
    sys.exit(1)

text = Path(file_path).read_text(encoding="utf-8", errors="replace")
result = {
    "file": file_path,
    "lines": len(text.splitlines()),
    "words": len(text.split()),
}
print(json.dumps(result))
```

## Bundled Official Plugins & Registry

RIDE ships three official plugins in the repository under `plugins/`:

| Plugin | Path | Purpose |
| --- | --- | --- |
| `todo-scanner` | `plugins/todo-scanner/` | Scans the active workspace for `TODO`, `FIXME`, and `HACK` comments and returns structured JSON results. |
| `git-stats` | `plugins/git-stats/` | Reports current Git branch, commit count, and top authors for the workspace. |
| `json-formatter` | `plugins/json-formatter/` | Validates and pretty-prints JSON input or the active JSON file. |

### `plugins/registry.json` Format

Official and third-party catalogs are indexed in `plugins/registry.json`:

```json
{
  "plugins": [
    {
      "id": "todo-scanner",
      "name": "TODO Scanner",
      "version": "0.1.0",
      "description": "Scan workspace files for TODO, FIXME, and HACK markers.",
      "author": "RIDE Contributors",
      "tags": ["search", "productivity"],
      "source_path": "plugins/todo-scanner",
      "repo_url": "https://github.com/MuhammedSungur/RIDE",
      "min_ride_version": "0.3.0"
    }
  ]
}
```

`PluginRegistry::load_bundled(workspace_root)` loads `plugins/registry.json`, and `PluginRegistry::search(query)` filters entries by ID, name, description, or tags.

## Installing, Scaffolding, and Publishing

### Install a Plugin

- **From a local directory**: Copy the plugin directory into `~/.config/ride/plugins/` (or `<workspace>/.ride/plugins/`), or call `PluginManager::install_from_path(src_dir, target_plugins_dir)` which copies the directory, validates `ride-plugin.toml`, and reloads plugins.
- **From Git**: Clone a plugin repository into your plugins directory, or call `PluginManager::install_from_git(repo_url, target_plugins_dir)` which runs `git clone --depth 1`, validates `ride-plugin.toml`, and reloads plugins:
  ```bash
  git clone --depth 1 https://github.com/your-org/ride-my-plugin ~/.config/ride/plugins/ride-my-plugin
  ```
- **Reload in RIDE**: Run **Plugins: Reload Plugins** from the Command Palette (`Ctrl+Shift+P`) or click Reload in the Plugins sidebar.
- **Uninstall**: Delete the plugin directory or call `PluginManager::uninstall(id)`.

### Scaffold a New Plugin

Use `PluginManager::scaffold_plugin(target_dir, id, name)` to generate a starter plugin directory containing a valid `ride-plugin.toml` and an executable command script ready for customization.

### Publish via Git

1. Place `ride-plugin.toml` and your executable scripts (with executable permissions set via `chmod +x`) at the root of a public Git repository.
2. Test installation locally using `git clone --depth 1 <repo-url> ~/.config/ride/plugins/<id>` and verify the plugin loads and runs without errors in RIDE.
3. Optionally submit a pull request adding your plugin's metadata entry to `plugins/registry.json`.
