#!/usr/bin/env python3
"""Materialize synthetic UTF-8 input + independent outcome key for a future UI run."""
import argparse
import hashlib
import json
from pathlib import Path
import re

# Fictional records. Owner tags are removed from the application input.
SOURCE = """Audience fictive : le dossier ⟦K|RP-47⟧ demeure au greffe.
⟦P:alpha|Lucie Fontenelle⟧ dépose la pièce de chronologie.
La note de ⟦P:alpha|Lucie Fontenelle⟧ est lue à voix haute.
Le procès-verbal attribue la correction du folio à ⟦P:alpha|Lucie Fontenelle⟧.
La signature de ⟦P:alpha|Lucie Fontenelle⟧ confirme la correction.

Cahier de greffe fictif : Mme ⟦P:greffe|Élise Merlac⟧ consigne les entrées.
Le registre est paraphé par Mme ⟦P:greffe|Élise Merlac⟧.
Mme ⟦P:greffe|Élise Merlac⟧ confirme la date du dépôt.
Cahier de transport fictif : Mme ⟦P:transport|Élise Merlac⟧ réceptionne les enveloppes.
Le manifeste porte le paraphe de Mme ⟦P:transport|Élise Merlac⟧.
Mme ⟦P:transport|Élise Merlac⟧ demande une copie du manifeste.
Les deux signataires sont des personnes distinctes : l'une tient le registre du greffe, l'autre reçoit les enveloppes.

Le montant ⟦K|180,00 €⟧ reste une mention comptable.
IBAN de test : ⟦I|FR76 3000 6000 0112 3456 7890 189⟧.
"""
TAG = re.compile(r"⟦(P:[a-z]+|I|K)\|([^⟧]+)⟧")
SCENARIO = (
    "open_review",
    "open_group",
    "view_each_context",
    "confirm_pure_group",
    "inspect_contaminated_group",
    "remove_members_from_selection",
    "confirm_remaining_subset",
    "resolve_other_owner_separately",
    "exercise_correction_and_undo",
    "verify_unresolved_required_export_is_blocked",
    "resolve_required_rows",
    "publish_allowed_export",
    "restart_process",
    "restore_original_exactly",
)


def render():
    chunks=[]; refs=[]; start=0; at=0
    for hit in TAG.finditer(SOURCE):
        prefix=SOURCE[start:hit.start()].encode()
        chunks.append(prefix); at+=len(prefix)
        value=hit[2].encode()
        role=hit[1]
        item={"start":at,"end":at+len(value)}
        if role.startswith("P:"):
            item.update(owner=role[2:],category="person",status="protect")
        elif role=="I":
            item.update(category="iban",status="protect")
        else:
            item.update(status="preserve")
        refs.append(item)
        chunks.append(value);at+=len(value);start=hit.end()
    chunks.append(SOURCE[start:].encode())
    data=b"".join(chunks)
    assert all(0 <= r["start"] < r["end"] <= len(data) for r in refs)
    for r in refs:
        data[r["start"]:r["end"]].decode()
    return data, refs


def write_exclusive(path,content):
    with path.open("xb") as f:
        f.write(content)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--application-input",type=Path,required=True)
    parser.add_argument("--evaluator-key",type=Path,required=True)
    args=parser.parse_args()
    assert args.application_input.resolve().parent != args.evaluator_key.resolve().parent, (
        "use isolated directories; Rust/driver never receive the evaluator key")
    data,refs=render()
    args.application_input.parent.mkdir(parents=True,exist_ok=True)
    args.evaluator_key.parent.mkdir(parents=True,exist_ok=True)
    write_exclusive(args.application_input,data)
    result={"schema":1,"synthetic":True,"text_sha256":hashlib.sha256(data).hexdigest(),
            "spans":refs,"scripted_stages":SCENARIO,
            "scoring_only":True,"expected_exact_original_restoration":True}
    write_exclusive(args.evaluator_key,(json.dumps(result,ensure_ascii=False,indent=2)+"\n").encode())


if __name__=="__main__":
    main()
