#!/usr/bin/env sh
set -eu

CTX="$(cat || true)"
ROOT="."

if [ -n "$CTX" ] && command -v python3 >/dev/null 2>&1; then
    PARSED="$(printf '%s' "$CTX" | python3 -c 'import json,sys
try:
    d=json.loads(sys.stdin.read())
    print(d.get("workspace_root") or "")
except Exception:
    pass' 2>/dev/null || true)"
    if [ -n "$PARSED" ]; then
        ROOT="$PARSED"
    fi
fi

if ! git -C "$ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    printf '{"is_git_repo":false,"branch":null,"commit_count":0,"top_authors":[]}\n'
    exit 0
fi

BRANCH="$(git -C "$ROOT" rev-parse --abbrev-ref HEAD 2>/dev/null || printf 'HEAD')"
COMMITS="$(git -C "$ROOT" rev-list --count HEAD 2>/dev/null || printf '0')"
AUTHORS_RAW="$(git -C "$ROOT" shortlog -sn --no-merges HEAD 2>/dev/null | head -n 5 || true)"

if command -v python3 >/dev/null 2>&1; then
    BRANCH="$BRANCH" COMMITS="$COMMITS" AUTHORS_RAW="$AUTHORS_RAW" python3 -c '
import json, os

authors = []
for line in os.environ.get("AUTHORS_RAW", "").splitlines():
    line = line.strip()
    if not line:
        continue
    parts = line.split(None, 1)
    if len(parts) == 2 and parts[0].isdigit():
        authors.append({"name": parts[1].strip(), "commits": int(parts[0])})

print(json.dumps({
    "is_git_repo": True,
    "branch": os.environ.get("BRANCH", ""),
    "commit_count": int(os.environ.get("COMMITS", "0") or 0),
    "top_authors": authors,
}, indent=2))
'
else
    printf '{"is_git_repo":true,"branch":"%s","commit_count":%s,"top_authors":[]}\n' "$BRANCH" "$COMMITS"
fi
