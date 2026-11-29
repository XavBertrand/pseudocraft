"""Select M2B on development data, then evaluate the frozen configuration separately."""
import argparse
from hashlib import sha256
import json
from pathlib import Path

from corpus import FIXTURES, ROOT
from metrics import Evaluation, decode, key
from probes import augment

HERE = Path(__file__).resolve().parent
M2 = json.loads((ROOT / "tools/m2/protocol.json").read_text())
PROTOCOL = json.loads((HERE / "protocol.json").read_text())
PROMPTS = {"m2": {label: label for label in M2["labels"]}}
PROMPTS.update((item["id"], item["models"]) for item in PROTOCOL["alternatives"])
MODEL_SCOPE = set(M2["labels"])
ALL_SCOPE = MODEL_SCOPE | set(PROTOCOL["rule_only"])
THRESHOLDS = PROTOCOL["thresholds"]


def load(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def digest(path):
    return sha256(Path(path).read_bytes()).hexdigest()


def write(path, value):
    Path(path).write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def prompt_config(ids):
    return [dict(id=name, labels=list(PROMPTS[name])) for name in ids]


def predictions(raw, config):
    models = PROMPTS[config["prompt"]]
    return {case_id: decode(item["spans"], models, config["threshold"], config["overrides"])
            for case_id, item in raw["runs"][config["prompt"]].items()}


def config_for(prompt, threshold):
    return dict(prompt=prompt, threshold=threshold, overrides={})


def validate_capture(raw, split, prompt_ids):
    fixture = FIXTURES / f"{split}.json"
    expected = {"bytes": fixture.stat().st_size, "sha256": digest(fixture)}
    if raw["dataset"] != expected or raw["prompts"] != prompt_config(prompt_ids):
        raise ValueError("Captured documents or prompts do not match the requested split")
    if raw["threads"] != 4 or abs(raw["floor"] - min(THRESHOLDS)) > 1e-7:
        raise ValueError("Candidate capture used a different thread count or score floor")
    cases = load(fixture)
    for captured in raw["runs"].values():
        if captured.keys() != {case["id"] for case in cases}:
            raise ValueError("Candidate capture is missing documents")
    return cases


def evaluate(raw, config, model, all_sensitive=None, errors=False):
    preds = predictions(raw, config)
    report = dict(config=config, model_scope=model.score(preds))
    if all_sensitive is not None:
        report["all_sensitive"] = all_sensitive.score(preds, errors=errors)
    return report


def rank(result):
    row = result["model_scope"]
    return (row["covered_characters"], row["tp"], -row["fp"],
            -len(result["config"]["overrides"]))


def eligible(result):
    row = result["model_scope"]
    selection = PROTOCOL["selection"]
    return ((row["precision"] or 0) >= selection["min_model_precision"]
            and row["strict_fp_per_document"] <= selection["max_strict_false_positives_per_document"])


def m2_errors():
    cases = load(ROOT / "tests/fixtures/gliner/fr-synthetic.json")
    source = load(ROOT / "docs/benchmarks/results/direct-windows-offline.json")
    excluded_tracks = {"nested", "preserved", "deterministic"}
    predictions = {}
    for case, record in zip(cases, source["cases"], strict=True):
        if case["id"] != record["id"]:
            raise ValueError("Archived M2 report does not match the fixture")
        excluded = {key(a) for a in case["annotations"] if a["track"] in excluded_tracks}
        predictions[case["id"]] = [p for p in record["spans"] if key(p) not in excluded]
    report = Evaluation(cases, excluded_tracks=excluded_tracks).score(predictions, errors=True)
    report["excluded_annotations"] = [dict(case=c["id"], **a) for c in cases
                                      for a in c["annotations"] if a["track"] in excluded_tracks]
    return report


def limits(raw, cases):
    chunks = [chunk for run in raw["runs"].values() for case in run.values()
              for chunk in case["chunks"]]
    first = next(iter(raw["runs"].values()))
    chunks_per_case = {name: len(record["chunks"]) for name, record in first.items()}
    crossing = [dict(case=case["id"], **a)
                for case in cases for a in case["annotations"]
                if any(a["start"] < c["end"] < a["end"] for c in first[case["id"]]["chunks"])]
    return dict(max_words=max(c["words"] for c in chunks),
                max_subtokens=max(c["subtokens"] for c in chunks),
                chunks_over_512_subtokens=sum(c["subtokens"] > 512 for c in chunks),
                chunks_per_document=chunks_per_case, annotations_crossing_chunk_cuts=crossing)


def experiments(raw, config, cases, all_sensitive):
    preds = predictions(raw, config)
    return {mode: all_sensitive.score(
                {case["id"]: augment(case["text"], preds[case["id"]], mode) for case in cases},
                errors=mode == "combined")
            for mode in ("rules", "exact", "alias", "combined")}


def point(result):
    scores = result["model_scope"]
    fields = ("precision", "recall", "f1", "coverage", "covered_characters", "tp", "fp",
              "strict_fp_per_document", "complete_misses", "partial_misses")
    return dict(config=result["config"], **{field: scores[field] for field in fields})


def develop(raw, out):
    cases = validate_capture(raw, "dev", list(PROMPTS))
    model, all_sensitive = Evaluation(cases, MODEL_SCOPE), Evaluation(cases, ALL_SCOPE)
    grid = sorted({*THRESHOLDS, *(round(i * PROTOCOL["curve_step"], 3) for i in range(4, 40))})
    uniform = [evaluate(raw, config_for(prompt, t), model, all_sensitive)
               for prompt in PROMPTS for t in THRESHOLDS]
    curve = [point(evaluate(raw, config_for(prompt, t), model)) for prompt in PROMPTS for t in grid]
    eligible_uniform = [row for row in uniform if eligible(row)]
    if not eligible_uniform:
        raise ValueError("No uniform configuration meets the published development constraints")
    best = max(eligible_uniform, key=rank)
    tuned = best
    trials = []
    # One coordinate pass in baseline label order. Every trial is measured on the whole
    # corpus because filtering one category can release overlaps for another category.
    for label in M2["labels"]:
        if (label not in PROMPTS[best["config"]["prompt"]].values()
                or best["model_scope"]["per_category"][label]["support"]
                < PROTOCOL["selection"]["min_dev_support_for_category_override"]):
            continue
        options = []
        for threshold in THRESHOLDS:
            config = tuned["config"]
            if threshold == config["threshold"]:
                continue
            overrides = {**config["overrides"], label: threshold}
            options.append(evaluate(raw, {**config, "overrides": overrides}, model))
        trials.extend({**point(row), "changed_category": label,
                       "metrics_for_changed_category": row["model_scope"]["per_category"][label]}
                      for row in options)
        tuned = max([tuned, *(row for row in options if eligible(row))], key=rank)
    gain = tuned["model_scope"]["coverage"] - best["model_scope"]["coverage"]
    selected = tuned if gain >= PROTOCOL["selection"]["min_dev_covered_character_gain_for_overrides"] else best
    config = selected["config"]
    lock = dict(config=config, development_sha256=digest(FIXTURES / "dev.json"),
                holdout_sha256=digest(FIXTURES / "holdout.json"),
                protocol_sha256=digest(HERE / "protocol.json"),
                probes_sha256=digest(HERE / "probes.py"))
    write(out / "selected.json", lock)
    write(out / "development.json", dict(
        assets=raw["assets"], dataset=raw["dataset"], limits=limits(raw, cases),
        selected=evaluate(raw, config, model, all_sensitive, errors=True),
        baseline=evaluate(raw, config_for("m2", M2["threshold"]), model, all_sensitive, errors=True),
        best_uniform=best, best_coordinate_result=tuned, category_trials=trials,
        per_prompt_best={prompt: next(iter(sorted(
            (row for row in eligible_uniform if row["config"]["prompt"] == prompt),
            key=rank, reverse=True)), None) for prompt in PROMPTS},
        uniform=uniform, curve=curve, hybrid_probes=experiments(raw, config, cases, all_sensitive)))


def holdout(raw, out):
    lock = load(out / "selected.json")
    for field, path in (("development_sha256", FIXTURES / "dev.json"),
                        ("holdout_sha256", FIXTURES / "holdout.json"),
                        ("protocol_sha256", HERE / "protocol.json"),
                        ("probes_sha256", HERE / "probes.py")):
        if lock[field] != digest(path):
            raise ValueError(f"Freeze verification failed: {field}")
    selected = lock["config"]
    cases = validate_capture(raw, "holdout", list(dict.fromkeys(("m2", selected["prompt"]))))
    model, all_sensitive = Evaluation(cases, MODEL_SCOPE), Evaluation(cases, ALL_SCOPE)
    uniform = {**selected, "overrides": {}}
    write(out / "holdout.json", dict(
        assets=raw["assets"], dataset=raw["dataset"], limits=limits(raw, cases),
        selected=evaluate(raw, selected, model, all_sensitive, errors=True),
        selected_uniform=evaluate(raw, uniform, model, all_sensitive),
        baseline=evaluate(raw, config_for("m2", M2["threshold"]), model, all_sensitive, errors=True),
        hybrid_probes=experiments(raw, selected, cases, all_sensitive)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("m2", "prompts-dev", "prompts-holdout", "dev", "holdout"))
    parser.add_argument("path", type=Path)
    parser.add_argument("--cache", type=Path)
    args = parser.parse_args()
    if args.action == "m2":
        write(args.path, m2_errors())
    elif args.action == "prompts-dev":
        write(args.path, prompt_config(PROMPTS))
    elif args.action == "prompts-holdout":
        config = load(args.path / "selected.json")["config"]
        print(json.dumps(prompt_config(dict.fromkeys(("m2", config["prompt"])))))
    elif args.cache is None:
        parser.error("scoring requires --cache")
    elif args.action == "dev":
        develop(load(args.cache), args.path)
    else:
        holdout(load(args.cache), args.path)


if __name__ == "__main__":
    main()
