import unittest

from corpus import FIXTURES, annotate
from evaluate import load
from metrics import Evaluation, decode
from probes import augment, byte_offsets, propagation, rules


class QualityTests(unittest.TestCase):
    def test_split_has_disjoint_families_and_byte_valid_annotations(self):
        dev, holdout = (load(FIXTURES / f"{split}.json") for split in ("dev", "holdout"))
        self.assertTrue({d["family"] for d in dev}.isdisjoint(d["family"] for d in holdout))
        self.assertEqual(len(dev) + len(holdout), 120)
        self.assertEqual(sum(len(d["annotations"]) for d in dev + holdout), 700)
        for split in (dev, holdout):
            self.assertTrue(any(not d["annotations"] for d in split))
            Evaluation(split)

    def test_overlap_order_and_strict_cutoff_follow_native_decode(self):
        candidates = [
            dict(start=0, end=9, label="organization", score=0.6),
            dict(start=0, end=4, label="person", score=0.5),
            dict(start=5, end=9, label="address", score=0.5),
        ]
        models = {span["label"]: span["label"] for span in candidates}
        self.assertEqual(decode(candidates, models, 0.5, {}), candidates[:1])
        self.assertEqual(decode(candidates, models, 0.4, {"organization": 0.6}), candidates[1:])

    def test_wrong_label_and_partial_byte_span_still_count_for_privacy(self):
        text, gold = annotate("📎 [[person|E\u0301va]] [[organization|Noir]] [[person|Maël]]")
        predictions = {"sample": [
            {**gold[0], "label": "organization"},
            dict(start=gold[1]["start"], end=gold[1]["end"] - 1, label="organization"),
        ]}
        metrics = Evaluation([dict(id="sample", text=text, annotations=gold)]).score(predictions)
        self.assertEqual(metrics["covered_characters"], 7)
        self.assertEqual(metrics["sensitive_characters"], 12)
        self.assertEqual(metrics["complete_misses"], 1)
        self.assertEqual(metrics["partial_misses"], 1)
        self.assertEqual(metrics["boundary_or_category_misses"], 1)
        self.assertEqual(metrics["recall"], 0)
        self.assertEqual(metrics["fp"], 2)

    def test_structured_rule_uses_precise_offsets_and_validates_identifiers(self):
        text = "📎 Date de naissance : 31/02/1990 ; NIR 2 90 01 75 000 100 00 ; 01\u202f99 00 00 00"
        [detected] = rules(text, byte_offsets(text))
        source = text.encode()
        self.assertEqual(detected["label"], "phone_number")
        self.assertEqual(source[detected["start"]:detected["end"]].decode(), "01\u202f99 00 00 00")

    def test_exact_propagation_respects_case_combining_marks_and_boundaries(self):
        text = "Éva Pluievent ; E\u0301VA PLUIEVENT ; xÉva Pluievent ; Éva Pluievent-Sud"
        native = [dict(start=0, end=len("Éva Pluievent".encode()), label="person", score=0.95)]
        result = augment(text, native, "exact")
        self.assertEqual([text.encode()[p["start"]:p["end"]].decode() for p in result],
                         ["Éva Pluievent", "E\u0301VA PLUIEVENT"])

    def test_surname_and_declared_alias_conflicts_prevent_propagation(self):
        text = ("Éva Ventoux et Léa Ventoux ; Mme Ventoux. "
                "Galets de Cuivre, dite « GDC » et Glaces du Cap, dite « GDC ». GDC.")
        native = []
        for surface in ("Éva Ventoux", "Léa Ventoux", "Galets de Cuivre", "Glaces du Cap"):
            source = text.encode()
            start = source.index(surface.encode())
            native.append(dict(start=start, end=start + len(surface.encode()), score=0.97,
                               label="person" if surface.endswith("Ventoux") else "organization"))
        additions = propagation(text, byte_offsets(text), native, aliases=True)
        self.assertEqual({p["source"] for p in additions}, {"exact"})


if __name__ == "__main__":
    unittest.main()
