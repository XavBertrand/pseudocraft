#!/usr/bin/env python3
"""Materialize pinned, public M7 corpora outside the checkout (developer tool).

python benchmarks/m7/external_corpora.py --cache /tmp/m7-source --fetch \
    --profile baseline --output /tmp/m7-public.json --stats /tmp/m7-counts.json
"""
import argparse
from collections import Counter
import hashlib
from itertools import combinations
import json
from pathlib import Path
import tempfile
import unicodedata
from urllib.request import urlopen

from import_gretel_fr import ALIASES as GRETEL_ALIASES, LABELS, byte_offsets

MANIFEST = Path(__file__).with_name("external-corpora.json")
LEGAL = dict(PERSON="person", ADDRESS="address", COMPANY="organization",
             PHONE="phone_number", EMAIL="email", IBAN="iban", DOB="date",
             SIREN="siren", NIR="nir", SIRET="siret", PLAQUE="license_plate",
             PASSEPORT="passport")
OPENPII = dict(DATE="date", GIVENNAME="person", SURNAME="person", CITY="location",
               EMAIL="email", TELEPHONENUM="phone_number",
               CREDITCARDNUMBER="credit_card", PASSPORTNUM="passport",
               DRIVERLICENSENUM="driving_licence")


def verify(source, spec):
    if source.stat().st_size != spec["bytes"]:
        raise ValueError("wrong source size")
    with source.open("rb") as file:
        sha = hashlib.file_digest(file, "sha256").hexdigest()
    if sha != spec["sha256"]:
        raise ValueError("wrong source SHA-256")


def source_file(cache, spec, fetch):
    path = cache / spec["file"]
    if not path.exists() and fetch:
        cache.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as tmp:
            partial = Path(tmp.name)
            try:
                with urlopen(spec["url"], timeout=120) as stream:
                    left = spec["bytes"]
                    while block := stream.read(min(left + 1, 1024 * 1024)):
                        left -= len(block)
                        if left < 0:
                            raise ValueError("download exceeds pinned size")
                        tmp.write(block)
                tmp.flush()
                verify(partial, spec)
            except BaseException:
                tmp.close()
                partial.unlink()
                raise
        partial.replace(path)
    verify(path, spec)
    return path


def rows(adapter, path):
    if adapter == "gretel":
        from pyarrow import parquet
        data = parquet.ParquetFile(path)
        for batch in data.iter_batches(columns=["generated_text", "pii_spans"]):
            yield from batch.to_pylist()
    else:
        with path.open(encoding="utf-8") as file:
            for line in file:
                yield json.loads(line)


def project(adapter, row, number):
    if adapter == "gretel":
        return str(number), row["generated_text"], json.loads(row["pii_spans"]), "text", gretel_label
    if adapter == "fr_legal":
        return row["id"], row["text"], row["entities"], "text", LEGAL.get
    if row["split"] != "validation":
        raise ValueError("unexpected source partition")
    if row["language"] != "fr" or row["region"] != "FR":
        return None
    return str(row["uid"]), row["source_text"], row["privacy_mask"], "value", OPENPII.get


def gretel_label(label):
    compact = label.strip().lower().replace("-", "_").replace(" ", "_")
    mapped = GRETEL_ALIASES.get(compact, compact)
    return mapped if mapped in LABELS else None


def canonical_digest(value):
    canonical = " ".join(unicodedata.normalize("NFKC", value).casefold().split())
    return hashlib.sha256(canonical.encode()).digest()


def selection_key(name, row_id):
    return hashlib.sha256(f"pseudocraft-m7-external-v1\0{name}\0{row_id}".encode()).hexdigest()


