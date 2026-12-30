"""Run the guard/number replay entry point without Cargo, network, or disk writes."""
import contextlib
from hashlib import sha256
import io
import json
import os
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

RUNNER = Path(__file__).resolve().parents[1] / "results/guard-and-number-20261006/run.py"


def exercise(source, optimize, fault=None, shared_target=False):
    payload = b"synthetic"
    digest = sha256(payload).hexdigest()
    names = ("small-config-edit", "add-wide-100", "disjoint-2000")
    entries = {name + ".json": name for name in names}
    files = {"source.rs": digest}
    manifest = {
        "previous_evidence": {"path": "frozen.zip", "sha256": digest, "fixture_entries": entries},
        "environment": {"fixtures": dict.fromkeys(entries, digest),
                        "source_hashes": {"baseline": files.copy(), "final": files.copy()}},
        "candidate_files": {"source.rs": payload.decode()},
        "probe": {"cargo": "", "lock": "", "sources": {}},
    }
    if fault == "bundle":
        manifest["previous_evidence"]["sha256"] = "wrong"
    if fault == "fixture":
        manifest["environment"]["fixtures"]["add-wide-100.json"] = "wrong"
    if fault == "source":
        manifest["environment"]["source_hashes"]["final"]["source.rs"] = "wrong"

    writes = {}
    counts = {}
    built = {}

    def build(cmd, **_):
        project = Path(cmd[cmd.index("--manifest-path") + 1]).parent
        target = (Path(cmd[cmd.index("--target-dir") + 1]) if "--target-dir" in cmd
                  else Path(os.environ.get("CARGO_TARGET_DIR", project / "target")))
        for name in ("allocation", "palim-scale-competitor-probe"):
            built[str(target / "release" / name)] = project
        return SimpleNamespace(returncode=0)

    def probe(cmd, **_):
        if shared_target:
            executable = Path(cmd[0])
            if built.get(str(executable)) != executable.parents[2]:
                raise FileNotFoundError(f"no matching project artifact: {executable}")
        if str(cmd[0]).endswith("allocation"):
            return json.dumps({
                "wire": "ok",
                "roundtrip_verified": ({"allocation-false": False, "allocation-string": "false"}
                                       .get(fault, True)),
                "allocation": {"final_live_delta_bytes": int(fault == "live")},
            }).encode()
        key = tuple(cmd)
        counts[key] = counts.get(key, 0) + 1
        wire = "ok"
        if fault == "wire" and "probe-final" in cmd[0] and cmd[1] == "plain":
            wire = "different"
        if fault == "repeat" and counts[key] == 2:
            wire = "different"
        return json.dumps({
            "wire": wire, "wire_bytes": len(wire),
            "self_verified": ({"timing-false": False, "timing-string": "false"}.get(fault, True)),
            "core_samples_ms": [1], "pipeline_samples_ms": [1],
        }).encode()

    env = {"__name__": "guard_replay_test", "__file__": str(RUNNER)}
    exec(compile(source, str(RUNNER), "exec", optimize=optimize), env)
    with contextlib.ExitStack() as stack:
        mock = lambda *a, **kw: stack.enter_context(patch(*a, **kw))
        mock("sys.argv", ["run.py"] + ([] if fault == "repeat" else ["--quick"]))
        mock("tempfile.mkdtemp", return_value="/virtual/palim")
        archive = mock("zipfile.ZipFile").return_value.__enter__.return_value
        archive.read.return_value = payload
        mock("pathlib.Path.mkdir")
        mock("pathlib.Path.glob", return_value=[Path(name) for name in entries])
        mock("pathlib.Path.read_text", return_value=json.dumps(manifest))
        mock("pathlib.Path.read_bytes", return_value=payload)
        mock("pathlib.Path.write_bytes")
        mock("pathlib.Path.write_text", autospec=True,
             side_effect=lambda path, value: writes.__setitem__(path.name, value))
        if shared_target:
            stack.enter_context(patch.dict(os.environ, {"CARGO_TARGET_DIR": "/virtual/shared"}))
        mock("subprocess.run", side_effect=build)
        mock("subprocess.check_output", side_effect=probe)
        stack.enter_context(contextlib.redirect_stdout(io.StringIO()))
        failure = None
        try:
            env["main"]()
        except (RuntimeError, AssertionError) as exc:
            failure = type(exc).__name__
    return failure, json.loads(writes["replay.json"]) if "replay.json" in writes else None


class GuardNumberReceipts(unittest.TestCase):
    def test_receipt_requires_all_evidence_even_when_optimized(self):
        source = RUNNER.read_text(encoding="utf-8")
        for optimize in (0, 1):
            for fault in ("bundle", "fixture", "source", "timing-false", "timing-string",
                          "wire", "repeat", "allocation-false", "allocation-string", "live"):
                with self.subTest(optimize=optimize, fault=fault):
                    failure, receipt = exercise(source, optimize, fault)
                    self.assertEqual(failure, "RuntimeError")
                    self.assertIsNone(receipt)

    def test_shared_cargo_target_keeps_baseline_and_final_artifacts_separate(self):
        source = RUNNER.read_text(encoding="utf-8")
        failure, receipt = exercise(source, 0, shared_target=True)
        self.assertIsNone(failure)
        self.assertEqual(receipt["timing_processes"], 18)
        self.assertEqual(receipt["allocation_probes"], 3)

    def test_valid_quick_replay_counts_and_receipt_are_unchanged(self):
        source = RUNNER.read_text(encoding="utf-8")
        for optimize in (0, 1):
            failure, receipt = exercise(source, optimize)
            self.assertIsNone(failure)
            self.assertEqual(receipt, {
                "quick": True, "timing_processes": 18, "allocation_probes": 3,
                "frozen_source_hashes_verified": True, "fixture_hashes_verified": True,
                "forward_and_inverse_verified": True,
            })
