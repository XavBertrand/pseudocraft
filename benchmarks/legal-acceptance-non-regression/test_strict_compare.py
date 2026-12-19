import copy
import hashlib
import unittest
from unittest.mock import Mock

from strict_compare import ProofError, read, score

D = "3"*64
ENV = {"suite_sha":"a"*40, **{k:D for k in
       ("toolchain_sha256","environment_sha256","profile_sha256","model_sha256")}}
EVENT = {"repo":"Example/PseudoCraft","pr":57,"base_ref":"develop","base_sha":"b"*40,"head_sha":"c"*40}
ASSERTS = [
    {"key":"crit1","kind":"critical","stage":"export"},
    {"key":"crit2","kind":"critical","stage":"export"},
    {"key":"personal","kind":"protected","stage":"review"},
    {"key":"literal","kind":"invariant","stage":"export"},
    {"key":"identity","kind":"identity","stage":"export"},
]
CASE = {"id":"v2.ACC-01","source_sha256":D,"corpus_sha256":D,"assertions":ASSERTS}
def fixture():
    contract={"schema":1,"event":EVENT,"environment":ENV,"scenarios":[CASE],"neutral_proofs":[],
              "margins":{"precision_bp":0,"recall_bp":0,"review":0}}
    def receipt(role):
        case={**CASE,"stages":{k:{"state":"pass","reason":None} for k in ("native","review","export","restore","reg04")},
            "metrics":{"precision_tp":9,"precision_denominator":10,"recall_tp":9,
                       "recall_denominator":10,"review":12},
            "assertions":[{"key":a["key"],"state":state,"neutral_proof":None} for a,state in
                           zip(ASSERTS,["protected","protected","protected","untouched","correct"])]}
        return {"schema":1,"event":EVENT,"environment":ENV,"role":role,"engine_sha":EVENT[role+"_sha"],
                "binary_sha256":D,"scenarios":[case]}
    return tuple(copy.deepcopy(x) for x in (contract,receipt("base"),receipt("head")))

def state(r, idx, value):
    r["scenarios"][0]["assertions"][idx]["state"]=value

def stage(r, component, value, reason=None):
    r["scenarios"][0]["stages"][component]={"state":value,"reason":reason}

def closed(r):
    stage(r,"export","blocked_verified","mixed_unresolved_ranges")
    stage(r,"restore","not_reached")
    for idx in (0,1,3,4):
        state(r,idx,"unobserved")