def read_dataset(name, spec, path, profile):
    pool = []
    normalized = Counter()
    skipped = Counter()
    duplicates = 0
    all_count = 0
    seen = set()
    for number, row in enumerate(rows(spec["adapter"], path)):
        all_count += 1
        data = project(spec["adapter"], row, number)
        if data is None:
            continue
        row_id, text, spans, surface, map_label = data
        if row_id in seen:
            raise ValueError("duplicate source ID")
        seen.add(row_id)
        if not isinstance(text, str) or not text:
            skipped["empty_text_documents"] += 1
            continue
        if text.startswith("\ufeff") or "\0" in text:
            skipped["unsupported_input_documents"] += 1
            continue
        offsets = byte_offsets(text)
        ent = set()
        unsupported = Counter()
        for span in spans:
            start, end = span["start"], span["end"]
            if not (type(start) is int and type(end) is int and 0 <= start < end <= len(text)):
                raise ValueError("invalid Unicode boundaries")
            if surface in span and text[start:end] != span[surface]:
                raise ValueError("gold surface mismatch")
            label = span["label"]
            category = map_label(label)
            if category is None:
                unsupported[label] += 1
                continue
            key = offsets[start], offsets[end], category
            duplicates += key in ent
            ent.add(key)
        key = selection_key(name, row_id)
        content_hash = canonical_digest(text)
        normalized[content_hash] += 1
        pool.append((key, content_hash, dict(
            id=f"{name}-{key[:16]}", corpus=name, split="full", text=text,
            entities=[dict(start=a, end=b, category=c) for a, b, c in sorted(ent)],
            critical=False), unsupported))
    if all_count != spec["rows"]:
        raise ValueError(f"{name}: expected {spec['rows']} source rows, read {all_count}")
    limit = spec.get(f"{profile}_limit", len(pool))
    pool.sort(key=lambda item: item[0])
    selected = pool[:limit]
    mapped_selected = Counter(e["category"] for _, _, case, _ in selected for e in case["entities"])
    ignored_selected = sum((x[3] for x in selected), Counter())
    source_ignored = sum((x[3] for x in pool), Counter())
    report = dict(official_partition=spec["official_partition"], dataset_revision=spec["revision"],
                  license=spec["license"], attribution=spec["attribution"],
                  source_url=spec["url"], source_sha256=spec["sha256"], source_records=all_count,
                  matching_language_records=len(seen), eligible_records=len(pool), records=len(selected),
                  source_duplicate_annotation_count=duplicates,
                  source_normalized_duplicate_documents=sum(x - 1 for x in normalized.values()),
                  source_excluded=dict(skipped), source_unprojected_annotation_counts=dict(source_ignored),
                  mapped_annotation_counts=dict(mapped_selected), unprojected_annotation_counts=dict(ignored_selected))
    return [x[2] for x in selected], report, set(normalized)


def reserved_path(path):
    # Source payloads only go to temporary/private developer storage, not tracked worktrees.
    resolved = path.resolve()
    return any(((base / ".git").is_file() or (base / ".git" / "HEAD").is_file()) for base in (resolved, *resolved.parents) if base.parent != base)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--datasets", nargs="+", help="default: all three pinned datasets")
    parser.add_argument("--cache", type=Path, required=True, help="directory outside git checkout")
    parser.add_argument("--fetch", action="store_true", help="download missing pinned public files")
    parser.add_argument("--profile", choices=["pr", "baseline", "full"], default="baseline")
    parser.add_argument("--output", type=Path, required=True, help="new M7 JSON file outside checkout")
    parser.add_argument("--stats", type=Path, required=True, help="new metadata JSON, counts only")
    args = parser.parse_args()
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    named = manifest["datasets"]
    selected = args.datasets or list(named)
    if len(set(selected)) != len(selected) or not set(selected) <= named.keys():
        parser.error("unknown or duplicate dataset")
    if any(reserved_path(p) for p in (args.output, args.cache)):
        parser.error("source and materialized corpus must stay outside Git checkouts")
    if args.output == args.stats or args.output.exists() or args.stats.exists():
        parser.error("output paths must be different and unused")
    results, stats, fingerprints = [], {}, {}
    try:
        for name in selected:
            spec = named[name]
            path = source_file(args.cache, spec, args.fetch)
            cases, stats[name], fingerprints[name] = read_dataset(name, spec, path, args.profile)
            results.extend(cases)
        if len(set(c["id"] for c in results)) != len(results):
            raise ValueError("materialized ID collision")
        overlaps = {f"{a} / {b}": len(fingerprints[a] & fingerprints[b])
                    for a, b in combinations(selected, 2)}
        with args.output.open("x", encoding="utf-8", newline="\n") as file:
            json.dump(dict(version=1, cases=results), file, ensure_ascii=False, separators=(",", ":"))
            file.write("\n")
        with args.output.open("rb") as file:
            materialized_sha = hashlib.file_digest(file, "sha256").hexdigest()
        with args.stats.open("x", encoding="utf-8", newline="\n") as file:
            json.dump(dict(version=1, profile=args.profile, documents=len(results),
                           materialized_sha256=materialized_sha, datasets=stats,
                           normalized_overlap_distinct_texts=overlaps),
                      file, indent=2, sort_keys=True, ensure_ascii=False)
            file.write("\n")
    except (OSError, ValueError, KeyError, TypeError, ImportError) as err:
        parser.error(f"public pins or annotations invalid ({type(err).__name__}): {err}")


if __name__ == "__main__":
    main()
