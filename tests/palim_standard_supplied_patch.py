"""Check the supplied-operation benchmark contract on the built Rust example."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class SuppliedPatch(unittest.TestCase):
    def test_apply_and_inverse_require_explicit_patch(self):
        bench = os.environ["PALIM_STANDARD_BENCH"]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "fixture.json"
            for engine, task in [("plain", "apply"), ("json-patch", "apply"),
                                 ("plain", "inverse")]:
                for fixture, valid in [
                    ({"left": 1, "right": 2}, False),
                    ({"left": 1, "right": 1}, False),
                    ({"left": 1, "right": 1, "patch": []}, True),
                    ({"left": 1, "right": 2, "patch": [
                        {"op": "test", "path": "", "value": 1},
                        {"op": "replace", "path": "", "value": 2},
                    ]}, True),
                ]:
                    with self.subTest(engine=engine, task=task, fixture=fixture):
                        path.write_text(json.dumps({"name": "contract", **fixture}), encoding="utf-8")
                        result = subprocess.run([bench, engine, path, "--task", task, "--dry-run"],
                                                capture_output=True, timeout=10)
                        if valid:
                            self.assertEqual(result.returncode, 0, result.stderr)
                            self.assertTrue(json.loads(result.stdout)["ok"])
                        else:
                            self.assertNotEqual(result.returncode, 0)
                            self.assertIn(b"fixture has no supplied patch", result.stderr)
                            self.assertEqual(result.stdout, b"")
            path.write_text('{"name":"control","left":1,"right":2}', encoding="utf-8")
            for task in ["pipeline", "export"]:
                result = subprocess.run([bench, "plain", path, "--task", task, "--dry-run"],
                                        capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertTrue(json.loads(result.stdout)["ok"])
