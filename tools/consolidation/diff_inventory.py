#!/usr/bin/env python3
"""Compare PR snapshots to the same merge base, by disjoint file category."""
import argparse
from collections import defaultdict
import subprocess


def category(p: str) -> str:
    if p.endswith(".md"):
        return "Documentation"
    if p.endswith("Cargo.lock"):
        return "Fichiers de verrouillage Cargo"
    if p.endswith(("Cargo.toml", ".gitignore")) or p.startswith("apps/desktop/src-tauri/capabilities/"):
        return "Manifestes, capacités et configuration"
    if p.startswith(".github/") or p.startswith("tools/m3b/assemble"):
        return "CI et assemblage"
    if p.startswith(("research/", "tools/")) and p.endswith(".json"):
        return "Résultats, métriques et références JSON"
    if "/fixtures/" in p or "/tests/" in p or ".test." in p:
        return "Tests et fixtures dans des fichiers dédiés"
    if p.startswith("crates/anonym-service/examples/"):
        return "Tests et fixtures dans des fichiers dédiés"
    if p.startswith(("crates/windows-sandbox/", "research/pdf-compat/windows-sandbox/")):
        name = p.split("/src/", 1)[-1]
        if p.endswith((".py", "bootstrap.rs")) or name.startswith("probe/") or name in {
            "main.rs", "dpapi_canary.rs", "http_canary.rs", "http_matrix.rs",
        }:
            return "Sondes et qualification"
        return "Rust production ou sécurité partagée"
    if p.startswith(("crates/pdfium-worker/", "research/pdf-compat/pdfium-worker/")):
        if p.endswith(".py") or p.endswith("/src/native.rs"):
            return "Bancs et expérimentations"
        return "Rust production ou sécurité partagée"
    if p.startswith("research/pdf-compat/") and p.endswith(".cmd"):
        return "Sondes et qualification"
    if p.startswith(("tools/", "research/")):
        return "Bancs et expérimentations"
    if p.startswith("apps/desktop/src/") and p.endswith((".tsx", ".ts", ".css")):
        return "Frontend React, TypeScript et styles"
    if p.startswith("apps/desktop/dev/"):
        return "Frontend de démonstration"
    if p.startswith(("crates/", "apps/desktop/src-tauri/")) and p.endswith(".rs"):
        return "Rust production ou sécurité partagée"
    return "Autres fichiers"


def inventory(base: str, *target: str) -> dict[str, list[int]]:
    args = ["--cached", base] if target == ("--cached",) else [base, *target]
    raw = subprocess.check_output(["git", "diff", "--no-renames", "--numstat", "-z", *args, "--", ".", ":(exclude)docs/milestones/PR18-CONSOLIDATION-AUDIT.md"])
    out = defaultdict(lambda: [0, 0, 0, 0])
    for entry in raw.decode().strip("\0").split("\0"):
        if not entry:
            continue
        adds, deletes, path = entry.split("\t", 2)
        stats = out[category(path)]
        stats[0] += 1
        if adds == "-":
            stats[3] += 1
        else:
            stats[1] += int(adds)
            stats[2] += int(deletes)
    return dict(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base")
    parser.add_argument("before")
    parser.add_argument("after", help="commit SHA or INDEX for staged work")
    ns = parser.parse_args()
    before = inventory(ns.base, ns.before)
    after = inventory(ns.base, "--cached") if ns.after == "INDEX" else inventory(ns.base, ns.after)
    print("| Catégorie | Avant : fichiers, + / − | Après : fichiers, + / − |")
    print("| --- | ---: | ---: |")
    row = lambda f, a, d, b: f"{f}, +{a} / −{d}" + (f" ({b} binaires)" if b else "")
    for key in sorted(before.keys() | after.keys()):
        print(f"| {key} | {row(*before.get(key, [0] * 4))} | {row(*after.get(key, [0] * 4))} |")
    print(f"| **Total** | {row(*map(sum, zip(*before.values())))} | {row(*map(sum, zip(*after.values())))} |")


if __name__ == "__main__":
    main()
