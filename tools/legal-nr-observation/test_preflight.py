from copy import deepcopy
import unittest
from preflight import REPO, REPO_ID, EVIDENCE_KEYS,observe,reuse_requirements

A="1"*40; B="2"*40; E="3"*40
def pr(a=A,b=B):
    rr={"id":REPO_ID,"full_name":REPO}
    return {"number":57,"state":"open","merged":False,
            "base":{"sha":a,"ref":"develop","repo":dict(rr)},
            "head":{"sha":b,"ref":"work","repo":dict(rr)}}
def get(f, moving=False):
    seen=0
    def answer(k):
        nonlocal seen
        if k.startswith("/pulls/"):
            seen+=1
            r=deepcopy(f)
            if moving and seen>1:r["head"]["sha"]="4"*40
            return r
        s=k.rsplit("/",1)[1]
        return {"sha":s,"tree":{"sha":s}}
    return answer

class Preflight(unittest.TestCase):
    def test_exact_pins_metadata_only(self):
        r=observe(57,A,B,E,"legal-acc-v2",get=get(pr()))
        self.assertEqual((r["base_sha"],r["head_sha"],r["evaluator_tree"]),(A,B,E))
        self.assertEqual(r["classification"],"unmeasured")
        self.assertFalse(r["candidate_checked_out"])
        self.assertFalse(r["windows_started"])

    def test_moving_head_is_rejected(self):
        with self.assertRaises(ValueError):
            observe(57,A,B,E,"legal-acc-v2",get=get(pr(),moving=True))

    def test_bad_args_never_reach_api(self):
        with self.assertRaises(ValueError):
            observe(57,A,B[:7],E,"legal-acc-v2",get=self.fail)
        with self.assertRaises(ValueError):
            observe(57,A,B,E,"$(evil)",get=self.fail)

    def test_forks_and_target_rejected(self):
        r=pr();r['head']['repo']['id']+=1
        with self.assertRaises(ValueError):observe(57,A,B,E,"legal-acc-v2",get=get(r))
        r=pr();r['base']['ref']="master"
        with self.assertRaises(ValueError):observe(57,A,B,E,"legal-acc-v2",get=get(r))

    def test_aggregate_or_mutated_runtime_not_reusable(self):
        wanted={x:"equal" for x in EVIDENCE_KEYS}
        got={**wanted,"capacity":"per_occurrence_producing_stage","provenance_verified":True,"complete":True}
        self.assertEqual(reuse_requirements(wanted,got,trusted_receipt=True), [])
        self.assertEqual(reuse_requirements(wanted,got,trusted_receipt=False), ["untrusted_receipt"])
        got["capacity"]="aggregate"
        got["runtime_fingerprint_sha256"]="different"
        self.assertEqual(reuse_requirements(wanted,got,trusted_receipt=True),
                         ["runtime_fingerprint_sha256","capacity_insufficient"])

if __name__=="__main__":unittest.main()

