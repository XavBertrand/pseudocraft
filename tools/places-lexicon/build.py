#!/usr/bin/env python3
"""Rebuild the generated place lists from the pinned official geographic code.

Developer tool only: neither the application nor its build depends on it. The
generated files are committed. A source which no longer matches its pinned
SHA-256 stops the script; nothing is written in that case.

    python3 -I tools/places-lexicon/build.py --sources <download directory>
"""

import argparse
import csv
import hashlib
import io
from pathlib import Path
import unicodedata
import urllib.request

OUTPUT = Path(__file__).resolve().parents[2] / "crates/anonym-core/data/places"

# INSEE, "Code officiel géographique au 1er janvier 2026", Licence Ouverte 2.0.
BASE = "https://www.insee.fr/fr/statistiques/fichier/8740222/"
DOWNLOADED = "2026-12-22"
SOURCES = {
    "v_commune_2026.csv": "7be1153de3a63df48fa0ca77f8490c8a0c5c9c4eb12f5cec1ca7f70b0237b1d3",
    "v_departement_2026.csv": "513900ca23edc682ef9b912d7bfc317129eac3a7d71ff19bc22b40ea4838e6eb",
    "v_region_2026.csv": "d903566d9c0d263389d279baea6761917b7460749a07bec8ba37dd8f2ff7d98a",
    "v_pays_territoire_2026.csv": "0dd9d1e83cfba3229b77444747fab0bba7d0ac1acec0442e8e5123c72fa1502d",
}


def rows(name, directory):
    path = directory / name
    if not path.exists():
        with urllib.request.urlopen(BASE + name, timeout=300) as response:
            path.write_bytes(response.read())
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != SOURCES[name]:
        raise SystemExit(f"{name}: SHA-256 does not match the pinned source")
    return csv.DictReader(io.StringIO(data.decode("utf-8-sig")))


def normalized(value):
    return unicodedata.normalize("NFC", value.strip()).lower()


def write(name, lines):
    (OUTPUT / name).write_text("".join(f"{line}\n" for line in sorted(lines)), encoding="utf-8")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--sources", type=Path, required=True)
    directory = parser.parse_args().sources
    communes = {normalized(r["LIBELLE"]) for r in rows("v_commune_2026.csv", directory) if r["TYPECOM"] == "COM"}
    departments = {f"{r['DEP']}\t{normalized(r['LIBELLE'])}" for r in rows("v_departement_2026.csv", directory)}
    regions = {normalized(r["LIBELLE"]) for r in rows("v_region_2026.csv", directory)}
    countries = {normalized(r["LIBCOG"]) for r in rows("v_pays_territoire_2026.csv", directory)}
    write("communes.txt", communes)
    write("departments.tsv", departments)
    write("regions.txt", regions)
    write("countries.txt", countries)


if __name__ == "__main__":
    main()
