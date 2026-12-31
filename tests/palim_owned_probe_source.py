"""Verify the owned-patch replay selects the published source by default."""
import importlib.util
import io
import json
from pathlib import Path
import sys
import unittest
import zipfile
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scratchpad/run-owned-patch.py"
SPEC = importlib.util.spec_from_file_location("owned_patch_replay", SCRIPT)
replay = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(replay)


class SourceSelected(Exception):
    pass


class OwnedPatchReplaySource(unittest.TestCase):
    def check_ref(self, options, expected):
        argv = [str(SCRIPT), "--output", "unused.json", *options]
        with patch.object(sys, "argv", argv), patch.object(replay, "command", side_effect=SourceSelected) as run:
            with self.assertRaises(SourceSelected):
                replay.main()
        run.assert_called_once_with(["git", "rev-parse", expected], ROOT)

    def test_defaults_to_published_baseline(self):
        self.check_ref([], "ca2c28ab78b28a4ec92c25e63ba499f78d6a3e7a")

    def test_explicit_source_is_preserved(self):
        self.check_ref(["--source-ref", "HEAD"], "HEAD")

    def test_rejects_repacked_fixtures_before_starting_rust(self):
        changed = io.BytesIO()
        with zipfile.ZipFile(changed, "w") as archive:
            for name in replay.CASES:
                archive.writestr(f"fixtures/{name}.json", json.dumps({
                    "name": name, "left": {}, "right": {"different": True},
                }))

        def only_git(args, *rest):
            if args[0] != "git":
                self.fail(f"unexpected command after input mismatch: {args[0]}")
            return "synthetic-commit"

        with patch.object(sys, "argv", [str(SCRIPT), "--output", "unused.json"]), patch.object(
                replay, "command", side_effect=only_git), patch.object(
                replay.subprocess, "run", return_value=SimpleNamespace(stdout=b"source")
        ), patch.object(replay.platform, "platform", return_value="synthetic"), patch.object(
                Path, "read_bytes", return_value=changed.getvalue()):
            with self.assertRaisesRegex(RuntimeError, "frozen fixture archive checksum mismatch"):
                replay.main()

    def test_pinned_archive_matches_published_receipt(self):
        receipt = ROOT / "results/owned-patch-20261007/measurements.json"
        published = json.loads(receipt.read_text(encoding="utf-8"))
        self.assertEqual(replay.FIXTURE_ARCHIVE_SHA256, published["fixture_archive_sha256"])
