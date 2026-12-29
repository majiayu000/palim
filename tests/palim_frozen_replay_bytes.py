"""Replay must feed Cargo the exact bytes archived in measurements.json."""
import hashlib
import io
import json
from pathlib import Path
import runpy
import sys
import unittest
from unittest.mock import patch
import zipfile


SCRIPT = Path(__file__).resolve().parents[1] / 'results' / 'opt-rotate-20261006' / 'run.py'


class BeforeBuild(Exception):
    pass


def sha(data):
    return hashlib.sha256(data).hexdigest()


class FrozenReplayBytes(unittest.TestCase):
    def test_crlf_and_non_utf8_defaults_preserve_staged_bytes(self):
        replay = runpy.run_path(str(SCRIPT))
        root = Path('mock-replay')
        fixture = '{"name":"café"}\n'
        source = '// café\nfn main() {}\n'
        cargo = 'palim={path="../final"}\n'
        lock = '# frozen\n'
        empty_zip = io.BytesIO()
        with zipfile.ZipFile(empty_zip, 'w'):
            pass
        archive = empty_zip.getvalue()
        env = {'fixture_hashes': {'case': sha(fixture.encode())},
               'source_hashes': {'baseline': {'src/lib.rs': sha(source.encode())}}}
        evidence = {
            'previous_evidence': {'path': 'prior.zip', 'sha256': sha(archive), 'fixture_entries': {}},
            'extra_fixtures': {'case.json': fixture}, 'steps': [], 'comparison': {'environment': env},
            'frozen_sources': {'baseline': {'src/lib.rs': source}},
            'probe': {'cargo': cargo, 'lock': lock, 'sources': {'main.rs': source}},
        }
        raw = json.dumps(evidence, ensure_ascii=False).encode()
        writes = {}

        def read_bytes(path):
            if path.name == 'measurements.json':
                return raw
            if path.name == 'prior.zip':
                return archive
            return writes[path]

        def text_read(path, encoding=None):
            return read_bytes(path).decode(encoding or 'cp1252')

        def text_write(path, content, encoding=None):
            writes[path] = content.replace('\n', '\r\n').encode(encoding or 'cp1252')

        original_zip = zipfile.ZipFile
        with patch.object(sys, 'argv', [str(SCRIPT), '--quick']), \
             patch('tempfile.mkdtemp', return_value=str(root)), \
             patch.object(Path, 'mkdir'), \
             patch.object(Path, 'read_bytes', read_bytes), \
             patch.object(Path, 'read_text', text_read), \
             patch.object(Path, 'write_bytes', lambda p, b: writes.__setitem__(p, b)), \
             patch.object(Path, 'write_text', text_write), \
             patch('zipfile.ZipFile', side_effect=lambda _: original_zip(io.BytesIO(archive))), \
             patch('subprocess.run', side_effect=BeforeBuild), self.assertRaises(BeforeBuild):
            replay['main']()
        self.assertEqual(writes[root / 'fixtures/case.json'], fixture.encode())
        self.assertEqual(writes[root / 'baseline/src/lib.rs'], source.encode())
        manifest = cargo.replace('../final', '../baseline').encode()
        self.assertEqual(writes[root / 'probe-baseline/Cargo.toml'], manifest)
        self.assertEqual(writes[root / 'probe-baseline/Cargo.lock'], lock.encode())
        self.assertEqual(writes[root / 'probe-baseline/src/main.rs'], source.encode())


if __name__ == '__main__':
    unittest.main()
