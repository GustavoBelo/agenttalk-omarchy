# Local CLI Contract (`agenttalk-omarchy` <-> `agenttalk-voice`)

`agenttalk-omarchy` controls the **exact same executable** that a user runs from
the terminal (`agenttalk-voice`). The overlay does not require a separate daemon
or a private IPC protocol for the voice engine.

## Launching the voice executable

By default, `agenttalk-overlay --run` starts:

```sh
agenttalk-voice --events jsonl
```

The command can be overridden via `--voice-cmd "<cmd>"` or the
`AGENTTALK_VOICE_CMD` environment variable.

When `agenttalk-voice` runs interactively in a terminal without `--events jsonl`,
it may emit human-readable text. When invoked with `--events jsonl`, it emits
newline-delimited JSON objects on `stdout` so the overlay can reflect live
session state.

## Environment variables passed by the overlay

- `PULSE_PROP=application.id=dev.agenttalk.voice` (configurable via `--app-id`):
  tags PipeWire/PulseAudio playback streams created by the voice executable so
  desktop audio ducking lowers other apps while leaving AgentTalk at full
  volume.
- `BROWSER=<agenttalk-overlay --browser %s>`: optional hook allowing the voice
  executable to surface HTTPS device/OAuth authorization URLs as a clickable
  pill on the overlay instead of stealing focus unexpectedly.

## Stdout JSONL events (voice -> overlay)

Each line on `stdout` is one JSON object. Non-JSON lines (or unknown event
types) are ignored safely by the overlay controller.

```json
{"type": "state", "state": "starting"}
{"type": "state", "state": "listening"}
{"type": "state", "state": "processing"}
{"type": "state", "state": "speaking"}
{"type": "state", "state": "authorize", "url": "https://example.invalid/auth"}
{"type": "state", "state": "error", "message": "Microphone unavailable"}
{"type": "state", "state": "closing"}
```

Shorthand objects without `"type"` (e.g. `{"state": "listening"}`) are also
accepted.

### Canonical states

| State        | Aliases     | Overlay meaning                                                |
|--------------|-------------|----------------------------------------------------------------|
| `starting`   | —           | Session is initializing audio/models/gateway connection.       |
| `listening`  | —           | Microphone active; triggers playback ducking on other streams. |
| `processing` | `thinking`  | Transcribing or waiting for the agent response.                |
| `speaking`   | `replying`  | Synthesizing or playing back the spoken reply.                 |
| `authorize`  | —           | Shows a clickable pill to open an HTTPS `url` in the browser.  |
| `error`      | —           | Shows an error state and optional `message`.                   |
| `closing`    | —           | Session is shutting down cleanly; overlay exits.               |

## Lifecycle control (overlay -> voice)

- The overlay launches the voice executable in its own process group
  (`start_new_session=True`).
- Toggling the overlay off sends `SIGTERM` to the voice process group (followed
  by `SIGKILL` after 3 seconds if it does not exit) and restores any ducked
  desktop audio streams.
- `agenttalk-voice` should handle `SIGTERM` / `SIGINT` cleanly, emit
  `{"type": "state", "state": "closing"}`, release audio devices, and exit `0`.

## Built-in simulator

Before `agenttalk-voice` is installed, you can validate the exact same contract
using the built-in Rust simulator:

```sh
# Terminal mode (human-readable)
./target/release/agenttalk-overlay --simulate-engine

# JSONL mode (same stdout format as agenttalk-voice --events jsonl)
./target/release/agenttalk-overlay --simulate-engine --events jsonl --cycles 1

# Controlled by the Quickshell overlay
./target/release/agenttalk-overlay --toggle --simulate
```
