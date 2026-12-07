#!/usr/bin/env python3
"""Audit pinned PII-Bench and score a separate typed-value diagnostic."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys
import unicodedata

REVISION = "b28c1345d8264b08510d8fba4528cbd70a4bbe24"
SOURCE = f"https://raw.githubusercontent.com/shenhao-stu/PII-Bench/{REVISION}/data/cleaned"
FILES = {
    "single": (1214, 2920459, "7d0896a38169fb095b177492f24410b62a317ee2fcc80ad8eeb524784fce0228"),
    "multi": (1228, 3489937, "3c8e834711bc6ab96b68c7348da1af5e534d19cdc636e8cc3225feaf8c271613"),
    "hard": (200, 488350, "4f56c9f7586f81f073c8a25d3d732ea90d2f3bcc72f13bbad15228de95fb2c17"),
    "distract": (200, 2368808, "bc8dcb5c284013d3fcef637134f09859c10838b20b1e4e78071f9b26b7472846"),
}
TYPES = {
    "Bank Account Number": "bank_account",
    "City or Region": "location",
    "Company Name": "organization",
    "Credit Card Number": "credit_card",
    "Driver's License": "driving_licence",
    "Email Address": "email",
    "Employee Badge Number": "employee_id",
    "License Plate Number": "license_plate",
    "Medical Institution Name": "organization",
    "Name": "person",
    "Nickname": "person",
    "Non-Governmental Organization Name": "organization",
    "Passport Number": "passport",
    "Phone Numbers": "phone_number",
    "Public Institution Name": "organization",
    "School Name": "organization",
    "Social Media Username": "username",
    "Specific Date": "date",
    "Student ID Number": "student_id",
    "Work or Home Detailed Address": "address",
}
CASEBOOK = Path(__file__).resolve().parents[2]


def canon(text):
    return " ".join(unicodedata.normalize("NFC", text).casefold().split())


def data(folder):
    for split, (count, size, digest) in FILES.items():
        path = folder / f"pii_{split}.jsonl"
        with path.open("rb") as f:
            blob = f.read(size + 1)
        if len(blob) != size or hashlib.sha256(blob).hexdigest() != digest:
            raise ValueError(f"{split} source integrity")
        rows = [json.loads(line) for line in blob.splitlines()]
        ids = set()
        for row in rows:
            ent = row["entities"]
            lists = [ent["total"], ent["total_subjects"], ent["total_types"], ent["total_tags"]]
            identifier = row["sample_id"]
            if (identifier in ids or not isinstance(row["usr_desc"], str)
                    or not row["usr_desc"] or len(set(map(len, lists))) != 1
                    or any(not isinstance(value, str) or not canon(value) for value in ent["total"])):
                raise ValueError(f"{split} unexpected row")
            ids.add(identifier)
        if len(rows) != count:
            raise ValueError(f"{split} unexpected row count")
        yield split, rows


def summary(folder):
    docs, out = {}, {}
    for split, rows in data(folder):
        docs[split] = {r["usr_desc"] for r in rows}
        out[split] = dict(queries=len(rows), descriptions=len(docs[split]),
                          multi_subject_queries=sum(r["num_subjects"] > 1 for r in rows),
                          tags=dict(Counter(t for r in rows for t in r["entities"]["total_tags"])))
    return dict(revision=REVISION, source=SOURCE, license="CC-BY-4.0", splits=out,
                hard_already_in_single_multi=len(docs["hard"] & (docs["single"] | docs["multi"])),
                distract_already_in_single_multi=len(docs["distract"] & (docs["single"] | docs["multi"])))


def prepare(folder):
    cases, by_id = [], {}
    for split, rows in data(folder):
        if split == "hard":
            continue  # Subset of existing descriptions, never add it to the base denominator.
        on_desc = {}
        for r in rows:
            text = r["usr_desc"]
            entities = r["entities"]
            gold = {(tag, canon(value)) for tag, value in zip(entities["total_tags"], entities["total"])}
            if text in on_desc:
                if gold != on_desc[text]:
                    raise ValueError(f"{split} query twins differ in task-1 value and tag set")
                continue
            on_desc[text] = gold
            identifier = f"shenhao-{split}-{hashlib.sha256(text.encode()).hexdigest()[:20]}"
            if identifier in by_id:
                raise ValueError("duplicate local ID")
            by_id[identifier] = (split, text, gold)
            cases.append(dict(id=identifier, corpus=f"shenhao-{split}", split="full",
                              text=text, entities=[], critical=False))
    return dict(version=1, cases=cases), by_id


def local_path(p):
    p = p.resolve()
    if p.is_relative_to(CASEBOOK):
        raise ValueError("path must be outside checkout")
    return p


def write_json(path, value):
    with local_path(path).open("x", encoding="utf-8", newline="\n") as out:
        json.dump(value, out, ensure_ascii=False, indent=2)
        out.write("\n")


def score(folder, pred_path):
    _, by_id = prepare(folder)
    pred = json.loads(local_path(pred_path).read_text(encoding="utf-8"))
    rows = {}
    if pred["version"] != 1:
        raise ValueError("invalid predictions version")
    engine = pred["engine"]
    if re.fullmatch(r"[a-zA-Z0-9_-]{1,60}", engine) is None:
        raise ValueError("invalid engine label")
    for row in pred["cases"]:
        key = row["id"]
        if key in rows or key not in by_id:
            raise ValueError("invalid or duplicate prediction ID")
        rows[key] = row["entities"]
    if rows.keys() != by_id.keys():
        raise ValueError("input coverage differs from prepared cohort")

    results = {split: Counter() for split in ("single", "multi", "distract")}
    summaries = {split: {} for split in results}
    for key, (split, text, tag_values) in by_id.items():
        gold = {(TYPES[tag], value) for tag, value in tag_values if tag in TYPES}
        raw = text.encode("utf-8")
        boundaries = {0}
        p = 0
        for char in text:
            p += len(char.encode())
            boundaries.add(p)
        projected = set()
        for span in rows[key]:
            start, end = span["start"], span["end"]
            if not (type(start) is int and type(end) is int and start < end
                    and {start, end} <= boundaries):
                raise ValueError("invalid UTF-8 byte interval")
            category = span["category"]
            if category in TYPES.values():
                projected.add((category, canon(raw[start:end].decode())))
        c = results[split]
        c["documents"] += 1
        c["unmapped_tag_values"] += sum(tag not in TYPES for tag, _ in tag_values)
        c["mapped_typed_values"] += len(gold)
        c["typed_values_recovered"] += len(gold & projected)
        for category, value in gold:
            group = summaries[split].setdefault(category, Counter())
            group["mapped_typed_values"] += 1
            group["typed_values_recovered"] += int((category, value) in projected)
    return dict(version=1, engine=engine, protocol="m7-typed-value-recall-not-official",
                splits={s: dict(counts=c, by_category=summaries[s]) for s, c in results.items()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["inventory", "prepare", "score"])
    parser.add_argument("folder", type=Path, help="directory with the four given pinned pii_*.jsonl files")
    parser.add_argument("output", type=Path)
    parser.add_argument("--predictions", type=Path, help="local typed UTF-8 span interchange for score")
    args = parser.parse_args()
    try:
        folder = local_path(args.folder)
        if args.command == "inventory":
            value = summary(folder)
        elif args.command == "prepare":
            value, _ = prepare(folder)
        else:
            if args.predictions is None:
                parser.error("score requires --predictions")
            value = score(folder, args.predictions)
        write_json(args.output, value)
    except (OSError, ValueError, KeyError, TypeError) as err:
        # Keep source, predictions and arbitrary exception values out of logs.
        print(f"PII-Bench adapter failed ({type(err).__name__})", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
