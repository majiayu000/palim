"""The benchmark report must identify changes in nested Rust modules."""
import contextlib
import hashlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1] / "tools"
sys.path.insert(0, str(TOOLS))
SPEC = importlib.util.spec_from_file_location("standard_benchmark", TOOLS / "standard-benchmark.py")
driver = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(driver)


class BenchmarkSourceManifest(unittest.TestCase):
    def test_report_tracks_nested_modules(self):
        case = {"name": "synthetic", "left": 1, "right": 2, "tasks": ["pipeline"]}
        nested = Path("src/export/nested.rs")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("src/lib.rs", nested, "src/readme.txt", "Cargo.lock",
                         "examples/standard_bench.rs", "target/release/examples/standard_bench"):
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
            expected = hashlib.sha256(b"fixture").hexdigest()
            for run, payload in enumerate([b"before", b"after"]):
                (root / nested).write_bytes(payload)
                out = root / str(run)
                argv = [str(SPEC.origin), "--dry-run", "--output", str(out), "--engine", "plain"]
                with (patch.object(driver, "ROOT", root), patch.object(sys, "argv", argv),
                      patch.object(driver, "fixtures", return_value=[case]),
                      patch.object(driver.subprocess, "check_output", return_value="synthetic"),
                      patch.object(driver.platform, "platform", return_value="synthetic"),
                      patch.object(driver, "run", return_value={
                          "ok": True, "measured": False, "operations": 1, "patch_bytes": 1}),
                      contextlib.redirect_stdout(io.StringIO())):
                    driver.main()
                report = json.loads((out / "environment.json").read_text())
                self.assertEqual(report["source_sha256"], {
                    str(Path("src/lib.rs")): expected,
                    str(nested): hashlib.sha256(payload).hexdigest(),
                })
