"""Independent scorer: expected partitions and actual exported TXT bytes.

Run only after operational evidence was saved separately. Replacements must
be records read from the validated producing Rust operation, not a plan
reconstructed by the scoring algorithm or inferred from the truth table.
"""
import hashlib
from collections import Counter, defaultdict

def sha(b):
    return hashlib.sha256(b).hexdigest()

def demand(ok, reason):
    if not ok:
        raise ValueError(reason)

def interval(r, source, check_surface=False):
    a,b = r["start"],r["end"]
    demand(type(a) is int and type(b) is int and 0 <= a < b <= len(source), "Invalid UTF-8 byte interval")
    text = source[a:b].decode("utf-8", "strict")
    if check_surface:
        demand(text == r["text"], "Annotation source differs")
    return a,b

def overlap(a,b):
    return a[0] < b[1] and b[0] < a[1]

def compare_actual(source, output, doc, replacements):
    demand(sha(source) == doc["source_sha256"], "Wrong source")
    source.decode("utf-8", "strict")
    output.decode("utf-8", "strict")
    ordered = sorted(((interval(r,source), r) for r in replacements), key=lambda x:x[0])
    cursor = 0
    pieces = []
    for (a,b),r in ordered:
        demand(cursor <= a, "Overlapping producing replacements")
        repl = r["replacement"].encode("utf-8")
        demand(repl and repl != source[a:b], "Vacuous replacement")
        pieces += [source[cursor:a],repl]
        cursor = b
    pieces.append(source[cursor:])
    demand(b"".join(pieces) == output, "Produced records do not reproduce the actual export bytes")
    owners, inverse = defaultdict(set), defaultdict(set)
    checked = Counter()
    residual = []
    for ref in doc["annotations"]:
        target = interval(ref,source,check_surface=True)
        rs = [((a,b), r) for (a,b), r in ordered if overlap(target,(a,b))]
        decision = ref["decision"]
        checked[decision] += 1
        if decision == "preserve":
            demand(not rs, "Protected rewrite touches an invariant")
        elif decision in ("protect", "unresolved"):
            a,b = target
            covered = sum(min(b,q)-max(a,p) for (p,q),_ in rs)
            demand(covered == b-a, "Unprotected known positive bytes in the actual export")
            if decision == "unresolved":
                residual.append(target)
            if ref.get("holder") and decision != "unresolved":
                matched = {r.get("owner") for _,r in rs}
                demand(len(matched)==1 and None not in matched and "" not in matched,
                       "No unique producing owner for known occurrence")
                owner = matched.pop()
                holder = ref["holder"]
                owners[holder].add(owner)
                inverse[owner].add(holder)
        else:
            raise ValueError("Unexpected annotation decision")
    demand(all(len(g)==1 for g in owners.values()), "Known holder fragmented")
    demand(all(len(g)==1 for g in inverse.values()), "False merge of distinct holders")
    return {"actual_export_sha256":sha(output),"checked":dict(checked),"identities":len(owners),
            "unresolved_holder_not_scored":len(residual)}

def verify_restore(source, restored, old_pid, new_pid):
    demand(type(old_pid) is int and type(new_pid) is int and old_pid>0 and new_pid>0
           and old_pid!=new_pid,"No verified process restart")
    demand(restored == source, "Restoration differs from the original bytes")
    return sha(restored)
