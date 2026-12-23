#!/usr/bin/env python3
"""Rebuild the three generated name lists from pinned open-data sources.

Developer tool only: neither the application nor its build depends on it. The
generated files are committed. A source which no longer matches its pinned
SHA-256 stops the script; nothing is written in that case.

    python3 -I tools/names-lexicon/build.py --sources <download directory>
"""

import argparse
import collections
import csv
import hashlib
import io
from pathlib import Path
import unicodedata
import urllib.request
import zipfile

OUTPUT = Path(__file__).resolve().parents[2] / "crates/anonym-core/data/names"

# INSEE, "Fichier des prénoms", 2025 edition published 16/07/2026, Licence Ouverte 2.0.
INSEE = {
    "file": "prenoms-2025-nat_csv.zip",
    "url": "https://www.insee.fr/fr/statistiques/fichier/8595130/prenoms-2025-nat_csv.zip",
    "sha256": "4c3662bbc75a021a2203b9bed0beff7e85c7928779b88602814ed407cfee512e",
    "downloaded": "2026-12-21",
}
# Lexique 3.83, CC BY-SA 4.0.
LEXIQUE = {
    "file": "Lexique383.tsv",
    "url": "https://www.lexique.org/databases/Lexique383/Lexique383.tsv",
    "sha256": "637ba37a767a66679c48371d673ece50cbf541b49a4e40e598963d4f3fbce52b",
    "downloaded": "2026-12-21",
}
MIN_BEARERS = 50
MIN_FREQUENCY_PER_MILLION = 1.0
# Closed grammatical classes: articles, pronouns, prepositions, conjunctions,
# and possessive, demonstrative, indefinite and interrogative adjectives.
CLOSED_CLASSES = ("ART:", "PRO:", "PRE", "CON", "ADJ:pos", "ADJ:dem", "ADJ:ind", "ADJ:int")


def fetch(source, directory):
    path = directory / source["file"]
    if not path.exists():
        with urllib.request.urlopen(source["url"], timeout=300) as response:
            path.write_bytes(response.read())
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != source["sha256"]:
        raise SystemExit(f"{source['file']}: SHA-256 does not match the pinned source")
    return data


def normalized(value):
    return unicodedata.normalize("NFC", value.strip()).lower()


def listed(name):
    return set((OUTPUT / name).read_text(encoding="utf-8").split())


def given_names(data):
    """Return {name: female share} and the number of entries refused as not names."""
    counts = collections.defaultdict(lambda: [0, 0])
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        (member,) = archive.namelist()
        rows = csv.DictReader(
            io.TextIOWrapper(archive.open(member), encoding="utf-8-sig"), delimiter=";"
        )
        for row in rows:
            name = normalized(row["prenom"])
            # Technical aggregates such as "_PRENOMS_RARES", and initials.
            if name.startswith("_") or len(name) < 2:
                continue
            counts[name][{"1": 0, "2": 1}[row["sexe"]]] += int(row["valeur"])
    frequent = {n: c for n, c in counts.items() if sum(c) >= MIN_BEARERS}
    # A civil title or a particle is never a given name, whatever the registry says.
    refused = frequent.keys() & (listed("civil_titles.txt") | listed("particles.txt"))
    shares = {n: f / (m + f) for n, (m, f) in frequent.items() if n not in refused}
    return shares, len(refused)


def lexique(data):
    return csv.DictReader(
        io.StringIO(data.decode("utf-8")), delimiter="\t", quoting=csv.QUOTE_NONE
    )


def function_words(data):
    """Single lowercase forms of a closed class, whatever their frequency."""
    forms = {
        unicodedata.normalize("NFC", row["ortho"].strip())
        for row in lexique(data)
        if row["cgram"].startswith(CLOSED_CLASSES)
    }
    # Keys are single words: locutions and elided forms never match one.
    return {f for f in forms if f and f == f.lower() and not set(f) & set(" '’")}


def common_words(data):
    totals = collections.Counter()
    for row in lexique(data):
        form = unicodedata.normalize("NFC", row["ortho"].strip())
        # Any capital marks a possible proper noun: keep lowercase forms only.
        if not form or form != form.lower():
            continue
        totals[form] += float(row["freqfilms2"]) + float(row["freqlivres"])
    return {form for form, total in totals.items() if total >= MIN_FREQUENCY_PER_MILLION}


def write(name, lines):
    (OUTPUT / name).write_text("".join(f"{line}\n" for line in lines), encoding="utf-8", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sources", type=Path, required=True, help="download cache directory")
    directory = parser.parse_args().sources
    directory.mkdir(parents=True, exist_ok=True)
    insee, lexicon = fetch(INSEE, directory), fetch(LEXIQUE, directory)
    shares, refused = given_names(insee)
    words = common_words(lexicon)
    grammatical = function_words(lexicon)
    write("given_names.tsv", (f"{name}\t{shares[name]:.3f}" for name in sorted(shares)))
    write("common_words.txt", sorted(words))
    write("function_words.txt", sorted(grammatical))
    size = sum(p.stat().st_size for p in OUTPUT.iterdir() if p.is_file())
    print(f"given names: {len(shares)} (refused titles or particles: {refused})")
    print(f"common words: {len(words)}")
    print(f"function words: {len(grammatical)}")
    print(f"total data size: {size} bytes")


if __name__ == "__main__":
    main()
