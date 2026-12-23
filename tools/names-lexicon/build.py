#!/usr/bin/env python3
"""Rebuild the generated name lists from pinned open-data sources.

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
# INSEE, "Fichier des noms de famille", births 1891-2000, Licence Ouverte.
SURNAMES = {
    "file": "noms2008nat_txt.zip",
    "url": "https://www.insee.fr/fr/statistiques/fichier/3536630/noms2008nat_txt.zip",
    "sha256": "c8693ff69bed32621250f1fc06e71b686e72bba1dbd771055e431d305527cfba",
    "downloaded": "2026-12-23",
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


PLACES = OUTPUT.parent / "places"
# Births whose given names read as those of adults named in a file.
ADULT_YEARS = range(1945, 2006)
# Surnames and given names a reader would take for a public figure.
FAMOUS = set("""arnault attal aznavour badinter balladur balzac barbie bardella bardot barre
belmondo biden boltzmann bonaparte borne bouygues brassens brel castex cezanne chanel
chirac clemenceau clinton corneille cousteau curie danton dassault darmanin degas delon
depardieu descartes dior dreyfus dupond eiffel einstein fabius federer fillon flaubert
gainsbourg gaulle giscard goebbels hallyday hamilton himmler hitler hollande jaures jospin
juppe leclerc lenine lepen macron marat mauriac mauroy mbappe melenchon merkel merckx messi
michelin mitterrand mohamed moliere monet mussolini nadal napoleon obama papon petain
peugeot piaf pinault platini pompidou poutine proust racine raffarin renault renoir
robespierre rocard rodin ronaldo sarkozy senna staline stendhal tabarly trump touvier valls
veil villepin voltaire vuitton zemmour zidane zola adolf benito""".split())
# The surname file carries no accent. These spellings get theirs back, so that a
# family written with and without accents still shares one fictitious name.
ACCENTED = """Barré Bégué Bénard Bérard Béraud Boulé Bruyère Carré Chéron Delépine
Desprès Dupré Frémont Grégoire Guégan Guérin Jégou Lécuyer Lefèvre Léger Lemaître Léonard
Léveillé Lévêque Ménard Mérieux Métayer Pépin Périer Péron Prévost Régnier Rémond Rivière
Séguin Sénéchal Thévenet Thévenot Bouché Chauvière Cléret Gérin Lagrée Mathé Bressé Ferré Foré Maré Paré Poiré Sauvé Théry Valéry Vasnié Lacôte Benoît""".split()
SURNAME_TARGETS = {False: 2600, True: 700}  # keyed by "starts with a vowel"
GIVEN_TARGETS = {("f", False): 480, ("f", True): 200, ("m", False): 480, ("m", True): 200,
                 ("u", False): 60, ("u", True): 15}


def folded(value):
    value = value.lower().replace("œ", "oe").replace("æ", "ae")
    return "".join(c for c in unicodedata.normalize("NFD", value) if not unicodedata.combining(c))


def titled(value):
    return "-".join(part[:1].upper() + part[1:] for part in value.split("-"))


def reserved_words():
    """Everything a fictitious name must not be: words, titles and places."""
    words = set()
    for name in ("common_words.txt", "function_words.txt", "civil_titles.txt",
                 "particles.txt", "legal_stoplist.txt"):
        words |= {folded(w) for w in listed(name)}
    for name in ("communes.txt", "departments.tsv", "regions.txt", "countries.txt"):
        for line in (PLACES / name).read_text(encoding="utf-8").splitlines():
            place = folded(line.split("\t")[-1])
            words.add(place)
            words.update(place.replace("-", " ").split())
    return words | FAMOUS


def pick(ranked, targets, group):
    """The most borne names of each group, in a stable order without clusters."""
    chosen, seen, left = [], set(), dict(targets)
    for name in ranked:
        key = group(name)
        if left.get(key, 0) and folded(name) not in seen:
            left[key] -= 1
            seen.add(folded(name))
            chosen.append(name)
    if any(left.values()):
        raise SystemExit(f"not enough names: {left}")
    return sorted(chosen, key=lambda n: hashlib.sha256(n.encode()).digest())


def vowel(name):
    return folded(name)[0] in "aeiouy"


def usable(name, reserved):
    key = folded(name)
    return (4 <= len(key) <= 11 and key.isascii() and key.isalpha() and key[0] != "h"
            and key not in reserved)


def pseudonym_surnames(data, given):
    counts = collections.Counter()
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        (member,) = archive.namelist()
        rows = csv.reader(io.TextIOWrapper(archive.open(member), encoding="latin-1"), delimiter="\t")
        next(rows)
        for row in rows:
            counts[row[0].lower()] += sum(map(int, row[1:]))
    reserved = reserved_words() | {folded(name) for name in given}
    ranked = [titled(n) for n, _ in sorted(counts.items(), key=lambda c: (-c[1], c[0]))
              if usable(n, reserved)]
    accented = {folded(name): name for name in ACCENTED}
    return [accented.get(folded(name), name) for name in pick(ranked, SURNAME_TARGETS, vowel)]


def pseudonym_given(data):
    """[(name, "f" | "m" | "u")]."""
    counts = collections.defaultdict(lambda: [0, 0])
    with zipfile.ZipFile(io.BytesIO(data)) as archive:
        (member,) = archive.namelist()
        rows = csv.DictReader(
            io.TextIOWrapper(archive.open(member), encoding="utf-8-sig"), delimiter=";"
        )
        for row in rows:
            year = row["periode"]
            if year.isdigit() and int(year) in ADULT_YEARS:
                counts[normalized(row["prenom"])][{"1": 0, "2": 1}[row["sexe"]]] += int(row["valeur"])
    reserved = reserved_words()

    def gender(name):
        male, female = counts[name.lower()]
        share = female / (male + female)
        return "f" if share >= 0.97 else "m" if share <= 0.03 else "u" if 0.2 <= share <= 0.8 else None

    # Given names are often common words or towns: those are left out too.
    ranked = [titled(n) for n, c in sorted(counts.items(), key=lambda c: (-sum(c[1]), c[0]))
              if sum(c) >= 200 and usable(n, reserved)]
    chosen = pick([n for n in ranked if gender(n)], GIVEN_TARGETS, lambda n: (gender(n), vowel(n)))
    return [(name, gender(name)) for name in chosen]


def write(name, lines):
    (OUTPUT / name).write_text("".join(f"{line}\n" for line in lines), encoding="utf-8", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sources", type=Path, required=True, help="download cache directory")
    directory = parser.parse_args().sources
    directory.mkdir(parents=True, exist_ok=True)
    insee, lexicon = fetch(INSEE, directory), fetch(LEXIQUE, directory)
    families = fetch(SURNAMES, directory)
    shares, refused = given_names(insee)
    words = common_words(lexicon)
    grammatical = function_words(lexicon)
    write("given_names.tsv", (f"{name}\t{shares[name]:.3f}" for name in sorted(shares)))
    write("common_words.txt", sorted(words))
    write("function_words.txt", sorted(grammatical))
    surnames = pseudonym_surnames(families, shares)
    given = pseudonym_given(insee)
    write("pseudonym_surnames.txt", surnames)
    write("pseudonym_given.tsv", (f"{name}\t{gender}" for name, gender in given))
    print(f"fictitious surnames: {len(surnames)}; fictitious given names: {len(given)}")
    size = sum(p.stat().st_size for p in OUTPUT.iterdir() if p.is_file())
    print(f"given names: {len(shares)} (refused titles or particles: {refused})")
    print(f"common words: {len(words)}")
    print(f"function words: {len(grammatical)}")
    print(f"total data size: {size} bytes")


if __name__ == "__main__":
    main()
