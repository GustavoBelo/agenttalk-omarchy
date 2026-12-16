# agenttalk-omarchy

Wayland/Hyprland floating orb overlay, shortcut integration, and audio-ducking
session controller for [AgentTalk](https://github.com/GustavoBelo/agenttalk-omarchy)
on Omarchy.

## Features

- **Floating Quickshell overlay (`overlay/shell.qml`):** anchors to the focused
  Hyprland monitor on `WlrLayer.Overlay` without stealing keyboard focus,
  showing live session states (`starting`, `listening`, `processing`,
  `speaking`, `authorize`, `error`, `closing`).
- **Same executable as the terminal:** controls `agenttalk-voice --events jsonl`
  directly (or any command set in `AGENTTALK_VOICE_CMD`), with a built-in
  `--simulate` mode for local validation.
- **Automatic playback ducking:** lowers unrelated PipeWire/PulseAudio playback
  streams via `pactl` while listening and restores them cleanly on exit.
- **Reversible Omarchy installation:** installs into XDG user directories and
  optionally manages a delimited block in `~/.config/hypr/bindings.lua` with
  clean rollback.

## Requirements

- Hyprland + Omarchy
- `quickshell` (`qs`)
- Python 3.10+ (standard library only)
- `pactl` (optional, for playback ducking)
- `agenttalk-voice` (optional when using `--simulate`)

## Quick manual validation (without touching your Super+E binding)

```sh
# 1. Start the overlay in simulation mode
./bin/agenttalk-overlay --toggle --simulate

# 2. Check live state via Quickshell IPC
./bin/agenttalk-overlay --status

# 3. Toggle it off cleanly
./bin/agenttalk-overlay --toggle
```

To test the simulator in a terminal directly:

```sh
PYTHONPATH=src python3 -m agenttalk_omarchy.simulator --cycles 1
```

To point the overlay at a real `agenttalk-voice` executable:

```sh
AGENTTALK_VOICE_CMD="agenttalk-voice --events jsonl" ./bin/agenttalk-overlay --toggle
```

## Reversible installation

Install the executable and QML assets into `~/.local/bin` and
`~/.local/share/agenttalk-omarchy` without modifying Hyprland bindings:

```sh
./scripts/install-omarchy.sh
```

Preview binding changes first with `--dry-run`, or bind a test shortcut:

```sh
./scripts/install-omarchy.sh --bind-key --key "SUPER + ALT + E" --simulate --dry-run
```

When ready to switch `SUPER + E` (commenting out any previous `SUPER + E`
binding reversibly):

```sh
./scripts/install-omarchy.sh --bind-key --replace-existing
```

To roll back everything (removes installed files and restores the previous
binding):

```sh
./scripts/uninstall-omarchy.sh
```

## Voice CLI contract

See [docs/voice-cli-contract.md](docs/voice-cli-contract.md) for the JSONL
event schema and lifecycle signals shared with `agenttalk-voice`.

## License

MIT License — see [LICENSE](LICENSE) and [NOTICE](NOTICE).
