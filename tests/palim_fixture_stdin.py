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
