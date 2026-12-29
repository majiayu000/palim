"""The dated cross-language replay must reach timings without a macOS-only probe."""
import ast
import importlib.util
import json
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch

REPORT = Path(__file__).resolve().parents[1] / "results/ci-crosslang-20261006"
SPEC = importlib.util.spec_from_file_location("crosslang_replay", REPORT / "run.py")
replay = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(replay)


class ReplayCpuTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.frozen = json.loads((REPORT / "measurements.json").read_bytes())["cross_language"]["runner_source"]

    def cpu(self, source):
        assignment = next(node for node in ast.parse(source).body
                          if isinstance(node, ast.Assign)
                          and any(isinstance(t, ast.Name) and t.id == "env" for t in node.targets))
        return ast.literal_eval(next(k.value for k in assignment.value.keywords if k.arg == "cpu"))

    def test_linux_needs_no_sysctl(self):
        with patch.object(replay.platform, "system", return_value="Linux"), patch.object(replay.subprocess, "check_output") as probe:
            self.assertIsNone(self.cpu(replay.replay_runner_source(self.frozen)))
            probe.assert_not_called()

    def test_darwin_brand_is_optional(self):
        for output, error, want in [("M-series\n", None, "M-series"), ("", None, None),
                                    (None, FileNotFoundError(), None),
                                    (None, subprocess.CalledProcessError(1, "sysctl"), None)]:
            with self.subTest(want=want, error=error), patch.object(replay.platform, "system", return_value="Darwin"), patch.object(
                    replay.subprocess, "check_output", return_value=output, side_effect=error):
                self.assertEqual(self.cpu(replay.replay_runner_source(self.frozen)), want)
