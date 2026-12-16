"""Simulated agenttalk-voice executable for terminal and overlay validation."""

from __future__ import annotations

import argparse
import os
import signal
import sys
import time

from .protocol import format_event

CYCLE_STEPS = (
    ("listening", ""),
    ("processing", ""),
    ("speaking", ""),
)


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="agenttalk-voice-sim",
        description="Simulate an agenttalk-voice session using the local JSONL contract.",
    )
    parser.add_argument(
        "--events",
        choices=("jsonl", "text"),
        default="text",
        help="Output format: jsonl for overlay control, text for terminal readability.",
    )
    parser.add_argument(
        "--step-ms",
        type=int,
        default=int(os.environ.get("AGENTTALK_SIM_STEP_MS", "1800")),
        help="Milliseconds between simulated state transitions.",
    )
    parser.add_argument(
        "--cycles",
        type=int,
        default=int(os.environ.get("AGENTTALK_SIM_CYCLES", "0")),
        help="Number of listen/process/speak cycles to run (0 means loop until stopped).",
    )
    return parser.parse_args(argv)


def emit(mode: str, state: str, message: str = "") -> None:
    if mode == "jsonl":
        print(format_event(state, message=message), flush=True)
    else:
        suffix = f": {message}" if message else ""
        print(f"[agenttalk-sim] state={state}{suffix}", flush=True)


def sleep_interruptible(seconds: float, should_stop) -> bool:
    deadline = time.monotonic() + max(0.0, seconds)
    while not should_stop():
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return False
        time.sleep(min(0.1, remaining))
    return True


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    stop = False

    def handle_signal(_signum: int, _frame) -> None:
        nonlocal stop
        stop = True

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, handle_signal)

    step_seconds = max(0.05, args.step_ms / 1000.0)
    emit(args.events, "starting")
    if sleep_interruptible(min(step_seconds, 0.4), lambda: stop):
        emit(args.events, "closing")
        return 0

    completed = 0
    while not stop:
        for state, message in CYCLE_STEPS:
            if stop:
                break
            emit(args.events, state, message)
            if sleep_interruptible(step_seconds, lambda: stop):
                break
        completed += 1
        if args.cycles > 0 and completed >= args.cycles:
            break

    emit(args.events, "closing")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
