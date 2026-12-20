#!/usr/bin/env python3
"""Replay the exact historical grouped ablation without private inputs."""
import argparse
import hashlib
import json
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import time

FEATURES = "nemo-c11,nemo-replay,identity-diagnostics"
TEST = "paired_synthdoc_familial_c11_benchmark"
EXPECTED = {(stage, i) for stage in ("native_before_projection", "product_after_projection") for i in range(3)}
BENCH = Path(__file__).resolve().parent

def run(argv, **kwargs):
    return subprocess.run(argv, check=True, **kwargs)

def command_line_events(path):
    for line in path.read_text().splitlines():
        if line.startswith("C11_SYNTH "):
            yield json.loads(line[len("C11_SYNTH "):])

def stable(ev):
    return {k: v for k, v in ev.items() if k != "elapsed_micros"}

def measure(repo, stage, base, out, records):
    with tempfile.TemporaryDirectory(prefix=f"c11-{stage}-") as tmp:
        tmp = Path(tmp)
        tree = tmp / "source"
        tree.mkdir()
        with (tmp / "base.tar").open("wb") as file:
            run(["git", "-C", str(repo), "archive", base], stdout=file)
        run(["tar", "-xf", str(tmp / "base.tar"), "-C", str(tree)])
        for key in records[stage]["patches"]:
            source = (BENCH / "ablation" / (key + ".patch.json")).read_bytes()
            if hashlib.sha256(source).hexdigest() != records[key]["patch_source_sha256"]:
                raise ValueError(f"{key}: readable source overlay digest mismatch")
            lines = json.loads(source)
            if not isinstance(lines, list) or not all(isinstance(s, str) and "\n" not in s for s in lines):
                raise ValueError(f"{key}: invalid source overlay lines")
            patch = ("\n".join(lines) + "\n").encode("utf-8")
            if hashlib.sha256(patch).hexdigest() != records[key]["patch_sha256"]:
                raise ValueError(f"{key}: decoded overlay digest mismatch")
            run(["git", "apply", "--whitespace=nowarn", "-"], cwd=tree, input=patch)
        with (out / (stage + ".build.jsonl")).open("w") as out_build, (out / (stage + ".compiler.log")).open("w") as err_build:
            run(["cargo", "test", "--offline", "--locked", "--target-dir", str(tmp / "target"), "-p", "anonym-core",
                 "--features", FEATURES, "--lib", "--no-run", "--message-format", "json"], cwd=tree,
                stdout=out_build, stderr=err_build)
        events = [json.loads(l) for l in (out / (stage + ".build.jsonl")).read_text().splitlines()]
        exe = next(ev["executable"] for ev in reversed(events) if ev.get("executable") and ev.get("target", {}).get("name") == "anonym_core")
        with (out / (stage + ".run.log")).open("w") as log:
            # Fresh helper process isolates resource accounting from cargo and
            # from earlier cells' maximum RSS.
            stats = run(["python3", str(Path(__file__).resolve()), "--measure-binary", exe],
                        stdout=log, stderr=subprocess.PIPE, text=True)
        runtime = json.loads(stats.stderr)
        witnesses = list(command_line_events(out / (stage + ".run.log")))
        if len(witnesses) != len(EXPECTED) or {(ev["stage"],ev["variant"]) for ev in witnesses} != EXPECTED:
            raise ValueError(f"{stage}: expected one outcome per input pair")
        return {"process": runtime, "witnesses": witnesses}

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--cell", action="append", choices=["R0", "R1", "R2approx", "R23", "R4", "R45", "R6"])
    parser.add_argument("--measure-binary", help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.measure_binary:
        start = time.monotonic()
        result = subprocess.run([args.measure_binary, TEST, "--nocapture"], stderr=sys.stdout)
        stat = resource.getrusage(resource.RUSAGE_CHILDREN)
        print(json.dumps({"elapsed_secs": time.monotonic()-start, "cpu_user_secs": stat.ru_utime,
                          "cpu_system_secs": stat.ru_stime, "max_rss_kib": stat.ru_maxrss,
                          "exit": result.returncode}), file=sys.stderr)
        raise SystemExit(result.returncode)
    if not args.out:
        parser.error("--out is required")
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    manifest = json.loads((BENCH / "ablation" / "manifest.json").read_text())
    published = json.loads((BENCH / "ablation-results.json").read_text())
    results = {}
    for stage in args.cell or manifest["order"]:
        actual = measure(BENCH.parents[1], stage, manifest["base"], out, manifest["cells"])
        if stage in published["results"]:
            reference = published["results"][stage]["witnesses"]
            by_id = lambda x: (x["stage"], x["variant"])
            if list(map(stable, sorted(actual["witnesses"],key=by_id))) != list(map(stable, sorted(reference,key=by_id))):
                (out / (stage + ".mismatch.json")).write_text(json.dumps(actual, indent=2)+"\n")
                raise SystemExit(f"{stage}: counters differ from the published results; inspect {out}")
        results[stage] = actual
        (out / "replay-results.json").write_text(json.dumps({"reference":manifest["base"],"results":results},indent=2)+"\n")
        print(f"{stage}: six published records verified" if stage in published["results"] else f"{stage}: six new records, compared separately")

if __name__ == "__main__":
    main()
