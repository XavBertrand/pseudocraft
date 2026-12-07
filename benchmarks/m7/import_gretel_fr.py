#!/usr/bin/env python3
"""Convert the pinned Gretel France test shard to M7 JSON (development only)."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import sys

REVISION = "3a44850c478f01b157b0ba0f02013a55920007de"
SOURCE = (
    "https://huggingface.co/datasets/gretelai/synthetic_pii_finance_multilingual"
    f"/resolve/{REVISION}/data/France_test-00000-of-00001.parquet"
)
SHA256 = "39fc2777822bbecab2d89bb23cbed40d9825ff4117897b8b025c02287f4ba845"
SIZE = 397822
ROWS = 443

# Only semantically equivalent classes. Generic ID/SSN/account labels do not imply
# French NIR, SIREN, IBAN, etc. Never infer the gold label from the model output.
LABELS = {
    "person", "organization", "location", "address", "email", "phone_number",
    "date", "iban", "nir", "siren", "siret", "username", "case_id",
    "credit_card", "bank_account", "license_plate", "passport", "url",
    "employee_id", "student_id", "driving_licence",
}
ALIASES = {
    "name": "person", "full_name": "person", "first_name": "person",
    "last_name": "person", "given_name": "person", "surname": "person",
    "company": "organization", "company_name": "organization",
    "organisation": "organization", "organization_name": "organization",
    "city": "location", "street_address": "address", "postal_address": "address",
    "email_address": "email", "phone": "phone_number", "telephone": "phone_number",
    "telephone_number": "phone_number", "date_of_birth": "date", "birth_date": "date",
    "user_name": "username", "credit_card_number": "credit_card", "bank_account_number": "bank_account",
    "passport_number": "passport", "driving_license": "driving_licence",
    "driver_license": "driving_licence", "driver_license_number": "driving_licence",
}


def byte_offsets(text):
    offsets = [0]
    for character in text:
        offsets.append(offsets[-1] + len(character.encode("utf-8")))
    return offsets


def convert(rows):
    cases = []
    unsupported = Counter()
    duplicates = 0
    for i, row in enumerate(rows):
        text = row["generated_text"]
        if not isinstance(text, str) or not text:
            raise ValueError(f"invalid text at row {i}")
        offsets = byte_offsets(text)
        spans = json.loads(row["pii_spans"])
        if not isinstance(spans, list):
            raise ValueError(f"invalid span list at row {i}")
        entities = set()
        for span in spans:
            start, end = span["start"], span["end"]
            if not (type(start) is int and type(end) is int and 0 <= start < end < len(offsets)):
                raise ValueError(f"invalid character offsets at row {i}")
            if "text" in span and text[start:end] != span["text"]:
                raise ValueError(f"annotation surface mismatch at row {i}")
            label = span["label"]
            if not isinstance(label, str):
                raise ValueError(f"invalid category at row {i}")
            label = re.sub(r"[ -]+", "_", label.strip().lower())
            category = ALIASES.get(label, label)
            if category not in LABELS:
                unsupported[label] += 1
                continue
            entity = (offsets[start], offsets[end], category)
            duplicates += int(entity in entities)
            entities.add(entity)
        cases.append({
            "id": f"gretel-fr-test-{i:04d}",
            "corpus": "gretel-fr-finance",
            "split": "full",
            "text": text,
            "entities": [
                {"start": start, "end": end, "category": category}
                for start, end, category in sorted(entities)
            ],
            "critical": False,
        })
    return cases, unsupported, duplicates


def main():
    parser = argparse.ArgumentParser(description=__doc__, epilog=f"Pinned source: {SOURCE}")
    parser.add_argument("parquet", type=Path, help="already downloaded public France test shard")
    parser.add_argument("output", type=Path, help="new M7 JSON destination outside the repository")
    args = parser.parse_args()
    with args.parquet.open("rb") as source:
        payload = source.read(SIZE + 1)
    if len(payload) != SIZE or hashlib.sha256(payload).hexdigest() != SHA256:
        parser.error("input size or SHA-256 does not match the pinned public shard")
    try:
        from pyarrow import BufferReader, parquet
    except ImportError:
        parser.error("install PyArrow in the development environment; not a runtime dependency")
    table = parquet.read_table(BufferReader(payload), columns=["generated_text", "pii_spans"])
    if table.num_rows != ROWS:
        parser.error("unexpected number of records in the pinned public shard")
    try:
        cases, unsupported, duplicates = convert(table.to_pylist())
    except (ValueError, KeyError, TypeError):
        parser.error("invalid shard annotation; no corpus written")
    with args.output.open("x", encoding="utf-8", newline="\n") as output:
        json.dump({"version": 1, "cases": cases}, output, ensure_ascii=False)
        output.write("\n")
    print(f"Converted {len(cases)} documents; removed {duplicates} identical span annotations.",
          file=sys.stderr)
    print(f"WARNING: {sum(unsupported.values())} unprojected annotations "
          f"(can affect precision): {dict(sorted(unsupported.items()))}",
          file=sys.stderr)


if __name__ == "__main__":
    main()
