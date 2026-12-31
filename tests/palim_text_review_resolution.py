"""The archived text replay must resolve tools from the checkout running it."""
from pathlib import Path
import shutil
import subprocess
import unittest

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "results/review/text/review.mjs"
NODE = shutil.which("node")
# Keep the archive's historical /tmp fixture names out of the host filesystem.
SHIM = r"""
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { pathToFileURL } from 'node:url';
const read = fs.readFileSync;
const scenario = process.argv[3] ?? 'text';
const forward = ['@@ -1,6 +1,5 @@\n-before\n+after\n', 0, 2];
const inverse = ['@@ -1,5 +1,6 @@\n-after\n+before\n', 0, 2];
const c = {name: 'relocated', left: 'before', right: 'after'};
const r = {name: c.name, delta: forward, inverse};
if (scenario === 'wrong-case') r.name = 'other';
if (scenario === 'forward-replacement') r.delta = [c.left, c.right];
if (scenario === 'reverse-replacement') r.inverse = [c.right, c.left];
let generated = false;
fs.writeFileSync = (path, payload) => {
  assert.equal(path, '/tmp/text-review-input.json');
  const cases = JSON.parse(payload);
  assert.equal(cases.length, 100);
  assert.equal(cases[99].name, 'long-boundary-99');
  generated = true;
};
fs.readFileSync = (path, ...args) => {
  if (path === '/tmp/text-review-input.json')
    return JSON.stringify(scenario === 'empty' ? [] : [c]);
  if (path === '/tmp/text-review-output.json')
    return JSON.stringify(scenario === 'empty' ? [] : scenario === 'extra' ? [r,r] : [r]);
  return read(path, ...args);
};
await import(pathToFileURL(process.argv[1]).href);
assert.equal(generated, process.argv[2] === 'generate');
"""


@unittest.skipUnless(NODE, "Node.js required")
class TextReviewResolution(unittest.TestCase):
    def run_mode(self, mode, scenario="text", check=True):
        return subprocess.run(
            [NODE, "--input-type=module", "-e", SHIM, str(SCRIPT), mode, scenario],
            cwd=ROOT.parent, capture_output=True, text=True, check=check,
        )

    def test_generate(self):
        self.assertIn("generated 100", self.run_mode("generate").stdout)

    @unittest.skipUnless((ROOT / "tools/node_modules/jsondiffpatch").is_dir(),
                         "install the locked tools dependencies to check the oracle")
    def test_verify(self):
        self.assertIn("1/1 passed; target hunk intervals noncrossing (1 hunks)",
                      self.run_mode("verify").stdout)
        for scenario, message in [
            ("forward-replacement", "expected a text hunk for forward"),
            ("reverse-replacement", "expected a text hunk for reverse"),
            ("wrong-case", "text result does not match relocated"),
            ("empty", "at least one case"),
            ("extra", "one result per case"),
        ]:
            with self.subTest(scenario=scenario):
                result = self.run_mode("verify", scenario, check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr)
