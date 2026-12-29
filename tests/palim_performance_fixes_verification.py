"""The comparison driver must reject synthetic bad results even under -O."""
import json
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

DRIVER = Path(__file__).resolve().parents[1] / "tools" / "performance-fixes.py"
FROZEN = "results/standard-benchmark-pipeline-20260930T214341.446185Z/fixtures"


def synthetic_driver(kind, root):
    """Exercise the actual driver while substituting only external executables."""
    baseline, candidate, out = (root / name for name in ("baseline", "candidate", "results"))
    for source in (baseline, candidate):
        (source / "src").mkdir(parents=True)
        (source / "src/lib.rs").write_text("// mock source\n")
        (source / "Cargo.lock").write_text("# mock lock\n")
        (source / "Cargo.toml").write_text("# mock manifest\n")
    frozen = baseline / FROZEN
    frozen.mkdir(parents=True)
    for name in ("small-config-edit", "disjoint-2000", "rotate-2000", "ambiguous-ids-2000"):
        (frozen / f"{name}.json").write_bytes(
            json.dumps({"left": "旧", "right": "新"}, ensure_ascii=False).encode("utf-8"))

    real_run = subprocess.run
    repeats = {}

    def run(args, cwd=None, **kwargs):
        command = str(args[0])
        if command == "rustc":
            return subprocess.CompletedProcess(args, 0, "mock rustc", "")
        if command == "git":
            return subprocess.CompletedProcess(args, 0, "mock commit", "")
        if command == "cargo":
            if kind == "unicode-manifest":
                import tomllib
                with (Path(cwd) / "Cargo.toml").open("rb") as manifest:
                    dep = tomllib.load(manifest)["dependencies"]["palim"]["path"]
                expected = baseline if Path(cwd).name == "baseline" else candidate
                if (Path(cwd) / dep).resolve() != expected.resolve():
                    raise ValueError(f"manifest points at {dep!r}, expected {expected}")
            target = args[args.index("--target-dir") + 1] if "--target-dir" in args else os.environ["CARGO_TARGET_DIR"]
            binary = Path(cwd) / target / "release/palim-performance-fixes-probe"
            binary.parent.mkdir(parents=True, exist_ok=True)
            binary.write_text("mock binary")
            return subprocess.CompletedProcess(args, 0, "", "")

        binary = Path(command)
        mode, fixture = args[1:]
        case = json.loads(Path(fixture).read_bytes())["name"]
        version = binary.parents[2].name
        key = (case, version)
        repeats[key] = repeats.get(key, 0) + 1
        row = dict(case=case, mode=mode, median_ms=1, wire_bytes=2, operations=1,
                   output={"same": True}, roundtrip_verified=True)
        if kind == "bad-roundtrip" and case == "small-config-edit" and version == "fixed":
            row["roundtrip_verified"] = False
        if kind == "unstable" and case == "small-config-edit" and version == "fixed" and repeats[key] == 2:
            row["output"] = {"same": False}
        if kind == "cross-version-difference" and case == "small-config-edit" and version == "fixed":
            row["output"] = {"same": False}
        if kind in ("exact-numbers", "unstable-numbers"):
            # Supply raw JSON; constructing these numbers as Python floats
            # would lose the evidence before it reaches the driver.
            changed = version == "fixed" and (kind == "exact-numbers" or repeats[key] == 2)
            tokens = {
                "small-config-edit": ("1.00000000000000001", "1.00000000000000002"),
                "rotate-2000": ("1e1000", "2e1000"),
                "disjoint-2000": ('"123"', "123"),
                "ambiguous-ids-2000": ('{"z":[-0,1e-999],"a":"文"}',
                                       '{"a":"文", "z":[-0, 1e-999]}'),
            }
            left, right = tokens.get(case, ("0", "0"))
            del row["output"]
            payload = json.dumps(row)[:-1] + ',"output":[' + (right if changed else left) + ']}'
            return subprocess.CompletedProcess(args, 0, payload, "")
        if kind == "c-locale":
            row["output"] = {"text": "文🦀"}
            if key == ("small-config-edit", "fixed") and repeats[key] == 1:
                # A real UTF-8 stdout pipe, decoded by the driver's run options.
                payload = json.dumps(row, ensure_ascii=False).encode("utf-8")
                return real_run([sys.executable, "-c", f"import sys;sys.stdout.buffer.write({payload!r})"],
                                cwd=cwd, **kwargs)
        return subprocess.CompletedProcess(args, 0, json.dumps(row), "")

    with (
        patch.dict(os.environ, {"CARGO_TARGET_DIR": str(root / "shared-target")}),
        patch("platform.platform", return_value="synthetic"),
        patch.object(subprocess, "run", side_effect=run),
        patch.object(sys, "argv", [str(DRIVER), str(baseline), str(candidate), str(out)]),
    ):
        runpy.run_path(str(DRIVER), run_name="__main__")


