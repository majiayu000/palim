"""Exercise the historical benchmark driver's final environment report offline."""
import contextlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import benchmark


class BenchmarkEnvironment(unittest.TestCase):
    def complete_run(self, system, brand=None, *, runner_ok=True):
        case = {"name": "synthetic", "left": 1, "right": 2, "skip_js": False}
        commands = []

        def version(cmd, *, text):
            commands.append(cmd)
            if cmd[0] in ("rustc", "node"):
                return "test version\n"
            if cmd == ["sysctl", "-n", "machdep.cpu.brand_string"] and brand:
                return brand + "\n"
            raise subprocess.CalledProcessError(1, cmd)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "tools").mkdir()
            (root / "tools/crates-snapshot.json").write_bytes(b"{}")
            out = root / "results"
            with (patch.object(benchmark, "ROOT", root), patch.object(benchmark, "OUT", out),
                  patch.object(benchmark, "inputs", return_value=[case]),
                  patch.object(benchmark, "run", side_effect=lambda cmd: {"ok": runner_ok}),
                  patch.object(benchmark.platform, "system", return_value=system),
                  patch.object(benchmark.platform, "platform", return_value=system),
                  patch.object(benchmark.platform, "machine", return_value="test-arch"),
                  patch.object(benchmark.subprocess, "check_output", side_effect=version),
                  contextlib.redirect_stdout(io.StringIO()) as stdout):
                benchmark.main()
            self.assertEqual(json.loads(stdout.getvalue().splitlines()[-1]), {"measured": 2, "skipped": 0})
            self.assertEqual(len(json.loads((out / "comparison.json").read_text())), 2)
            report = json.loads((out / "benchmark-environment.json").read_text())
            self.assertEqual(report["machine"], "test-arch")
            self.assertIn("synthetic", report["fixture_sha256"])
            return report, commands

    def test_optimized_python_still_exits_after_failed_measurement(self):
        probe = ("from palim_benchmark_environment import BenchmarkEnvironment\n"
                 "BenchmarkEnvironment().complete_run('Linux', runner_ok=False)")
        failed = subprocess.run([sys.executable, "-O", "-c", probe], cwd=Path(__file__).parent,
                                capture_output=True, text=True)
        self.assertEqual(failed.returncode, 1, failed.stdout)
        self.assertEqual(failed.stderr.strip(), "a measured benchmark failed verification")

    def test_linux_does_not_probe_macos_brand(self):
        report, commands = self.complete_run("Linux")
        self.assertIsNone(report["cpu"])
        self.assertEqual(commands, [["rustc", "-Vv"], ["node", "-v"]])

    def test_darwin_preserves_reported_brand(self):
        report, _ = self.complete_run("Darwin", "Synthetic CPU")
        self.assertEqual(report["cpu"], "Synthetic CPU")

    def test_unavailable_darwin_brand_does_not_discard_results(self):
        report, _ = self.complete_run("Darwin")
        self.assertIsNone(report["cpu"])


if __name__ == "__main__":
    unittest.main()
