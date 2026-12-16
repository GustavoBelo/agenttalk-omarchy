"""Tests for protocol parsing, audio ducking, session runner, and reversible install."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[1]
SRC_DIR = REPO_ROOT / "src"
if str(SRC_DIR) not in sys.path:
    sys.path.insert(0, str(SRC_DIR))

from agenttalk_omarchy.ducking import AudioDucking
from agenttalk_omarchy.protocol import format_event, is_allowed_auth_url, normalize_state, parse_event_line


class ProtocolTests(unittest.TestCase):
    def test_canonical_and_alias_states(self) -> None:
        self.assertEqual(normalize_state("listening"), "listening")
        self.assertEqual(normalize_state("thinking"), "processing")
        self.assertEqual(normalize_state("replying"), "speaking")
        self.assertIsNone(normalize_state("unknown"))

    def test_parse_event_line_accepts_full_and_shorthand(self) -> None:
        ev1 = parse_event_line('{"type":"state","state":"processing","message":"Working"}')
        self.assertEqual(ev1, {"type": "state", "state": "processing", "message": "Working"})

        ev2 = parse_event_line('{"state":"replying"}')
        self.assertEqual(ev2, {"type": "state", "state": "speaking"})

        self.assertIsNone(parse_event_line("plain log line"))
        self.assertIsNone(parse_event_line('{"type":"metric","state":"listening"}'))
        self.assertIsNone(parse_event_line('{"type":"state","state":"bogus"}'))

    def test_format_event_and_auth_url_validation(self) -> None:
        encoded = format_event("authorize", url="https://auth.example.invalid/device")
        self.assertEqual(
            json.loads(encoded),
            {"type": "state", "state": "authorize", "url": "https://auth.example.invalid/device"},
        )
        self.assertTrue(is_allowed_auth_url("https://auth.example.invalid/device"))
        self.assertTrue(
            is_allowed_auth_url("https://auth.example.invalid/device", allowed_host="auth.example.invalid")
        )
        self.assertFalse(is_allowed_auth_url("http://auth.example.invalid/device"))
        self.assertFalse(
            is_allowed_auth_url("https://evil.example.invalid/device", allowed_host="auth.example.invalid")
        )


class DuckingTests(unittest.TestCase):
    def test_lower_and_restore_skips_own_stream(self) -> None:
        streams = [
            {
                "index": 10,
                "mute": False,
                "properties": {"application.id": "dev.agenttalk.voice", "object.serial": "1"},
                "volume": {"front-left": {"value": 65536}, "front-right": {"value": 65536}},
            },
            {
                "index": 20,
                "mute": False,
                "properties": {"application.id": "org.music.player", "object.serial": "2"},
                "volume": {"front-left": {"value": 60000}, "front-right": {"value": 60000}},
            },
        ]
        calls: list[tuple[str, ...]] = []

        def fake_pactl(*args: str) -> subprocess.CompletedProcess[str]:
            calls.append(args)
            if args == ("-f", "json", "list", "sink-inputs"):
                return subprocess.CompletedProcess(["pactl", *args], 0, stdout=json.dumps(streams))
            if args[:2] == ("set-sink-input-volume", "20"):
                left, right = int(args[2]), int(args[3])
                streams[1]["volume"]["front-left"]["value"] = left
                streams[1]["volume"]["front-right"]["value"] = right
                return subprocess.CompletedProcess(["pactl", *args], 0, stdout="")
            return subprocess.CompletedProcess(["pactl", *args], 1, stdout="")

        ducking = AudioDucking(session_group=999999, pactl_runner=fake_pactl)
        ducking.lower()
        self.assertEqual(streams[1]["volume"]["front-left"]["value"], 33000)
        self.assertEqual(streams[0]["volume"]["front-left"]["value"], 65536)

        ducking.restore()
        self.assertEqual(streams[1]["volume"]["front-left"]["value"], 60000)


class SessionAndInstallTests(unittest.TestCase):
    def test_simulated_session_emits_lifecycle_states(self) -> None:
        result = subprocess.run(
            [
                str(REPO_ROOT / "bin" / "agenttalk-overlay"),
                "--run",
                "--simulate",
                "--sim-step-ms",
                "60",
                "--sim-cycles",
                "1",
                "--no-duck",
            ],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=10,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        states = [json.loads(line)["state"] for line in result.stdout.splitlines() if line.strip()]
        self.assertEqual(states, ["starting", "listening", "processing", "speaking", "closing"])

    def test_reversible_install_and_uninstall_in_temp_home(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            hypr_dir = tmp_path / ".config" / "hypr"
            hypr_dir.mkdir(parents=True)
            bindings = hypr_dir / "bindings.lua"
            original_content = 'o.bind("SUPER + E", "Existing", "existing-cmd --toggle")\n'
            bindings.write_text(original_content, encoding="utf-8")

            env = dict(os.environ)
            env["HOME"] = str(tmp_path)
            env["XDG_CONFIG_HOME"] = str(tmp_path / ".config")
            env["XDG_DATA_HOME"] = str(tmp_path / ".local" / "share")
            env["XDG_BIN_HOME"] = str(tmp_path / ".local" / "bin")
            env.pop("AGENTTALK_HYPR_BINDINGS", None)

            # Without --replace-existing, conflicting binding must fail safely.
            conflict = subprocess.run(
                [str(REPO_ROOT / "scripts" / "install-omarchy.sh"), "--bind-key"],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                check=False,
            )
            self.assertNotEqual(conflict.returncode, 0)
            self.assertEqual(bindings.read_text(encoding="utf-8"), original_content)

            # With --replace-existing, installs and comments out previous binding reversibly.
            install = subprocess.run(
                [
                    str(REPO_ROOT / "scripts" / "install-omarchy.sh"),
                    "--bind-key",
                    "--replace-existing",
                    "--simulate",
                ],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                check=False,
            )
            self.assertEqual(install.returncode, 0, install.stderr)
            self.assertTrue((tmp_path / ".local" / "bin" / "agenttalk-overlay").is_symlink())
            updated = bindings.read_text(encoding="utf-8")
            self.assertIn("-- >>> agenttalk-omarchy >>>", updated)
            self.assertIn("-- [agenttalk-omarchy-replaced] ", updated)

            # Uninstall restores bindings.lua verbatim and removes installed files.
            uninstall = subprocess.run(
                [str(REPO_ROOT / "scripts" / "uninstall-omarchy.sh")],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                check=False,
            )
            self.assertEqual(uninstall.returncode, 0, uninstall.stderr)
            self.assertFalse((tmp_path / ".local" / "bin" / "agenttalk-overlay").exists())
            self.assertFalse((tmp_path / ".local" / "share" / "agenttalk-omarchy").exists())
            self.assertEqual(bindings.read_text(encoding="utf-8"), original_content)


if __name__ == "__main__":
    unittest.main()