class ComparisonVerification(unittest.TestCase):
    def execute(self, kind, optimized, env=None):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "Palim 📦" if kind == "unicode-manifest" else Path(tmp)
            result = subprocess.run(
                [sys.executable, *(["-O"] if optimized else []), __file__,
                 "--synthetic-driver", kind, str(root)], text=True, capture_output=True, env=env
            )
            report = root / "results" / "summary.json"
            if report.exists():
                return result, json.loads(report.read_text())
            return result, None

    @unittest.skipUnless(os.name == "posix", "requires the POSIX C locale")
    def test_unicode_fixtures_and_probe_output_in_c_locale(self):
        env = dict(os.environ, LC_ALL="C", PYTHONUTF8="0", PYTHONCOERCECLOCALE="0")
        result, summary = self.execute("c-locale", False, env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(summary["comparison"])
        self.assertTrue(all(r["identical_output"] for r in summary["comparison"]))

    @unittest.skipIf(sys.version_info < (3, 11), "requires the standard TOML parser")
    def test_unicode_checkout_manifest(self):
        result, summary = self.execute("unicode-manifest", False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(summary["comparison"])

    def test_bad_roundtrip_is_fatal(self):
        for optimized in (False, True):
            with self.subTest(optimized=optimized):
                result, summary = self.execute("bad-roundtrip", optimized)
                self.assertNotEqual(result.returncode, 0)
                if optimized:
                    self.assertIn("roundtrip verification failed", result.stderr)
                self.assertIsNone(summary)

    def test_unstable_repeats_are_fatal(self):
        for optimized in (False, True):
            with self.subTest(optimized=optimized):
                result, summary = self.execute("unstable", optimized)
                self.assertNotEqual(result.returncode, 0)
                if optimized:
                    self.assertIn("inconsistent repeated output", result.stderr)
                self.assertIsNone(summary)

    def test_exact_numbers_are_not_rounded_in_output_comparisons(self):
        for optimized in (False, True):
            with self.subTest(optimized=optimized):
                result, summary = self.execute("exact-numbers", optimized)
                self.assertEqual(result.returncode, 0, result.stderr)
                changed = {r["case"] for r in summary["comparison"] if not r["identical_output"]}
                self.assertEqual(changed, {"small-config-edit", "rotate-2000", "disjoint-2000"})
                self.assertTrue(all(isinstance(r["median_ms"], (float, int)) for r in summary["records"]))

                failed, summary = self.execute("unstable-numbers", optimized)
                self.assertNotEqual(failed.returncode, 0)
                self.assertIn("fixed/small-config-edit/optimized: inconsistent repeated output", failed.stderr)
                self.assertIsNone(summary)

    def test_valid_repeats_and_cross_version_differences(self):
        for kind in ("valid", "cross-version-difference"):
            with self.subTest(kind=kind):
                normal, first = self.execute(kind, False)
                optimized, second = self.execute(kind, True)
                self.assertEqual(normal.returncode, 0, normal.stderr)
                self.assertEqual(optimized.returncode, 0, optimized.stderr)
                self.assertEqual(first, second)
                self.assertTrue(all(record["roundtrip_verified"] for record in first["records"]))
                self.assertEqual(len(first["records"]), 6 * len(first["comparison"]))
                changed = [row["case"] for row in first["comparison"] if not row["identical_output"]]
                self.assertEqual(changed, ["small-config-edit"] if kind == "cross-version-difference" else [])


if __name__ == "__main__":
    if len(sys.argv) > 1 and sys.argv[1] == "--synthetic-driver":
        synthetic_driver(sys.argv[2], Path(sys.argv[3]))
    else:
        unittest.main()
