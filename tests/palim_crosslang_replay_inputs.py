"""Verify frozen cross-language replay inputs before starting any builds."""
import hashlib
import importlib.util
import io
from pathlib import Path
import unittest
import zipfile

SCRIPT = Path(__file__).resolve().parents[1] / "results/ci-crosslang-20261006/run.py"
SPEC = importlib.util.spec_from_file_location("crosslang_inputs", SCRIPT)
replay = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(replay)


class ReplayInputs(unittest.TestCase):
    def verify(self, files, hashes, runner="frozen"):
        with zipfile.ZipFile(io.BytesIO(), "w") as archive:
            for name, payload in files.items():
                archive.writestr(name, payload)
            root = zipfile.Path(archive)
            manifest = {name: hashlib.sha256(payload).hexdigest() for name, payload in hashes.items()}
            replay.verify_input_hashes(root, {"environment": {"hashes": manifest}, "runner_source": runner})

    def test_only_generated_outputs_may_be_absent(self):
        hashes = {"fixtures/disjoint-2000.json": b"[]", "run.py": b"frozen",
                  "go/probe": b"go", "rust/target/release/palim-scale-competitor-probe": b"rust"}
        self.verify({"fixtures/disjoint-2000.json": b"[]"}, hashes)
        for path in ("fixtures/disjoint-2000.json", "source/benches/core.rs", "js/package-lock.json"):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "missing frozen replay input"):
                self.verify({}, {path: b"required"})

    def test_changed_bytes_fail_before_adaptation_or_build(self):
        for path in ("fixtures/disjoint-2000.json", "go/probe", "run.py"):
            with self.subTest(path=path), self.assertRaisesRegex(ValueError, "differs from the recorded hash"):
                self.verify({path: b"changed"}, {path: b"expected"}, runner="changed")
