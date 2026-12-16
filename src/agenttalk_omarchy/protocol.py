"""Normalized JSONL state protocol between agenttalk-voice and the overlay."""

from __future__ import annotations

import json
from typing import Any
from urllib.parse import urlsplit

CANONICAL_STATES = frozenset({
    "starting",
    "listening",
    "processing",
    "speaking",
    "authorize",
    "error",
    "closing",
})

STATE_ALIASES = {
    "thinking": "processing",
    "replying": "speaking",
}


def normalize_state(state: str) -> str | None:
    """Map aliases to canonical overlay states, returning None if unknown."""
    key = state.strip().lower()
    key = STATE_ALIASES.get(key, key)
    return key if key in CANONICAL_STATES else None


def format_event(state: str, *, message: str = "", url: str = "") -> str:
    """Serialize a canonical state event as a single JSONL line."""
    canonical = normalize_state(state)
    if canonical is None:
        raise ValueError(f"Unsupported overlay state: {state!r}")
    payload: dict[str, Any] = {"type": "state", "state": canonical}
    if message:
        payload["message"] = message
    if url:
        payload["url"] = url
    return json.dumps(payload, ensure_ascii=False)


def parse_event_line(line: str) -> dict[str, str] | None:
    """Parse one stdout line from agenttalk-voice into a normalized state event."""
    text = line.strip()
    if not text or not text.startswith("{"):
        return None
    try:
        raw = json.loads(text)
    except json.JSONDecodeError:
        return None
    if not isinstance(raw, dict):
        return None

    event_type = raw.get("type")
    if event_type is not None and event_type != "state":
        return None

    raw_state = raw.get("state")
    if not isinstance(raw_state, str):
        return None

    canonical = normalize_state(raw_state)
    if canonical is None:
        return None

    event: dict[str, str] = {"type": "state", "state": canonical}
    message = raw.get("message")
    if isinstance(message, str) and message.strip():
        event["message"] = message.strip()
    url = raw.get("url")
    if isinstance(url, str) and url.strip():
        event["url"] = url.strip()
    return event


def is_allowed_auth_url(url: str, allowed_host: str = "") -> bool:
    """Allow only HTTPS authorization URLs, optionally pinned to one host."""
    parsed = urlsplit(url.strip())
    if parsed.scheme != "https" or not parsed.netloc:
        return False
    if allowed_host:
        return parsed.netloc.lower() == allowed_host.strip().lower()
    return True
