import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from report import ARMS, CUTOFFS, REPORT_FILES, band, canonical, coverage, merge, reference, serialize_tables

class Report(unittest.TestCase):
    def test_reference_exact_bytes(self):
        src=b"\xef\xbb\xbf\xc3\x89mile\r\n"
        b,_,_=canonical(src)
        with tempfile.TemporaryDirectory() as d:
            f=Path(d)/"ref.json"
            f.write_text(json.dumps({"schema_version":1,"private":True,"kind":"sensitivity_only",
               "source_sha256":hashlib.sha256(src).hexdigest(),
               "canonical_sha256":hashlib.sha256(b).hexdigest(),
               "spans":[{"start":0,"end":6,"verdict":"sensible"}]}))
            self.assertEqual(reference(src,f),{(0,6):"sensible"})
            with self.assertRaises(ValueError):
                reference(src.replace(b"\r\n",b"\n"),f)

    def test_coverage_offsets_and_bands(self):
        self.assertEqual(len(CUTOFFS),37)
        self.assertEqual(CUTOFFS[0],.05)
        self.assertEqual(CUTOFFS[-1],.95)
        self.assertEqual([coverage(merge([(1,4),(4,7)]),s) for s in [(2,7),(0,3),(7,8)]],
            ["complete","partial","absent"])
        self.assertEqual([band(n) for n in range(5)],[0,"1–4","1–4","1–4","1–4"])

    def test_eight_safe_reports_do_not_contain_source_or_scope(self):
        root=Path(__file__).resolve().parents[1]
        schemas=json.loads((root/"schemas-s0-s1-s2.json").read_bytes())
        text="Émile <script>confidentiel</script> Alex"
        body,_,offsets=canonical(text.encode())
        ref={(0,6):"sensible",(7,15):"non_sensible"}
        with tempfile.TemporaryDirectory() as d:
            rows={}
            for arm in ARMS:
                low=[{"label":"first_name","utf8":[offsets[a],offsets[b]],"score":.9} for a,b in [(0,5),(6,13),(6,14),(7,13),(8,13)]]
                rows[arm]={"version":1,"private":True,"windows":1,"count_gate_zero_windows":0,
                    "score_floor":.05,"gated":low,"ungated":low,
                    "configured_shadow":None,"optional_rule_shadows":{},
                    "timing_ms":{"replay_total":2},
                    "baseline":{"human_decisions":"not_loaded","export":"not_attempted",
                      "product":{"status":"review_ready","automatic":[],"pending":[],"mapping":[]},
                      "nemo":{"_seed_detection_result":{"observations":[]},
                        "_regex_detection_results":[],"_admission_results":{"results":[]},
                        "_admitted_candidates":{"candidates":[]},"_reconciled_candidates":{"candidates":[]}},
                      "final_entities":[]}}
            serialize_tables(rows,body,ref,schemas,Path(d),{})
            aggr=Path(d)/"AGREGES_SEULEMENT"
            self.assertEqual({p.name for p in aggr.iterdir()},{f"{x}.json" for x in REPORT_FILES})
            for p in aggr.iterdir():
                s=p.read_text(encoding="utf-8")
                for bad in ("Émile","confidentiel","identity_options","source_sha256","start_position","utf8"):
                    self.assertNotIn(bad,s)
            private=(Path(d)/"PRIVE_NE_PAS_PARTAGER"/"occurrences.html").read_text(encoding="utf-8")
            self.assertIn("Émile",private)
            self.assertIn("&lt;script&gt;confidentiel",private)
            self.assertNotIn("<script>confidentiel",private)

if __name__=="__main__":
    unittest.main()
