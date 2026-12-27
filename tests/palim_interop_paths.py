"""Verify interop's filesystem paths at the Node-to-native process boundary."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

TOOLS = Path(__file__).resolve().parents[1] / "tools"


@unittest.skipUnless(os.name == "posix", "test runner uses a POSIX executable script")
class InteropPaths(unittest.TestCase):
    def test_encoded_checkout_reaches_native_runner_with_generated_input(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve() / "Palim #1 %2F 测试"
            tools = root / "tools"
            tools.mkdir(parents=True)
            shutil.copy2(TOOLS / "interop.mjs", tools)
            (tools / "node_modules").symlink_to(TOOLS / "node_modules", target_is_directory=True)
            fixtures = root / "tests" / "fixtures"
            fixtures.mkdir(parents=True)
            case = {"name": "checkout-path", "left": 1, "right": 2}
            (fixtures / "correctness.json").write_text(json.dumps([case]))

            # Stop at the process boundary. No Rust computation is needed to
            # prove that Node read the fixture, wrote it, and passed its native
            # filename to the expected executable.
            runner = root / "target" / "release" / "examples" / "fixture_runner"
            runner.parent.mkdir(parents=True)
            runner.write_text("#!/bin/sh\nprintf '%s\\n' \"$1\" \"$2\" > native-args\nexit 1\n")
            runner.chmod(0o755)
            result = subprocess.run(["node", "tools/interop.mjs"], cwd=root,
                                    capture_output=True, text=True, timeout=30)
            self.assertNotEqual(result.returncode, 0)
            args = root / "native-args"
            self.assertTrue(args.is_file(), result.stderr)
            run, = (root / "results").glob("interop-*/")
            expected = run / "interop-inputs.json"
            self.assertIn(str(run), result.stderr)
            self.assertEqual(args.read_text().splitlines(), ["generate", str(expected)])
            self.assertEqual(json.loads(expected.read_text())[0], case)


if __name__ == "__main__":
    unittest.main()
