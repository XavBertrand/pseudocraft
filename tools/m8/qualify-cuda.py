#!/usr/bin/env python3
"""Windows CPU/CUDA qualification on a frozen development subset, never the CPU A/B/C job."""
import argparse
import csv
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
CORPUS = ROOT / "benchmarks/legal-fr-synth"
MANIFEST_SHA = "b22fe39de5ffaf3465e0eef04e6e1cc712689320b8ffe221ff4f51c408d87956"
CASES = ("DEV-02", "DEV-04", "DEV-07", "DEV-09", "DEV-10", "DEV-11", "DEV-17")
WANTED = {"onnx_gliner": "cuda", "qwen": "cuda"}
HEX = re.compile(r"[a-f0-9]{64}")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_bytes())


def write(path, obj):
    with path.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(obj, out, ensure_ascii=False, sort_keys=True, indent=2)
        out.write("\n")


def prepare():
    manifest_file = CORPUS / "manifest.json"
    require(sha(manifest_file) == MANIFEST_SHA, "unexpected benchmark manifest")
    manifest = read(manifest_file)
    generator = CORPUS / "corpus.py"
    source = CORPUS / "sources/dev.json"
    require(sha(generator) == manifest["generator_sha256"], "unexpected corpus generator")
    require(sha(source) == manifest["source_sha256"]["sources/dev.json"], "unexpected development input")
    spec = importlib.util.spec_from_file_location("frozen_public_corpus", generator)
    legal = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(legal)
    entries = {d["id"]: d for d in manifest["documents"] if d["split"] == "development"}
    selected = {row["id"]: row for row in read(source) if row["id"] in CASES}
    require(set(selected) == set(CASES), "missing development case")
    cases = []
    for doc in CASES:
        text, oracle = legal.parse(selected[doc], "dev")
        pin = entries[doc]
        require(hashlib.sha256(text).hexdigest() == pin["sha256"]
                and hashlib.sha256(legal.encode(oracle)).hexdigest() == pin["ground_truth_sha256"],
                "unexpected text or annotations")
        targets, preserve = [], []
        for mark in oracle["spans"]:
            span = {k: mark[k] for k in ("start", "end")}
            if mark["status"] == "preserve":
                preserve.append(span)
            elif mark["status"] == "sensitive":
                cat = mark["category"]
                if cat == "contact":
                    cat = "email" if "@" in mark["surface"] else "phone_number"
                targets.append(dict(span=span, category=cat, critical=mark["critical"], identity=mark.get("identity")))
        cases.append(dict(id=doc, kind=oracle["kind"], text=text.decode("utf-8"), targets=targets, preserve=preserve))
    return dict(partition="development", cases=cases)


def nvidia_rows(exe, fields, noun="gpu"):
    result = subprocess.run([exe, f"--query-{noun}={fields}", "--format=csv,noheader,nounits"],
                            text=True, capture_output=True, timeout=7, check=False)
    if result.returncode:
        return []
    return [[field.strip() for field in row] for row in csv.reader(result.stdout.splitlines())]


def gpu_snapshot(exe):
    rows = nvidia_rows(exe, "index,name,driver_version,memory.total,memory.used")
    return [dict(index=int(index), name=name, driver=driver, total_mib=int(total), used_mib=int(used))
            for index, name, driver, total, used in rows if index.isdigit() and total.isdigit() and used.isdigit()]


def sample(exe, proc_id, env_index, peak):
    for entry in gpu_snapshot(exe):
        if entry["index"] == env_index:
            peak["peak_board_used_mib"] = max(peak.get("peak_board_used_mib", 0), entry["used_mib"])
    rows = nvidia_rows(exe, "pid,used_gpu_memory", "compute-apps")
    samples = [int(usage) for pid, usage in rows if pid == str(proc_id) and usage.isdigit()]
    if samples:
        peak["peak_process_mib"] = max(peak["peak_process_mib"] or 0, sum(samples))


