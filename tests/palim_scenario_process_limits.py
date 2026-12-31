"""A bounded large JS run must not discard successful scenario observations."""
import contextlib
import io
import json
from pathlib import Path
import runpy
import subprocess
import unittest
from unittest.mock import patch

DRIVER = Path(__file__).resolve().parents[1] / 'results/github-user-needs-20261003/verify.py'


class LargeScenarioProcesses(unittest.TestCase):
    def replay(self, outcomes):
        evidence = {}
        order = []
        failed = [str(i) for i, result in enumerate(outcomes, 1) if result != 'ok']
        outcomes = iter(outcomes)
        def command(args, **kwargs):
            status, data, stderr = 0, '', ''
            if args[0] == 'node' and Path(args[-1]).name == 'large.json':
                self.assertEqual(kwargs['timeout'], 30)
                self.assertIn('--max-old-space-size=1024', args)
                order.append('js')
                outcome = next(outcomes)
                if outcome == 'timeout':
                    raise subprocess.TimeoutExpired(args, 30)
                if outcome == 'error':
                    status, stderr = 9, 'synthetic exit'
                else:
                    data = json.dumps({'rows': [{'loaded_diff_samples_ms': [2]}]})
            elif args[0] == 'node' and Path(args[-1]).name == 'small.json':
                data = '{"rows":[{"name":"small-case"}],"incoming":[]}'
            elif str(args[0]).endswith('palim-github-issue-probe'):
                if Path(args[-1]).name != 'incoming.json':
                    order.append('rust')
                data = '[{"name":"case","loaded_diff_samples_ms":[1]}]'
            return subprocess.CompletedProcess(args, status, data, stderr)

        def capture(path, value):
            if path.name == 'verification.json':
                evidence.update(json.loads(value))

        with contextlib.ExitStack() as st:
            def mock(*a, **kw):
                return st.enter_context(patch(*a, **kw))
            mock('sys.argv', [str(DRIVER), '/repo', '/out', '/tools'])
            mock('tempfile.TemporaryDirectory').return_value.__enter__.return_value = '/work'
            mock('pathlib.Path.mkdir')
            mock('pathlib.Path.glob', return_value=[])
            mock('pathlib.Path.read_bytes', return_value=b'synthetic')
            mock('pathlib.Path.read_text', autospec=True, side_effect=lambda path:
                 '{"version":"test"}' if path.name == 'package.json' else
                 '[{"name":"case","kind":"native","measure":true}]')
            mock('pathlib.Path.write_text', autospec=True, side_effect=capture)
            mock('pathlib.Path.write_bytes')
            mock('pathlib.Path.symlink_to')
            mock('subprocess.run', side_effect=command)
            st.enter_context(contextlib.redirect_stdout(io.StringIO()))
            if failed:
                with self.assertRaisesRegex(SystemExit, 'Incomplete large JavaScript runs: ' + ', '.join(failed)):
                    runpy.run_path(str(DRIVER), run_name='__main__')
            else:
                runpy.run_path(str(DRIVER), run_name='__main__')
        self.assertEqual(order, ['rust', 'js', 'js', 'rust', 'rust', 'js'])
        self.assertEqual([p['process'] for p in evidence['large_processes']], [1, 2, 3])
        self.assertEqual([p['palim'][0]['loaded_diff_samples_ms'] for p in evidence['large_processes']], [[1]] * 3)
        self.assertEqual(evidence['javascript'][0]['name'], 'small-case')
        return evidence

    def test_independent_errors_preserve_the_other_results(self):
        for outcomes in (['ok', 'timeout', 'error'], ['timeout', 'ok', 'error'], ['ok', 'error', 'ok'], ['ok'] * 3):
            with self.subTest(outcomes=outcomes):
                report = self.replay(outcomes)
                for value, p in zip(outcomes, report['large_processes'], strict=True):
                    status = p['js_large']
                    self.assertEqual(status['timeout_seconds'], 30)
                    self.assertEqual(status['memory_limit_mib'], 1024)
                    if value == 'ok':
                        self.assertEqual(status['exit_code'], 0)
                        self.assertEqual(p['javascript'][0]['loaded_diff_samples_ms'], [2])
                    else:
                        self.assertEqual(p['javascript'], [])
                        if value == 'timeout':
                            self.assertIs(status['timed_out'], True)
                        else:
                            self.assertEqual((status['exit_code'], status['stderr']), (9, 'synthetic exit'))
                self.assertEqual(report['js_large'], report['large_processes'][0]['js_large'])
