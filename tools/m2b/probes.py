"""Synthetic-only probes for structured spans and document-wide propagation."""
import re
from datetime import date
import unicodedata

from metrics import key, overlap

BOUNDARY = r"(?<!\w){}(?!\w)"
SEP = "[ \u00a0\u202f]"
LETTER_DIGIT = r"[A-Z0-9]"
MONTHS = "janvier février mars avril mai juin juillet août septembre octobre novembre décembre".split()
PHONE_PARTS = r"(?:0[1-9]|\+33[ .-]?(?:\(0\)[ .-]?)?[1-9])(?:[ .\-\u00a0\u202f]?\d{2}){4}"
SPECS = {
    "email": r"[A-Z0-9._%+\-]+@[A-Z0-9.-]+\.[A-Z]{2,}",
    "phone_number": PHONE_PARTS,
    "iban": rf"FR\d{{2}}(?:{SEP}?{LETTER_DIGIT}{{4}}){{5}}{SEP}?{LETTER_DIGIT}{{3}}",
    "siren": rf"(?<=\bSIREN[ :])[: ]*(?P<value>\d{{3}}(?:{SEP}?\d{{3}}){{2}})",
    "siret": rf"(?<=\bSIRET[ :])[: ]*(?P<value>\d{{3}}(?:{SEP}?\d{{3}}){{2}}{SEP}?\d{{5}})",
    "nir": (rf"(?:\bNIR|n° sécurité sociale)[ :\t]+"
            rf"(?P<value>[12]{SEP}?\d{{2}}{SEP}?\d{{2}}{SEP}?\d{{2}}{SEP}?\d{{3}}{SEP}?\d{{3}}{SEP}?\d{{2}})"),
    "date": (r"(?:date de naissance\s*:?|née?\s+le)\s+"
             rf"(?P<value>\d{{1,2}}(?:[/-]\d{{1,2}}[/-]|\s+(?:{'|'.join(MONTHS)})\s+)\d{{4}})"),
    "case_id": (r"(?:dossier\s+(?:n°\s*)?|\bRG\s*[: ]\s*)"
                r"(?P<value>[A-Z]-\d{4}-[A-Z]{2}|\d{2}/\d{5})"),
}


def valid(label, value):
    compact = "".join(value.upper().split())
    if label == "iban":
        rearranged = compact[4:] + compact[:4]
        number = "".join(str(int(char, 36)) if char.isalpha() else char for char in rearranged)
        return int(number) % 97 == 1
    if label in {"siren", "siret"}:
        return sum(sum(divmod(int(d) * (1 + i % 2), 10))
                   for i, d in enumerate(reversed(compact))) % 10 == 0
    if label == "date":
        day, month, year = re.split(r"[/\s-]+", value.lower())
        try:
            date(int(year), int(month) if month.isdecimal() else MONTHS.index(month) + 1, int(day))
        except ValueError:
            return False
    if label == "nir":
        return int(compact[-2:]) == 97 - int(compact[:-2]) % 97
    return True


def byte_offsets(text):
    indices = [0]
    for char in text:
        indices.append(indices[-1] + len(char.encode()))
    return indices


def span(label, start, end, indices, source):
    return dict(label=label, start=indices[start], end=indices[end], source=source)


def rules(text, indices):
    for label, pattern in SPECS.items():
        for match in re.finditer(BOUNDARY.format(f"(?:{pattern})"), text, re.I | re.ASCII):
            group = "value" if match.re.groupindex else 0
            if valid(label, match[group]):
                yield span(label, *match.span(group), indices, "rules")


def normalized(text):
    """Casefold canonical clusters while retaining offsets into the original string."""
    chunks, positions = [], {0: 0}
    length = 0
    for match in re.finditer(r".[\u0300-\u036f]*", text, re.S):
        piece = unicodedata.normalize("NFC", match[0]).casefold().replace("’", "'")
        chunks.append(piece)
        length += len(piece)
        positions[length] = match.end()
    return "".join(chunks), positions


def propagation(text, indices, native, aliases):
    original = text.encode()
    folded, positions = normalized(text)
    seeds, surnames = {}, {}
    for pred in native:
        label = pred["label"]
        if label not in {"person", "organization"} or pred["score"] < 0.90:
            continue
        surface = original[pred["start"]:pred["end"]].decode()
        parts = surface.split()
        if not 2 <= len(parts) <= 6 or any(
                not token[0].isupper() and token not in {"de", "des", "du", "et"}
                and not token.startswith(("d’", "d'")) for token in parts):
            continue
        seed = normalized(surface)[0]
        seeds.setdefault(seed, set()).add(label)
        if label == "person":
            surname = normalized(parts[-1])[0]
            surnames.setdefault(surname, set()).add(seed)

    matches = []
    for seed, labels in seeds.items():
        if len(labels) != 1:
            continue
        label = next(iter(labels))
        for match in re.finditer(r"(?<![\w'-])" + re.escape(seed) + r"(?![\w'-])", folded):
            if match.start() in positions and match.end() in positions:
                a, b = positions[match.start()], positions[match.end()]
                matches.append(span(label, a, b, indices, "exact"))
    yield from matches
    if not aliases:
        return

    declared = {}
    for entity in matches:
        if entity["label"] != "organization":
            continue
        following = original[entity["end"]:].decode()
        declaration = re.match(r"\s*(?:\(ci-après|,\s*dite)\s+«\s*([A-Z]{2,6})\s*»", following)
        if declaration:
            alias = declaration[1]
            owner = normalized(original[entity["start"]:entity["end"]].decode())[0]
            declared.setdefault(alias, set()).add(owner)
    for alias, owners in declared.items():
        if len(owners) == 1:
            for match in re.finditer(BOUNDARY.format(re.escape(alias)), text):
                yield span("organization", *match.span(), indices, "declared_alias")

    for surname, people in surnames.items():
        if len(people) != 1 or len(surname) < 4:
            continue
        pattern = r"(?<!\w)(?:mme|m\.|me)\s+(" + re.escape(surname) + r")(?![\w'-])"
        for match in re.finditer(pattern, folded):
            a, b = match.span(1)
            if a in positions and b in positions and text[positions[a]].isupper():
                yield span("person", positions[a], positions[b], indices, "titled_surname")


def augment(text, native, mode):
    indices = byte_offsets(text)
    candidates = []
    if mode in {"rules", "combined"}:
        candidates.extend(rules(text, indices))
    if mode in {"exact", "alias", "combined"}:
        candidates.extend(propagation(text, indices, native, mode != "exact"))

    result = list(native)
    # Validated structured spans first, then maximal confirmed aliases. A partial
    # overlap with material outside a candidate remains unresolved in this probe.
    candidates.sort(key=lambda item: (item["source"] != "rules", item["start"] - item["end"], key(item)))
    for candidate in candidates:
        a, b, label = key(candidate)
        hits = [p for p in result if overlap((a, b), key(p))]
        if any(key(p) == (a, b, label) for p in hits):
            continue
        if all(a <= p["start"] and p["end"] <= b
               and (candidate["source"] == "rules" or p["label"] == label)
               for p in hits):
            result = [p for p in result if p not in hits]
            result.append(candidate)
    return sorted(result, key=key)
