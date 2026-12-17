#!/usr/bin/env python3
"""Regenerate the N4 validation prompt assets from the pinned NeMo source."""
# SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES.
# SPDX-License-Identifier: Apache-2.0
from argparse import ArgumentParser
import ast
import json
from pathlib import Path
import re
import subprocess

REFERENCE = "9fbf71351c4a5b9c94334eb655e6c8f6f7579bc9"
BLOCK = re.compile(
    r'\s*\{%- if <<TAG_NOTATION>> == "xml" -%\}(.*?)'
    r'\{%- elif <<TAG_NOTATION>> == "bracket" -%\}(.*?)'
    r'\{%- elif <<TAG_NOTATION>> == "paren" -%\}(.*?)'
    r'\{%- else -%\}(.*?)\{%- endif -%\}\s*',
    re.S,
)


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("upstream", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    pinned = subprocess.check_output(
        ["git", "-C", str(args.upstream), "rev-parse", "HEAD"], text=True
    ).strip()
    if pinned != REFERENCE or subprocess.check_output(
        ["git", "-C", str(args.upstream), "status", "--porcelain", "--untracked-files=no"]
    ):
        raise SystemExit("use a clean checkout of the exact NeMo reference")
    engine = args.upstream / "src/anonymizer/engine"
    work = ast.parse((engine / "detection/detection_workflow.py").read_text(encoding="utf-8"))
    function = next(
        n for n in work.body if isinstance(n, ast.FunctionDef) and n.name == "_get_validation_prompt"
    )
    template = ast.literal_eval(function.body[0].value)
    constants = ast.parse((engine / "constants.py").read_text(encoding="utf-8"))
    examples = next(
        ast.literal_eval(n.value)
        for n in constants.body
        if isinstance(n, ast.AnnAssign) and getattr(n.target, "id", None) == "ENTITY_LABEL_EXAMPLES"
    )
    choices = []

    def replace(match):
        choices.append(
            {key: value.strip() for key, value in zip(
                ("xml", "bracket", "paren", "sentinel"), match.groups(), strict=True
            )}
        )
        return f"<<NOTATION_BLOCK_{len(choices)}>>"

    compiled = BLOCK.sub(replace, template)
    if len(choices) != 3:
        raise SystemExit("upstream validation prompt structure changed")
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "n4_validation_prompt.txt").write_bytes(compiled.encode("utf-8"))
    for name, value in (("notations", choices), ("examples", examples)):
        (args.out / f"n4_validation_{name}.json").write_bytes(
            (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
        )


if __name__ == "__main__":
    main()