class TestObserver(unittest.TestCase):
    def assert_verdict(self, v, triple):
        result=score(*triple)
        self.assertEqual(result["verdict"],v)
        self.assertEqual(result["absolute_qualification"],"not_evaluated_here")
        return result

    def test_equivalent_and_order_invariant(self):
        triple=fixture()
        triple[2]["scenarios"][0]["assertions"].reverse()
        self.assert_verdict("non_regression_observee",triple)

    def test_wrong_base_or_environment_rejected(self):
        for case in ("stale_engine","environment","different_event"):
            c,b,h=fixture()
            if case=="stale_engine": b["engine_sha"]="d"*40
            if case=="environment": h["environment"]["profile_sha256"]="5"*64
            if case=="different_event": h["event"]["pr"]=58
            with self.subTest(case=case),self.assertRaises(ProofError):
                score(c,b,h)

    def test_manifest_and_duplicate_or_omitted_element_rejected(self):
        for case in ("manifest","duplicate","missing"):
            c,b,h=fixture()
            s=h["scenarios"][0]
            if case=="manifest": s["corpus_sha256"]="f"*64
            if case=="duplicate": s["assertions"].append(s["assertions"][0])
            if case=="missing": s["assertions"].pop()
            with self.subTest(case=case),self.assertRaises(ProofError):
                score(c,b,h)

    def test_legacy_aggregate_not_acceptable(self):
        c,b,h=fixture()
        h["scenarios"][0]["assertions"]={"critically_protected":7}
        with self.assertRaises(ProofError):
            score(c,b,h)

    def test_same_critical_total_but_swapped_failure_blocks(self):
        c,b,h=fixture()
        state(b,0,"partial")
        state(h,1,"partial")
        r=self.assert_verdict("regression_bloquante",(c,b,h))
        self.assertEqual(r["counts"]["gained_protection"],1)
        self.assertEqual(r["counts"]["lost_protection"],1)

    def test_shared_closed_guard_does_not_demonstrate_export(self):
        c,b,h=fixture()
        closed(b)
        closed(h)
        r=self.assert_verdict("arbitrage_requis",(c,b,h))
        self.assertEqual(r["counts"]["not_comparable_assertion"],4)

    def test_gained_export_cannot_certify_previously_unobserved_pairs(self):
        c,b,h=fixture()
        closed(b)
        self.assert_verdict("arbitrage_requis",(c,b,h))

    def test_new_refusal_and_non_exact_restore_block(self):
        c,b,h=fixture()
        closed(h)
        self.assert_verdict("regression_bloquante",(c,b,h))
        c,b,h=fixture()
        stage(h,"restore","failed","non_exact_restore")
        self.assert_verdict("regression_bloquante",(c,b,h))

    def test_loss_of_reg04_or_invariants_or_false_merge_blocks(self):
        for case in ("reg04","invariant","false_merge"):
            c,b,h=fixture()
            if case=="reg04": stage(h,"reg04","failed","reg04_failed")
            if case=="invariant": state(h,3,"touched")
            if case=="false_merge": state(h,4,"false_merge")
            self.assert_verdict("regression_bloquante",(c,b,h))

    def test_new_fragmentation_requires_arbitration(self):
        c,b,h=fixture()
        state(h,4,"fragmented")
        self.assert_verdict("arbitrage_requis",(c,b,h))

    def test_incomplete_or_unclassified_refusal_is_proof_error(self):
        for fail in ("not_reached","infrastructure_error","blocked_verified"):
            c,b,h=fixture()
            stage(h,"export",fail,"unverified_driver_error")
            with self.assertRaises(ProofError):
                score(c,b,h)

    def test_typed_tradeoff_does_not_coerce_absolute_pass(self):
        c,b,h=fixture()
        state(b,2,"partial")
        h["scenarios"][0]["metrics"]["review"]=13
        r=self.assert_verdict("arbitrage_requis",(c,b,h))
        self.assertEqual(r["counts"]["gained_protection"],1)
        self.assertEqual(r["counts"]["review_tradeoff"],1)
        c,b,h=fixture()
        h["scenarios"][0]["metrics"]["precision_denominator"]=11
        self.assert_verdict("arbitrage_requis",(c,b,h))

    def test_neutral_only_when_prebound_by_trusted_scorer(self):
        c,b,h=fixture()
        state(h,0,"neutral_guarded")
        h["scenarios"][0]["assertions"][0]["neutral_proof"]={
            "issuer":"synthetic-observer","proof_sha256":D,"guard_accepted":True,
            "output_verified":True,"restore_exact":True,
        }
        with self.assertRaises(ProofError):
            score(c,b,h)
        c["neutral_proofs"]=[{"role":"head","scenario":"v2.ACC-01","key":"crit1",
                              "issuer":"synthetic-observer","proof_sha256":D}]
        self.assert_verdict("non_regression_observee",(c,b,h))
        h["scenarios"][0]["assertions"][0]["neutral_proof"]["restore_exact"]=False
        with self.assertRaises(ProofError):
            score(c,b,h)

    def test_escaped_duplicate_keys_and_digest(self):
        p=Mock()
        p.read_bytes.return_value=b'{"x":0,"x":1}'
        with self.assertRaisesRegex(ProofError,"duplicate_json_key"):
            read(p,hashlib.sha256(p.read_bytes()).hexdigest())
        with self.assertRaisesRegex(ProofError,"receipt_digest_mismatch"):
            read(p,"1"*64)

    def test_missing_metric_support_is_neither_zero_nor_green(self):
        for key in ("recall_denominator","precision_denominator"):
            c,b,h=fixture()
            h["scenarios"][0]["metrics"][key]=0
            with self.assertRaises(ProofError):
                score(c,b,h)

if __name__ == "__main__":
    unittest.main()

