"""The Windows probe's evidence must not change behavior or expose arguments."""
import contextlib
import importlib.util
import io
from pathlib import Path
import sys
import unittest


PATH = Path(__file__).resolve().parents[2] / "scripts/windows-model-cache-e2e/run.py"
sys.path.insert(0, str(PATH.parent))
SPEC = importlib.util.spec_from_file_location("cache_probe_diagnostics", PATH)
probe = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(probe)


class ProbeDiagnosticsTests(unittest.TestCase):
    def test_driver_success_and_failure_preserve_behavior_without_secrets(self):
        class Fake:
            def button(self, value):
                return value

            def script(self, value):
                raise probe.Failure("secret document and C:/private/path")

            type = locate = click = dialog = start = stop = button

        fake = Fake()
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            probe.instrument_driver(fake)
            self.assertEqual(fake.button("private value"), "private value")
            with self.assertRaises(probe.Failure) as raised:
                fake.script("document text")
        self.assertEqual(str(raised.exception), "secret document and C:/private/path")
        trace = output.getvalue()
        self.assertIn("PC_DIAG button ok none none", trace)
        self.assertIn("PC_DIAG script error Failure none", trace)
        for secret in ("private value", "document text", "secret document", "C:/private/path"):
            self.assertNotIn(secret, trace)

    def test_only_allowlisted_webdriver_details_are_emitted(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            probe.diagnostic_event("probe", "error", probe.Failure("WebDriver HTTP 500: invalid session id"))
            probe.diagnostic_event("probe", "error", probe.Failure("WebDriver HTTP 500: private data"))
        lines = output.getvalue().splitlines()
        self.assertIn("http_500_invalid_session_id", lines[0])
        self.assertNotIn("private", lines[1])


if __name__ == "__main__":
    unittest.main()
