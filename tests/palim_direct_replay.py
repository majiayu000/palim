"""The documented direct-comparison replay must enforce its checks under Python -O."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import patch

DRIVER = Path(__file__).resolve().parents[1] / "results/diff-performance-direct-20261001/run.py"


class DirectReplay(unittest.TestCase):
    def replay(self, scenario, optimize):
        program = compile(DRIVER.read_bytes(), str(DRIVER), "exec", optimize=optimize)
        candidate, baseline, binary, out = map(Path, ["candidate", "baseline", "old-bin", "report"])
        candidate_exe = candidate.resolve() / "target/release/examples/standard_bench"
        saved = {}
        calls = 0

        def contents(path):
            return b"new binary" if path == candidate_exe and scenario != "same-binary" else b"x"

        def run(args, **kwargs):
            nonlocal calls
            calls += 1
            row = {"engine": args[1], "name": Path(args[2]).stem, "ok": scenario != "bad",
                   "measured": scenario != "unmeasured", "operations": 1, "operation_counts": {},
                   "pipeline_ms": 1, "patch_bytes": 3 if calls == 1 and scenario == "unstable" else 2}
            return SimpleNamespace(stdout=json.dumps(row))

        with (patch.object(sys, "argv", [str(DRIVER), *map(str, [candidate, baseline, binary, out])]),
              patch.object(Path, "mkdir"), patch.object(Path, "glob", return_value=[]),
              patch.object(Path, "read_bytes", contents),
              patch.object(Path, "write_text", lambda path, value: saved.update({path.name: value})),
              patch("tempfile.TemporaryDirectory", return_value=SimpleNamespace(name="fixtures")),
              patch("platform.platform", return_value="test"), patch("platform.processor", return_value="test"),
              patch("platform.system", return_value="Linux"),
              patch.object(subprocess, "check_output", return_value="synthetic"),
              patch.object(subprocess, "run", side_effect=run), contextlib.redirect_stdout(io.StringIO())):
            exec(program, {"__file__": str(DRIVER), "__name__": "__main__"})
        return json.loads(saved["summary.json"])

    def test_invalid_measurements_never_produce_a_comparison(self):
        for optimize in (0, 1):
            for scenario, diagnostic in [("same-binary", "binaries must differ"),
                                         ("bad", "not verified and measured"),
                                         ("unmeasured", "not verified and measured"),
                                         ("unstable", "inconsistent repeated output")]:
                with self.subTest(optimize=optimize, scenario=scenario):
                    with self.assertRaisesRegex(RuntimeError, diagnostic):
                        self.replay(scenario, optimize)

    def test_valid_comparison_is_unchanged_by_optimization(self):
        regular = self.replay("valid", 0)
        self.assertEqual(regular, self.replay("valid", 1))
        self.assertEqual(len(regular["comparison"]), 11)
        self.assertEqual(len(regular["records"]), 66)
