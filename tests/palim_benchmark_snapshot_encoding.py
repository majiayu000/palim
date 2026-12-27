"""Benchmark inputs use the snapshot's UTF-8 encoding in any process locale."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


TOOLS = Path(__file__).resolve().parents[1] / "tools"


@unittest.skipUnless(os.name == "posix", "this test selects the POSIX C locale")
class SnapshotEncoding(unittest.TestCase):
    def test_utf8_snapshot_in_c_locale(self):
        with tempfile.TemporaryDirectory() as tmp:
            tools = Path(tmp) / "tools"
            tools.mkdir()
            for script in ("benchmark.py", "standard-benchmark.py"):
                shutil.copyfile(TOOLS / script, tools / script)
            crates = [{"id": i, "description": "café 测试"} for i in range(100)]
            (tools / "crates-snapshot.json").write_bytes(
                json.dumps({"crates": crates}, ensure_ascii=False).encode("utf-8")
            )
            env = dict(os.environ, LC_ALL="C", PYTHONUTF8="0", PYTHONCOERCECLOCALE="0")
            # Print ASCII JSON so that stdout's own locale is irrelevant.
            result = subprocess.run(
                [sys.executable, "-c", "import benchmark, json; "
                 "c = next(c for c in benchmark.inputs() if c['name'].startswith('crates-')); "
                 "print(json.dumps([c['left']['crates'][0], c['right']['crates'][0]]))"],
                cwd=tools, env=env, capture_output=True, timeout=30,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(json.loads(result.stdout), [crates[0], crates[-1]])

            # Even unrelated case selection builds the shared fixture list first.
            result = subprocess.run(
                [sys.executable, "standard-benchmark.py", "--dry-run", "--case", "missing"],
                cwd=tools, env=env, capture_output=True, timeout=30,
            )
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertIn(b"unknown fixture names", result.stderr)


if __name__ == "__main__":
    unittest.main()
