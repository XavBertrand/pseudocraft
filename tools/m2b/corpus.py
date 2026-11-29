"""Expand manually marked synthetic text into UTF-8 byte annotations."""
import argparse
import json
import re
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = ROOT / "tests/fixtures/gliner/m2b"
MARK = re.compile(r"\[\[([a-z_]+)\|([^\[\]]+)\]\]")
POOLS = {
    "dev": {
        "first": ["Élisa", "Maël", "Anne-Lise", "Nadir", "Zoé"],
        "last": ["Brumécaille", "d’Ormeflot", "Virelune", "Clairépine", "Solebrune"],
        "other": ["Lila Dorlierre", "Noé Vastron", "Yanis Feuilledor", "Ève Rocheplume", "Inès Pluievent"],
        "org": ["Méridienne de Verre", "Ateliers du Pin Bleu", "Ardoise Delta", "Lanterne Opale", "Corde d’Ambre"],
        "alias": ["MDV", "APB", "ADL", "LOP", "CDA"],
        "city": ["Lyon", "Rouen", "Besançon", "Nantes", "Épinal"],
        "street": ["rue du Cristal Lent", "allée des Lanternes Bleues", "impasse des Chardons Clairs",
                   "quai du Cygne Pourpre", "avenue des Trois Comètes"],
    },
    "holdout": {
        "first": ["Héloïse", "Rémi", "Oumayma", "Loïc", "Ana-Maria"],
        "last": ["Fougétoile", "D’Ailesève", "Montélace", "Dorséclat", "Neigefort"],
        "other": ["Célian Voilebrune", "Agathe Duneclaire", "Mina Pervenchelot", "Olivier Lustrève", "Aïcha Nacrevent"],
        "org": ["Galets de Cuivre", "Canopée Lilas", "Trait de Marée", "Studios Axone", "Écluse des Brumes"],
        "alias": ["GDC", "CLI", "TDM", "SAX", "EDB"],
        "city": ["Albi", "Metz", "Orléans", "Brest", "Toulon"],
        "street": ["passage des Ormes d’Étain", "rue du Verger Miroir", "route des Hirondelles Mauves",
                   "place de la Lune Pâle", "cours des Sources d’Argile"],
    },
}


def luhn(body):
    def total(digits):
        return sum(sum(divmod(int(d) * (1 + i % 2), 10))
                   for i, d in enumerate(reversed(digits)))
    return body + str((-total(body + "0")) % 10)


def spaced(value, width, sep=" "):
    return sep.join(value[i:i + width] for i in range(0, len(value), width))


def values(split, family_id, i):
    pool = POOLS[split]
    first, last = pool["first"][i], pool["last"][i]
    name = f"{first} {last}"
    tag = f"{family_id:02}{i:02}"
    # Fictional fixtures with checksum-bearing test values and a zero bank code.
    siren = luhn(f"0000{tag}")
    siret = luhn(siren + "0000")
    bank_body = f"0000000000{tag}000000000"
    iban = f"FR{98 - int(bank_body + '152700') % 97:02}{bank_body}"
    suffix = i if split == "dev" else i + 50
    nir_body = f"2900175000{100 + suffix}"
    return dict(
        name=name, upper=name.upper(), nfd=unicodedata.normalize("NFD", name),
        last=last, initial=f"{first[0]}. {last}", other=pool["other"][i],
        org=pool["org"][i], alias=pool["alias"][i], city=pool["city"][i],
        street=pool["street"][i], number=11 + i, tag=tag,
        local=f"01 99 00 00 {suffix:02}", intl=f"+33 (0)1 99 00 00 {suffix:02}",
        dotted=f"01.99.00.00.{suffix:02}", compact=f"01990000{suffix:02}",
        tel_nbsp=f"01\u202f99\u202f00\u202f00\u202f{suffix:02}",
        mail=f"liaison+{tag}@bureau-{family_id:02}.invalid",
        url=f"https://espace-{family_id:02}.invalid/u/{tag}",
        login=f"acces_{tag}", plate=f"XX-{suffix + 101}-ZZ", passport=f"00ZZ{tag}1",
        iban=iban, iban_sp=spaced(iban, 4, "\u00a0"),
        siren=siren, siren_sp=spaced(siren, 3), siret=siret,
        siret_sp=f"{spaced(siren, 3)} {siret[9:]}",
        nir=f"2 90 01 75 000 {100 + suffix} {97 - int(nir_body) % 97:02}",
        day=f"{11+i:02}", rg=f"2{i}/0{tag}", case=f"Z-{tag}-AB",
    )


def annotate(marked):
    pieces, annotations = [], []
    start, offset = 0, 0
    for match in MARK.finditer(marked):
        prefix, surface = marked[start:match.start()], match[2]
        pieces.extend((prefix, surface))
        a = offset + len(prefix.encode())
        offset = a + len(surface.encode())
        annotations.append(dict(start=a, end=offset, label=match[1], text=surface))
        start = match.end()
    pieces.append(marked[start:])
    text = "".join(pieces)
    if "[[" in text or "]]" in text:
        raise ValueError("invalid manual annotation")
    return text, annotations


def expand(source):
    sets = {split: [] for split in POOLS}
    names = set()
    for index, family in enumerate(source, 1):
        split, name = family["split"], family["family"]
        if name in names:
            raise ValueError(f"duplicate family {name}")
        names.add(name)
        for i in range(5):
            marked = family["text"].format(**values(split, index, i))
            text, annotations = annotate(marked)
            sets[split].append(dict(id=f"{name}-{i + 1}", family=name, text=text,
                                    annotations=annotations))
    return sets


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    source = json.loads((FIXTURES / "templates.json").read_text(encoding="utf-8"))
    for split, records in expand(source).items():
        path = FIXTURES / f"{split}.json"
        output = json.dumps(records, ensure_ascii=False, indent=2) + "\n"
        if args.check:
            if path.read_bytes() != output.encode():
                raise SystemExit(f"fixture differs from source: {path}")
        else:
            path.write_bytes(output.encode())


if __name__ == "__main__":
    main()
