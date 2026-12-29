"""The JS comparison runner must benchmark the supplied UTF-8 bytes."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest


BENCH = Path(__file__).resolve().parents[1] / "tools" / "bench-js.mjs"


class JsBenchmarkUtf8(unittest.TestCase):
    def test_malformed_utf8_is_not_a_successful_noop(self):
        prefix = b'{"name":"utf8","left":"'
        suffix = b'","right":"\xef\xbf\xbd"}'
        valid = prefix + b'\xef\xbf\xbd' + suffix
        with tempfile.TemporaryDirectory() as tmp:
            fixture = Path(tmp) / "case.json"
            for label, content, ok in [
                ("invalid byte", prefix + b'\xff' + suffix, False),
                ("valid replacement character", valid, True),
                ("leading BOM", b'\xef\xbb\xbf' + valid, False),
            ]:
                with self.subTest(label=label):
                    fixture.write_bytes(content)
                    result = subprocess.run(["node", str(BENCH), str(fixture)],
                                            capture_output=True, timeout=15)
                    if ok:
                        self.assertEqual(result.returncode, 0, result.stderr)
                        row, = json.loads(result.stdout)
                        self.assertIs(row["ok"], True)
                        self.assertIs(row["inverse_ok"], True)
                    else:
                        self.assertNotEqual(result.returncode, 0)
                        self.assertEqual(result.stdout, b"")
