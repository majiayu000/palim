"""Exercise the benchmark drivers' environment reports offline."""
import contextlib
import io
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import call, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import benchmark

SPEC = importlib.util.spec_from_file_location(
    "standard_benchmark", Path(benchmark.__file__).with_name("standard-benchmark.py"))
standard = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(standard)


class BenchmarkEnvironment(unittest.TestCase):
    def test_windows_timeouts_kill_and_reap_the_direct_runner(self):
        fixture = Path("tiny.json")
        for driver, budget in ((benchmark, 60), (standard, 180)):
            with (self.subTest(driver=driver.__name__), patch.object(os, "name", "nt"),
                  patch("shutil.which", return_value="time.exe"),
                  patch.object(os, "killpg", side_effect=AssertionError("POSIX only"), create=True),
                  patch.object(subprocess, "Popen") as spawn):
                proc = spawn.return_value
                proc.communicate.side_effect = [subprocess.TimeoutExpired("runner", budget), ("", "")]
                if driver is benchmark:
                    self.assertEqual(driver.run(["runner"]), {"ok": False, "error": "60 second timeout"})
                else:
                    row = driver.run("plain", fixture, "pipeline", True)
                    self.assertEqual(row["status"], "skipped-resource-budget")
                    self.assertIs(row["measured"], False)
                    self.assertEqual(row["timeout_seconds"], budget)
                self.assertNotEqual(spawn.call_args.args[0][0], "time.exe")
                proc.kill.assert_called_once_with()
                self.assertEqual(proc.communicate.call_args_list, [call(timeout=budget), call()])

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
            out, = out.glob("native-benchmark-*")
            self.assertEqual(len(json.loads((out / "comparison.json").read_text())), 2)
            report = json.loads((out / "benchmark-environment.json").read_text())
            self.assertEqual(report["machine"], "test-arch")
            self.assertIn("synthetic", report["fixture_sha256"])
            return report, commands

    def test_standard_dry_run_preserves_verification_when_cpu_brand_is_unavailable(self):
        case = {"name": "synthetic", "left": 1, "right": 2, "tasks": ["pipeline"]}
        for brand, expected in ((FileNotFoundError("sysctl"), None),
                                (subprocess.CalledProcessError(1, "sysctl"), None),
                                ("  \n", None), ("Synthetic CPU\n", "Synthetic CPU")):
            with self.subTest(brand=brand), tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp) / "results"

                def version(cmd, *, text):
                    if cmd == ["rustc", "-Vv"]:
                        return "test toolchain"
                    self.assertEqual(cmd, ["sysctl", "-n", "machdep.cpu.brand_string"])
                    if isinstance(brand, Exception):
                        raise brand
                    return brand

                with (patch.object(sys, "argv", [str(SPEC.origin), "--dry-run", "--output",
                                                 str(out), "--engine", "plain"]),
                      patch.object(standard, "fixtures", return_value=[case]),
                      patch.object(standard, "sha256", return_value="0" * 64),
                      patch.object(standard.platform, "system", return_value="Darwin"),
                      patch.object(standard.platform, "platform", return_value="test"),
                      patch.object(standard.subprocess, "check_output", side_effect=version),
                      patch.object(standard, "run", return_value={
                          "ok": True, "measured": False, "operations": 1, "patch_bytes": 1}) as run,
                      contextlib.redirect_stdout(io.StringIO())):
                    standard.main()

                run.assert_called_once_with("plain", out / "fixtures/synthetic.json", "pipeline", True)
                environment = json.loads((out / "environment.json").read_text())
                self.assertEqual(environment["cpu"], expected)
                self.assertEqual(json.loads((out / "summary.json").read_text())["verified"], 1)

    def test_standard_hashes_the_same_platform_artifact_it_launches(self):
        case = {"name": "tiny", "left": 1, "right": 2, "tasks": ["pipeline"]}
        row = json.dumps(dict(name="tiny", ok=True, measured=False, operations=1, patch_bytes=2))
        root = Path("virtual-cargo-project").resolve()
        bindir = root / "target" / "release" / "examples"
        for system, suffix in (("Windows", ".exe"), ("Linux", ""), ("Darwin", "")):
            with self.subTest(system=system):
                executable = bindir / ("standard_bench" + suffix)
                reports = {}

                def read_bytes(path):
                    if path.parent == bindir:
                        if path != executable:
                            raise FileNotFoundError(path)
                        return b"compiled artifact"
                    return b"fixture or source"

                argv = ["standard-benchmark.py", "--dry-run", "--engine", "plain",
                        "--output", str(root / "results")]
                with (patch.object(sys, "argv", argv), patch.object(standard, "ROOT", root),
                      patch.object(standard, "fixtures", return_value=[case]),
                      patch.object(standard, "dump", side_effect=lambda p, v: reports.update({p.name: v})),
                      patch.object(Path, "mkdir"), patch.object(Path, "rglob", return_value=[]),
                      patch.object(Path, "read_bytes", read_bytes),
                      patch.object(standard.platform, "system", return_value=system),
                      patch.object(standard.platform, "platform", return_value=system),
                      patch.object(standard, "rss_timer", return_value=[]),
                      patch.object(standard.subprocess, "check_output", return_value="test toolchain"),
                      patch.object(standard.subprocess, "Popen") as spawn,
                      contextlib.redirect_stdout(io.StringIO())):
                    spawn.return_value.returncode = 0
                    spawn.return_value.communicate.return_value = (row, "")
                    standard.main()

                self.assertEqual(spawn.call_args.args[0][0], str(executable))
                self.assertEqual(reports["environment.json"]["binary_sha256"],
                                 standard.hashlib.sha256(b"compiled artifact").hexdigest())
                self.assertEqual(reports["summary.json"]["verified"], 1)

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
