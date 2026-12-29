"""Keep enough per-phase evidence to recompute every JS benchmark median."""
import json
from pathlib import Path
from statistics import median
import subprocess
import tempfile
import unittest


BENCH = Path(__file__).resolve().parents[1] / "tools" / "bench-js.mjs"


class JsBenchmarkSamples(unittest.TestCase):
    def test_every_median_has_its_five_samples(self):
        with tempfile.TemporaryDirectory() as tmp:
            fixture = Path(tmp) / "case.json"
            for left, right in [([1, 2], [2, 3]), ({"a": 1}, {"a": 1})]:
                with self.subTest(left=left, right=right):
                    fixture.write_text(json.dumps({"name": "samples", "left": left, "right": right}))
                    result = subprocess.run(["node", str(BENCH), str(fixture)],
                                            capture_output=True, timeout=15, check=True)
                    row, = json.loads(result.stdout)
                    self.assertIs(row["ok"], True)
                    self.assertIs(row["inverse_ok"], True)
                    for phase in ("diff", "pipeline", "patch", "reverse"):
                        samples = row[f"{phase}_samples_ms"]
                        self.assertEqual(len(samples), 5)
                        self.assertTrue(all(value >= 0 for value in samples))
                        self.assertEqual(median(samples), row[f"{phase}_ms"])
