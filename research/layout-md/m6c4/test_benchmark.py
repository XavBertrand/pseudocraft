"""Metrics unit tests; do not require a Windows worker or models."""
import unittest

from benchmark import exact_score_page, parse_markdown, sanitized_report
from fixtures import basic_table, test_page


class Scores(unittest.TestCase):
    def setUp(self):
        self.truth = test_page("native", basic_table())
        self.inventory = "\n".join([
            "## Page 1", "", "### Tableau 1 (4 × 3)",
            "| Ligne | Colonne | Hauteur | Largeur | État | Texte |",
            "| --- | --- | --- | --- | --- | --- |",
            *[
                f"| {c['row']+1} | {c['col']+1} | 1 | 1 | {'texte' if c['text'] else 'vide'} | {c['text']} |"
                for c in self.truth["tables"][0]["cells"]
            ],
            "", "### Fragments sans cellule", "- hors table",
        ])

    def score(self, markdown):
        return exact_score_page(self.truth, parse_markdown(markdown)[0])

    def test_exact(self):
        values = self.score(self.inventory)
        self.assertEqual(values["grids_exact"], 1)
        self.assertEqual(values["expected_cells"], values["cells_text_exact"])
        self.assertEqual(values["expected_numeric_tokens"], values["numeric_tokens_in_right_cell"])
        self.assertEqual(values["wrong_or_extra_numeric_tokens_in_cells"], 0)

    def test_wrong_numeric_cell_not_hidden_by_text_preservation(self):
        altered = self.inventory.replace("75,83", "518,44").replace("-362,91", "75,83").replace(
            "| 4 | 2 | 1 | 1 | texte | 518,44 |", "| 4 | 2 | 1 | 1 | texte | -362,91 |"
        )
        values = self.score(altered)
        self.assertEqual(values["grids_exact"], 1)
        self.assertEqual(values["table_words_retained"], values["expected_table_words"])
        self.assertEqual(values["numeric_tokens_in_right_cell"], 0)
        self.assertEqual(values["wrong_or_extra_numeric_tokens_in_cells"], 3)

    def test_unknown_not_empty(self):
        values = self.score(self.inventory.replace("| vide |", "| inconnu |"))
        self.assertEqual(values["cells_text_exact"], values["expected_cells"] - 1)

    def test_literal_not_structured(self):
        values = self.score("## Page 1\n### Fragments sans cellule\n- Axe azur\n- 75&#x2c;83")
        self.assertEqual(values["numeric_tokens_in_right_cell"], 0)
        self.assertEqual(values["predicted_tables"], 0)
        self.assertEqual(values["exact_fragments_retained"], 2)

    def test_text_containing_delimiter_and_literal_markup(self):
        doc = parse_markdown(
            "## Page 1\n### Tableau 1 (1 × 1)\n"
            "| 1 | 1 | 1 | 1 | texte | a&#xB7;b · x&#x7c;y |"
        )
        self.assertEqual(doc[0]["tables"][0]["cells"][(0, 0, 1, 1)], ("texte", ("a·b", "x|y")))

    def test_aggregate_allowlist(self):
        raw = {
            "version":1,"status":"ok","secret":"fictional seed must not pass",
            "pages":[{"index":0,"kind":"native","status":"literal",
                      "reason":"fictional reason must not pass","fragments":3,"skipped_fragments":True}],
        }
        got = sanitized_report(raw,{0})
        self.assertEqual(got["pages"],{0:{"kind":"native","status":"literal","fragments":3}})
        self.assertNotIn("secret",got)


if __name__=="__main__":
    unittest.main()
