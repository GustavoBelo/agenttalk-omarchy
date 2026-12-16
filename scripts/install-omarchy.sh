#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

PREFIX_BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
PREFIX_SHARE="${XDG_DATA_HOME:-$HOME/.local/share}/agenttalk-omarchy"
HYPR_BINDINGS="${AGENTTALK_HYPR_BINDINGS:-${XDG_CONFIG_HOME:-$HOME/.config}/hypr/bindings.lua}"
BIN_SRC="${AGENTTALK_OVERLAY_BIN_SRC:-$REPO_ROOT/target/release/agenttalk-overlay}"

DRY_RUN=0
BIND_KEY=0
REPLACE_EXISTING=0
SIMULATE=0
KEY_COMBO="SUPER + E"

usage() {
  cat <<'EOF'
Usage: install-omarchy.sh [options]

Build and install agenttalk-omarchy (Rust binary + Quickshell overlay)
reversibly into XDG user directories. Does not modify
~/.config/hypr/bindings.lua unless --bind-key is passed.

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

ensure_binary() {
  if [[ -x "$BIN_SRC" ]]; then
    return 0
  fi
  if [[ "$DRY_RUN" -eq 1 ]]; then
    printf '[dry-run] cargo build --release --manifest-path %q\n' "$REPO_ROOT/Cargo.toml"
    return 0
  fi
  cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml"
}

install_files() {
  run_cmd mkdir -p "$PREFIX_BIN" "$PREFIX_SHARE/bin" "$PREFIX_SHARE/overlay"
  run_cmd rm -rf "$PREFIX_SHARE/overlay"
  run_cmd cp -a "$REPO_ROOT/overlay" "$PREFIX_SHARE/"
  run_cmd cp -f "$BIN_SRC" "$PREFIX_SHARE/bin/agenttalk-overlay"
  run_cmd chmod +x "$PREFIX_SHARE/bin/agenttalk-overlay"
  run_cmd ln -sfn "$PREFIX_SHARE/bin/agenttalk-overlay" "$PREFIX_BIN/agenttalk-overlay"
}

update_bindings() {
  local helper="$PREFIX_SHARE/bin/agenttalk-overlay"
  if [[ "$DRY_RUN" -eq 1 && -x "$BIN_SRC" ]]; then
    helper="$BIN_SRC"
  fi

  local bind_args=(--bind-hypr "$HYPR_BINDINGS" --key "$KEY_COMBO")
  if [[ "$SIMULATE" -eq 1 ]]; then
    bind_args+=(--simulate)
  fi
  if [[ "$REPLACE_EXISTING" -eq 1 ]]; then
    bind_args+=(--replace-existing)
  fi
  if [[ "$DRY_RUN" -eq 1 ]]; then
    bind_args+=(--dry-run)
  fi

  if [[ -x "$helper" ]]; then
    "$helper" "${bind_args[@]}"
  else
    printf '[dry-run] %q' "$helper"
    printf ' %q' "${bind_args[@]}"
    printf '\n'
  fi
}

ensure_binary
install_files
if [[ "$BIND_KEY" -eq 1 ]]; then
  update_bindings
else
  echo "Installed agenttalk-overlay to $PREFIX_BIN/agenttalk-overlay (Hyprland bindings untouched)."
  echo "Test manually first: agenttalk-overlay --toggle --simulate"
fi
