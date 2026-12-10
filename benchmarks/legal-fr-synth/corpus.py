#!/usr/bin/env python3
"""Build/check the annotated French legal synthetic corpus without the engine."""
import argparse
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import sys
import unicodedata

ROOT = Path(__file__).resolve().parent
VERSION = 1
DEVELOP = "ccb4e42bfe87fb4a1a2074c08a68099d9c784514"
SPLITS = {"dev": "development", "val": "validation", "qual": "qualification",
          "reg": "regression"}
FIELDS = {"id", "family", "kind", "tags", "text"}
LABEL = re.compile(r"\[\[([A-Z]+):([^|\[\]\n]+)\|([^\[\]\n]+)\]\]")
IDENTITY = re.compile(r"[a-z][a-z0-9_-]*\Z")
CLASSES = {"P": "person", "A": "person", "O": "organization", "C": "contact",
           "L": "address", "B": "business", "N": "non_sensitive", "U": "unknown"}
CRITICAL = {"P", "A", "C", "L"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def encode(value):
    return (json.dumps(value, ensure_ascii=False, sort_keys=True, indent=2) + "\n").encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def key(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    return " ".join(re.sub(r"[‐‑‒–—−-]", "-", text).split())


def layout_shingles(raw):
    # Replace annotated entities and numerical values before screening reuse of prose.
    text = LABEL.sub(lambda m: " balise " if m[1] in {"P", "O", "A", "C", "L"} else m[3], raw)
    tokens = re.findall(r"[^\W_]+", re.sub(r"\d+", "numero", key(text)))
    return {tuple(tokens[i:i+7]) for i in range(len(tokens)-6)}


def word_count(text):
    return len(re.findall(r"\b\w+\b", text, re.UNICODE))


def parse(example, split):
    require(isinstance(example, dict) and example.keys() == FIELDS, "unknown/missing source fields")
    doc, family, kind, tags, raw = (example[k] for k in ("id", "family", "kind", "tags", "text"))
    require(isinstance(doc, str) and re.fullmatch(split.upper()+r"-[0-9]{2,3}", doc), f"{doc}: id")
    require(isinstance(family, str) and family.startswith(split+"-") and IDENTITY.fullmatch(family),
            f"{doc}: family")
    require(isinstance(kind, str) and bool(kind.strip()), f"{doc}: kind")
    require(isinstance(tags, list) and all(isinstance(t, str) and t.strip() for t in tags) and
            len(set(tags)) == len(tags), f"{doc}: tags")
    require(isinstance(raw, str) and "\r" not in raw and "\x00" not in raw, f"{doc}: TXT format")
    require(raw == unicodedata.normalize("NFC", raw), f"{doc}: source not NFC")
    for address in re.findall(r"[\w.+%-]+@([\w.-]+\.[\w-]+)", raw):
        require(address.lower().endswith(".example"), f"{doc}: non-fixture email domain")
    data = bytearray()
    mentions = []
    entities = {}
    alternatives = []

    def add_literal(s):
        require("[[" not in s and "]]" not in s, f"{doc}: broken annotation delimiter")
        data.extend(s.encode("utf-8"))

    last = 0
    for hit in LABEL.finditer(raw):
        add_literal(raw[last:hit.start()])
        label, ref, surface = hit.groups()
        require(label in CLASSES and surface == surface.strip(), f"{doc}: invalid annotation {label}")
        require(not surface.isspace(), f"{doc}: empty annotation")
        beg = len(data)
        data.extend(surface.encode("utf-8"))
        status = ("sensitive" if label in {"P", "A", "O", "C", "L"} else
                  "preserve" if label in {"N", "B"} else "indeterminate")
        mention = dict(start=beg, end=len(data), surface=surface, category=CLASSES[label],
                       critical=label in CRITICAL, status=status)
        if label in {"P", "O"}:
            require(IDENTITY.fullmatch(ref), f"{doc}: invalid entity {ref}")
            entity = entities.setdefault(ref, {"category": CLASSES[label], "forms": set()})
            require(entity["category"] == CLASSES[label], f"{doc}: inconsistent category for {ref}")
            entity["forms"].add(surface)
            mention["identity"] = ref
        elif label == "A":
            owners = ref.split(",")
            require(len(owners) > 1 and len(owners) == len(set(owners)) and
                    all(IDENTITY.fullmatch(o) for o in owners), f"{doc}: ambiguous owners")
            mention["possible_identities"] = owners
            alternatives.append(owners)
        else:
            require(ref == "_", f"{doc}: unexpected reference for {label}")
        mentions.append(mention)
        last = hit.end()
    add_literal(raw[last:])
    if not data.endswith(b"\n"):
        data.extend(b"\n")
    for group in alternatives:
        require(all(o in entities and entities[o]["category"] == "person" for o in group),
                f"{doc}: ambiguity points outside person reference")
    text = data.decode()
    require(split == "reg" or word_count(text) >= 100, f"{doc}: document too short")
    require(mentions and any(m["status"] == "sensitive" for m in mentions), f"{doc}: no sensitive targets")
    identities = {owner: {**v, "forms": sorted(v["forms"])} for owner, v in entities.items()}
    offsets = {0, len(data)}
    n = 0
    for c in text:
        n += len(c.encode())
        offsets.add(n)
    previous = 0
    for m in mentions:
        a, b = m["start"], m["end"]
        require(previous <= a < b and a in offsets and b in offsets and
                data[a:b].decode() == m["surface"], f"{doc}: invalid span {a}:{b}")
        previous = b
    homonyms = defaultdict(set)
    for e, item in identities.items():
        if item["category"] == "person":
            for variant in item["forms"]:
                homonyms[key(variant)].add(e)
    same_surface_groups = {g: sorted(v) for g, v in homonyms.items() if len(v) > 1}
    oracle = dict(version=VERSION, id=doc, family=family, split=SPLITS[split],
                  kind=kind, tags=sorted(tags), text_sha256=sha(data),
                  spans=mentions, identities=identities, homonyms=same_surface_groups)
    return bytes(data), oracle


def make():
    artifacts = {}
    docs, families, contents = set(), {}, {}
    manifests, summary, lexical_layouts = [], {}, []
    source_hashes = {}
    for split in SPLITS:
        source = ROOT / "sources" / f"{split}.json"
        source_bytes = source.read_bytes()
        source_hashes[f"sources/{split}.json"] = sha(source_bytes)
        rows = json.loads(source_bytes)
        require(isinstance(rows, list) and rows, f"{split}: empty/malformed source")
        counter, kinds, tags = Counter(), Counter(), Counter()
        lengths = []
        for row in sorted(rows, key=lambda x: x["id"]):
            data, truth = parse(row, split)
            doc, family = truth["id"], truth["family"]
            require(doc not in docs, f"{doc}: duplicate id")
            digest = sha(data)
            require(digest not in contents, f"{doc}: duplicate content {contents.get(digest)}")
            docs.add(doc)
            contents[digest] = doc
            canonical_family = family.removeprefix(split + "-")
            require(families.setdefault(canonical_family, split) == split, f"{doc}: family crosses splits")
            folder = truth["split"]
            txt, annotation = f"{folder}/{doc}.txt", f"{folder}/{doc}.json"
            artifacts[txt], artifacts[annotation] = data, encode(truth)
            manifests.append(dict(id=doc, split=folder, family=family, kind=truth["kind"], txt=txt,
                                  annotation=annotation, sha256=digest, ground_truth_sha256=sha(artifacts[annotation])))
            lengths.append(word_count(data.decode()))
            if split != "reg":
                current_shingles = layout_shingles(row["text"])
                for prior_doc, prior_split, prior in lexical_layouts:
                    if split == prior_split:
                        continue
                    denominator = min(len(prior), len(current_shingles))
                    require(denominator < 15 or len(prior & current_shingles) / denominator < 0.60,
                            f"{doc}: potential cross-split template reuse with {prior_doc}")
                lexical_layouts.append((doc, split, current_shingles))
            counter.update({"documents": 1, "words": lengths[-1],
                            "identities": len(truth["identities"]), "homonym_groups": len(truth["homonyms"]),
                            "identity_variants": sum(len(e["forms"]) > 1 for e in truth["identities"].values())})
            persons = {e for e, item in truth["identities"].items() if item["category"] == "person"}
            names = {key(f) for e in persons for f in truth["identities"][e]["forms"]}
            negatives = {key(m["surface"]) for m in truth["spans"] if m["category"] == "non_sensitive"}
            counter.update({"documents_with_multiple_people": int(len(persons) > 1),
                            "documents_with_at_least_four_people": int(len(persons) >= 4),
                            "negative_same_spelling_groups": len(names & negatives)})
            kinds.update([truth["kind"]])
            tags.update(truth["tags"])
            for m in truth["spans"]:
                counter.update({"annotations": 1, m["status"]: 1, "critical": int(m["critical"]),
                                "ambiguous_identity": int("possible_identities" in m)})
                if m["status"] == "sensitive":
                    counter.update({"sensitive_" + m["category"]: 1})
                if m["status"] == "preserve":
                    counter.update({"preserve_" + m["category"]: 1})
        summary[SPLITS[split]] = dict(counts=dict(counter), genres=dict(kinds), tags=dict(tags),
                                    families=sum(s == split for s in families.values()),
                                    word_count_range=[min(lengths), max(lengths)],
                                    documents_at_least_400_words=sum(v >= 400 for v in lengths))
    artifacts["manifest.json"] = encode(dict(version=VERSION, develop=DEVELOP, generation_seed=None,
                                             generator_sha256=sha(Path(__file__).read_bytes()),
                                             source_sha256=source_hashes, documents=manifests))
    artifacts["statistics.json"] = encode(summary)
    return artifacts


def validate(output, artifacts):
    require(output.is_dir(), f"not a generated corpus directory: {output}")
    existing = {str(f.relative_to(output).as_posix()) for f in output.rglob("*") if f.is_file()}
    require(existing == artifacts.keys(),
            f"generated file set mismatch: missing {sorted(artifacts.keys()-existing)}, unexpected {sorted(existing-artifacts.keys())}")
    for path, data in artifacts.items():
        require((output/path).read_bytes() == data, f"content, offsets or hash differ: {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["build", "check", "seal"])
    parser.add_argument("--out", type=Path, help="directory outside this benchmark (build/check)")
    args = parser.parse_args()
    try:
        artifacts = make()
        if args.action == "seal":
            require(args.out is None, "--out is not allowed for seal")
            for path in ["manifest.json", "statistics.json"]:
                (ROOT/path).write_bytes(artifacts[path])
            return 0
        require(args.out is not None, "--out required")
        output = args.out.resolve()
        require(not output.is_relative_to(ROOT), "--out must be outside the benchmark source directory")
        for path in ["manifest.json", "statistics.json"]:
            require((ROOT/path).read_bytes() == artifacts[path], f"release descriptor differs: {path}")
        if args.action == "build":
            output.mkdir(parents=True, exist_ok=False)
            for path, data in artifacts.items():
                target = output/path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(data)
        validate(output, artifacts)
        print(f"OK: {sum(path.endswith('.txt') for path in artifacts)} TXT/annotation pairs; exact bytes, annotations and hashes verified")
        return 0
    except (ValueError, KeyError, TypeError, OSError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
