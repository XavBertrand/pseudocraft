"""Regenerate the production native-text PDF fixtures using the probe generator."""
import sys
from pathlib import Path

sys.dont_write_bytecode = True
fixture_dir = Path(__file__).resolve().parent
sys.path.insert(0, str(fixture_dir.parents[3] / "tools/m5b-native-pdf/fixtures"))
from generate import make_pdf, run  # noqa: E402


def make(name, pages, **kwargs):
    make_pdf(name, pages, output=fixture_dir, **kwargs)


def main():
    legal = (
        run(48, 42, "Greffe — 1")
        + run(48, 696, "Demanderesse : Élo", "die d’Arc-Lévy")
        + run(48, 758, "Tribunal judiciaire — jugement")
        + run(48, 662, "Audience : 14 octobre 2026")
    )
    table = (
        run(48, 760, "Pièce") + run(220, 760, "Objet") + run(440, 760, "Montant")
        + run(48, 729, "1") + run(220, 729, "Af", "Ž", "che créée") + run(440, 729, "250 €")
        + run(48, 42, "Greffe — 2")
    )
    make("legal.pdf", [(b"", legal), (b"", table)], flate=True)
    crop = run(80, 120, "À côté d’", "Évry", rotated=True) + run(100, 100, "CADRE", rotated=True)
    make("crop.pdf", [(b"/CropBox [40 60 510 700] /Rotate 90", crop)])
    for variant in ["missing", "incorrect"]:
        make(f"{variant}.pdf", [(b"", run(48, 720, "Élodie"))], bad_mapping=variant)
    make("hidden.pdf", [(b"", run(48, 720, "Visible") + b"BT /F1 14 Tf 3 Tr 48 680 Td (Hidden) Tj ET")])
    make("decode-limit.pdf", [(b"", b" " * (128 * 1024 + 1))], flate=True)
    make("work-limit.pdf", [(b"", run(48, 720, "A" * 8001))], flate=True)
    make("pages-limit.pdf", [(b"", run(48, 720, "Page"))] * 33)
    dense = b"".join(run(48, 760 - row * 18, "€" * 60) for row in range(40))
    make("text-limit.pdf", [(b"", dense)] * 19, flate=True)
    # Synthetic cross-format evidence including a rule-recognized contact and ambiguous identifier.
    case = (
        run(48, 746, "Mme Éloïse Brumelle confirme.")
        + run(48, 720, "Mme Brumelle répond. Contact : elodie@example.test")
        + run(48, 692, "IBAN : FR00 0000 0000 0000 0000 0000 000")
    )
    make("case.pdf", [(b"", case)], flate=True)
    # Completely synthetic check digits, not copied from an imported document.
    identifiers = (
        run(48, 746, "Numéro de sécurité sociale (essai) : 2 90 01 75")
        + run(48, 726, "000 100 00")
        + run(48, 694, "IBAN : FR00 0000 0000 0000 0000 0000 000")
        + run(48, 662, "Virement (FR00 0000 0000 0000 0000 0000 000)")
        + run(48, 630, "Montant : 420 500 €")
    )
    make("identifier-review.pdf", [(b"", identifiers)], flate=True)
    partial = (
        run(48, 746, "Contact : controle@example.invalid")
        + run(48, 694, "IBAN : FR00 0000 0000")
    )
    make("identifier-partial.pdf", [(b"", partial)], flate=True)



if __name__ == "__main__":
    main()
