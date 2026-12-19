import io
import json
import unittest
import zipfile

from observation_adapter import Oracle, inspect_legacy_archive, sha

SOURCE = "Éra Ada et Éra Ada. Luma Ciel. Dossier."
BYTES = SOURCE.encode()
IDS = ["ACC-01"]
COMMIT = "4" * 40


def span(s, at=0):
    a=BYTES.index(s.encode(),at)
    return a,a+len(s.encode())


SPAN_A=span("Éra Ada")
SPAN_B=span("Éra Ada",SPAN_A[1])
SPAN_C=span("Luma Ciel")
INV=span("Dossier")


def gold(alt=False, reordered=False):
    parsed=[]
    for bound,s,owner,kind in [(SPAN_A,"Éra Ada","private1","sensitive"),(SPAN_B,"Éra Ada","private1","sensitive"),
                              (SPAN_C,"Luma Ciel","private2","sensitive"),(INV,"Dossier",None,"preserve")]:
        parsed.append({"start":bound[0],"end":bound[1],"surface":s,"category":"person",
                       "status":kind,"critical":bound==SPAN_A,"identity":owner,
                       **({"possible_identities":["amb1","amb2"]} if alt and bound==SPAN_C else {})})
    return json.dumps({"complete_sensitivity":True,"text_sha256":sha(BYTES),
                       "spans":list(reversed(parsed)) if reordered else parsed}).encode()


def oracle(payload=None,suite="V2"):
    payload=gold() if payload is None else payload
    return Oracle(scenario_id="ACC-01",suite=suite,source=BYTES,gold_bytes=payload,
                  trusted_source_sha=sha(BYTES),trusted_gold_sha=sha(payload))


def receipt(docs=None):
    raw=json.dumps({"version":2,"execution_contract":1,"git_sha":COMMIT,
                    "input_scope":"public_synthetic_french_legal_acceptance",
                    "documents":docs if docs is not None else
                     [{"id":"ACC-01","execution_status":"completed","restored_exact":True,
                       "output_coverage":{"critical_total":1,"critical_complete":1}}]}).encode()
    file=io.BytesIO()
    with zipfile.ZipFile(file,"w") as archive:
        archive.writestr("native.json",raw)
    return file.getvalue()


class ObservationAdapterTest(unittest.TestCase):
    def test_equal_totals_dont_show_swaps(self):
        ref=oracle()
        args={"export_ranges":None}
        left=ref.measure(review_ranges=[SPAN_A],**args)
        right=ref.measure(review_ranges=[SPAN_B],**args)
        self.assertNotEqual(left,right)
        self.assertEqual(len([s for s in left["assertions"] if s["state"]=="protected"]),1)
        self.assertEqual(len([s for s in right["assertions"] if s["state"]=="protected"]),1)

    def test_utf8_union_overlap_and_missing_scope(self):
        ref=oracle()
        a,b=SPAN_A
        good=ref.measure(review_ranges=[(a,a+2),(a+2,b),(INV[0],INV[0]+1)],export_ranges=None)
        states=[r["state"] for r in good["assertions"]]
        self.assertIn("protected",states)
        self.assertIn("touched",states)
        self.assertIn("unobserved",states)
        with self.assertRaisesRegex(ValueError,"UTF"):
            ref.measure(review_ranges=[(a,a+1)],export_ranges=None)
        empty=ref.measure(review_ranges=[],export_ranges=None)
        self.assertNotIn("protected",[r["state"] for r in empty["assertions"]])

    def test_keys_opaque_stable_and_ambiguous_never_inferred(self):
        manifest=lambda obj: obj.manifest(corpus_sha256="b"*64)
        one=manifest(oracle())
        self.assertEqual(one,manifest(oracle(gold(reordered=True))))
        self.assertEqual(3,sum(x["kind"]=="identity" for x in one["assertions"]))
        self.assertEqual(1,sum(x["kind"]=="identity" for x in manifest(oracle(gold(alt=True)))["assertions"]))
        self.assertFalse(any(x["kind"]=="identity" for x in manifest(oracle(suite="V1"))["assertions"]))
        output=json.dumps(one)
        self.assertNotIn("private1",output)
        self.assertNotIn(SOURCE,output)

    def test_verified_owner_reopened_records_and_missing_stay_unmeasurable(self):
        ref=oracle()
        one=ref.measure(review_ranges=[],export_ranges=[SPAN_A,SPAN_B,SPAN_C],owner_tokens={})
        self.assertIsNone(one["assertions"])
        self.assertEqual(one["unobserved_open_identity_assertions"],3)
        owners={(*s,"person"):t for s,t in [(SPAN_A,"confirmed-a"),(SPAN_B,"confirmed-b"),(SPAN_C,"confirmed-a")]}
        two=ref.measure(review_ranges=[],export_ranges=[SPAN_A,SPAN_B,SPAN_C],owner_tokens=owners)
        statuses=[s["state"] for s in two["assertions"]]
        self.assertIn("fragmented",statuses)
        self.assertIn("false_merge",statuses)
        self.assertNotIn("confirmed-a",json.dumps(two))

    def test_legacy_is_not_promoted_to_occurrence_evidence(self):
        raw=receipt()
        options={"zip_sha256":sha(raw),"member":"native.json","commit":COMMIT,"version":2,"ids":IDS}
        result=inspect_legacy_archive(raw,**options)
        self.assertEqual(result["capability"],"aggregate_only_not_a_pair_receipt")
        self.assertNotIn("assertions",result)
        self.assertEqual(result["scenarios"]["ACC-01"]["per_occurrence_capability"],"unknown_not_measured")
        with self.assertRaisesRegex(ValueError,"fingerprint"):
            inspect_legacy_archive(raw+b"X",**options)
        with self.assertRaisesRegex(ValueError,"scope"):
            inspect_legacy_archive(raw,**(options|{"commit":"c"*40}))
        impostor=receipt([{"id":"ACC-01","execution_status":"completed"}]*2)
        with self.assertRaisesRegex(ValueError,"inventory"):
            inspect_legacy_archive(impostor,**(options|{"zip_sha256":sha(impostor)}))

if __name__=="__main__":
    unittest.main()

