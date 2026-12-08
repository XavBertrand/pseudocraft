"""Synthetic fixture for local analysis and privacy boundary regressions."""
from collections import Counter
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import analyze

SCRIPT = Path(analyze.__file__).resolve()
SECRET = "Élise BrumelPrivé"
SECRET_ALIAS = "AliasInéditPrivé"
BODY = f"⚖ M. {SECRET}\r\n{SECRET.upper()} signe. BrumelPrivé ; BrumelPrivée."
MARKER = 99117331


def specimen():
    first, second = analyze.find_ranges(BODY, SECRET)
    # Third exact surname occurrence is deliberately absent from engine traces.
    surname = analyze.find_ranges(BODY, "BrumelPrivé")
    pending = surname[2]
    winner = first
    losing = surname[0]

    def detection(pair, label="person", source="model"):
        return {**analyze.as_span(pair), "label": label, "source": source, "confidence": 0.9}

    def event(stage, reason, pair, related=None, category="person", source="model", **kw):
        return {"stage": stage, "reason": reason, "span": analyze.as_span(pair),
                "related_span": None if related is None else analyze.as_span(related),
                "category": category, "source": source, **kw}

    events = [
        event("seed_resolve", "accepted", winner, source="rule"),
        event("seed_resolve", "overlapping_winner", losing, winner),
        event("seed_containment", "no_single_contained_model_fragment", first),
        event("consolidation", "covered_model_fragment", losing),
        event("propagation", "shared_given_name", pending, category=None),
        event("propagation", "shared_given_name", pending, category=None),
        event("propagation", "multiple_owners", pending, category="organization"),
        event("identity_claim", "standalone", second),
        event("model_score", "below_or_equal_threshold", first, confidence=0.1),
        event("model_score", "above_threshold", first, reread=True, confidence=0.8),
        event("model_score", SECRET, second, confidence=0.4),
        event("final_review", "review_required", pending, confidence=0.7),
    ]
    coverage = {stage: {"retained": n, "observed": n, "dropped": 0, "outside_focus": 0}
                for stage, n in Counter(e["stage"] for e in events).items()}
    coverage["model_score"].update(observed=11, dropped=6, outside_focus=2)
    return {
        "schema_version": 1, "source": BODY, "trace": {"events": events, "counts": coverage},
        "retained": [
            {"detection": detection(first), "identity_group": MARKER, "proposed_pseudonym": SECRET_ALIAS},
            {"detection": detection(second), "identity_group": MARKER+1, "proposed_pseudonym": SECRET_ALIAS},
        ],
        "pending": [
            {"detection": detection(pending), "decision": {"reason": "ambiguous_identity",
             "candidates": [{"compatible": True, "original": SECRET}, {"compatible": False}]}},
        ],
        "summary": {"counts": {"mandatory_decisions_all_categories": 1,
                    "automatic_substitutions_all_categories": 2}, "poison": SECRET},
    }


