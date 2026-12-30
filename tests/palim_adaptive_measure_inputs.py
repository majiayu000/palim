"""Measurement replays must use the frozen fixture bytes in the manifest."""
import io
from pathlib import Path
import runpy
import unittest
from unittest.mock import Mock, patch


SCRIPT = Path(__file__).resolve().parents[1] / "results/adaptive-rfc-20261006/run.py"


class ProbeReached(Exception):
    pass


class AdaptiveMeasureInputs(unittest.TestCase):
    def setUp(self):
        self.replay = runpy.run_path(str(SCRIPT))
        self.work = Path("work")
        self.inputs = {"timed.json": b'{"x":1}', "direct.json": b'{"x":2}'}
        self.evidence = {
            "previous_evidence": {"fixture_entries": {"timed.json": "archived"}},
            "fixture_sha256": {n: self.replay["digest"](v) for n, v in self.inputs.items()},
        }
        self.probe = Mock(side_effect=ProbeReached)

    def run_measure(self):
        def read(path, mode):
            self.assertEqual((path.parent, mode), (self.work / "fixtures", "rb"))
            if path.name not in self.inputs:
                raise FileNotFoundError(path.name)
            return io.BytesIO(self.inputs[path.name])

        measure = self.replay["measure"]
        with patch.object(Path, "open", read), patch.dict(measure.__globals__, record=self.probe):
            measure(self.work, self.evidence, Path("output.json"))

    def test_changed_later_fixture_stops_before_first_timing(self):
        self.inputs["direct.json"] = b'{"x":1}'
        with self.assertRaisesRegex(ValueError, r"fixture digest mismatch: direct\.json"):
            self.run_measure()
        self.probe.assert_not_called()

    def test_missing_later_fixture_stops_before_first_timing(self):
        del self.inputs["direct.json"]
        with self.assertRaisesRegex(FileNotFoundError, r"direct\.json"):
            self.run_measure()
        self.probe.assert_not_called()

    def test_matching_fixtures_reach_first_timing(self):
        with self.assertRaises(ProbeReached):
            self.run_measure()
        self.probe.assert_called_once_with(self.work, "baseline", "timed", "plain")
