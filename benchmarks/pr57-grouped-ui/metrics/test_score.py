import unittest
from score import compare, summarize, PROOFS

def sample(mode, count):
    m = dict(mode=mode, native="windows-webview2", phase="paired", model_calls=0,
             run_id=f"run-{mode}", residual_decisions=2)
    for k in ("comparability_id", "input_sha256", "initial_protection_sha256",
              "final_partition_sha256", "residual_protection_sha256"):
        m[k] = k + "-same"
    raw = [dict(kind="physical", gesture_id=i,input="pointer",action="click") for i in range(count)]
    raw.append(dict(kind="semantic", gesture_id=0, action="confirm"))
    for ids in ([0,1],[1,2],[]):
        raw.append(dict(kind="impression",snippet_id="s1",total_words=4,visible_token_indices=ids))
    raw += [dict(kind="proof",stage=p,result=True) for p in PROOFS]
    return m, [dict(e, seq=i, ts_monotonic_ms=i, mode=mode, run_id=m["run_id"]) for i,e in enumerate(raw,1)]

class TestScore(unittest.TestCase):
    def test_compare(self):
        r = compare([sample("U0",10),sample("U1",6),sample("U2",5)])
        self.assertEqual(r["gesture_reduction_fraction"],{"U1":.4,"U2":.5})
        self.assertEqual(r["runs"]["U2"]["gestures"],5)
        self.assertEqual(r["runs"]["U2"]["distinct_visible_words"],3)
        self.assertEqual(r["runs"]["U2"]["cumulative_visible_words"],4)
    def test_rust_quality(self):
        m,e = sample("U1",5)
        e[-1]["result"]=False
        with self.assertRaisesRegex(ValueError,"final-quality"):
            summarize(m,e)
    def test_duplicate_gesture(self):
        m,e = sample("U1",5)
        e[1]["gesture_id"]=e[0]["gesture_id"]
        with self.assertRaisesRegex(ValueError,"counted twice"):
            summarize(m,e)
    def test_not_comparable(self):
        a,b,c = sample("U0",10),sample("U1",6),sample("U2",5)
        b[0]["residual_decisions"]=0
        with self.assertRaisesRegex(ValueError,"Incomparable"):
            compare([a,b,c])
    def test_non_windows(self):
        m,e=sample("U2",5)
        m["native"]="linux"
        with self.assertRaisesRegex(ValueError,"Windows"):
            summarize(m,e)

if __name__ == "__main__":
    unittest.main()
