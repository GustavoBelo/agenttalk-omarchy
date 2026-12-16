#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

PREFIX_BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
PREFIX_SHARE="${XDG_DATA_HOME:-$HOME/.local/share}/agenttalk-omarchy"
HYPR_BINDINGS="${AGENTTALK_HYPR_BINDINGS:-${XDG_CONFIG_HOME:-$HOME/.config}/hypr/bindings.lua}"

DRY_RUN=0
BIND_KEY=0
REPLACE_EXISTING=0
SIMULATE=0
KEY_COMBO="SUPER + E"

usage() {
  cat <<'EOF'
Usage: install-omarchy.sh [options]

Install agenttalk-omarchy reversibly into XDG user directories.
Does not modify ~/.config/hypr/bindings.lua unless --bind-key is passed.

Options:
  --bind-key            Add a managed binding block to Hyprland bindings.lua
  --key "<combo>"       Keybinding to register with --bind-key (default: "SUPER + E")
  --replace-existing    Comment out an existing binding for the same key (reversible)
  --simulate            Configure the keybinding to run in --simulate mode
  --dry-run             Print planned actions without writing files
  -h, --help            Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bind-key) BIND_KEY=1; shift ;;
    --key) KEY_COMBO="${2:?missing value for --key}"; shift 2 ;;
    --replace-existing) REPLACE_EXISTING=1; shift ;;
    --simulate) SIMULATE=1; shift ;;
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

install_files() {
  run_cmd mkdir -p "$PREFIX_BIN" "$PREFIX_SHARE"
  run_cmd rm -rf "$PREFIX_SHARE/bin" "$PREFIX_SHARE/src" "$PREFIX_SHARE/overlay"
  run_cmd cp -a "$REPO_ROOT/bin" "$REPO_ROOT/src" "$REPO_ROOT/overlay" "$PREFIX_SHARE/"
  run_cmd chmod +x "$PREFIX_SHARE/bin/agenttalk-overlay"
  run_cmd ln -sfn "$PREFIX_SHARE/bin/agenttalk-overlay" "$PREFIX_BIN/agenttalk-overlay"
}

update_bindings() {
  local cmd_str="agenttalk-overlay --toggle"
  if [[ "$SIMULATE" -eq 1 ]]; then
    cmd_str="agenttalk-overlay --toggle --simulate"
  fi

  python3 - "$HYPR_BINDINGS" "$KEY_COMBO" "$cmd_str" "$REPLACE_EXISTING" "$DRY_RUN" <<'PY'
from pathlib import Path
import re
import sys

bindings_path = Path(sys.argv[1])
key_combo = sys.argv[2]
cmd_str = sys.argv[3]
replace_existing = sys.argv[4] == "1"
dry_run = sys.argv[5] == "1"

START = "-- >>> agenttalk-omarchy >>>"
END = "-- <<< agenttalk-omarchy <<<"
REPLACED_PREFIX = "-- [agenttalk-omarchy-replaced] "

original = bindings_path.read_text(encoding="utf-8") if bindings_path.exists() else ""

# Strip existing managed block first so installation is idempotent.
cleaned = re.sub(
    rf"\n?{re.escape(START)}\n.*?{re.escape(END)}\n?",
    "\n",
    original,
    flags=re.DOTALL,
)

key_pattern = re.compile(rf'^(\s*o\.bind\(\s*"{re.escape(key_combo)}")')
lines = cleaned.splitlines()
conflict_indices = [i for i, line in enumerate(lines) if key_pattern.search(line)]

if conflict_indices and not replace_existing:
    print(
        f"Existing binding for {key_combo!r} found in {bindings_path}. "
        "Pass --replace-existing to comment it out reversibly, or choose another --key.",
        file=sys.stderr,
    )
    raise SystemExit(1)

if conflict_indices and replace_existing:
    for idx in conflict_indices:
        lines[idx] = REPLACED_PREFIX + lines[idx]

managed_block = [
    START,
    f'o.bind("{key_combo}", "AgentTalk", "{cmd_str}")',
    END,
]

body = "\n".join(lines).rstrip("\n")
new_content = (body + "\n\n" if body else "") + "\n".join(managed_block) + "\n"

if dry_run:
    print(f"[dry-run] update {bindings_path} with binding for {key_combo}: {cmd_str}")
    raise SystemExit(0)

bindings_path.parent.mkdir(parents=True, exist_ok=True)
backup_path = bindings_path.with_name(bindings_path.name + ".agenttalk.bak")
if bindings_path.exists() and not backup_path.exists():
    backup_path.write_text(original, encoding="utf-8")
bindings_path.write_text(new_content, encoding="utf-8")
print(f"Updated {bindings_path} (reversible managed block for {key_combo}).")
PY
}

install_files
if [[ "$BIND_KEY" -eq 1 ]]; then
  update_bindings
else
  echo "Installed agenttalk-overlay to $PREFIX_BIN/agenttalk-overlay (Hyprland bindings untouched)."
  echo "Test manually first: agenttalk-overlay --toggle --simulate"
fi
