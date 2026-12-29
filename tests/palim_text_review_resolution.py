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
    return JSON.stringify([{name: 'relocated', left: 'before', right: 'after'}]);
  if (path === '/tmp/text-review-output.json')
    return JSON.stringify([{delta: ['before','after'], inverse: ['after','before']}]);
  return read(path, ...args);
};
await import(pathToFileURL(process.argv[1]).href);
assert.equal(generated, process.argv[2] === 'generate');
"""


@unittest.skipUnless(NODE, "Node.js required")
class TextReviewResolution(unittest.TestCase):
    def run_mode(self, mode):
        return subprocess.run(
            [NODE, "--input-type=module", "-e", SHIM, str(SCRIPT), mode],
            cwd=ROOT.parent, capture_output=True, text=True, check=True,
        ).stdout

    def test_generate(self):
        self.assertIn("generated 100", self.run_mode("generate"))

    @unittest.skipUnless((ROOT / "tools/node_modules/jsondiffpatch").is_dir(),
                         "install the locked tools dependencies to check the oracle")
    def test_verify(self):
        self.assertIn("1/1 passed", self.run_mode("verify"))
