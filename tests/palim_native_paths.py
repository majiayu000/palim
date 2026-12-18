"""Offline runner checks against built Palim development examples."""
from pathlib import Path
import errno
import json
import os
import subprocess
import sys
import tempfile
import unittest

DATA = {"name": "paths", "left": {"city": "广州"}, "right": {"city": "南京"}}
PAYLOAD = json.dumps(DATA, ensure_ascii=False).encode("utf-8")
FIXTURE = Path(os.environ["PALIM_FIXTURE_RUNNER"]).resolve()
BENCH = Path(os.environ["PALIM_STANDARD_BENCH"]).resolve()

class NativePaths(unittest.TestCase):
    def test_utf8_path_and_stdin_remain_equivalent(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "例 子.json"
            path.write_bytes(PAYLOAD)
            filesystem = subprocess.run([FIXTURE,"generate",path], capture_output=True, timeout=10)
            stdin = subprocess.run([FIXTURE,"generate","-"], input=PAYLOAD, capture_output=True, timeout=10)
            self.assertEqual(filesystem.returncode, 0, filesystem.stderr)
            self.assertEqual(stdin.returncode, 0, stdin.stderr)
            self.assertEqual(json.loads(filesystem.stdout), json.loads(stdin.stdout))
            self.assertTrue(json.loads(stdin.stdout)[0]["ok"])
            bench = subprocess.run([BENCH,"plain",path,"--task","pipeline","--dry-run"],
                                   capture_output=True, timeout=10)
            self.assertEqual(bench.returncode, 0, bench.stderr)
            self.assertTrue(json.loads(bench.stdout)["ok"])

    @unittest.skipUnless(os.name == "posix", "requires POSIX opaque filename bytes")
    def test_filesystem_path_need_not_be_utf8(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.fsencode(tmp) + b"/\xb1\xa8\xb8\xe6.json"
            try:
                with open(path, "wb") as f:
                    f.write(PAYLOAD)
            except OSError as err:
                if err.errno == errno.EILSEQ:
                    self.skipTest("filesystem does not support non-UTF-8 filenames")
                raise
            for exe, args in [
                (FIXTURE, ["generate",path]),
                (BENCH, ["plain",path,"--task","pipeline","--dry-run"]),
            ]:
                with self.subTest(example=exe.name):
                    result = subprocess.run([exe,*args], capture_output=True, timeout=10)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    report = json.loads(result.stdout)
                    report = report[0] if isinstance(report, list) else report
                    self.assertTrue(report["ok"])
                    self.assertEqual(report["name"], DATA["name"])

    @unittest.skipUnless(os.name == "posix", "requires POSIX opaque argument bytes")
    def test_non_unicode_selectors_report_usage_without_panicking(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fixture.json"
            path.write_bytes(PAYLOAD)
            for exe, args, expected in [
                (FIXTURE, [b"\xff",path], b"usage: fixture_runner"),
                (BENCH, [b"\xff",path], b"engine is not valid UTF-8"),
                (BENCH, ["plain",path,"--task",b"\xff"], b"task is not valid UTF-8"),
                (BENCH, ["plain",path,b"\xff"], b"option is not valid UTF-8"),
            ]:
                with self.subTest(example=exe.name, args=args):
                    result = subprocess.run([exe,*args], capture_output=True, timeout=10)
                    self.assertEqual(result.returncode, 1, result.stderr)
                    self.assertIn(expected, result.stderr)
                    self.assertNotIn(b"panicked", result.stderr)
                    self.assertEqual(result.stdout, b"")

if __name__ == "__main__":
    unittest.main()
