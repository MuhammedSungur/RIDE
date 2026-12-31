#!/usr/bin/env python3
"""RIDE official plugin: scans a workspace for TODO, FIXME, and HACK comments."""

import json
import os
import re
import sys

SKIP_DIRS = {
    ".git",
    ".hg",
    ".svn",
    "target",
    "node_modules",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
}
MAX_FILE_BYTES = 2 * 1024 * 1024
TAG_RE = re.compile(r"\b(TODO|FIXME|HACK)\b(?:\s*[:\-]\s*|\s+)?(.*)")


def main() -> int:
    raw = sys.stdin.read().strip()
    ctx = {}
    if raw:
        try:
            ctx = json.loads(raw)
        except json.JSONDecodeError:
            ctx = {}

    root = ctx.get("workspace_root") or os.getcwd()
    root = os.path.abspath(root)
    max_items = int(ctx.get("max_items", 500))

    counts = {"TODO": 0, "FIXME": 0, "HACK": 0}
    items = []

    if os.path.isdir(root):
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS)
            for fname in sorted(filenames):
                full_path = os.path.join(dirpath, fname)
                try:
                    if os.path.getsize(full_path) > MAX_FILE_BYTES:
                        continue
                    with open(full_path, "rb") as fb:
                        sample = fb.read(4096)
                        if b"\x00" in sample:
                            continue
                    with open(full_path, "r", encoding="utf-8", errors="replace") as f:
                        rel_path = os.path.relpath(full_path, root)
                        for line_no, line in enumerate(f, start=1):
                            m = TAG_RE.search(line)
                            if not m:
                                continue
                            tag = m.group(1)
                            text = m.group(2).strip()
                            counts[tag] += 1
                            if len(items) < max_items:
                                items.append(
                                    {
                                        "file": rel_path,
                                        "line": line_no,
                                        "tag": tag,
                                        "text": text,
                                    }
                                )
                except OSError:
                    continue

    result = {
        "root": root,
        "count": sum(counts.values()),
        "counts": counts,
        "items": items,
    }
    sys.stdout.write(json.dumps(result, indent=2) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
