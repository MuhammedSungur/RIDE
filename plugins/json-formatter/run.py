#!/usr/bin/env python3
"""RIDE official plugin: validates and pretty-prints JSON text or files."""

import json
import sys


def main() -> int:
    raw_stdin = sys.stdin.read().strip()
    ctx = {}
    if raw_stdin:
        try:
            ctx = json.loads(raw_stdin)
        except json.JSONDecodeError as exc:
            sys.stdout.write(
                json.dumps(
                    {
                        "valid": False,
                        "error": f"Invalid plugin context JSON: {exc.msg}",
                        "line": exc.lineno,
                        "column": exc.colno,
                    },
                    indent=2,
                )
                + "\n"
            )
            return 0

    indent = ctx.get("indent", 2)
    sort_keys = bool(ctx.get("sort_keys", False))

    if "text" in ctx and isinstance(ctx["text"], str):
        source_text = ctx["text"]
    elif "file" in ctx and isinstance(ctx["file"], str):
        try:
            with open(ctx["file"], "r", encoding="utf-8") as f:
                source_text = f.read()
        except OSError as exc:
            sys.stdout.write(
                json.dumps({"valid": False, "error": str(exc)}, indent=2) + "\n"
            )
            return 0
    else:
        sys.stdout.write(
            json.dumps(
                {"valid": False, "error": "Provide 'text' or 'file' in context JSON"},
                indent=2,
            )
            + "\n"
        )
        return 0

    try:
        parsed = json.loads(source_text)
    except json.JSONDecodeError as exc:
        sys.stdout.write(
            json.dumps(
                {
                    "valid": False,
                    "error": exc.msg,
                    "line": exc.lineno,
                    "column": exc.colno,
                },
                indent=2,
            )
            + "\n"
        )
        return 0

    formatted = json.dumps(parsed, indent=indent, sort_keys=sort_keys, ensure_ascii=False)
    sys.stdout.write(
        json.dumps({"valid": True, "formatted": formatted}, indent=2, ensure_ascii=False)
        + "\n"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
