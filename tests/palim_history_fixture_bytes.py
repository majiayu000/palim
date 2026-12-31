"""The history workload bytes must match the published fixture checksums."""
from contextlib import contextmanager
import hashlib
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve().parents[1] / "tools" / "history-fixtures.py"
# Published by results/current-numbers-20261015/REPORT.md.
CHECKSUMS = {
    "id-history-2000.json": "13f4256bb3a6fa1652bb76c35cf4409e4724157a6e9e2fc07919cfb6096ac2e8",
    "helixflow-schema-2000.json": "07ce4310ea5d2c56b323c72f3f474d3f9bccc6a3b92bbeb61817e780c9e546f6",
}


class HistoryFixtureBytes(unittest.TestCase):
    def assert_published(self, out):
        self.assertEqual({p.name for p in out.iterdir()}, set(CHECKSUMS))
        for name, expected in CHECKSUMS.items():
            with self.subTest(name=name):
                self.assertEqual(hashlib.sha256((out / name).read_bytes()).hexdigest(), expected)

    def test_cli_emits_published_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "fixtures"
            subprocess.run([sys.executable, str(SCRIPT), str(out)], check=True)
            self.assert_published(out)

    def test_partial_write_can_be_retried(self):
        normal_open = Path.open
        for failed_name in CHECKSUMS:
            with self.subTest(fixture=failed_name), tempfile.TemporaryDirectory() as tmp:
                out = Path(tmp)

                @contextmanager
                def fail_write(path, mode="r", *args, **kwargs):
                    with normal_open(path, mode, *args, **kwargs) as target:
                        if mode == "xb" and path.name == failed_name:
                            write = target.write

                            def partial(data):
                                write(data[:8])
                                raise OSError("simulated disk full")

                            with patch.object(target, "write", partial):
                                yield target
                        else:
                            yield target

                with patch.object(Path, "open", fail_write), patch.object(
                        sys, "argv", [str(SCRIPT), str(out)]):
                    with self.assertRaisesRegex(OSError, "simulated disk full"):
                        runpy.run_path(str(SCRIPT), run_name="__main__")
                self.assertFalse((out / failed_name).exists())
                subprocess.run([sys.executable, str(SCRIPT), str(out)], check=True)
                self.assert_published(out)

    def test_conflicting_second_fixture_leaves_first_absent(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            first, second = (out / name for name in CHECKSUMS)
            second.write_bytes(b"saved input")
            result = subprocess.run([sys.executable, str(SCRIPT), str(out)], capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(first.exists())
            self.assertEqual(second.read_bytes(), b"saved input")

    def test_existing_matching_fixtures_need_no_writes(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            subprocess.run([sys.executable, str(SCRIPT), str(out)], check=True)
            normal_open = Path.open

            def no_output_write(path, mode="r", *args, **kwargs):
                if path.parent == out and any(c in mode for c in "wax+"):
                    self.fail(f"attempt to rewrite {path.name}")
                return normal_open(path, mode, *args, **kwargs)

            with patch.object(Path, "open", no_output_write), patch.object(
                    sys, "argv", [str(SCRIPT), str(out)]):
                runpy.run_path(str(SCRIPT), run_name="__main__")
            self.assert_published(out)

    def test_platform_text_newline_does_not_change_fixture_hashes(self):
        normal_open = Path.open

        def crlf_by_default(path, mode="r", buffering=-1, encoding=None,
                            errors=None, newline=None):
            if "w" in mode and "b" not in mode and newline is None:
                newline = "\r\n"
            return normal_open(path, mode, buffering, encoding, errors, newline)

        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "fixtures"
            with patch.object(Path, "open", crlf_by_default), patch.object(
                    sys, "argv", [str(SCRIPT), str(out)]):
                runpy.run_path(str(SCRIPT), run_name="__main__")
            self.assert_published(out)


if __name__ == "__main__":
    unittest.main()
