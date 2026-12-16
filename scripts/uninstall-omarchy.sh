#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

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

find_helper() {
  for candidate in \
    "$PREFIX_SHARE/bin/agenttalk-overlay" \
    "$PREFIX_BIN/agenttalk-overlay" \
    "${AGENTTALK_OVERLAY_BIN_SRC:-}" \
    "$REPO_ROOT/target/release/agenttalk-overlay" \
    "$REPO_ROOT/target/debug/agenttalk-overlay"; do
    if [[ -n "$candidate" && -x "$candidate" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done
  return 1
}

if [[ -f "$HYPR_BINDINGS" ]]; then
  if helper="$(find_helper)"; then
    unbind_args=(--unbind-hypr "$HYPR_BINDINGS")
    if [[ "$DRY_RUN" -eq 1 ]]; then
      unbind_args+=(--dry-run)
    fi
    "$helper" "${unbind_args[@]}"
  else
    echo "Warning: agenttalk-overlay binary not found; cannot restore $HYPR_BINDINGS automatically." >&2
  fi
fi

if [[ -L "$PREFIX_BIN/agenttalk-overlay" ]]; then
  target="$(readlink -f "$PREFIX_BIN/agenttalk-overlay" 2>/dev/null || true)"
  if [[ "$target" == "$PREFIX_SHARE/bin/agenttalk-overlay" || -z "$target" ]]; then
    run_cmd rm -f "$PREFIX_BIN/agenttalk-overlay"
  fi
fi

if [[ -d "$PREFIX_SHARE" ]]; then
  run_cmd rm -rf "$PREFIX_SHARE"
fi

echo "Uninstalled agenttalk-omarchy."
