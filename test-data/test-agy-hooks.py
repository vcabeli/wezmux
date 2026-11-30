#!/usr/bin/env python3
"""Regression tests for bin/hooks/agy/* and bin/install-agy-hooks.sh."""

import json
import os
import pathlib
import sqlite3
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
AGY_HOOKS = ROOT / "bin" / "hooks" / "agy"
INSTALLER = ROOT / "bin" / "install-agy-hooks.sh"


def make_summaries_db(state_dir: pathlib.Path, rows: list[tuple[str, str, str]]) -> None:
    db = state_dir / "conversation_summaries.db"
    conn = sqlite3.connect(db)
    conn.execute(
        """
        CREATE TABLE conversation_summaries (
            conversation_id TEXT PRIMARY KEY,
            title TEXT NOT NULL DEFAULT "",
            preview TEXT NOT NULL DEFAULT ""
        )
        """
    )
    conn.executemany(
        "INSERT INTO conversation_summaries (conversation_id, title, preview) VALUES (?, ?, ?)",
        rows,
    )
    conn.commit()
    conn.close()


def run_hook(
    script: str,
    payload: dict,
    tty_file: pathlib.Path,
    state_dir: pathlib.Path,
    extra_env: dict | None = None,
) -> tuple[dict, str]:
    env = os.environ.copy()
    env["WEZMUX_HOOK_TTY"] = str(tty_file)
    env["AGY_STATE_DIR"] = str(state_dir)
    if extra_env:
        env.update(extra_env)
    tty_file.write_text("", encoding="utf-8")
    proc = subprocess.run(
        [str(AGY_HOOKS / script)],
        input=json.dumps(payload),
        text=True,
        capture_output=True,
        env=env,
        check=True,
    )
    return json.loads(proc.stdout), tty_file.read_text(encoding="utf-8")


class AgyHooksTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.tmp_path = pathlib.Path(self.tmp.name)
        self.state_dir = self.tmp_path / "state"
        self.state_dir.mkdir()
        self.tty_file = self.tmp_path / "tty.out"

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_session_start_injects_inline_prompt_only_inside_wezmux(self) -> None:
        make_summaries_db(
            self.state_dir,
            [("conv-1", "Workspace Previews", "fallback prompt")],
        )
        payload = {
            "conversationId": "conv-1",
            "lastUserInput": "fallback prompt",
        }

        out, osc = run_hook(
            "on-session-start.sh",
            payload,
            self.tty_file,
            self.state_dir,
            {"WEZMUX": "1"},
        )
        self.assertIn("injectSteps", out)
        prompt = out["injectSteps"][0]["systemMessage"]["systemMessage"]
        self.assertIn("<wezmux_diagram>", prompt)
        self.assertIn("\x1b]7777;title;Workspace Previews\x07", osc)

        out_outside, _ = run_hook(
            "on-session-start.sh",
            payload,
            self.tty_file,
            self.state_dir,
            {"WEZMUX": ""},
        )
        self.assertEqual(out_outside, {})

    def test_pre_invocation_marks_working_and_falls_back_to_prompt_title(self) -> None:
        payload = {
            "conversationId": "conv-new",
            "lastUserInput": "Fix sidebar previews\nfor agy",
            "invocationNum": 0,
        }
        out, osc = run_hook(
            "on-pre-invocation.sh", payload, self.tty_file, self.state_dir
        )
        self.assertEqual(out, {})
        self.assertIn("\x1b]7777;title;Fix sidebar previews for agy\x07", osc)
        self.assertIn("\x1b]7777;status;working\x07", osc)
        self.assertIn("\x1b]9;Antigravity is working...\x07", osc)

        # Follow-up invocation within the same turn keeps working status without spamming OSC 9
        payload["invocationNum"] = 2
        out2, osc2 = run_hook(
            "on-pre-invocation.sh", payload, self.tty_file, self.state_dir
        )
        self.assertEqual(out2, {})
        self.assertIn("\x1b]7777;status;working\x07", osc2)
        self.assertNotIn("\x1b]9;", osc2)

    def test_needs_input_and_post_tool_use(self) -> None:
        out, osc = run_hook(
            "on-needs-input.sh",
            {"toolCall": {"name": "ask_question"}},
            self.tty_file,
            self.state_dir,
        )
        self.assertEqual(out, {"decision": "allow"})
        self.assertIn("\x1b]7777;status;needs_input\x07", osc)
        self.assertIn("\x1b]7777;message;Waiting for your answer\x07", osc)
        self.assertIn("\x1b]9;Antigravity needs your input\x07", osc)

        out2, osc2 = run_hook(
            "on-post-tool-use.sh",
            {"conversationId": "conv-1", "toolCall": {"name": "run_command"}},
            self.tty_file,
            self.state_dir,
        )
        self.assertEqual(out2, {})
        self.assertIn("\x1b]7777;status;working\x07", osc2)
        self.assertIn("\x1b]7777;tool;run_command\x07", osc2)

    def test_stop_extracts_preview_from_transcript(self) -> None:
        make_summaries_db(
            self.state_dir,
            [("conv-2", "Fix Previews", "make sure previews work")],
        )
        transcript_dir = self.tmp_path / "logs"
        transcript_dir.mkdir()
        full_transcript = transcript_dir / "transcript_full.jsonl"
        compact_transcript = transcript_dir / "transcript.jsonl"
        lines = [
            json.dumps({"step_index": 0, "type": "USER_INPUT", "content": "hi"}),
            json.dumps(
                {
                    "step_index": 1,
                    "type": "PLANNER_RESPONSE",
                    "content": "First intermediate note",
                }
            ),
            json.dumps({"step_index": 2, "type": "GENERIC", "content": "tool output"}),
            json.dumps(
                {
                    "step_index": 3,
                    "type": "PLANNER_RESPONSE",
                    "content": "All done;\nworkspace previews work now!",
                }
            ),
        ]
        compact_transcript.write_text("\n".join(lines) + "\n", encoding="utf-8")
        full_transcript.write_text("", encoding="utf-8")

        out, osc = run_hook(
            "on-stop.sh",
            {
                "conversationId": "conv-2",
                "terminationReason": "NO_TOOL_CALL",
                "transcriptPath": str(full_transcript),
                "lastUserInput": "make sure previews work",
            },
            self.tty_file,
            self.state_dir,
        )
        self.assertEqual(out, {})
        self.assertIn("\x1b]7777;title;Fix Previews\x07", osc)
        self.assertIn("\x1b]7777;status;idle\x07", osc)
        self.assertIn(
            "\x1b]7777;message;All done workspace previews work now!\x07", osc
        )
        self.assertIn("\x1b]9;Antigravity finished\x07", osc)

    def test_installer_merges_and_preserves_existing_hooks(self) -> None:
        cfg_dir = self.tmp_path / "gemini-config"
        cfg_dir.mkdir()
        hooks_json = cfg_dir / "hooks.json"
        hooks_json.write_text(
            json.dumps({"custom-lint": {"Stop": [{"command": "echo lint"}]}}),
            encoding="utf-8",
        )
        env = os.environ.copy()
        env["AGY_CONFIG_DIR"] = str(cfg_dir)

        subprocess.run([str(INSTALLER)], env=env, check=True, capture_output=True)
        # Idempotent second run
        subprocess.run([str(INSTALLER)], env=env, check=True, capture_output=True)

        data = json.loads(hooks_json.read_text(encoding="utf-8"))
        self.assertIn("custom-lint", data)
        self.assertIn("wezmux", data)
        self.assertEqual(
            set(data["wezmux"].keys()),
            {"SessionStart", "PreInvocation", "PreToolUse", "PostToolUse", "Stop"},
        )


if __name__ == "__main__":
    unittest.main()
