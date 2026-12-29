"""Exercise argument parsing and metadata output for the local benchmark CLI."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

TOOLS = Path(__file__).resolve().parents[1] / "tools"
sys.path.insert(0, str(TOOLS))
SPEC = importlib.util.spec_from_file_location("standard_benchmark", TOOLS / "standard-benchmark.py")
benchmark = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(benchmark)


class ExplicitCases(unittest.TestCase):
    def test_dump_preserves_fixture_bytes_across_host_newlines(self):
        import benchmark as native

        class Capture(io.BytesIO):
            def close(self):
                pass  # Inspect the bytes after the writer exits its context.

        for driver in (native, benchmark):
            with self.subTest(driver=driver.__name__):
                raw = Capture()

                def open_output(path, mode="r", buffering=-1, encoding=None, errors=None, newline=None):
                    if "b" in mode:
                        return raw
                    return io.TextIOWrapper(raw, encoding=encoding or "utf-8",
                                            newline="\r\n" if newline is None else newline)

                with patch.object(Path, "open", open_output), patch.object(Path, "mkdir"):
                    driver.dump(Path("fixture.json"), {"city": "温"})
                self.assertEqual(raw.getvalue(), b'{\n  "city": "\\u6e29"\n}\n')

    def cli(self, task, names, engine="plain"):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "new benchmark run"
            argv = [
                str(SPEC.origin), "--task", task, "--output", str(output),
                "--dry-run", "--engine", engine,
            ]
            for name in names:
                argv.extend(["--case", name])
            calls = []
            stdout = io.StringIO()
            stderr = io.StringIO()

            def run(engine, fixture, task, dry_run):
                # Fake only the process/timer boundary; real fixture generation
                # and command-line result writing run for successful requests.
                calls.append((engine, fixture.stem, task, dry_run))
                return {"ok": True, "name": fixture.stem, "operations": 1,
                        "patch_bytes": 12, "measured": False}

            with (patch.object(sys, "argv", argv), patch.object(benchmark, "run", run),
                  patch.object(benchmark, "sha256", return_value="0" * 64),
                  patch.object(benchmark, "subprocess", SimpleNamespace(check_output=lambda *a, **kw: "test toolchain")),
                  contextlib.redirect_stdout(stdout), contextlib.redirect_stderr(stderr)):
                code = 0
                try:
                    benchmark.main()
                except SystemExit as exc:
                    code = exc.code
            summary_path = output / "summary.json"
            summary = json.loads(summary_path.read_text()) if summary_path.exists() else None
            return code, output.exists(), stderr.getvalue(), summary, calls

    def test_mixed_incompatible_selection_is_rejected_before_writes(self):
        code, exists, error, summary, calls = self.cli(
            "pipeline", ["shuffle-20000", "small-config-edit", "reverse-20000"],
        )
        self.assertEqual(code, 2)
        self.assertIn("pipeline", error)
        self.assertIn("reverse-20000", error)
        self.assertIn("shuffle-20000", error)
        self.assertFalse(exists)
        self.assertIsNone(summary)
        self.assertEqual(calls, [])

    def test_incompatible_only_names_are_reported(self):
        code, exists, error, _, calls = self.cli("pipeline", ["shuffle-20000"])
        self.assertEqual(code, 2)
        self.assertIn("shuffle-20000", error)
        self.assertFalse(exists)
        self.assertEqual(calls, [])

    def test_valid_selection_keeps_defaults_and_duplicate_handling(self):
        code, exists, _, summary, calls = self.cli(
            "pipeline", ["small-config-edit", "rotate-2000", "rotate-2000"],
        )
        self.assertEqual(code, 0)
        self.assertTrue(exists)
        self.assertEqual(summary["verified"], 2)
        self.assertEqual(summary["measured"], 0)
        self.assertEqual({name for _, name, _, _ in calls}, {"small-config-edit", "rotate-2000"})
        self.assertTrue(all(task == "pipeline" and dry for _, _, task, dry in calls))

    def test_omitting_cases_uses_all_compatible_fixtures(self):
        expected = {c["name"] for c in benchmark.fixtures() if "export" in c["tasks"]}
        code, exists, _, summary, calls = self.cli("export", [])
        self.assertEqual(code, 0)
        self.assertTrue(exists)
        self.assertEqual(summary["verified"], len(expected))
        self.assertEqual({name for _, name, _, _ in calls}, expected)

    def test_unknown_case_is_still_a_usage_error(self):
        code, exists, stderr, _, calls = self.cli("pipeline", ["does-not-exist", "small-config-edit"])
        self.assertEqual(code, 2)
        self.assertIn("unknown fixture names: ['does-not-exist']", stderr)
        self.assertFalse(exists)
        self.assertEqual(calls, [])

    def test_unsupported_engine_remains_an_explicit_skip(self):
        code, exists, _, summary, calls = self.cli("export", ["small-config-edit"], "json-patch")
        self.assertEqual(code, 0)
        self.assertTrue(exists)
        self.assertEqual(summary["unsupported"], 1)
        self.assertEqual(summary["verified"], 0)
        self.assertEqual(calls, [])

if __name__ == "__main__":
    unittest.main()
