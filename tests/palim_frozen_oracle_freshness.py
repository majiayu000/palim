"""Frozen RFC replay must validate files produced by the current invocation."""
import contextlib
import hashlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "results/adaptive-rfc-20261006/run.py"
SPEC = importlib.util.spec_from_file_location("adaptive_replay", SCRIPT)
replay = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(replay)


class FrozenReplayFreshness(unittest.TestCase):
    def test_previous_run_cannot_supply_a_missing_oracle(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            work = repo / "work"
            prior = repo / "results/opt-rotate-20261006/measurements.json"
            prior.parent.mkdir(parents=True)
            prior.write_text(json.dumps({"oracle": {"fixtures": {}, "modules": ""}}))
            for label in ("baseline", "fold", "candidate"):
                source = work / label
                (source / "src").mkdir(parents=True)
                (source / "benches").mkdir()
                for name in ("Cargo.toml", "Cargo.lock", "README.md", "src/rfc.rs"):
                    (source / name).write_text("")

            expected = {"expected.json": {"sha256": hashlib.sha256(b"[]").hexdigest()}}
            evidence = {"oracle": {"final_comparison": expected}}
            first = repo / "first.json"
            second = repo / "second.json"

            def emit_oracle(args, *, cwd, env):
                (Path(env["PALIM_INDEX_ORACLE_OUTPUT_DIR"]) / "expected.json").write_bytes(b"[]")

            with patch.object(replay, "REPO", repo), contextlib.redirect_stdout(io.StringIO()):
                with patch.object(replay, "command", side_effect=emit_oracle):
                    replay.frozen(work, evidence, first)
                self.assertEqual(len(json.loads(first.read_text())), 3)
                with patch.object(replay, "command", return_value=b""):
                    with self.assertRaises(FileNotFoundError):
                        replay.frozen(work, evidence, second)
                self.assertFalse(second.exists())


if __name__ == "__main__":
    unittest.main()
