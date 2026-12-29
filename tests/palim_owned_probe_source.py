"""Verify the owned-patch replay selects the published source by default."""
import importlib.util
from pathlib import Path
import sys
import unittest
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
