"""Offline U0/U1/U2 score; accepts only executed native runs with parity evidence."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path

MODES = ("U0", "U1", "U2")
PROOFS = (
    "initial_protections", "expected_partition", "required_unresolved",
    "incomplete_export_blocked", "authorized_export_coverage",
    "no_new_critical_leak", "exact_restore_after_restart",
)
ALLOWED_INPUT = {"pointer": {"click", "scroll"}, "keyboard": {"key", "paste"}}
TIMINGS = {"rust_proposal", "rust_confirm", "render_stable"}


def need(ok, problem):
    if not ok:
        raise ValueError(problem)


def summarize(manifest, events):
    need(manifest.get("native") == "windows-webview2", "No native Windows evidence")
    need(manifest.get("model_calls") == 0, "Inference forbidden")
    need(manifest.get("phase") == "paired", "Wrong measurement phase")
    for k in ("comparability_id", "input_sha256", "initial_protection_sha256",
              "final_partition_sha256", "residual_protection_sha256"):
        need(isinstance(manifest.get(k), str) and manifest[k], f"Missing {k}")
    physical, semantic, timings = Counter(), Counter(), defaultdict(list)
    recorded = set()
    proof, visible = {}, defaultdict(set)
    impression_words, volumes_observed = 0, False
    last = -1
    for i, e in enumerate(events, 1):
        need(e["seq"] == i, "Missing or out-of-order events")
        need(e["run_id"] == manifest["run_id"] and e["mode"] == manifest["mode"], "Run mismatch")
        t = e["ts_monotonic_ms"]
        need(isinstance(t, (int, float)) and t >= last, "Invalid timestamps")
        last = t
        kind = e["kind"]
        if kind == "physical":
            need(e["action"] in ALLOWED_INPUT.get(e["input"], set()), "Unrecognized physical event")
            gid = e["gesture_id"]
            need(gid not in recorded, "Physical gesture counted twice")
            recorded.add(gid)
            physical[e["action"]] += 1
        elif kind == "semantic":
            if e.get("gesture_id") is not None:
                need(e["gesture_id"] in recorded, "Semantic event has no corresponding gesture")
            semantic[e["action"]] += 1
        elif kind == "impression":
            ids = e.get("visible_token_indices")
            if ids is not None:
                need(len(ids) == len(set(ids)) and all(type(x) is int and 0 <= x < e["total_words"] for x in ids), "Invalid visible tokens")
                visible[e["snippet_id"]].update(ids)
                impression_words += len(ids)
                volumes_observed = True
        elif kind == "timing":
            need(e["stage"] in TIMINGS and e["duration_ms"] >= 0, "Invalid timing")
            timings[e["stage"]].append(e["duration_ms"])
        elif kind == "proof":
            need(e["stage"] not in proof, "Repeated proof: preserve runs separately")
            proof[e["stage"]] = e["result"] is True
        else:
            raise ValueError(f"Unknown kind: {kind}")
    need(all(proof.get(x) for x in PROOFS), "Missing or failed final-quality proof")
    need(sum(physical.values()) > 0, "No executed gestures")
    for k in ("residual_decisions",):
        need(type(manifest.get(k)) is int and manifest[k] >= 0, f"Missing {k}")
    return dict(mode=manifest["mode"], gestures=sum(physical.values()), physical=dict(physical),
                semantic=dict(semantic), timing_ms=dict(timings),
                distinct_visible_words=sum(map(len, visible.values())) if volumes_observed else None,
                cumulative_visible_words=impression_words if volumes_observed else None,
                visible_snippets=sum(bool(s) for s in visible.values()) if volumes_observed else None,
                residual_decisions=manifest["residual_decisions"])


def compare(runs):
    need(len(runs) == 3 and {m["mode"] for m, _ in runs} == set(MODES), "Need exactly one run of each mode")
    checks = ("comparability_id", "input_sha256", "initial_protection_sha256",
              "final_partition_sha256", "residual_protection_sha256", "residual_decisions")
    for k in checks:
        need(len({m[k] for m, _ in runs}) == 1, f"Incomparable runs: {k}")
    result = {m["mode"]: summarize(m, e) for m, e in runs}
    deltas = {mode: 1 - result[mode]["gestures"] / result["U0"]["gestures"] for mode in MODES[1:]}
    return {"runs": result, "gesture_reduction_fraction": deltas}


def load(p):
    m = json.loads((p / "manifest.json").read_text(encoding="utf-8"))
    data = (p / "events.jsonl").read_bytes()
    need(hashlib.sha256(data).hexdigest() == m["events_sha256"], "Event stream hash mismatch")
    return m, [json.loads(line) for line in data.splitlines()]


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("run", nargs=3, type=Path)
    opt = cli.parse_args()
    print(json.dumps(compare([load(path) for path in opt.run]), ensure_ascii=False, indent=2))
