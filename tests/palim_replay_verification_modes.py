"""Verification receipts must survive python -O / PYTHONOPTIMIZE."""
from contextlib import redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

SCRIPT = Path(__file__).resolve().parents[1] / 'results/opt-rotate-20261006/run.py'


def digest(raw):
    return hashlib.sha256(raw).hexdigest()


class OptimizedReplay(unittest.TestCase):
    def run_case(self, optimize, fault=None):
        namespace = {'__file__': str(SCRIPT), '__name__': 'replay'}
        exec(compile(SCRIPT.read_bytes(), str(SCRIPT), 'exec', optimize=optimize), namespace)
        wire = b'[]'
        zipped = io.BytesIO()
        with zipfile.ZipFile(zipped, 'w'):
            pass
        archive = zipped.getvalue()
        hash_of = lambda raw, kind: 'mismatch' if fault == kind else digest(raw)
        case = dict(case='one', mode='plain')
        data = {
            'previous_evidence': {'path': 'archive.zip', 'sha256': hash_of(archive, 'archive'), 'fixture_entries': {}},
            'extra_fixtures': {'one.json': '{}'}, 'steps': [],
            'frozen_sources': {k: {'src/lib.rs': ''} for k in ('baseline', 'final')},
            'probe': {'cargo': '', 'lock': '', 'sources': {}},
            'comparison': {
                'environment': {'fixture_hashes': {'one': hash_of(b'{}', 'fixture')},
                                'source_hashes': {'final': {'src/lib.rs': hash_of(b'', 'source')}}},
                'records': [dict(case, label=k) for k in ('baseline', 'final')],
                'allocations': [dict(case, label='final', wire_sha256=hash_of(wire, 'allocation wire'))],
            },
        }
        files = {}
        root = Path('mock-run')

        def read_bytes(path):
            if path.name == 'measurements.json':
                return json.dumps(data).encode()
            if path.name == 'archive.zip':
                return archive
            return files[path]

        def probe(args, **kwargs):
            if Path(args[0]).name == 'allocation':
                return json.dumps({'wire': '[]', 'roundtrip_verified': fault != 'roundtrip',
                                   'allocation': {'final_live_delta_bytes': int(fault == 'live bytes')}})
            divergent = fault == 'paired wire' and 'probe-final' in Path(args[0]).parts
            return json.dumps({'wire': '[1]' if divergent else '[]', 'self_verified': fault != 'timing',
                               'core_samples_ms': [1], 'pipeline_samples_ms': [2]})

        zip_type = zipfile.ZipFile
        with patch.object(sys, 'argv', [str(SCRIPT)]), patch.object(tempfile, 'mkdtemp', return_value=str(root)), \
             patch.object(Path, 'mkdir'), patch.object(Path, 'read_bytes', read_bytes), \
             patch.object(Path, 'write_bytes', lambda path, raw: files.__setitem__(path, raw)), \
             patch.object(Path, 'write_text', lambda path, text: files.__setitem__(path, text.encode())), \
             patch.object(zipfile, 'ZipFile', side_effect=lambda path: zip_type(io.BytesIO(archive))), \
             patch.object(subprocess, 'run'), patch.object(subprocess, 'check_output', side_effect=probe), \
             redirect_stdout(io.StringIO()):
            if fault is None:
                namespace['main']()
                receipt = json.loads(files[root / 'replay.json'])
                self.assertEqual((receipt['timing_processes'], receipt['allocation_probes']), (6, 1))
                self.assertTrue(receipt['forward_and_inverse_verified'])
            else:
                with self.assertRaises((AssertionError, ValueError)):
                    namespace['main']()
                self.assertNotIn(root / 'replay.json', files)

    def test_valid_and_invalid_evidence_with_and_without_optimization(self):
        for optimize in (0, 1, 2):
            for fault in (None, 'archive', 'fixture', 'source', 'timing', 'paired wire', 'roundtrip',
                          'live bytes', 'allocation wire'):
                with self.subTest(optimize=optimize, fault=fault):
                    self.run_case(optimize, fault)


if __name__ == '__main__':
    unittest.main()
