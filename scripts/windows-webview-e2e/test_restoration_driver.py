"""Contract tests for the Windows driver's React-controlled restoration input."""
import importlib.util
import json
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import general_driver

# Run the three regression checks against the actual staged general driver.
with TemporaryDirectory() as work:
    module_path = general_driver.stage(Path(work) / "general")
    spec = importlib.util.spec_from_file_location("qualified_general_webview_driver", module_path)
    run = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(run)


class FakeDriver:
    def __init__(self):
        self.text = "previous synthetic publication"
        self.events = []
        self.pending = False

    def script(self, js, *args):
        if 'llm-response' in js:
            return self.text
        raise AssertionError("unexpected DOM read")

    def click(self, xp):
        assert "Effacer" in xp
        self.events.append("visible_clear")
        self.text = ""

    def wait_for(self, js, description, *args):
        self.events.append(description)
        if "placeholder" in js and not args:
            assert self.text == "" and not self.pending
        elif args:
            assert args == ("original synthetic source",)
            assert "element.textContent === arguments[0]" in js
            assert "aria-busy" in js and ".placeholder, [role=alert]" in js
        else:
            raise AssertionError("unexpected wait")

    def clear(self, _):
        raise AssertionError("legacy WebDriver clear must not be used")

    def type(self, *_):
        raise AssertionError("legacy WebDriver typing must not be used")


def native(driver, xpath, text):
    assert "llm-response" in xpath
    driver.events.append("native_paste")
    driver.text = text


class RestorationHarnessTests(unittest.TestCase):
    def test_waits_for_visible_clear_then_pastes_exactly(self):
        driver = FakeDriver()
        with patch.object(run, "paste_synthetic_restoration", side_effect=native):
            run.replace_synthetic_restoration(driver, "//textarea[@id='llm-response']", "new alias")
        self.assertEqual(driver.events,
                         ["visible_clear", "React acknowledged empty restoration input", "native_paste"])
        self.assertEqual(driver.text, "new alias")

    def test_rejects_residual_input_instead_of_accepting_normalized_text(self):
        driver = FakeDriver()
        def bad_paste(d, xp, value):
            native(d, xp, value + " ")
        with patch.object(run, "paste_synthetic_restoration", side_effect=bad_paste):
            with self.assertRaisesRegex(run.Failure, "native paste changed"):
                run.replace_synthetic_restoration(driver, "//textarea[@id='llm-response']", "new alias")

    def test_exact_restore_clears_pastes_then_waits_for_the_whole_source(self):
        driver = FakeDriver()
        with patch.object(run, "paste_synthetic_restoration", side_effect=native):
            run.qualify_restoration(driver, "//textarea[@id='llm-response']",
                                    "second.md", "alias", "original synthetic source")
        self.assertEqual(driver.events,
                         ["visible_clear", "React acknowledged empty restoration input",
                          "native_paste", "exact historical restoration for second.md"])
        self.assertEqual(driver.text, "alias")

    def test_driver_uses_the_current_screens(self):
        source = general_driver.build().decode("utf-8")
        self.assertNotIn('button("Documents")', source)
        self.assertNotIn("Restaurer une réponse", source)
        self.assertNotIn("//select[@id='restoration-export']", source)
        self.assertEqual(source.count('driver.button("Retrouver les vrais noms")'), 2)
        self.assertEqual(source.count('qualify_restoration(driver, text_field, '), 5)
        self.assertIn("== [known_alias])", source)


class IsolationTests(unittest.TestCase):
    def test_isolated_driver_has_qualified_bytes_and_never_rewrites_frozen_probe(self):
        path = general_driver.HERE / "run.py"
        before = path.read_bytes()
        with TemporaryDirectory() as work:
            folder = Path(work) / "general"
            staged = general_driver.stage(folder, history=True)
            self.assertEqual(general_driver.sha(staged.read_bytes()),
                             general_driver.QUALIFIED_GENERAL_DRIVER)
            self.assertTrue((folder / "historical-restore.py").is_file())
            with self.assertRaises(FileExistsError):
                general_driver.stage(folder)
        self.assertEqual(path.read_bytes(), before)
        self.assertEqual(general_driver.sha(before.replace(b"\r\n", b"\n")),
                         general_driver.FROZEN_RESTORE_PROBE)
        self.assertGreater(general_driver.verify_acceptance_sources(), 0)

    def test_staged_runtime_sibling_closure_is_importable_in_isolation(self):
        isolated = """
import importlib.util
import pathlib
import sys
stage = pathlib.Path(sys.argv[1]).resolve()
sys.path.insert(0, str(stage))
import run
import identity_study
assert pathlib.Path(run.__file__).parent == stage
assert pathlib.Path(identity_study.__file__).parent == stage
fixture = identity_study.study_fixture()
assert identity_study.anchored_spans(fixture)
assert identity_study.totals(fixture, {"marks": []})
if sys.argv[2] == "history":
    spec = importlib.util.spec_from_file_location("historical_restore", stage / "historical-restore.py")
    probe = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(probe)
    assert probe.Driver is run.Driver
"""
        required = {"run.py", "native-dialog.ps1", "identity_study.py", "identity-study.json"}
        for history in (False, True):
            with self.subTest(history=history), TemporaryDirectory() as work:
                stage = Path(work) / "stage"
                general_driver.stage(stage, history)
                self.assertEqual({p.name for p in stage.iterdir()},
                                 required | ({"historical-restore.py"} if history else set()))
                for name in required - {"run.py"}:
                    self.assertEqual((stage / name).read_bytes(),
                                     general_driver.frozen_bytes(general_driver.HERE / name))
                subprocess.run([sys.executable, "-I", "-B", "-c", isolated,
                                str(stage), "history" if history else "general"],
                               cwd=work, check=True)

    def test_tampering_with_input_or_patch_fails_closed(self):
        source = general_driver.frozen_bytes(general_driver.HERE / "run.py")
        replacements = json.loads(general_driver.frozen_bytes(
            general_driver.HERE / "general-driver-delta.json"))
        with self.assertRaisesRegex(ValueError, "frozen"):
            general_driver.derive(source + b" ", replacements)
        for index in range(len(replacements)):
            changed = [dict(entry) for entry in replacements]
            changed[index]["after"] += " "
            with self.assertRaisesRegex(ValueError, "differs"):
                general_driver.derive(source, changed)
        for unexpected in (replacements[1:], replacements + replacements[:1]):
            with self.assertRaisesRegex(ValueError, "five"):
                general_driver.derive(source, unexpected)
        absent = [dict(entry) for entry in replacements]
        absent[0]["before"] = "absent from the frozen probe"
        for refused in (absent, replacements[:4] + replacements[:1]):
            with self.assertRaisesRegex(ValueError, "exactly once"):
                general_driver.derive(source, refused)


if __name__ == "__main__":
    unittest.main()
