"""Recognize Core V2-only diffs without executing code from the candidate."""
import os
import re
import subprocess
import sys

BASE = "02b698c3ee0b527964795bfaa88ba7e6f7cff5a7"
FOUNDATION = "d685aff89f631e717aa7e20e7ed47413abda3c56"
BOOTSTRAP_FILES = {
    ".github/workflows/legal-product-acceptance.yml",
    ".github/workflows/legal-product-acceptance-v2.yml",
    ".github/scripts/core-v2-scope.py",
    ".github/scripts/test-core-v2-scope.py",
    ".github/scripts/core-v2-qualification.py",
    "benchmarks/core-v2/QUALIFICATION.md",
    "benchmarks/legal-fr-acceptance/test_workflow_policy.py",
}
SOURCE = re.compile(
    r"(?:crates/pseudocraft-engine|tools/engine-v2-bench)/"
    r"(?:Cargo\.(?:toml|lock)|(?:src|tests)/(?:[A-Za-z0-9_-]+/)*[A-Za-z0-9_-]+\.rs)"
)
DOC = re.compile(r"benchmarks/core-v2/[A-Za-z0-9_-]+\.md")


def git(*args):
    return subprocess.check_output(["git", *args])


def changes(base, head):
    # Two trees, not a merge-base comparison. No rename hides a source deletion.
    raw = git("diff", "--raw", "--no-renames", "-z", base, head, "--").split(b"\0")
    result = []
    for info, path in zip(raw[:-1:2], raw[1::2], strict=True):
        before, after, _, _, status = info[1:].decode("ascii").split()
        result.append((path.decode("utf-8", "surrogateescape"), before, after, status))
    return result


def allowed(changed):
    return bool(changed) and any(SOURCE.fullmatch(p) for p, *_ in changed) and all(
        (SOURCE.fullmatch(p) or DOC.fullmatch(p))
        and before in {"000000", "100644"} and after in {"000000", "100644"}
        and status in {"A", "M", "D"}
        for p, before, after, status in changed
    )


def main():
    base, head = sys.argv[1:]
    if not all(re.fullmatch(r"[a-f0-9]{40}", x) for x in (base, head)):
        raise ValueError("Expected exact Git commit IDs")
    if subprocess.run(["git", "merge-base", "--is-ancestor", base, head], check=False).returncode:
        return "product"
    if base == BASE and os.environ.get("PR") == "50":
        delta = changes(FOUNDATION, head)
        if (
            git("merge-base", FOUNDATION, head).decode().strip() == FOUNDATION
            and {p for p, *_ in delta} == BOOTSTRAP_FILES
            and all(a in {"000000", "100644"} and b == "100644" and s in {"A", "M"}
                    for _, a, b, s in delta)
        ):
            return "core_v2_foundation"
    return "core_v2" if allowed(changes(base, head)) else "product"


if __name__ == "__main__":
    print(main())
