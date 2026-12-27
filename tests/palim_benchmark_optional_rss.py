"""A missing POSIX time executable must not disable benchmark verification."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1] / "tools"
sys.path.insert(0, str(TOOLS))
import benchmark

SPEC = importlib.util.spec_from_file_location("standard_benchmark", TOOLS / "standard-benchmark.py")
standard = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(standard)


@unittest.skipUnless(os.name == "posix", "these drivers launch POSIX process groups")
class OptionalRss(unittest.TestCase):
    def launch(self, driver, *, valid=True):
        case = {"name": "tiny", "left": 1, "right": 2 if valid else 3,
                "tasks": ["pipeline"], "skip_js": True}
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binary = root / "target/release/examples" / (
                "fixture_runner" if driver is benchmark else "standard_bench")
            binary.parent.mkdir(parents=True)
            binary.write_text("#!" + sys.executable + """
import json, pathlib, sys
fixture = json.loads(pathlib.Path(sys.argv[2]).read_text())
row = dict(name=fixture['name'], ok=fixture['left'] + 1 == fixture['right'],
           measured=False, operations=1, patch_bytes=20)
# A runner's own diagnostic is not a measurement from a time wrapper.
print('Maximum resident set size (kbytes): 1024', file=sys.stderr)
print(json.dumps([row] if sys.argv[1] == 'benchmark' else row))
""")
            binary.chmod(0o755)
            for path in ("Cargo.lock", "examples/standard_bench.rs", "tools/crates-snapshot.json"):
                file = root / path
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("{}")
            out = root / "results"
            argv = [str(SPEC.origin), "--dry-run", "--engine", "plain", "--output", str(out)]
            with (patch.object(driver, "ROOT", root), patch.object(benchmark, "OUT", out),
                  patch.object(driver, "inputs" if driver is benchmark else "fixtures", return_value=[case]),
                  patch("shutil.which", return_value=None),
                  patch.object(driver.subprocess, "check_output", return_value="test"),
                  patch.object(driver.platform, "system", return_value="Linux"),
                  patch.object(driver.platform, "platform", return_value="test"),
                  patch.object(sys, "argv", argv), contextlib.redirect_stdout(io.StringIO())):
                driver.main()
            if driver is standard:
                self.assertEqual(json.loads((out / "summary.json").read_text())["verified"], 1)
                self.assertIsNone(json.loads((out / "environment.json").read_text())["rss_method"])
            else:
                out, = out.glob("native-benchmark-*")
            row, = [row for row in json.loads((out / "comparison.json").read_text()) if "ok" in row]
            self.assertTrue(row["ok"])
            self.assertIsNone(row["rss_mib"])
            self.assertGreaterEqual(row["process_seconds"], 0)

    def test_verification_survives_without_a_timer(self):
        for driver in (benchmark, standard):
            with self.subTest(driver=driver.__name__):
                self.launch(driver)

    def test_failed_verification_is_still_fatal(self):
        for driver, error, message in ((benchmark, SystemExit, "failed verification"),
                                       (standard, RuntimeError, "incorrect patch")):
            with self.subTest(driver=driver.__name__), self.assertRaisesRegex(error, message):
                self.launch(driver, valid=False)

    def test_supported_timer_units(self):
        self.assertEqual(benchmark.peak_rss_mib(["/usr/bin/time", "-v"],
                         "Maximum resident set size (kbytes): 2048"), 2)
        self.assertEqual(benchmark.peak_rss_mib(["/usr/bin/time", "-l"],
                         "2097152  maximum resident set size"), 2)
