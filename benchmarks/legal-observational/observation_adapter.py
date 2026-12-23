"""Pure helper for a trusted legal observer. Does not launch Rust, WebView2, model or action."""
import hashlib
import io
import itertools
import json
import re
import stat
import zipfile
from collections import Counter
from dataclasses import dataclass

SHA = re.compile(r"[0-9a-f]{64}")
COMMIT = re.compile(r"[0-9a-f]{40}")
SCENARIO = re.compile(r"[A-Z0-9][A-Z0-9._-]{0,63}")
CATEGORY = re.compile(r"[a-z][a-z0-9_]{0,63}")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def canonical(obj):
    return json.dumps(obj, ensure_ascii=True, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def unique_object(items):
    result = {}
    for key, value in items:
        require(key not in result, "duplicate JSON field")
        result[key] = value
    return result


def decode(raw):
    return json.loads(raw, object_pairs_hook=unique_object)


def bounds(start, end, source):
    size = len(source)
    require(type(start) == type(end) == int and 0 <= start < end <= size, "invalid source span")
    require(source[start] & 0xC0 != 0x80 and (end == size or source[end] & 0xC0 != 0x80),
            "unaligned UTF-8 byte range")
    return (start, end)


@dataclass(frozen=True)
class Reference:
    span: tuple
    category: str
    status: str
    critical: bool
    owner: str | None
    ambiguous: bool

    def occurrence(self):
        return (*self.span, self.category)


class Oracle:
    """Reference binding is read only after plan/export capture. Never pass to the product."""
    def __init__(self, *, scenario_id, suite, source, gold_bytes, trusted_source_sha, trusted_gold_sha):
        require(bool(SCENARIO.fullmatch(scenario_id)) and suite in ("V1", "V2"), "invalid scope")
        require(bool(SHA.fullmatch(trusted_source_sha)) and sha(source) == trusted_source_sha, "source pin mismatch")
        require(bool(SHA.fullmatch(trusted_gold_sha)) and sha(gold_bytes) == trusted_gold_sha, "Gold pin mismatch")
        source.decode("utf-8", errors="strict")
        gold = decode(gold_bytes)
        require(gold["complete_sensitivity"] is True, "incomplete sensitivity reference")
        if "text_sha256" in gold:
            require(gold["text_sha256"] == trusted_source_sha, "reference source mismatch")
        refs = []
        seen = set()
        for row in gold["spans"]:
            start, end = bounds(row["start"], row["end"], source)
            require(type(row["surface"]) == str and row["surface"].encode("utf-8") == source[start:end],
                    "reference surface mismatch")
            category = row["category"]
            require(type(category) == str and bool(CATEGORY.fullmatch(category)), "noncanonical category")
            category = "phone_number" if category == "phone" else category
            require(row["status"] in ("sensitive", "preserve") and type(row["critical"]) == bool,
                    "invalid reference status")
            owner = row.get("identity")
            alts = row.get("possible_identities", [])
            require(owner is None or (type(owner) == str and bool(owner)), "bad owner token")
            require(type(alts) == list and all(type(x) == str and x for x in alts), "bad possible owners")
            ref = Reference((start, end), category, row["status"], row["critical"], owner, bool(alts))
            require(ref.occurrence() not in seen, "duplicate or conflicting reference range/category")
            seen.add(ref.occurrence())
            refs.append(ref)
        self.id = scenario_id
        self.sha = trusted_source_sha
        self.source = source
        self.gold_sha = trusted_gold_sha
        self._spec = {}
        # Stable across Gold ordering and engine revision; event manifest independently pins whole Gold.
        def add(kind, stage, positions, relation=None):
            key = sha(canonical(["legal-observer-v1", suite, scenario_id, trusted_source_sha, kind, stage, positions]))
            require(key not in self._spec, "duplicate assertion key")
            self._spec[key] = (kind, stage, positions, relation)
        for ref in sorted(refs, key=Reference.occurrence):
            kind = "invariant" if ref.status == "preserve" else "critical" if ref.critical else "protected"
            for stage in ("review", "export"):
                add(kind, stage, [ref.occurrence()])
        # V1 alias-only evidence does not establish true owner identity.
        # V2 follows the same-category exact written-span, reopened-record evidence contract.
        if suite == "V2":
            people = sorted((r for r in refs if r.status == "sensitive" and r.owner and not r.ambiguous
                             and r.category in ("person", "organization")), key=Reference.occurrence)
            for x, y in itertools.combinations(people, 2):
                if x.category == y.category:
                    add("identity", "export", [x.occurrence(), y.occurrence()], x.owner == y.owner)

    def manifest(self, *, corpus_sha256):
        require(type(corpus_sha256) == str and bool(SHA.fullmatch(corpus_sha256)), "unbound corpus")
        return {"id": self.id, "source_sha256": self.sha, "corpus_sha256": corpus_sha256,
                "assertions": [{"key": k, "kind": v[0], "stage": v[1]} for k,v in sorted(self._spec.items())]}

    def measure(self, *, review_ranges, export_ranges, owner_tokens=None):
        """For trusted callers only; None means stage not observed, [] means verified empty output.

        Export ranges are the verified writer's actual source replacement spans.
        Review ranges are verified and unambiguous in the evaluator, not arbitrary candidates.
        Closed-stage substantiation is external; this function never manufactures it.
        Owner tokens come ONLY from the verified exact written category and reopened dictionary,
        transiently, not from proposed links, Gold, pseudonym equality or the candidate summary.
        """
        stages = {k: None if ranges is None else merged(bounds(a,b,self.source) for a,b in ranges)
                  for k,ranges in (("review",review_ranges),("export",export_ranges))}
        result = []
        unavailable_owner = 0
        for key,(kind,stage,positions,same_gold) in sorted(self._spec.items()):
            ranges = stages[stage]
            if ranges is None:
                state = "unobserved"
            elif kind == "identity":
                x,y = [(owner_tokens or {}).get(o) for o in positions]
                if not x or not y:
                    # An open stage with missing attribution is not a negative or neutral proof.
                    # Emit no scoreable receipt; the trusted caller must report actual incompleteness.
                    unavailable_owner += 1
                    continue
                require(type(x) == type(y) == str, "bad trusted identity token")
                state = "correct" if (x==y)==same_gold else "fragmented" if same_gold else "false_merge"
            else:
                start,end,_ = positions[0]
                touches = any(a<end and start<b for a,b in ranges)
                state = (("touched" if touches else "untouched") if kind=="invariant"
                         else "protected" if any(a<=start and end<=b for a,b in ranges)
                         else "partial" if touches else "clear")
            result.append({"key": key, "state": state, "neutral_proof": None})
        return {"assertions": result if not unavailable_owner else None, "unobserved_open_identity_assertions": unavailable_owner}


def merged(spans):
    result = []
    for a,b in sorted(spans):
        if result and result[-1][1] >= a:
            result[-1] = (result[-1][0],max(result[-1][1],b))
        else:
            result.append((a,b))
    return result


def inspect_legacy_archive(raw, *, zip_sha256, member, commit, version, ids):
    """Prove legacy scope/capability. Never projects counts into single-occurrence evidence."""
    require(type(raw)==bytes and len(raw)<=8*1024*1024 and sha(raw)==zip_sha256, "archive fingerprint mismatch")
    require(bool(COMMIT.fullmatch(commit)) and version in (1,2), "bad trusted identity")
    require(bool(re.fullmatch(r"[a-zA-Z0-9._-]+\.json", member)), "unsafe expected path")
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        infos = archive.infolist()
        require(len(infos)<=16 and sum(r.file_size for r in infos)<=8*1024*1024, "archive limits exceeded")
        entries=[r for r in infos if r.filename==member]
        require(len(entries)==1 and not stat.S_ISLNK(entries[0].external_attr >> 16), "ambiguous or unsafe report")
        payload=archive.read(entries[0])
    report=decode(payload)
    require(report.get("version")==version and report.get("execution_contract")==1
            and report.get("input_scope")=="public_synthetic_french_legal_acceptance"
            and report.get("git_sha")==commit, "legacy report scope mismatch")
    docs=report["documents"]
    require(type(docs)==list and Counter(d["id"] for d in docs)==Counter(ids), "legacy scenario inventory mismatch")
    records={}
    for d in docs:
        state=d.get("execution_status")
        require(state in {"completed","product_blocked","infrastructure_error"}, "unknown legacy execution status")
        # Do not expose failure detail here: only the verified preexisting stage/state capability.
        records[d["id"]]={"legacy_execution_status":state, "per_occurrence_capability":"unknown_not_measured"}
    return {"schema":1,"capability":"aggregate_only_not_a_pair_receipt","archive_sha256":zip_sha256,
            "report_sha256":sha(payload),"receipt_commit":commit,"version":version,"scenarios":records}

