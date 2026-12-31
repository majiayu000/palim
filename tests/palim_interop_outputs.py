"""The public Node command must keep each run's interoperability evidence separate."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1] / "tools"
ARTIFACTS = ("interop-inputs.json", "rust-deltas.json", "js-deltas.json",
             "js-deltas-rust-check.json", "interop.json", "interop-summary.json")

# Isolate the native process boundary; jsondiffpatch, fast-json-patch and the
# public Node orchestration still run normally. A root replacement is sufficient
# for this test of output routing, independent of either native diff algorithm.
RUNNER = """#!/usr/bin/env node
const fs = require('node:fs');
const [mode, file] = process.argv.slice(2);
const cases = JSON.parse(fs.readFileSync(file, 'utf8'));
const rows = cases.map(({name, left, right}) => {
  if (mode === 'generate') return {name, ok: true, delta: [left, right],
    inverse: [right, left], json_patch: [{op: 'replace', path: '', value: right}]};
  if (name === 'output-check' && process.env.FAIL_OUTPUT_CHECK === '1')
    return {name, ok: false, error: 'test failure'};
  if (name === 'malformed-control') return {name, ok: true, upstream_inverse_valid: false,
    upstream_inverse_error: 'invalid inverse format'};
  if (name === 'fuzzy-control') return {name, ok: true, upstream_inverse_valid: true,
    upstream_inverse_ok: false, upstream_inverse_zero_error_fuzzy_ok: false,
    upstream_inverse_fuzzy_ok: false};
  return {name, ok: true, upstream_inverse_valid: true, upstream_inverse_ok: true,
    upstream_inverse_zero_error_fuzzy_ok: true, upstream_inverse_fuzzy_ok: true};
});
if (mode === 'apply' && process.env.FAIL_OUTPUT_CHECK === '2')
  rows.splice(rows.findIndex(row => row.name === 'output-check'), 1);
