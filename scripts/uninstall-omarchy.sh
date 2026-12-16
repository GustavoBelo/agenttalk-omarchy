#!/usr/bin/env bash
set -euo pipefail

PREFIX_BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
PREFIX_SHARE="${XDG_DATA_HOME:-$HOME/.local/share}/agenttalk-omarchy"
HYPR_BINDINGS="${AGENTTALK_HYPR_BINDINGS:-${XDG_CONFIG_HOME:-$HOME/.config}/hypr/bindings.lua}"

DRY_RUN=0

usage() {
  cat <<'EOF'
Usage: uninstall-omarchy.sh [options]

Reversibly remove agenttalk-omarchy from XDG user directories and restore
any managed binding block in ~/.config/hypr/bindings.lua.

Options:
  --dry-run   Print planned actions without modifying files
  -h, --help  Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
done

run_cmd() {
  if [[ "$DRY_RUN" -eq 1 ]]; then
    printf '[dry-run]'
    printf ' %q' "$@"
    printf '\n'
  else
    "$@"
  fi
}

if [[ -L "$PREFIX_BIN/agenttalk-overlay" ]]; then
  target="$(readlink -f "$PREFIX_BIN/agenttalk-overlay" 2>/dev/null || true)"
  if [[ "$target" == "$PREFIX_SHARE/bin/agenttalk-overlay" || -z "$target" ]]; then
    run_cmd rm -f "$PREFIX_BIN/agenttalk-overlay"
  fi
fi

if [[ -d "$PREFIX_SHARE" ]]; then
  run_cmd rm -rf "$PREFIX_SHARE"
fi

if [[ -f "$HYPR_BINDINGS" ]]; then
  python3 - "$HYPR_BINDINGS" "$DRY_RUN" <<'PY'
from pathlib import Path
import re
import sys

bindings_path = Path(sys.argv[1])
dry_run = sys.argv[2] == "1"

START = "-- >>> agenttalk-omarchy >>>"
END = "-- <<< agenttalk-omarchy <<<"
REPLACED_PREFIX = "-- [agenttalk-omarchy-replaced] "

original = bindings_path.read_text(encoding="utf-8")
updated = re.sub(
    rf"\n*{re.escape(START)}\n.*?{re.escape(END)}\n*",
    "\n",
    original,
    flags=re.DOTALL,
)

restored_lines = []
for line in updated.splitlines():
    if line.startswith(REPLACED_PREFIX):
        restored_lines.append(line.removeprefix(REPLACED_PREFIX))
    else:
        restored_lines.append(line)

new_content = "\n".join(restored_lines).rstrip("\n") + ("\n" if restored_lines else "")

if new_content == original:
    print(f"No managed agenttalk-omarchy block found in {bindings_path}.")
    raise SystemExit(0)

if dry_run:
    print(f"[dry-run] restore {bindings_path}")
    raise SystemExit(0)

bindings_path.write_text(new_content, encoding="utf-8")
print(f"Restored {bindings_path}.")
PY
fi

echo "Uninstalled agenttalk-omarchy."
