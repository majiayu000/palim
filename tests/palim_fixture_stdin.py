"""Check a real offline fixture_runner binary. No external inputs."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


class StdinFixture(unittest.TestCase):
    def test_generate_stdin_matches_a_local_fixture_file(self):
        binary = os.environ["PALIM_FIXTURE_RUNNER"]
        payload = json.dumps({
            "name": "local-stdin",
            "left": {"name": "原始"},
            "right": {"name": "修订"},
        }, ensure_ascii=False).encode()
        with tempfile.TemporaryDirectory() as tmp:
            file = Path(tmp) / "fixture.json"
            file.write_bytes(payload)
            common = [binary, "generate"]
            filesystem = subprocess.run([*common, str(file)], cwd=tmp, capture_output=True)
            stdin = subprocess.run([*common, "-"], input=payload, cwd=tmp, capture_output=True)
        self.assertEqual(filesystem.returncode, 0, filesystem.stderr)
        self.assertEqual(stdin.returncode, 0, stdin.stderr)
        self.assertEqual(json.loads(stdin.stdout), json.loads(filesystem.stdout))
        self.assertTrue(json.loads(stdin.stdout)[0]["ok"])

    def test_benchmark_keeps_samples_for_every_reported_median(self):
        payload = b'{"name":"sample-receipt","left":{"v":1},"right":{"v":2}}'
        completed = subprocess.run(
            [os.environ["PALIM_FIXTURE_RUNNER"], "benchmark", "-"],
            input=payload, capture_output=True, check=True,
        )
        [record] = json.loads(completed.stdout)
        self.assertIs(record["ok"], True)
        for stage in ("diff", "pipeline", "patch", "reverse"):
            with self.subTest(stage=stage):
                samples = record[f"{stage}_samples_ms"]
                self.assertEqual(len(samples), 5)
                self.assertEqual(samples, sorted(samples))
                self.assertTrue(all(0 <= value < float("inf") for value in samples))
                self.assertEqual(record[f"{stage}_ms"], samples[2])
