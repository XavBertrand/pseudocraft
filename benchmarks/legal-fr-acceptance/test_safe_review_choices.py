"""The synthetic oracle cannot override a missing UI privacy decision."""
import contextlib
import importlib.util
import io
from pathlib import Path
import unittest

PATH = Path(__file__).resolve().parents[2] / 'scripts/windows-legal-acceptance/run.py'
SPEC = importlib.util.spec_from_file_location('legal_probe', PATH)
legal = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(legal)


class Driver:
    def __init__(self, choice, suggestions):
        self.choice, self.suggestions, self.clicked = choice, suggestions, []

    def optional(self, selector):
        return self.suggestions if selector == legal.SUGGESTIONS else self.choice

    def click(self, selector):
        self.clicked.append(selector)

    def script(self, _):
        return dict(kind='identity', exclude=False, keep=False, link=True, create=True, mask=True)


class SafeReviewChoices(unittest.TestCase):
    def test_existing_choice_is_used_without_opening_suggestions(self):
        driver = Driver(True, False)
        legal.open_false_positive_choices(driver, 'choice')
        self.assertEqual(driver.clicked, [])

    def test_suggestions_open_only_when_available(self):
        driver = Driver(False, True)
        legal.open_false_positive_choices(driver, 'choice')
        self.assertEqual(driver.clicked, [legal.SUGGESTIONS])

    def test_no_safe_action_fails_without_clicking_or_disclosing_content(self):
        driver = Driver(False, False)
        output = io.StringIO()
        with contextlib.redirect_stdout(output), self.assertRaisesRegex(RuntimeError, 'acceptance_no_safe_false_positive_action'):
            legal.open_false_positive_choices(driver, 'choice')
        self.assertEqual(driver.clicked, [])
        self.assertEqual(output.getvalue(), 'PC_STATE identity 00111\n')


if __name__ == '__main__':
    unittest.main()
