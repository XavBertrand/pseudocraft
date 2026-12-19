"""Contract tests for the Windows driver's React-controlled restoration input."""
import unittest
from unittest.mock import patch

import run


class FakeDriver:
    def __init__(self):
        self.text = "previous synthetic publication"
        self.events = []
        self.pending = False

    def script(self, js, *args):
        if '.selectedOptions[0]' in js:
            return "historical-operation-b"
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
            assert args == ("original synthetic source", "historical-operation-b")
            assert "element.textContent === arguments[0]" in js
            assert "'#restoration-export')?.value === arguments[1]" in js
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

    def test_exact_restore_wait_is_bound_to_selected_operation(self):
        driver = FakeDriver()
        with patch.object(run, "paste_synthetic_restoration", side_effect=native):
            scope = run.qualify_restoration(driver, "//textarea[@id='llm-response']",
                                             "second.md", "alias", "original synthetic source")
        self.assertEqual(scope, "historical-operation-b")
        self.assertEqual(driver.events[-1], "exact historical restoration for second.md")


if __name__ == "__main__":
    unittest.main()
