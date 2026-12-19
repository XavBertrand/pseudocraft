"""Cross-layer check: trusted synthetic plan/write ranges -> opaque assertions -> verdict."""
import importlib.util
import json
from pathlib import Path
import unittest

from strict_compare import score

ADAPTER = Path(__file__).resolve().parents[1] / "legal-observational" / "observation_adapter.py"
spec = importlib.util.spec_from_file_location("pr57_observation_adapter_contract", ADAPTER)
evidence = importlib.util.module_from_spec(spec)
spec.loader.exec_module(evidence)

SOURCE = "Éra Ada et Luma Ciel. Dossier.".encode()
D = "3" * 64
EVENT = {"repo": "Example/PseudoCraft", "pr": 57, "base_ref": "develop", "base_sha": "b" * 40, "head_sha": "c" * 40}
ENV = {"suite_sha": "a" * 40, **{k: D for k in ("toolchain_sha256", "environment_sha256", "profile_sha256", "model_sha256")}}


def bounds(token):
    t = token.encode()
    idx = SOURCE.index(t)
    return idx, idx + len(t)


A, B = bounds("Éra Ada"), bounds("Luma Ciel")


def contract_parts():
    spans = []
    for token, status, critical, identity in (
        ("Éra Ada", "sensitive", True, "opaque-one"),
        ("Luma Ciel", "sensitive", False, "opaque-two"),
        ("Dossier", "preserve", False, None),
    ):
        a, b = bounds(token)
        spans.append({"start": a, "end": b, "surface": token, "category": "person",
                      "status": status, "critical": critical, "identity": identity})
    gold = json.dumps({"complete_sensitivity": True, "text_sha256": evidence.sha(SOURCE), "spans": spans}).encode()
    o = evidence.Oracle(scenario_id="ACC-01", suite="V1", source=SOURCE, gold_bytes=gold,
                        trusted_source_sha=evidence.sha(SOURCE), trusted_gold_sha=evidence.sha(gold))
    case = o.manifest(corpus_sha256=D)
    return o, case, {"schema": 1, "event": EVENT, "environment": ENV, "scenarios": [case],
                     "margins": {"precision_bp": 0, "recall_bp": 0, "review": 0}, "neutral_proofs": []}


def arm(role, case, oracle, ranges, review):
    observed = oracle.measure(review_ranges=ranges, export_ranges=ranges)
    n = len(ranges)
    return {"schema": 1, "event": EVENT, "environment": ENV, "role": role,
            "engine_sha": EVENT[role + "_sha"], "binary_sha256": D,
            "scenarios": [{
                "id": case["id"], "source_sha256": case["source_sha256"], "corpus_sha256": case["corpus_sha256"],
                "stages": {s: {"state": "pass", "reason": None} for s in ("native", "review", "export", "restore", "reg04")},
                "metrics": {"precision_tp": n, "precision_denominator": n, "recall_tp": n,
                            "recall_denominator": 2, "review": review},
                "assertions": observed["assertions"],
            }]}


class ObserverReceiptTest(unittest.TestCase):
    def test_equal_aggregate_does_not_hide_loss_on_a_different_occurrence(self):
        o,case,c = contract_parts()
        report = score(c,arm("base",case,o,[A],1),arm("head",case,o,[B],1))
        self.assertEqual(report["verdict"],"regression_bloquante")
        self.assertGreater(report["counts"]["lost_protection"],0)
        self.assertGreater(report["counts"]["gained_protection"],0)
        self.assertNotIn("Éra Ada",json.dumps(report,ensure_ascii=False))

    def test_new_protection_and_extra_review_is_explicit_arbitrage(self):
        o,case,c = contract_parts()
        report = score(c,arm("base",case,o,[A],1),arm("head",case,o,[A,B],2))
        self.assertEqual(report["verdict"],"arbitrage_requis")
        self.assertIn("review_tradeoff",report["counts"])
        self.assertEqual(report["absolute_qualification"],"not_evaluated_here")