console.log(JSON.stringify(rows));
if (rows.some(row => !row.ok)) process.exitCode = 1;
"""


@unittest.skipUnless(os.name == "posix", "native runner stub uses a POSIX shebang")
class InteropOutputs(unittest.TestCase):
    def test_numbers_survive_the_wire_or_fail_before_creating_evidence(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tools = root / "tools"
            tools.mkdir()
            shutil.copy2(TOOLS / "interop.mjs", tools)
            (tools / "node_modules").symlink_to(TOOLS / "node_modules", target_is_directory=True)
            fixtures = root / "tests/fixtures"
            fixtures.mkdir(parents=True)
            fixture = fixtures / "correctness.json"
            # Distinguish equivalent spellings and leave digits inside strings alone.
            fixture.write_text(r'[{"name":"9007199254740993","left":[1.00e+0,0.10,"\"1e400"],'
                               r'"right":[9007199254740992,1e+3,0e-99999999999999999999]}]')
            runner = root / "target/release/examples/fixture_runner"
            runner.parent.mkdir(parents=True)
            runner.write_text(RUNNER)
            runner.chmod(0o755)
            result = subprocess.run(["node", "tools/interop.mjs"], cwd=root,
                                    capture_output=True, text=True, timeout=60)
            self.assertEqual(result.returncode, 0, result.stderr + result.stdout[:800])
            run, = (root / "results").glob("interop-*/")
            case = json.loads((run / "interop-inputs.json").read_text())[0]
            self.assertEqual(case, {"name": "9007199254740993", "left": [1, 0.1, '"1e400'],
                                    "right": [9007199254740992, 1000, 0]})

            for raw in ("9007199254740993", "9.007199254740993e15",
                        "1.00000000000000001", "1e400", "1e-400", "-0"):
                with self.subTest(raw=raw):
                    fixture.write_text('[{"name":"numeric","left":[9007199254740992],'
                                       '"right":[' + raw + ']}]')
                    result = subprocess.run(["node", "tools/interop.mjs"], cwd=root,
                                            capture_output=True, text=True, timeout=30)
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("number changes in JavaScript transport: " + raw, result.stderr)
                    self.assertEqual(set((root / "results").iterdir()), {run})

    def test_duplicate_names_fail_before_native_checks(self):
        for names in (["same", "same"], ["keyed-mixed-0"], ["text-0"], [None], ["   "]):
            with self.subTest(names=names), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                tools = root / "tools"
                tools.mkdir()
                shutil.copy2(TOOLS / "interop.mjs", tools)
                (tools / "node_modules").symlink_to(TOOLS / "node_modules", target_is_directory=True)
                fixtures = root / "tests/fixtures"
                fixtures.mkdir(parents=True)
                (fixtures / "correctness.json").write_text(json.dumps([
                    {"name": name, "left": 1, "right": 2} for name in names
                ]))
                result = subprocess.run(["node", "tools/interop.mjs"], cwd=root,
                                        capture_output=True, text=True, timeout=30)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("interop fixture", result.stderr)
                self.assertFalse((root / "results").exists())

    def test_success_and_failure_keep_reports_and_intermediate_files_separate(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tools = root / "tools"
            tools.mkdir()
            shutil.copy2(TOOLS / "interop.mjs", tools)
            (tools / "node_modules").symlink_to(TOOLS / "node_modules", target_is_directory=True)
            fixtures = root / "tests/fixtures"
            fixtures.mkdir(parents=True)
            (fixtures / "correctness.json").write_text(json.dumps([
                {"name": name, "left": 1, "right": 2}
                for name in ("output-check", "malformed-control", "fuzzy-control")
            ]))
            runner = root / "target/release/examples/fixture_runner"
            runner.parent.mkdir(parents=True)
            runner.write_text(RUNNER)
            runner.chmod(0o755)
            results = root / "results"
            results.mkdir()
            for name in ARTIFACTS:
                (results / name).write_bytes(b"prior evidence\n")

            def launch(fail):
                return subprocess.run(["node", "tools/interop.mjs"], cwd=root, text=True,
                                      capture_output=True, timeout=60,
                                      env={**os.environ, "FAIL_OUTPUT_CHECK": str(int(fail))})

            def hashes(directory):
                return {name: hashlib.sha256((directory / name).read_bytes()).hexdigest()
                        for name in ARTIFACTS}

            historical = hashes(results)
            success = launch(False)
            self.assertEqual(success.returncode, 0, success.stderr + success.stdout[:800])
            self.assertEqual(hashes(results), historical)
            first, = results.glob("interop-*/")
            self.assertIn(str(first), success.stderr)
            first_hashes = hashes(first)
            self.assertFalse(json.loads((first / "interop-summary.json").read_text())["failures"])

            seen = {first}
            for mode, reason in ((1, "test failure"), (2, "no Rust apply result")):
                with self.subTest(mode=mode):
                    failure = launch(mode)
                    self.assertEqual(failure.returncode, 1, failure.stderr)
                    second, = set(results.glob("interop-*/")) - seen
                    seen.add(second)
                    self.assertIn(str(second), failure.stderr)
                    self.assertEqual(hashes(results), historical)
                    self.assertEqual(hashes(first), first_hashes)
                    self.assertTrue(all((second / name).is_file() for name in ARTIFACTS))
                    report = json.loads((second / "interop-summary.json").read_text())
                    self.assertEqual([r["name"] for r in report["failures"]], ["output-check"])
                    inverse = report["upstream_inverse_compatibility"]
                    self.assertEqual(inverse["malformed"], [
                        {"name": "malformed-control", "error": "invalid inverse format"}])
                    self.assertEqual(inverse["not_checked"], [{"name": "output-check", "error": reason}])
                    self.assertEqual([r["name"] for r in inverse["valid_fuzzy_failures"]], ["fuzzy-control"])
                    self.assertEqual(inverse["default_fuzzy_successes"], inverse["js_self_successes"] - 3)


if __name__ == "__main__":
    unittest.main()