class AnalyzerTests(unittest.TestCase):
    def invoke(self, root, *args):
        return subprocess.run([sys.executable, str(SCRIPT), "--report", str(root / "private.json"),
                               "--out", str(root / "out"), *args],
                              capture_output=True, timeout=30)

    def test_analysis_and_search_are_local_and_aggregate_is_allowlisted(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "out"
            out.mkdir(mode=0o700)
            (root / "private.json").write_text(json.dumps(specimen()), encoding="utf-8")
            query = root / SECRET_ALIAS
            query.write_bytes(b"\xef\xbb\xbf" + SECRET.encode())
            p = self.invoke(root, "--query-file", str(query), "--private-details")
            self.assertEqual(p.returncode, 0, p.stderr)
            data = (out / "analyse-aggregate.json").read_bytes()
            md = (out / "analyse-aggregate.md").read_bytes()
            if sys.platform != "win32":
                for filename in ("FOCUS.json", "occurrences-locales.json", "analyse-aggregate.json"):
                    self.assertEqual((out / filename).stat().st_mode & 0o777, 0o600)
            for marker in (SECRET, SECRET_ALIAS, str(MARKER), "confidence", "context",
                           "pending.json", "poison", "span", str(root.name)):
                self.assertNotIn(marker.encode(), data + md + p.stdout + p.stderr)
            a = json.loads(data)
            self.assertEqual(a["decisions"]["by_official_reason_and_category"], {"ambiguous_identity": {"person": 1}})
            self.assertEqual(a["decisions"]["by_number_of_compatible_candidates"], {"one": 1})
            self.assertEqual(a["overlap_arbitration_by_source"], [
                {"stage": "seed_resolve", "rejected_source": "model", "winner_source": "rule", "events": 1}])
            self.assertEqual(a["correlated_signals_not_exclusive_causes"], {"propagation": {"shared_given_name.untyped": 1}})
            self.assertEqual(a["hypotheses_not_errors"]["normalized_forms_in_several_proposed_groups"], 1)
            r = json.loads((out / "occurrences-locales.json").read_bytes())
            self.assertEqual(r["model_score_coverage"]["dropped"], 6)
            self.assertEqual([x["line"] for x in r["occurrences"]], [1, 2])
            self.assertEqual(r["occurrences"][0]["model_exact_retained_only"]["reread.person"]["max_score"], 0.8)
            self.assertEqual(json.loads((out / "FOCUS.json").read_bytes()),
                             [analyze.as_span(x) for x in analyze.find_ranges(BODY, SECRET)])
            self.assertEqual(self.invoke(root).returncode, 1)
            self.assertEqual((out / "analyse-aggregate.json").read_bytes(), data)

    def test_focus_batches_and_empty_search(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "out"
            out.mkdir(mode=0o700)
            sample = specimen()
            sample["source"] += " " + " ".join(["canari"] * 130)
            (root / "private.json").write_text(json.dumps(sample), encoding="utf-8")
            query = root / "q"
            query.write_text("canari")
            self.assertEqual(self.invoke(root, "--query-file", str(query)).returncode, 0)
            for name, length in (("FOCUS.json", 128), ("FOCUS-02.json", 2)):
                self.assertEqual(len(json.loads((out / name).read_bytes())), length)
            for file in out.iterdir():
                file.unlink()
            query.write_text("absent")
            self.assertEqual(self.invoke(root, "--query-file", str(query)).returncode, 0)
            self.assertFalse((out / "FOCUS.json").exists())

    def test_annotation_compiler_requires_human_labels_and_exact_utf8(self):
        body = BODY.encode()
        pair = analyze.find_ranges(BODY, SECRET)[0]
        entry = {**analyze.as_span(pair), "category": "person", "owner": MARKER,
                 "free_text": SECRET}
        gold, oracle = analyze.annotations(body, {"mentions": [entry]})
        self.assertEqual(gold["mentions"][0]["owner"], MARKER)
        self.assertEqual(oracle, [{"span": analyze.as_span(pair), "category": "person"}])
        self.assertNotIn(SECRET, json.dumps(gold))
        for bad in ({"mentions": [{**entry, "start": pair[0]+1}]},
                    {"mentions": [{**entry, "owner": None}]},
                    {"mentions": [entry, entry]},
                    {"mentions": [entry], "legal_negative": [analyze.as_span(pair)]}):
            with self.assertRaises(analyze.Invalid):
                analyze.annotations(body, bad)

    def test_annotation_cli_binds_to_original_text_with_optional_bom(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "out"
            out.mkdir(mode=0o700)
            (root / "private.json").write_text(json.dumps(specimen()), encoding="utf-8")
            refs = root / "refs.json"
            pair = analyze.find_ranges(BODY, SECRET)[0]
            refs.write_text(json.dumps({"mentions": [
                {**analyze.as_span(pair), "category": "person", "owner": MARKER}
            ]}))
            source = root / "source.txt"
            source.write_bytes(BODY.replace("\r\n", "\n").encode())
            args = ("--txt", str(source), "--annotations", str(refs))
            self.assertEqual(self.invoke(root, *args).returncode, 1)
            self.assertFalse(any(out.iterdir()))
            source.write_bytes(b"\xef\xbb\xbf" + BODY.encode())
            self.assertEqual(self.invoke(root, *args).returncode, 0)
            self.assertEqual(json.loads((out / "ORACLE.json").read_bytes()),
                             [{"span": analyze.as_span(pair), "category": "person"}])

    def test_report_count_mismatch_and_git_destination_fail_closed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "out").mkdir(mode=0o700)
            p = root / "private.json"
            fixture = specimen()
            fixture["trace"]["counts"]["model_score"]["retained"] = 2
            p.write_text(json.dumps(fixture), encoding="utf-8")
            result = self.invoke(root)
            self.assertEqual(result.returncode, 1)
            self.assertIn(b"incoh", result.stderr)
            self.assertNotIn(SECRET.encode(), result.stderr)
            p.write_text(json.dumps(specimen()), encoding="utf-8")
            (root / ".git").write_text("gitdir: synthetic", encoding="utf-8")
            self.assertEqual(self.invoke(root).returncode, 1)
            self.assertFalse(any((root / "out").iterdir()))


if __name__ == "__main__":
    unittest.main()
