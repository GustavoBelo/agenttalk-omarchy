"""Lower unrelated PipeWire/PulseAudio playback streams while listening."""

from __future__ import annotations

import json
import os
import subprocess
from typing import Callable

DEFAULT_APP_ID = "dev.agenttalk.voice"
DEFAULT_DUCK_FACTOR = 0.55


def run_pactl(*args: str) -> subprocess.CompletedProcess[str]:
    """Run pactl with a short timeout, returning a failed result if unavailable."""
    command = ["pactl", *args]
    try:
        return subprocess.run(
            command,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=2,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        return subprocess.CompletedProcess(command, 1, stdout="")


def stream_volumes(stream: dict) -> tuple[int, ...]:
    return tuple(channel["value"] for channel in stream["volume"].values())


class AudioDucking:
    """Temporarily attenuates other desktop playback streams during a voice session."""

    def __init__(
        self,
        session_group: int,
        *,
        app_id: str = DEFAULT_APP_ID,
        factor: float = DEFAULT_DUCK_FACTOR,
        node_prefixes: tuple[str, ...] = (),
        pactl_runner: Callable[..., subprocess.CompletedProcess[str]] = run_pactl,
    ) -> None:
        self.session_group = session_group
        self.app_id = app_id
        self.factor = max(0.0, min(1.0, factor))
        self.node_prefixes = tuple(p for p in node_prefixes if p)
        self._pactl = pactl_runner
        self.saved: dict[tuple[int, str], tuple[tuple[int, ...], tuple[int, ...]]] = {}

    def playback_streams(self) -> dict[tuple[int, str], dict] | None:
        result = self._pactl("-f", "json", "list", "sink-inputs")
        if result.returncode:
            return None
        try:
            items = json.loads(result.stdout)
        except json.JSONDecodeError:
            return None
        return {
            (s["index"], str(s.get("properties", {}).get("object.serial", ""))): s
            for s in items
            if isinstance(s, dict) and s.get("volume")
        }

    def is_own_stream(self, stream: dict) -> bool:
        props = stream.get("properties", {})
        if props.get("application.id") == self.app_id:
            return True
        node = props.get("node.name", "")
        if node == "echo-cancel-playback":
            return True
        if any(node.startswith(prefix) for prefix in self.node_prefixes):
            return True
        try:
            return os.getpgid(int(props["application.process.id"])) == self.session_group
        except (KeyError, ValueError, OSError):
            return False

    def lower(self) -> None:
        if self.factor >= 1.0:
            return
        streams = self.playback_streams()
        if streams is None:
            return
        for key, stream in streams.items():
            if key in self.saved or stream.get("mute") or self.is_own_stream(stream):
                continue
            original = stream_volumes(stream)
            lowered = tuple(round(volume * self.factor) for volume in original)
            if original != lowered:
                self.saved[key] = (original, lowered)
                res = self._pactl("set-sink-input-volume", str(key[0]), *map(str, lowered))
                if res.returncode:
                    self.saved.pop(key, None)

    def restore(self) -> None:
        if not self.saved:
            return
        streams = self.playback_streams() or {}
        for key, (original, lowered) in list(self.saved.items()):
            current = streams.get(key)
            if current is not None and stream_volumes(current) == lowered:
                self._pactl("set-sink-input-volume", str(key[0]), *map(str, original))
            self.saved.pop(key, None)
