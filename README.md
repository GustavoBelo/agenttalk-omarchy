# agenttalk-omarchy

Wayland/Hyprland floating voice orb, shortcut integration, and Rust
audio-ducking session controller for [AgentTalk](https://github.com/GustavoBelo/agenttalk-gateway)
on Omarchy.

## Features

- **Floating Quickshell overlay (`overlay/shell.qml`):** anchors to the focused
  Hyprland monitor on `WlrLayer.Overlay` without stealing keyboard focus
  (`WlrKeyboardFocus.None`), showing live session states (`starting`,
  `listening`, `processing`, `speaking`, `authorize`, `error`, `closing`).
- **Live engine badge & expandable drawer:** compact micro-pill below the orb
  showing the active voice engine and remaining Gemini/Vertex credit
  (`Gemini · $X.XX`, `GPT-Live`, or `Local · <worker>`). Clicking it opens a
  mini-drawer to switch engines (`Auto | Gemini | GPT-Live | Local`) and STT
  worker location (`Auto | Local | Omarchy | Mac`) live over `stdin` while
  updating `voice.json` atomically.
- **Native Rust controller (`agenttalk-overlay`):** instant hotkey startup,
  memory safety, Quickshell IPC controls (`--status`, `--set-stt`,
  `--set-engine`), and zero Python runtime dependency.
- **Same executable as the terminal:** controls
  [agenttalk-voice](https://github.com/GustavoBelo/agenttalk-voice) (`--events jsonl`)
  directly (or any command set in `AGENTTALK_VOICE_CMD`), with a built-in
  `--simulate` mode for local validation.
- **Automatic playback ducking:** lowers unrelated PipeWire/PulseAudio playback
  streams via `pactl` while listening and restores them cleanly on exit.
- **Reversible Omarchy installation:** installs into XDG user directories and
  optionally manages a delimited block in `~/.config/hypr/bindings.lua` with
  clean rollback.

## AgentTalk Ecosystem

- [agenttalk-gateway](https://github.com/GustavoBelo/agenttalk-gateway): authenticated multi-engine voice/text gateway with Vertex/AI Studio/Codex spend and quota guards.
- [agenttalk-voice](https://github.com/GustavoBelo/agenttalk-voice): full-duplex Rust voice client with 24 kHz live audio, distributed Whisper STT failover, and local Piper privacy.
- **agenttalk-omarchy** (this repo): Wayland/Hyprland floating orb overlay and session controller for Omarchy.

## Requirements

- Hyprland + Omarchy
- `quickshell` (`qs`)
- Rust toolchain (`cargo` / `rustc`) to build from source
- `pactl` (optional, for playback ducking)
- `agenttalk-voice` (optional when using `--simulate`)

## Build

```sh
cargo build --release
```

## Quick manual validation (without touching your Super+E binding)

```sh
# 1. Start the overlay in simulation mode
./target/release/agenttalk-overlay --toggle --simulate

# 2. Check live state via Quickshell IPC
./target/release/agenttalk-overlay --status

# 3. Toggle it off cleanly
./target/release/agenttalk-overlay --toggle
```

To test the built-in simulator in a terminal directly:

```sh
./target/release/agenttalk-overlay --simulate-engine --cycles 1
```

To point the overlay at a real `agenttalk-voice` executable:

```sh
AGENTTALK_VOICE_CMD="agenttalk-voice --events jsonl" ./target/release/agenttalk-overlay --toggle
```

## Reversible installation

Build and install the binary and QML overlay into `~/.local/bin` and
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

MIT License. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
