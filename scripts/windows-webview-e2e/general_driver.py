#!/usr/bin/env python3
"""Stage the qualified *general Windows* driver without altering the V1/V2 probe.

Five replacements adapt the frozen probe to the current interface and six adapt
the frozen native picker, which then expects the name proposed for each synthetic
destination. The digests of both results are pinned below.
Never import this module from the frozen acceptance probes.
"""
import argparse
import hashlib
import importlib.util
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
FROZEN_RESTORE_PROBE = "0a0951e2c4adc00b0f7eed933846f9bf34bde69a3f6418aa3319304cfe84c742"
QUALIFIED_GENERAL_DRIVER = "c580aff62f9e76385a4e3a1238017a63fb514eaca565917448ae2b095bf70c5b"
FROZEN_NATIVE_DIALOG = "4cfe709992e2e8cbe61d79f904c4709497877db389614bf516ec46d32cea5302"
QUALIFIED_NATIVE_DIALOG = "015093fc6082ea382675e99b456bce95387fdc760f441b4d30a0bd5dbfe9119b"


def sha(data):
    return hashlib.sha256(data).hexdigest()


def frozen_bytes(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"not a regular qualification source: {path.name}")
    return path.read_bytes().replace(b"\r\n", b"\n")


def verify_acceptance_sources():
    # Read the unchanged V2 registry; never duplicate or rewrite its pins.
    path = REPO / "benchmarks/legal-fr-acceptance-v2/stage_webview.py"
    spec = importlib.util.spec_from_file_location("pr57_frozen_stage_webview", path)
    if spec is None or spec.loader is None:
        raise ValueError("the frozen staging registry cannot be loaded")
    staging = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(staging)
    for name, pinned in (("run.py", FROZEN_RESTORE_PROBE), ("native-dialog.ps1", FROZEN_NATIVE_DIALOG)):
        if staging.SOURCES.get("scripts/windows-webview-e2e/" + name) != pinned:
            raise ValueError(f"unexpected frozen V1 pin: {name}")
    for relative, expected in staging.SOURCES.items():
        data = staging.read_regular(staging.source_path(REPO, relative)).replace(b"\r\n", b"\n")
        if staging.sha(data) != expected:
            raise ValueError(f"the v1 probe changed: {relative}")
    return len(staging.SOURCES)


def derive(frozen, replacements, source=FROZEN_RESTORE_PROBE, count=5,
           qualified=QUALIFIED_GENERAL_DRIVER):
    if sha(frozen) != source:
        raise ValueError("the frozen V1 source changed")
    if len(replacements) != count:
        raise ValueError("unexpected number of qualified replacements")
    result = frozen
    for replacement in replacements:
        before = replacement["before"].encode("utf-8")
        after = replacement["after"].encode("utf-8")
        if not before or before == after or result.count(before) != 1:
            raise ValueError("the qualified change does not match exactly once")
        result = result.replace(before, after, 1)
    if sha(result) != qualified:
        raise ValueError("generated script differs from the qualified one")
    return result


def delta(name):
    return json.loads(frozen_bytes(HERE / name))


def build():
    return derive(frozen_bytes(HERE / "run.py"), delta("general-driver-delta.json"))


def build_dialog():
    return derive(frozen_bytes(HERE / "native-dialog.ps1"), delta("native-dialog-delta.json"),
                  FROZEN_NATIVE_DIALOG, 6, QUALIFIED_NATIVE_DIALOG)


def stage(destination, history=False):
    data = build()
    # Resolve the full sibling closure before creating the destination.
    # run.py loads identity_study lazily in both identity modes; that
    # module in turn reads identity-study.json next to itself.
    files = {"run.py": data, "native-dialog.ps1": build_dialog()}
    siblings = ["identity_study.py", "identity-study.json"]
    if history:
        siblings.append("historical-restore.py")
    files.update({name: frozen_bytes(HERE / name) for name in siblings})
    destination.mkdir(exist_ok=False)
    for name, value in files.items():
        (destination / name).write_bytes(value)
    return destination / "run.py"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    command = parser.add_mutually_exclusive_group(required=True)
    command.add_argument("--check", action="store_true")
    command.add_argument("--out", type=Path)
    parser.add_argument("--history", action="store_true",
                        help="also stage the synthetic historical DPAPI probe")
    args = parser.parse_args()
    if args.check and args.history:
        parser.error("--history requires --out")
    count = verify_acceptance_sources()
    if args.check:
        build()
        build_dialog()
    else:
        stage(args.out, args.history)
    print(f"OK: {count} frozen acceptance source pins; general driver {QUALIFIED_GENERAL_DRIVER}; "
          f"native picker {QUALIFIED_NATIVE_DIALOG}")


if __name__ == "__main__":
    main()
