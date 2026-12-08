#!/usr/bin/env python3
"""Replay the frozen independent M7.3 holdout; share only aggregate outputs."""
from collections import Counter, defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
import sys
from subprocess import SubprocessError

from analyze import Invalid, Parser, local_path, private_dir, small_read, write_report
from compare_oracle import compare, materialize, reference, relation, replay_case, view

LOCK = Path(__file__).with_name("identity_holdout.lock.json")


def load_corpus(folder, lock):
    files = {}
    for name in ("independent-cases.json", "per-case-metadata.json"):
        content = small_read(folder / name, 64 * 1024)
        if sha256(content).hexdigest() != lock["sha256"][name]:
            raise Invalid("Empreinte du corpus figé incorrecte.")
        files[name] = json.loads(content)
    cases, meta = files["independent-cases.json"], files["per-case-metadata.json"]
    if cases.keys() != meta.keys() or len(cases) != lock["counts"]["cases"]:
        raise Invalid("Le manifeste ne couvre pas exactement le corpus.")
    return cases, meta


def hard_pairs(gold, body, raw):
    rows = reference(gold, body)
    pairs = set()
    for left, right in raw:
        if type(left) is not int or type(right) is not int or not (1 <= left < right <= len(rows)):
            raise Invalid("Paire négative critique invalide.")
        a, owner_a = rows[left - 1]
        b, owner_b = rows[right - 1]
        if owner_a is None or owner_b is None or owner_a == owner_b or (a, b) in pairs:
            raise Invalid("Paire négative non justifiée ou dupliquée.")
        pairs.add((a, b))
    return pairs


def add(target, result, critical):
    target["cases"]["count"] += 1
    target["mentions"]["reference"] += result["reference_mentions"]
    target["mentions"]["indeterminable"] += result["unknown_reference_owners"]
    target["automatic_status"].update(result["automatic_status"])
    target["oracle_status"].update(result["oracle_status"])
    target["mention_transitions"].update(result["mention_transitions"])
    target["unknown_owner_automatically_grouped"].update(result["unknown_owner_automatically_grouped"])
    target["all_document_mandatory_decisions"].update(result["all_document_mandatory_decisions"])
    for kind, transitions in result["pair_transitions"].items():
        target[kind].update(transitions)
    target["critical_different_owner_pairs"].update(critical)


def run():
    p = Parser(description=__doc__)
    for flag in ("fixture-dir", "binary", "models", "ort", "out"):
        p.add_argument("--" + flag, required=True)
    args = p.parse_args()
    lock = json.loads(LOCK.read_bytes())
    cases, meta = load_corpus(local_path(args.fixture_dir), lock)
    out = private_dir(args.out)
    if any(out.iterdir()):
        raise Invalid("Utiliser un dossier de sortie vide.")
    paths = tuple(map(local_path, (args.binary, args.models, args.ort)))
    totals, families = defaultdict(Counter), defaultdict(lambda: defaultdict(Counter))
    counts = Counter(cases=len(cases), mentions=0, indeterminable=0, critical_negative_pairs=0)
    # Verify the full frozen inventory before invoking either engine.
    for case, marked in cases.items():
        family = meta[case]["family"]
        if not re.fullmatch(r"[a-z0-9-]+", case) or family not in lock["families"]:
            raise Invalid("Identifiants du corpus non reconnus.")
        body, gold, _ = materialize(marked)
        counts["mentions"] += len(gold["mentions"])
        counts["indeterminable"] += sum("owner" not in m for m in gold["mentions"])
        counts["critical_negative_pairs"] += len(hard_pairs(gold, body, meta[case]["hard_negative_pairs"]))
    if counts != lock["counts"]:
        raise Invalid("Les dénominateurs du corpus ne correspondent pas au manifeste.")
    for case, marked in cases.items():
        auto, ora, gold = replay_case(*paths, out / case, marked)
        result = compare(auto, ora, gold)
        body, _, _ = materialize(marked)
        ref = reference(gold, body)
        _, ga = view(auto, ref)
        _, go = view(ora, ref)
        critical = Counter(f"{relation(a, b, ga)}->{relation(a, b, go)}"
                           for a, b in hard_pairs(gold, body, meta[case]["hard_negative_pairs"]))
        add(totals, result, critical)
        add(families[meta[case]["family"]], result, critical)
    write_report(out, "independent-qualification-aggregate.json", {
        "schema_version": 1, "counts": counts, "totals": totals, "by_family": families,
    })
    print("Qualification indépendante terminée. Ne partager que l’agrégat.")


if __name__ == "__main__":
    try:
        run()
    except Invalid as error:
        sys.exit(f"Qualification arrêtée : {error}")
    except (OSError, ValueError, TypeError, KeyError, AttributeError, RecursionError, SubprocessError):
        sys.exit("Qualification arrêtée : fichier ou données invalides.")
