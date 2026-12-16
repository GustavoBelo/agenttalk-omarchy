"""Overlay controller and session runner for AgentTalk on Omarchy/Hyprland."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import queue
import shlex
import signal
import subprocess
import sys
from threading import Thread

from .ducking import AudioDucking, DEFAULT_APP_ID, DEFAULT_DUCK_FACTOR
from .protocol import format_event, is_allowed_auth_url, parse_event_line

AUTH_MARKER = "AGENTTALK_OVERLAY_AUTH "


def repo_root() -> Path:
    """Resolve the repository or installed share root containing overlay/shell.qml."""
    env_root = os.environ.get("AGENTTALK_OMARCHY_ROOT")
    if env_root:
        return Path(env_root).expanduser().resolve()
    return Path(__file__).resolve().parents[2]


def shell_qml_path() -> Path:
    return repo_root() / "overlay" / "shell.qml"


def emit_state(state: str, *, message: str = "", url: str = "") -> None:
    print(format_event(state, message=message, url=url), flush=True)


def build_voice_command(args: argparse.Namespace) -> list[str]:
    """Resolve the voice executable command shared between terminal and overlay."""
    if args.simulate or os.environ.get("AGENTTALK_SIMULATE") == "1":
        cmd = [
            sys.executable,
            "-B",
            "-m",
            "agenttalk_omarchy.simulator",
            "--events",
            "jsonl",
        ]
        if args.sim_step_ms is not None:
            cmd.extend(["--step-ms", str(args.sim_step_ms)])
        if args.sim_cycles is not None:
            cmd.extend(["--cycles", str(args.sim_cycles)])
        return cmd

    raw_cmd = args.voice_cmd or os.environ.get("AGENTTALK_VOICE_CMD", "agenttalk-voice --events jsonl")
    return shlex.split(raw_cmd)


def run_browser_helper(url: str) -> int:
    allowed_host = os.environ.get("AGENTTALK_AUTH_HOST", "")
    if not is_allowed_auth_url(url, allowed_host=allowed_host):
        return 1
    print(AUTH_MARKER + url.strip(), flush=True)
    return 0


def run_session(args: argparse.Namespace) -> int:
    stop = False

    def stop_signal(_signum: int, _frame) -> None:
        nonlocal stop
        stop = True

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, stop_signal)

    voice_cmd = build_voice_command(args)
    env = dict(os.environ)
    src_dir = str(repo_root() / "src")
    existing_pythonpath = env.get("PYTHONPATH", "")
    env["PYTHONPATH"] = f"{src_dir}:{existing_pythonpath}" if existing_pythonpath else src_dir
    env["BROWSER"] = shlex.join([
        sys.executable,
        "-B",
        "-m",
        "agenttalk_omarchy.session",
        "--browser",
        "%s",
    ])
    env["PULSE_PROP"] = f"application.id={args.app_id}"

    try:
        session = subprocess.Popen(
            voice_cmd,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            start_new_session=True,
        )
    except FileNotFoundError:
        binary = voice_cmd[0] if voice_cmd else "agenttalk-voice"
        emit_state(
            "error",
            message=f"Voice command not found: {binary}. Set AGENTTALK_VOICE_CMD or use --simulate.",
        )
        return 1

    messages: queue.Queue[str | None] = queue.Queue()

    def read_stdout() -> None:
        assert session.stdout is not None
        for line in session.stdout:
            messages.put(line.rstrip())
        messages.put(None)

    Thread(target=read_stdout, daemon=True).start()

    prefixes = tuple(
        p.strip()
        for p in os.environ.get("AGENTTALK_AUDIO_NODE_PREFIXES", "").split(",")
        if p.strip()
    )
    ducking = AudioDucking(
        session.pid,
        app_id=args.app_id,
        factor=1.0 if args.no_duck else args.duck_factor,
        node_prefixes=prefixes,
    )

    last_state = "starting"
    last_error = ""
    ducking_active = False

    try:
        while not stop:
            if ducking_active:
                ducking.lower()
            try:
                line = messages.get(timeout=0.35)
            except queue.Empty:
                continue
            if line is None:
                break
            if line.startswith(AUTH_MARKER):
                url = line.removeprefix(AUTH_MARKER).strip()
                if is_allowed_auth_url(url, allowed_host=os.environ.get("AGENTTALK_AUTH_HOST", "")):
                    last_state = "authorize"
                    emit_state("authorize", url=url)
                continue

            event = parse_event_line(line)
            if event is None:
                continue

            state = event["state"]
            last_state = state
            if state == "listening":
                ducking_active = True
            elif state in ("closing", "error"):
                ducking_active = False
            if state == "error" and event.get("message"):
                last_error = event["message"]

            emit_state(
                state,
                message=event.get("message", ""),
                url=event.get("url", ""),
            )
    finally:
        if session.poll() is None:
            try:
                os.killpg(session.pid, signal.SIGTERM)
                session.wait(timeout=3)
            except ProcessLookupError:
                pass
            except subprocess.TimeoutExpired:
                try:
                    os.killpg(session.pid, signal.SIGKILL)
                    session.wait(timeout=2)
                except (ProcessLookupError, subprocess.TimeoutExpired):
                    pass
        ducking.restore()

    if not stop and last_state not in ("closing", "error"):
        exit_code = session.returncode
        if exit_code:
            emit_state(
                "error",
                message=last_error or f"Voice session exited with code {exit_code}.",
            )
            return exit_code
        emit_state("closing")
    return 0


def toggle_overlay(args: argparse.Namespace) -> int:
    shell = str(shell_qml_path())
    sent = subprocess.run(
        ["qs", "-p", shell, "ipc", "call", "agenttalk", "toggle"],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=False,
    )
    if sent.returncode == 0:
        return 0

    env = dict(os.environ)
    env["AGENTTALK_OMARCHY_ROOT"] = str(repo_root())
    if args.simulate:
        env["AGENTTALK_SIMULATE"] = "1"
    if args.voice_cmd:
        env["AGENTTALK_VOICE_CMD"] = args.voice_cmd
    if args.no_duck:
        env["AGENTTALK_NO_DUCK"] = "1"
    if args.sim_step_ms is not None:
        env["AGENTTALK_SIM_STEP_MS"] = str(args.sim_step_ms)
    if args.sim_cycles is not None:
        env["AGENTTALK_SIM_CYCLES"] = str(args.sim_cycles)

    os.execvpe("qs", ["qs", "-n", "-d", "-p", shell], env)
    return 0


def query_status() -> int:
    shell = str(shell_qml_path())
    result = subprocess.run(
        ["qs", "-p", shell, "ipc", "call", "agenttalk", "status"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        print('{"running": false}')
        return 1
    output = result.stdout.strip()
    print(output if output else '{"running": true}')
    return 0


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="agenttalk-overlay",
        description="AgentTalk Quickshell overlay controller for Omarchy and Hyprland.",
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--toggle", action="store_true", help="Toggle the Quickshell overlay.")
    mode.add_argument("--status", action="store_true", help="Query running overlay status via IPC.")
    mode.add_argument("--run", action="store_true", help="Run the voice session controller (default).")
    mode.add_argument("--browser", metavar="URL", help="Internal BROWSER hook for HTTPS auth URLs.")

    parser.add_argument(
        "--simulate",
        action="store_true",
        help="Use the built-in simulated voice engine instead of agenttalk-voice.",
    )
    parser.add_argument(
        "--sim-step-ms",
        type=int,
        default=None,
        help="Step interval in milliseconds when --simulate is enabled.",
    )
    parser.add_argument(
        "--sim-cycles",
        type=int,
        default=None,
        help="Number of listen/process/speak cycles in simulation mode (0 = loop).",
    )
    parser.add_argument(
        "--voice-cmd",
        default=None,
        help="Command used to start agenttalk-voice (overrides AGENTTALK_VOICE_CMD).",
    )
    parser.add_argument(
        "--app-id",
        default=os.environ.get("AGENTTALK_APP_ID", DEFAULT_APP_ID),
        help="PulseAudio/PipeWire application.id assigned to the voice session.",
    )
    parser.add_argument(
        "--duck-factor",
        type=float,
        default=float(os.environ.get("AGENTTALK_DUCK_FACTOR", str(DEFAULT_DUCK_FACTOR))),
        help="Playback volume multiplier while listening (default: 0.55).",
    )
    parser.add_argument(
        "--no-duck",
        action="store_true",
        default=os.environ.get("AGENTTALK_NO_DUCK") == "1",
        help="Disable playback audio ducking while listening.",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if args.browser is not None:
        return run_browser_helper(args.browser)
    if args.toggle:
        return toggle_overlay(args)
    if args.status:
        return query_status()
    try:
        return run_session(args)
    except (OSError, subprocess.SubprocessError, ValueError) as exc:
        emit_state("error", message=str(exc) or "Could not start or maintain the voice session.")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
