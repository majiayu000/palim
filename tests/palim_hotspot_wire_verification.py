"""Run the hotspot comparison driver against synthetic probe outputs."""
import io
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

DRIVER = Path(__file__).resolve().parents[1] / "tools" / "remaining-hotspots.py"


def synthetic_run(root, divergent):
    baseline, candidate, output = (root / s for s in ("baseline", "candidate", "output"))
    for source in (baseline, candidate):
        for folder in ("src", "benches", "examples"):
            (source / folder).mkdir(parents=True)
        for name in ("Cargo.toml", "Cargo.lock", "README.md"):
            (source / name).write_text("synthetic source")
    results = baseline / "results"
    frozen = results / "standard-benchmark-pipeline-20260930T214341.446185Z" / "fixtures"
    frozen.mkdir(parents=True)
    for name in ("small-config-edit", "rotate-2000", "disjoint-2000", "ambiguous-ids-2000"):
        (frozen / f"{name}.json").write_text('{"left":1,"right":2}')
    archive = results / "core-leadership-20261003"
    archive.mkdir()
    inner = io.BytesIO()
    with zipfile.ZipFile(inner, "w") as bundle:
        bundle.writestr("fixtures/unicode-three-edits.json",
                        '{"name":"unicode-three-edits","left":1,"right":2}')
    with zipfile.ZipFile(archive / "evidence.zip", "w") as bundle:
        bundle.writestr("baseline-competitors.zip", inner.getvalue())

    def simulate(args, cwd=None, **kwargs):
        command = Path(args[0])
        if command.name == "cargo":
            bindir = Path(cwd) / "target" / "release"
            bindir.mkdir(parents=True)
            for kind in ("timing", "allocation"):
                (bindir / kind).write_text("synthetic probe")
        result = "synthetic toolchain"
        if command.name in ("timing", "allocation"):
            name, mode = Path(args[1]).stem, args[2]
            differs = (divergent and command.parents[2].name == "candidate"
                       and command.name == "allocation" and (name, mode) == ("small-config-edit", "native"))
            wire = "[1, 2]" if differs else "[1,2]"
            result = json.dumps(dict(case=name, mode=mode, wire=wire, wire_bytes=len(wire),
                                     operations=None, allocation=None, roundtrip_verified=True,
                                     samples_ms=[1] if command.name == "timing" else []))
        return subprocess.CompletedProcess(args, 0, result, "")

    with patch.object(subprocess, "run", side_effect=simulate), patch.object(
        sys, "argv", list(map(str, (DRIVER, baseline, candidate, output)))
    ), patch("platform.platform", return_value="synthetic"):
        runpy.run_path(str(DRIVER), run_name="__main__")


class HotspotWireVerification(unittest.TestCase):
    def test_wire_equality_gate_in_normal_and_optimized_python(self):
        for flags in ([], ["-O"]):
            for divergent in (False, True):
                with self.subTest(flags=flags, divergent=divergent), tempfile.TemporaryDirectory() as tmp:
                    result = subprocess.run(
                        [sys.executable, *flags, __file__, "--synthetic", tmp, str(int(divergent))],
                        text=True, capture_output=True, timeout=30)
                    summary = Path(tmp) / "output" / "summary.json"
                    if divergent:
                        self.assertNotEqual(result.returncode, 0)
                        self.assertIn("output changed", result.stderr)
                        self.assertIn("small-config-edit", result.stderr)
                        self.assertIn("native", result.stderr)
                        self.assertFalse(summary.exists())
                    else:
                        self.assertEqual(result.returncode, 0, result.stderr)
                        rows = json.loads(summary.read_text())
                        self.assertTrue(rows)
                        self.assertTrue(all(row["identical_output"] for row in rows))


if __name__ == "__main__":
    if sys.argv[1:2] == ["--synthetic"]:
        synthetic_run(Path(sys.argv[2]), bool(int(sys.argv[3])))
    else:
        unittest.main()