def run_arm(args, stage, exe, system, partition, device):
    output = stage / f"{device}.json"
    out_files = stage / f"{device}-txt"
    out_files.mkdir()
    # CLI takes explicit CPU/CUDA; it is not allowed to infer the active backend
    # from that request. The JSON must report the backend actually used.
    cmd = [str(args.probe), device, str(partition), str(args.gliner),
           str(args.ort), str(args.gguf), str(output), str(out_files),
           str(args.cuda_ort), str(args.qwen_worker)]
    before = next(item for item in gpu_snapshot(exe) if item["index"] == args.gpu_index)
    peak = {"baseline_board_used_mib": before["used_mib"], "peak_process_mib": None, "sample_count": 0}
    with (stage / f"{device}.log").open("xb") as log:
        proc = subprocess.Popen(cmd, cwd=stage, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        deadline = time.monotonic() + args.timeout
        try:
            while proc.poll() is None:
                if time.monotonic() >= deadline:
                    raise RuntimeError(f"{device} exceeded the qualification timeout")
                sample(exe, proc.pid, args.gpu_index, peak)
                peak["sample_count"] += 1
                time.sleep(0.25)
            require(proc.returncode == 0, f"{device} probe failed with exit status {proc.returncode}")
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()
    report = read(output)
    require(report.get("os") == "windows" and report.get("optimized") is True
            and report.get("partition") == "development"
            and report.get("requested") == device and report.get("corpus_sha256") == sha(partition)
            and type(report.get("peak_rss_bytes")) is int and report["peak_rss_bytes"] > 0,
            f"invalid {device} Windows probe evidence")
    require(peak["sample_count"] and "peak_board_used_mib" in peak, f"missing {device} VRAM observations")
    peak["note"] = ("Board memory is shared and the sampled peak is a lower bound. "
                    "Root process only; Qwen worker/other allocations may not appear in WDDM counters.")
    peak["gpu"] = system
    report["sampled_vram"] = peak
    return report


def coverage(row):
    return {(r["span"]["start"], r["span"]["end"], r["category"], r["critical"]): r
            for r in row["occurrences"]}


def key_for(span):
    return (span["span"]["start"], span["span"]["end"], span["category"])


def verify_shape(report, inputs):
    require(set(report.get("backends", {})) == set(WANTED), "missing measured model backend")
    rows = report["rows"]
    require(len(rows) == len(inputs["cases"]), "incomplete documents")
    for row, expected in zip(rows, inputs["cases"]):
        expected_keys = [(a, b, cat, t["critical"]) for t in expected["targets"]
                         for a, b, cat in [key_for(t)]]
        spans = coverage(row)
        require(row["id"] == expected["id"] and sorted(spans) == sorted(expected_keys)
                and len(spans) == len(row["occurrences"]), "wrong case or modified annotation")
        require(row["status"] in {"exported", "review_required", "guard_blocked"}, "unexpected processing failure")
        if row["status"] == "exported":
            require(isinstance(row.get("written_sha256"), str) and HEX.fullmatch(row["written_sha256"])
                    and all(type(o.get("residual")) is bool for o in spans.values()),
                    "an export must provide write-readback and occurrence evidence")
        else:
            require(row.get("written_sha256") is None and row.get("exact_restore") is None
                    and all(o.get("residual") is None for o in spans.values()),
                    "a blocked document is not a measured export")


def summarize(report):
    rows = report["rows"]
    names = {stage for row in rows for stage in row["latency_ms"]}
    timings = {name: {"median_ms": statistics.median(
        samples := [row["latency_ms"][name] for row in rows if name in row["latency_ms"]]),
        "samples": len(samples)}
        for name in sorted(names)}
    return dict(backends=report["backends"], device_status=report.get("device_status"),
                onnx_load_ms=report.get("onnx_load_ms"), gguf_load_ms=report.get("gguf_load_ms"), exported=sum(x["status"] == "exported" for x in rows),
                blocked=sum(x["status"] != "exported" for x in rows), peak_rss_bytes=report["peak_rss_bytes"],
                sampled_vram=report["sampled_vram"], timings=timings)


def compare(cpu, cuda, inputs):
    verify_shape(cpu, inputs)
    verify_shape(cuda, inputs)
    failures, changes = [], []
    if cpu["backends"] != dict.fromkeys(WANTED, "cpu"):
        failures.append(dict(reason="reference arm not CPU-only"))
    if cuda["backends"] != WANTED:
        failures.append(dict(reason="CUDA did not actually execute both backends"))
    if not any(row["status"] == "exported" for row in cpu["rows"]):
        failures.append(dict(reason="no actual baseline exports, cannot assess restoration"))
    for left, right in zip(cpu["rows"], cuda["rows"]):
        doc = left["id"]
        lc, rc = coverage(left), coverage(right)
        for arm, row in (("cpu", left), ("cuda", right)):
            if row["status"] == "exported" and row.get("exact_restore") is not True:
                failures.append(dict(id=doc, arm=arm, reason="non-exact restoration"))
        if left["status"] != "exported" and right["status"] == "exported":
            failures.append(dict(id=doc, reason="newly exportable; review whether an obligation was lost"))
        if left["status"] == "exported" and right["status"] != "exported":
            failures.append(dict(id=doc, reason="new export block; cannot treat missing file as coverage"))
        for key in sorted(lc):
            l, r = lc[key], rc[key]
            if key[-1] and r["residual"] is True and l["residual"] is not True:
                failures.append(dict(id=doc, occurrence=list(key), reason="new critical residual in written output"))
            evaluated = ("exact_detection", "actual_coverage", "residual")
            if any(l[field] != r[field] for field in evaluated):
                changes.append(dict(id=doc, occurrence=list(key),
                                    cpu={field: l[field] for field in evaluated},
                                    cuda={field: r[field] for field in evaluated}))
        left_preserve = {(span["start"], span["end"]) for span in (left.get("preserve_spans") or [])}
        right_preserve = {(span["start"], span["end"]) for span in (right.get("preserve_spans") or [])}
        if right_preserve - left_preserve or (right.get("preserve_hits") or 0) > (left.get("preserve_hits") or 0):
            failures.append(dict(id=doc, reason="new hit on a protected business/non-sensitive span"))
        if (right["identity"].get("false_fusion", 0) > left["identity"].get("false_fusion", 0)):
            failures.append(dict(id=doc, reason="new false entity fusion"))
        for field in ("status", "predictions", "detection_sha256", "written_sha256", "raw_pending",
                      "prepared_pending", "guard_masks", "identity", "advisory", "preserve_spans"):
            if left.get(field) != right.get(field):
                changes.append(dict(id=doc, field=field, cpu=left.get(field), cuda=right.get(field)))
    return dict(result="pass" if not failures else "fail", failures=failures, changes=changes,
                arms={"cpu": summarize(cpu), "cuda": summarize(cuda)})


def verify_gpu_pack(args):
    """The pack members and the manifest pin must come from an approved pack release."""
    require(bool(HEX.fullmatch(args.cuda_manifest_sha256))
            and sha(args.cuda_manifest) == args.cuda_manifest_sha256, "wrong CUDA pack manifest")
    manifest = read(args.cuda_manifest)
    root = args.cuda_manifest.parent
    require(manifest.get("ort_version") == "1.24.3"
            and set(manifest.get("files", {})), "invalid CUDA pack manifest")
    files = set()
    for name, pin in manifest["files"].items():
        require(re.fullmatch(r"[a-zA-Z0-9._-]+", name) and Path(name).suffix.lower() in {".dll", ".exe"},
                "invalid CUDA pack member")
        candidate = root / name
        require(not candidate.is_symlink() and candidate.resolve().parent == root
                and type(pin.get("bytes")) is int and pin["bytes"] > 0
                and candidate.stat().st_size == pin["bytes"] and sha(candidate) == pin.get("sha256"),
                "wrong CUDA pack member")
        files.add(candidate)
    dlls = {candidate for candidate in root.iterdir() if candidate.suffix.lower() in {".dll", ".exe"}}
    require(files == dlls and args.cuda_ort in files and args.qwen_worker in files
            and {"onnxruntime.dll", "onnxruntime_providers_shared.dll", "onnxruntime_providers_cuda.dll"}
                <= {file.name.lower() for file in files}, "incomplete or unexpected executable pack inventory")
    return args.cuda_manifest_sha256


def verify_assets(args):
    q = read(ROOT / "tools/m8/contextual-model.json")
    require(args.gguf.stat().st_size == q["bytes"] and sha(args.gguf) == q["sha256"], "wrong Qwen weights")
    pins = {}
    for line in (ROOT / "tools/m2/local-model.sha256").read_text().splitlines():
        digest, model = line.split()
        require(bool(HEX.fullmatch(digest)) and "/" not in model and "\\" not in model,
                "invalid pinned GLiNER file name")
        require(sha(args.gliner / model) == digest, "wrong GLiNER weights/tokenizer")
        pins[model] = digest
    cpu_ort = read(ROOT / "tools/m2/runtime-assets.json")
    ort_digest = sha(args.ort)
    require(cpu_ort["version"] == "1.24.3"
            and ort_digest == cpu_ort["windows"]["files"]["onnxruntime/capi/onnxruntime.dll"],
            "wrong CPU ONNX Runtime DLL")
    return dict(gguf_sha256=q["sha256"], gliner_sha256=pins, ort_entry_sha256=ort_digest,
                cuda_pack_manifest_sha256=verify_gpu_pack(args),
                cuda_ort_sha256=sha(args.cuda_ort), qwen_worker_sha256=sha(args.qwen_worker),
                probe_sha256=sha(args.probe), manifest_sha256=MANIFEST_SHA)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--probe", type=Path, required=True, help="release CUDA qualification executable")
    parser.add_argument("--gliner", type=Path, required=True, help="verified GLiNER model directory")
    parser.add_argument("--ort", type=Path, required=True, help="ONNX Runtime 1.24.3 entry DLL")
    parser.add_argument("--cuda-ort", type=Path, required=True, help="verified optional CUDA ONNX Runtime entry DLL")
    parser.add_argument("--qwen-worker", type=Path, required=True, help="verified optional CUDA Qwen worker")
    parser.add_argument("--cuda-manifest", type=Path, required=True, help="approved local GPU executable inventory")
    parser.add_argument("--cuda-manifest-sha256", required=True, help="SHA-256 trusted independently of the local pack")
    parser.add_argument("--gguf", type=Path, required=True, help="verified shared Qwen model")
    parser.add_argument("--out", type=Path, required=True, help="new local directory for aggregate evidence")
    parser.add_argument("--gpu-index", type=int, default=0, help="physical GPU index to sample")
    parser.add_argument("--timeout", type=int, default=7200, help="per-arm wall-clock limit, seconds")
    args = parser.parse_args()
    require(sys.platform == "win32", "this runner requires native Windows, not WSL")
    exe = shutil.which("nvidia-smi")
    require(exe, "nvidia-smi is unavailable; cannot qualify a real NVIDIA GPU")
    system = next((item for item in gpu_snapshot(exe) if item["index"] == args.gpu_index), None)
    require(system is not None, "cannot inspect the requested physical NVIDIA GPU")
    require(args.timeout > 0, "positive wall-clock limit required")
    require(args.gpu_index == 0 and len(gpu_snapshot(exe)) == 1, "qualify on a single visible physical GPU")
    for name in ("probe", "gliner", "ort", "cuda_ort", "qwen_worker", "cuda_manifest", "gguf", "out"):
        setattr(args, name, getattr(args, name).resolve())
    pins = verify_assets(args)
    inputs = prepare()
    args.out.mkdir()
    with tempfile.TemporaryDirectory(prefix="pseudocraft-gpu-qual-") as work:
        stage = Path(work)
        path = stage / "development-subset.json"
        write(path, inputs)
        cpu = run_arm(args, stage, exe, system, path, "cpu")
        cuda = run_arm(args, stage, exe, system, path, "cuda")
        result = compare(cpu, cuda, inputs)
        result["pins"] = pins | dict(subset_sha256=sha(path), ids=list(CASES))
        write(args.out / "comparison.json", result)
    print("Qualification RTX:", result["result"])
    return 0 if result["result"] == "pass" else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (ValueError, KeyError, OSError, RuntimeError, subprocess.SubprocessError) as error:
        print(f"Qualification RTX : {error}", file=sys.stderr)
        sys.exit(1)
