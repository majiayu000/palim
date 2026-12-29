"""The documented GitHub-scenario replay must prepare its output before building."""
from pathlib import Path
import runpy
import sys
import tempfile
import unittest
from unittest.mock import patch


DRIVER = Path(__file__).resolve().parents[1] / "results/github-user-needs-20261003/verify.py"


class FirstCommand(Exception):
    pass


class ScenarioOutput(unittest.TestCase):
    def check_preflight(self, output, expected):
        with (patch.object(sys, "argv", [str(DRIVER), ".", str(output), "tools"]),
              patch("platform.platform", return_value="test"),
              patch("subprocess.run", side_effect=FirstCommand) as run):
            with self.assertRaises(expected):
                runpy.run_path(str(DRIVER), run_name="__main__")
        self.assertEqual(run.call_count, int(expected is FirstCommand))

    def test_new_and_existing_directories(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "nested" / "replay"
            self.check_preflight(output, FirstCommand)
            self.assertTrue(output.is_dir())
            marker = output / "keep.txt"
            marker.write_bytes(b"keep")
            self.check_preflight(output, FirstCommand)
            self.assertEqual(marker.read_bytes(), b"keep")

    def test_file_conflict_is_rejected_before_external_commands(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / "taken"
            output.write_bytes(b"keep")
            self.check_preflight(output, FileExistsError)
            self.assertEqual(output.read_bytes(), b"keep")
