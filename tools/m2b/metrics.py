"""Occurrence-level and character-level metrics on independently marked spans."""
from collections import defaultdict
from struct import pack, unpack


def key(span):
    return span["start"], span["end"], span["label"]


def overlap(a, b):
    return a[0] < b[1] and b[0] < a[1]


def f32(value):
    return unpack("<f", pack("<f", value))[0]


def decode(candidates, models, threshold, overrides):
    """Apply the native strict cutoff before its stable descending-score greedy pass."""
    cutoffs = {label: f32(overrides.get(category, threshold))
               for label, category in models.items()}
    selected = []
    for span in candidates:
        a, b, label = key(span)
        if f32(span["score"]) <= cutoffs[label]:
            continue
        if any(overlap((a, b), key(other)) for other in selected):
            continue
        selected.append({**span, "label": models[label]})
    return sorted(selected, key=key)


def char_span(span, offsets):
    return set(range(offsets[span["start"]], offsets[span["end"]]))


def offsets(text):
    result = {0: 0}
    byte = 0
    for index, char in enumerate(text, 1):
        byte += len(char.encode())
        result[byte] = index
    return result


def validate_span(span, source, boundaries):
    a, b, label = key(span)
    if a not in boundaries or b not in boundaries or a >= b or not label:
        raise ValueError(f"Invalid annotation or detection: {(a, b, label)}")
    if "text" in span and source[a:b].decode() != span["text"]:
        raise ValueError("Annotation surface differs from its UTF-8 slice")


def summarize(counts):
    tp, fp, fn = (counts.get(name, 0) for name in ("tp", "fp", "fn"))
    sensitive = counts.get("sensitive_characters", 0)
    return {
        **counts,
        "support": tp + fn,
        "precision": tp / (tp + fp) if tp + fp else None,
        "recall": tp / (tp + fn) if tp + fn else None,
        "f1": 2 * tp / (2 * tp + fp + fn) if tp + fp + fn else None,
        "coverage": counts.get("covered_characters", 0) / sensitive if sensitive else None,
    }


COUNT_NAMES = (
    "tp", "fp", "fn", "exact_boundary_recall_count", "boundary_or_category_misses",
    "complete_misses", "partial_misses", "fully_covered_occurrences",
    "no_overlap_false_positives", "non_sensitive_substituted_characters",
    "sensitive_characters", "covered_characters",
)


def miss_kind(gold, hits, covered, total):
    if not hits:
        return "complete_miss"
    if any(key(p)[:2] == key(gold)[:2] for p in hits):
        return "wrong_category"
    state = "partial_coverage" if covered < total else "full_coverage_boundary_error"
    return state if any(p["label"] == gold["label"] for p in hits) else state + "_and_wrong_category"


class Evaluation:
    def __init__(self, cases, labels=None, excluded_tracks=()):
        self.cases = []
        self.labels = labels
        for case in cases:
            boundaries = offsets(case["text"])
            source = case["text"].encode()
            for ann in case["annotations"]:
                validate_span(ann, source, boundaries)
            gold = [a for a in case["annotations"]
                    if (labels is None or a["label"] in labels)
                    and a.get("track") not in excluded_tracks]
            if len({key(a) for a in gold}) != len(gold):
                raise ValueError(f"duplicate annotation: {case['id']}")
            self.cases.append((case["id"], boundaries, source, gold))

    def score(self, predictions, errors=False):
        counts = defaultdict(lambda: dict.fromkeys(COUNT_NAMES, 0))
        overall = counts[None]
        false_negatives, false_positives = [], []

        for case_id, boundaries, source, gold in self.cases:
            predicted = predictions[case_id]
            for span in predicted:
                validate_span(span, source, boundaries)
            predicted_by_key = {key(p): p for p in predicted}
            if len(predicted) != len(predicted_by_key):
                raise ValueError(f"duplicate prediction: {case_id}")
            gold_keys = {key(a) for a in gold}
            predicted_chars = set().union(*(char_span(p, boundaries) for p in predicted))
            gold_chars = set().union(*(char_span(a, boundaries) for a in gold))
            overall["covered_characters"] += len(gold_chars & predicted_chars)
            overall["sensitive_characters"] += len(gold_chars)
            overall["non_sensitive_substituted_characters"] += len(predicted_chars - gold_chars)
            for ann in gold:
                a = key(ann)
                chars = char_span(ann, boundaries)
                covered = len(chars & predicted_chars)
                hits = [p for p in predicted if overlap(a, key(p))]
                category = counts[a[2]]
                category["covered_characters"] += covered
                category["sensitive_characters"] += len(chars)
                for target in (overall, category):
                    target["exact_boundary_recall_count"] += any(key(p)[:2] == a[:2] for p in hits)
                    if covered == 0:
                        target["complete_misses"] += 1
                    elif covered < len(chars):
                        target["partial_misses"] += 1
                    else:
                        target["fully_covered_occurrences"] += 1
                    if a in predicted_by_key:
                        target["tp"] += 1
                    else:
                        target["fn"] += 1
                        target["boundary_or_category_misses"] += covered == len(chars)
                if errors and a not in predicted_by_key:
                    false_negatives.append(dict(
                        case=case_id, **ann, kind=miss_kind(ann, hits, covered, len(chars)),
                        uncovered_characters=len(chars) - covered,
                        overlaps=[with_surface(p, source) for p in hits],
                    ))
            for pred in predicted:
                p = key(pred)
                if p in gold_keys:
                    continue
                hits = [a for a in gold if overlap(p, key(a))]
                unneeded = len(char_span(pred, boundaries) - gold_chars)
                category = counts[p[2]]
                category["non_sensitive_substituted_characters"] += unneeded
                for target in (overall, category):
                    target["fp"] += 1
                    target["no_overlap_false_positives"] += not hits
                if errors:
                    if not hits:
                        kind = "no_sensitive_overlap"
                    elif any(key(a)[:2] == p[:2] for a in hits):
                        kind = "wrong_category"
                    else:
                        kind = "incorrect_boundary" if any(a["label"] == p[2] for a in hits) \
                            else "incorrect_boundary_and_category"
                    false_positives.append(dict(
                        case=case_id, **with_surface(pred, source), kind=kind,
                        non_sensitive_characters=unneeded, overlaps=hits,
                    ))

        summary = summarize(overall)
        documents = len(self.cases)
        summary.update(documents=documents, strict_fp_per_document=summary["fp"] / documents,
                       no_overlap_fp_per_document=summary["no_overlap_false_positives"] / documents)
        categories = set(counts) - {None}
        if self.labels:
            categories.update(self.labels)
        summary["per_category"] = {label: summarize(counts[label]) for label in sorted(categories)}
        if errors:
            summary.update(false_negatives=false_negatives, false_positives=false_positives)
        return summary


def with_surface(span, source):
    return {**span, "text": source[span["start"]:span["end"]].decode()}
