"""Synthetic paired cases; the actual resolver is exercised by smoke.py."""
import copy
import unittest

from analyze import Invalid, span
from compare_oracle import compare, materialize


def fake(mode, body, rows, groups, pending, seeds):
    def detection(idx):
        return {**rows[idx], "label": "person"}

    events = [
        {"stage": "seed_input", "reason": "proposed",
         "span": {"start": rows[i]["start"], "end": rows[i]["end"]}, "category": "person"}
        for i in seeds
    ]
    return {
        "schema_version": 1, "source": body.decode(), "trace": {
            "events": events, "counts": {"seed_input": {
                "observed": len(seeds), "retained": len(seeds), "dropped": 0, "outside_focus": 0,
            }},
        },
        "retained": [{"detection": detection(i), "identity_group": group} for i, group in groups],
        "pending": [{"detection": detection(i), "decision": {"reason": "identity_conflict"}} for i in pending],
        "summary": {"mode": mode, "counts": {
            "mandatory_decisions_all_categories": len(pending),
            "automatic_substitutions_all_categories": len(groups),
        }},
    }


class PairedOracleTest(unittest.TestCase):
    def setUp(self):
        self.body, self.gold, self.exact = materialize(
            "⚖ {1:Édith Lorvane}, {1:Lorvane}, {2:Lorvane}, {?:Lorvane}."
        )
        self.rows = self.gold["mentions"]
        self.auto = fake("automatic", self.body, self.rows, [(0, 0), (2, 0)], [3], [0, 2, 3])
        self.ora = fake("oracle", self.body, self.rows, [(0, 29), (1, 29), (2, 30), (3, 30)], [], range(4))

    def test_paired_transitions_do_not_align_group_numbers_between_runs(self):
        private = []
        got = compare(self.auto, self.ora, self.gold, private_details=private)
        self.assertEqual(private[0]["automatic_group"], 0)
        self.assertEqual(private[0]["oracle_group"], 29)
        self.assertEqual(private[2]["reference_owner"], 2)
        self.assertEqual(got["mention_transitions"]["missing->automatic_group"], 1)
        self.assertEqual(got["pair_transitions"]["same_owner"], {"not_comparable->same": 1})
        self.assertEqual(got["pair_transitions"]["different_owners"],
                         {"same->different": 1, "not_comparable->different": 1})
        self.assertEqual(got["unknown_owner_automatically_grouped"], {"automatic": 0, "oracle": 1})
        self.assertNotIn("Lorvane", str(got))
        self.assertNotIn("29", str(got))

    def test_oracle_has_no_gold_owner_and_uses_utf8_offsets(self):
        self.assertTrue(all(set(x) == {"span", "category"} for x in self.exact))
        a, b = span(self.exact[0]["span"])
        self.assertEqual(self.body[a:b].decode(), "Édith Lorvane")
        self.assertEqual(a, len("⚖ ".encode()))

    def test_fails_closed_for_wrong_source_modes_or_missing_oracle_seeds(self):
        invalid = copy.deepcopy(self.ora)
        invalid["source"] += " "
        with self.assertRaises(Invalid):
            compare(self.auto, invalid, self.gold)
        with self.assertRaises(Invalid):
            compare(self.ora, self.auto, self.gold)
        invalid = fake("oracle", self.body, self.rows, [], [], range(3))
        with self.assertRaises(Invalid):
            compare(self.auto, invalid, self.gold)


if __name__ == "__main__":
    unittest.main()
