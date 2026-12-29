"""Native benchmark reruns must never replace published or earlier samples."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import benchmark


class NativeBenchmarkOutput(unittest.TestCase):
    def test_success_and_failure_preserve_history_and_each_other(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "results"
            (out / "fixtures").mkdir(parents=True)
            (root / "tools").mkdir()
            (root / "tools/crates-snapshot.json").write_text("{}")
            historical = [out / "comparison.json", out / "benchmark-environment.json",
                          out / "fixtures/tiny.json"]
            for file in historical:
                file.write_bytes(b"historical bytes\n")
            # The same fixture name may describe different input in a later run.
            cases = {ok: {"name": "tiny", "left": 1, "right": value, "skip_js": True}
                     for ok, value in ((True, 2), (False, 3))}

            def launch(ok):
                log = io.StringIO()
                with (patch.object(benchmark, "ROOT", root), patch.object(benchmark, "OUT", out),
                      patch.object(benchmark, "inputs", return_value=[cases[ok]]),
                      patch.object(benchmark, "run", return_value={"ok": ok}),
                      patch.object(benchmark.platform, "platform", return_value="synthetic"),
                      patch.object(benchmark.subprocess, "check_output", return_value="test"),
                      contextlib.redirect_stdout(log)):
                    if ok:
                        benchmark.main()
                    else:
                        with self.assertRaisesRegex(SystemExit, "failed verification"):
                            benchmark.main()
                return log.getvalue()

            logs = [launch(True), launch(False)]
            self.assertEqual([file.read_bytes() for file in historical],
                             [b"historical bytes\n"] * len(historical))
            runs = list(out.glob("native-benchmark-*"))
            self.assertEqual(len(runs), 2)
            outcomes = []
            for run in runs:
                fixture = run / "fixtures/tiny.json"
                environment = json.loads((run / "benchmark-environment.json").read_text())
                rows = json.loads((run / "comparison.json").read_text())
                measured, = [row for row in rows if "ok" in row]
                payload = fixture.read_bytes()
                self.assertEqual(json.loads(payload), cases[measured["ok"]])
                self.assertEqual(environment["fixture_sha256"],
                                 {"tiny": hashlib.sha256(payload).hexdigest()})
                outcomes.append(measured["ok"])
                self.assertIn(str(run), logs[0 if measured["ok"] else 1])
            self.assertCountEqual(outcomes, [True, False])


if __name__ == "__main__":
    unittest.main()
