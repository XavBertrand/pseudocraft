"""Aggregate exact mention coverage from the real review DOM, before manual edits."""
from pathlib import Path
import json

FIXTURE = Path(__file__).with_name("identity-study.json")
LABELS = {
    "Personne": "person",
    "Organisation": "organization",
    "Lieu": "location",
}
MEASURE = """
    const source = document.querySelector('pre[aria-label="Texte original du document"]');
    if (!source) return null;
    const rows = new Map([...document.querySelectorAll('.identity-map-mention')]
      .map(row => [row.closest('[data-mention-key]')?.dataset.mentionKey ?? row.dataset.mention,
                   row.closest('[data-identity-owner]')?.dataset.identityOwner]));
    const begin = source.textContent.lastIndexOf(arguments[0]);
    if (begin < 0) return null;
    const marks = [...source.querySelectorAll('mark[data-mention]')].map(mark => {
      const prefix = document.createRange();
      prefix.setStart(source, 0);
      prefix.setEndBefore(mark);
      return [prefix.toString().length - begin, mark.textContent, mark.title,
              rows.get(mark.dataset.mention) ?? null];
    });
    return {text: source.textContent.slice(begin), marks};
"""


def study_fixture():
    data = json.loads(FIXTURE.read_text(encoding="utf-8"))
    if data["schema"] != 1:
        raise ValueError("unexpected synthetic identity fixture schema")
    return data


def anchored_spans(data):
    found, offset = {}, 0
    for line in data["lines"]:
        text, after = line["text"], 0
        for mention, category, identity in line["mentions"]:
            start = text.index(mention, after)
            after = start + len(mention)
            found[(offset + start, mention)] = (category, identity)
        offset += len(text) + 1
    return found


def totals(data, actual):
    expected = anchored_spans(data)
    marks = list(actual["marks"])
    marks = {(start, surface): (LABELS.get(label), identity) for start, surface, label, identity in marks if start >= 0}
    exact = expected.keys() & marks.keys()
    typed = {key for key in exact if expected[key][0] == marks[key][0]}
    linked = {key: (expected[key][1], marks[key][1]) for key in typed
              if expected[key][1] and marks[key][1]}
    pairs = [(first, second) for i, first in enumerate(linked.values())
             for second in list(linked.values())[i + 1:]]
    return {
        "expected": len(expected), "exact_span": len(exact), "exact_type": len(typed),
        "extra_span": len(marks.keys() - expected.keys()),
        "identity_pairs_observable": len(pairs),
        "incorrect_identity_pairs": sum((a == b) != (x == y) for (a, x), (b, y) in pairs),
    }
