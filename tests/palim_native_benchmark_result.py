"""Native benchmark verification requires one explicit boolean outcome."""
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import benchmark


@unittest.skipUnless(os.name == "posix", "the native driver launches POSIX process groups")
class NativeBenchmarkResult(unittest.TestCase):
    def run_output(self, payload):
        with patch.object(benchmark, "rss_timer", return_value=[]):
            return benchmark.run([sys.executable, "-c", "print(" + repr(payload) + ")"])

    def test_invalid_output_is_a_failed_measurement(self):
        for payload in ("", "not JSON", "[]", "{}", "[null]", "[{}]",
                        '[{"ok":"false"}]', '[{"ok":1}]',
                        '[{"ok":true},{"ok":false}]'):
            with self.subTest(payload=payload):
                result = self.run_output(payload)
                self.assertIs(result["ok"], False)
                self.assertIn("one benchmark result", result["error"])

    def test_single_explicit_outcome_preserves_the_runner_result(self):
        self.assertIs(self.run_output('[{"ok":true}]')["ok"], True)
        row = self.run_output('[{"ok":false,"error":"forward mismatch"}]')
        self.assertIs(row["ok"], False)
        self.assertEqual(row["error"], "forward mismatch")
