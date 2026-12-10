"""Isolated Windows A/B/C benchmark; no runtime app or production changes."""
from collections import Counter
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
from urllib.request import build_opener
import zipfile

import corpus as legal

ROOT = Path(__file__).resolve().parents[2]
A = "f34323d0a75c843199358a713adf39986d695202"
REPO = "XavBertrand/pseudocraft"
BRANCH = "refs/heads/bench/m8-abc-windows"
QWEN = "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e"
SOURCE = {"development": "dev", "validation": "val"}
MODES = {"development-smoke", "validation-after-smoke", "independent-qualification-after-smoke"}
EXAMPLE = Path("crates/anonym-core/examples/m8_qualification")


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_bytes())


def write(path, value):
    with path.open("x", encoding="utf-8", newline="\n") as out:
        json.dump(value, out, ensure_ascii=False, indent=2)
        out.write("\n")


def checked(command, cwd=ROOT, env=None, capture=False):
    return subprocess.run(command, cwd=cwd, env=env, text=True, check=True,
                          capture_output=capture).stdout


def git(*args):
    return checked(["git", *args], capture=True).strip()


def api(endpoint):
    return json.loads(checked(["gh", "api", "--method", "GET", f"repos/{REPO}/{endpoint}"], capture=True))


def require(condition, message):
    if not condition:
        raise ValueError(message)


def verify_native(candidate, run_id):
    require(re.fullmatch(r"[a-f0-9]{40}", candidate) and candidate != A and re.fullmatch(r"[0-9]+", run_id), "exact native SHA/run required")
    run = api(f"actions/runs/{run_id}")
    require(run["path"].split("@")[0] == ".github/workflows/windows-experimental.yml" and
            run["status"] == "completed" and run["conclusion"] == "success", "native workflow not green")
    rows = api(f"actions/runs/{run_id}/attempts/{run['run_attempt']}/jobs?per_page=100")["jobs"]
    jobs = [row for row in rows if row["name"] == "windows-experimental" and row["conclusion"] == "success"]
    require(len(jobs) == 1, "native Windows job not green")
    names = {
        "Qualify the actual Windows Tauri UI and native WebView2 (synthetic only)",
        "Qualify all pinned model downloads on a clean Windows cache and both Qwen features offline",
        "Require native Windows WebView2 qualification",
        "Require independent Windows model cache scenarios",
    }
    require(names <= {step["name"] for step in jobs[0]["steps"] if step["conclusion"] == "success"},
            "missing proof of the required native UI and real Qwen tests")
    for revision in (A, candidate):
        try:
            git("cat-file", "-e", f"{revision}^{{commit}}")
        except subprocess.CalledProcessError:
            git("fetch", "--no-tags", "origin", revision)
    head = run["head_sha"]
    require(re.fullmatch(r"[a-f0-9]{40}", head), "invalid Actions head SHA")
    tested = head
    if run["event"] == "pull_request":
        pairs = [pr for pr in run["pull_requests"] if pr["number"] == 40 and pr["head"]["sha"] == candidate]
        require(len(pairs) == 1, "native evidence is not tied to exact #40 candidate")
        if head == candidate:
            git("fetch", "--no-tags", "origin", "refs/pull/40/merge")
            tested = git("rev-parse", "FETCH_HEAD")
        else:
            git("fetch", "--no-tags", "origin", head)
        parents = git("rev-list", "--parents", "-n", "1", tested).split()
        require(parents == [tested, pairs[0]["base"]["sha"], candidate], "PR merge provenance unavailable; use exact-head Windows run")
    else:
        require(run["event"] in {"workflow_dispatch", "push"} and head == candidate, "Windows run used another SHA")
    tree = git("rev-parse", f"{tested}^{{tree}}")
    require(tree == git("rev-parse", f"{candidate}^{{tree}}"), "Windows test tree is not the candidate tree")
    for pin in ("tools/m3b/model-release.json", "tools/m2/local-model.sha256", "tools/m2/runtime-assets.json"):
        for revision in (A, candidate):
            require(git("show", f"{revision}:{pin}") == (ROOT / pin).read_text().strip(),
                    "ONNX/ORT manifest differs between arms")
    return {"baseline": A, "candidate": candidate, "checked_sha": tested, "checked_tree": tree,
            "run": f"https://github.com/{REPO}/actions/runs/{run_id}",
            "run_attempt": run["run_attempt"], "job": jobs[0]["html_url"], "required_checks": sorted(names)}


def prepare(partition, basedir=legal.ROOT, authorized=False):
    if partition == "qualification":
        require(authorized, "independent qualification requires explicit authorization")
        short = "qual"
    else:
        short = SOURCE[partition]
    frozen = read(basedir / "manifest.json")
    source_path = f"sources/{short}.json"
    require(sha(basedir / "corpus.py") == frozen["generator_sha256"], "wrong corpus generator")
    source = basedir / source_path
    raw = source.read_bytes()
    require(hashlib.sha256(raw).hexdigest() == frozen["source_sha256"][source_path], "wrong selected partition")
    members = {d["id"]: d for d in frozen["documents"] if d["split"] == partition}
    cases = []
    for row in json.loads(raw):
        body, truth = legal.parse(row, short)
        pin = members.pop(truth["id"])
        require(hashlib.sha256(body).hexdigest() == pin["sha256"] and hashlib.sha256(legal.encode(truth)).hexdigest() == pin["ground_truth_sha256"], "wrong generated annotation")
        targets, preserve = [], []
        for mark in truth["spans"]:
            span = {key: mark[key] for key in ("start", "end")}
            if mark["status"] == "preserve":
                preserve.append(span)
            elif mark["status"] == "sensitive":
                cat = mark["category"]
                if cat == "contact":
                    cat = "email" if "@" in mark["surface"] else "phone_number"
                targets.append({"span": span, "category": cat, "critical": mark["critical"], "identity": mark.get("identity")})
        cases.append({"id": truth["id"], "kind": truth["kind"], "text": body.decode(), "targets": targets, "preserve": preserve})
    require(not members and cases, "incomplete partition")
    return {"partition": partition, "cases": cases}


def assets(root):
    root.mkdir()
    module = ROOT / "tools/m3b/prepare-offline-models.py"
    spec = importlib.util.spec_from_file_location("offline_assets", module)
    loader = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(loader)
    opener = build_opener(loader.HttpsRedirect())
    model_pin = read(ROOT / "tools/m3b/model-release.json")
    require(model_pin["repository"] == REPO, "unexpected GLiNER source")
    archive = root / model_pin["file"]
    require(archive.parent == root and archive.suffix == ".zip", "invalid GLiNER asset name")
    loader.fetch(opener, archive, loader.release_spec(model_pin, model_pin)[1], model_pin["bytes"], model_pin["sha256"])
    require(sha(archive) == model_pin["sha256"], "wrong GLiNER archive")
    model = root / "gliner"
    with zipfile.ZipFile(archive) as z:
        z.extractall(model)
    gliner = {}
    for line in (ROOT / "tools/m2/local-model.sha256").read_text().splitlines():
        digest, name = line.split()
        require(re.fullmatch(r"[a-zA-Z0-9._-]+", name) and sha(model / name) == digest, "wrong GLiNER file")
        gliner[name] = digest
    runtime_pin = read(ROOT / "tools/m2/runtime-assets.json")["windows"]
    url = runtime_pin["url"]
    require(re.fullmatch(r"https://files\.pythonhosted\.org/packages/[A-Za-z0-9/._-]+\.whl", url), "unexpected ORT source")
    wheel = root / "ort.whl"
    checked(["curl.exe", "-q", "--location", "--fail", "--silent", "--show-error", "--retry", "2",
             "--max-time", "180", "--proto", "=https", "--proto-redir", "=https", "--output", str(wheel), url])
    require(sha(wheel) == runtime_pin["archive_sha256"], "wrong ORT wheel")
    runtime = root / "ort"
    runtime.mkdir()
    with zipfile.ZipFile(wheel) as z:
        for name, digest in runtime_pin["files"].items():
            require(re.fullmatch(r"onnxruntime/(?:capi/)?[a-zA-Z0-9._-]+", name), "wrong ORT path")
            target = runtime / Path(name).name
            target.write_bytes(z.read(name))
            require(sha(target) == digest, "wrong ORT file")
    pin = read(ROOT / "tools/m8/contextual-model.json")
    require(pin["repository"] == REPO and pin["sha256"] == QWEN and pin["bytes"] == 1117320736 and
            pin["tag"] == "model-contextual-qwen2.5-1.5b-instruct-q4-k-m-v1" and pin["file"] == "qwen2.5-1.5b-instruct-q4_k_m.gguf" and
            pin["release_status"] == "published", "unexpected Qwen manifest")
    qwen = root / pin["file"]
    loader.fetch(opener, qwen, loader.release_spec(pin, pin)[1], pin["bytes"], pin["sha256"])
    require(qwen.stat().st_size == pin["bytes"] and sha(qwen) == QWEN, "wrong Qwen file")
    return model, runtime / "onnxruntime.dll", qwen, {
        "gliner_archive": model_pin["sha256"], "gliner_files": gliner,
        "ort_wheel": runtime_pin["archive_sha256"], "ort_files": runtime_pin["files"],
        "qwen_sha256": QWEN, "qwen_bytes": pin["bytes"], "qwen_release": pin["tag"],
    }


def ratio(a, b):
    return a / b if b else None


def summarize(rows, arm):
    metrics = {}
    categories = sorted({o["category"] for row in rows for o in row["occurrences"]} |
                        {c for row in rows for c in row["predictions"]})
    for key in [*categories, "all", "critical"]:
        targets = [o for row in rows for o in row["occurrences"] if key == "all" or o["category"] == key or key == "critical" and o["critical"]]
        counts = Counter(o["actual_coverage"] or "not_exported" for o in targets)
        pred = sum(sum(row["predictions"].values()) if key == "all" else row["predictions"].get(key, 0) for row in rows)
        exact = sum(o["exact_detection"] for o in targets)
        metrics[key] = {"coverage": dict(counts), "gold": len(targets), "exact_typed": exact,
                        "exported": len(targets) - counts["not_exported"],
                        "residual": sum(o["residual"] is True for o in targets),
                        "precision_on_annotations": ratio(exact, pred) if key != "critical" else None,
                        "recall_on_annotations": ratio(exact, len(targets)),
                        "f1_on_annotations": ratio(2 * exact, len(targets) + pred) if key != "critical" else None}
    identities = Counter()
    for row in rows:
        identities.update(row["identity"])
    stats = {role: {"counts": Counter(), "reasons": Counter()} for role in ("validator", "augmentation")}
    for row in rows:
        for role, result in stats.items():
            advice = (row["advisory"] or {}).get(role, {})
            result["reasons"][advice.get("coverage_reason", "no_advisory_run")] += 1
            result["counts"].update({key: value for key, value in advice.items() if isinstance(value, int)})
    windows = stats["augmentation"]["counts"]
    stats["augmentation"]["successful_byte_fraction"] = ratio(windows["covered_bytes"], windows["source_bytes"])
    timings = {}
    for stage in sorted({s for row in rows for s in row["latency_ms"]}):
        times = sorted(row["latency_ms"][stage] for row in rows if stage in row["latency_ms"])
        timings[stage] = {"calls": len(times), "total": sum(times), "p50": times[(len(times)-1)//2], "p95": times[(95*len(times)+99)//100-1]}
    return {"status": dict(Counter(r["status"] for r in rows)), "coverage": metrics, "identity": dict(identities),
            "identity_group_precision": ratio(identities["correct_group"], identities["correct_group"]+identities["false_fusion"]),
            "review": {key: sum(r[key] or 0 for r in rows) for key in ("raw_pending", "prepared_pending")},
            "preserve_hits": sum(r["preserve_hits"] or 0 for r in rows), "exact": sum(r["exact_restore"] is True for r in rows),
            "restoration_errors": sum(r["exact_restore"] is False for r in rows), "advice": stats if arm == "C" else None, "latency_ms": timings}


def transitions(a, b):
    def index(rows):
        return {(r["id"], o["span"]["start"], o["span"]["end"], o["category"]): o for r in rows for o in r["occurrences"]}
    left, right = index(a), index(b)
    require(left.keys() == right.keys(), "arms used different occurrence keys")
    def outcome(o):
        return ["protected", "residual"][o["residual"]] if o["residual"] is not None else "not_exported"
    counts, critical = Counter(), Counter()
    for key in left:
        step = f"{outcome(left[key])} -> {outcome(right[key])}"
        counts[step] += 1
        if left[key]["critical"]:
            critical[step] += 1
    return {"all": counts, "critical": critical}


def measure(corpus, checkout, target, out, proof, model_files, pins):
    out.mkdir()
    written = out.parent / "temporary-written"
    written.mkdir()
    with tempfile.TemporaryDirectory(prefix="m8-corpus-") as directory:
        public_input = Path(directory) / "public-only.json"
        write(public_input, corpus)
        files = [str(x) for x in model_files]
        reports = {}
        for arm, tree in (("A", checkout[0]), ("B", checkout[1]), ("C", checkout[1])):
            model, runtime, qwen = files
            env = dict(os.environ, CARGO_TARGET_DIR=str(target))
            env.pop("GH_TOKEN", None)
            args = [arm, str(public_input), model, runtime, str(out / f"{arm}.json"), str(written)]
            features = "native,local-llm" if arm == "C" else "native"
            checked(["cargo", "run", "--release", "--locked", "-p", "anonym-core", "--features",
                     features, "--example", "m8_qualification", "--", *args, *([qwen] if arm=="C" else [])], tree, env)
            reports[arm] = read(out / f"{arm}.json")
        require(all(r["corpus_sha256"] == sha(public_input) and r["os"] == "windows" and r["optimized"] and r["peak_rss_bytes"] for r in reports.values()), "unverified benchmark host or corpus")
    written.rmdir()
    result = {"proof": proof, "pins": pins, "manifest_sha256": sha(legal.ROOT / "manifest.json"),
              "harness_sha256": {file: sha(ROOT / file) for file in (
                  "benchmarks/legal-fr-synth/run_m8_abc.py", str(EXAMPLE / "main.rs"), str(EXAMPLE / "runner.rs"))},
              "corpus_sha256": reports["A"]["corpus_sha256"], "summary": {},
              "transitions": {f"{a}-{b}": transitions(reports[a]["rows"], reports[b]["rows"]) for a,b in (("A","B"),("A","C"),("B","C"))}}
    for arm, r in reports.items():
        rows = r["rows"]
        result["summary"][arm] = dict(summarize(rows, arm), peak_rss_bytes=r["peak_rss_bytes"],
             by_genre={genre: summarize([row for row in rows if row["genre"] == genre], arm) for genre in sorted({row["genre"] for row in rows})})
    keys = ("status","written_sha256","raw_pending","prepared_pending")
    b = {r["id"]: tuple(r[k] for k in keys) for r in reports["B"]["rows"]}
    c = {r["id"]: tuple(r[k] for k in keys) for r in reports["C"]["rows"]}
    require(b.keys() == c.keys(), "B/C case mismatch")
    result["changed_B_C"] = [key for key in sorted(b) if b[key] != c[key]]
    write(out / "comparison.json", result)
    lines = ["# M8 A/B/C · Windows", "", "| Bras | Restaurations exactes | Résidus critiques / exports évalués | Pic mémoire processus (octets) |",
             "|---|---:|---:|---:|"]
    for arm, row in result["summary"].items():
        critical = row["coverage"]["critical"]
        lines.append(f"| {arm} | {row['exact']} | {critical['residual']} / {critical['exported']} | {row['peak_rss_bytes']} |")
    lines.extend(["", "Un export bloqué n’est pas une protection mesurée. Les pistes C ne sont jamais des masques."])
    (out / "report.md").write_text("\n".join(lines)+"\n", encoding="utf-8")
    require(not result["changed_B_C"] and all(not row["status"].get("error") and not row["restoration_errors"] for row in result["summary"].values()), "failed processing, restoration, or B/C read-only invariant; see report")
    require(result["summary"]["C"]["advice"]["augmentation"]["counts"].get("examined_windows", 0), "C did not successfully examine any source windows")


def hosted():
    require(sys.platform == "win32" and os.environ.get("GITHUB_REPOSITORY") == REPO and os.environ.get("GITHUB_REF") == BRANCH,
            "reserved for the isolated native Windows job")
    plan = read(ROOT / "tools/m8/windows-abc-plan.json")
    require(plan["campaign"] in MODES, "explicit supported campaign required")
    root = Path(os.environ["RUNNER_TEMP"])
    out = root / "m8-abc-reports"
    out.mkdir()
    proof = verify_native(plan["candidate_sha"], plan["windows_run_id"])
    write(out / "windows-gate.json", proof)
    paths = assets(root / "m8-abc-models")
    pins = dict(paths[3], campaign=plan["campaign"], image=os.environ.get("ImageOS"), image_version=os.environ.get("ImageVersion"),
                logical_cpu=os.cpu_count(), cpu=os.environ.get("PROCESSOR_IDENTIFIER"), rustc=checked(["rustc", "-V"], capture=True).strip())
    write(out / "provenance.json", pins)
    with tempfile.TemporaryDirectory(prefix="m8-abc-trees-") as tmp:
        trees = [Path(tmp) / name for name in ("baseline", "candidate")]
        added = []
        try:
            for tree, revision in zip(trees, (A, proof["candidate"])):
                git("worktree", "add", "--detach", str(tree), revision)
                added.append(tree)
                require(checked(["git", "rev-parse", "HEAD"], tree, capture=True).strip() == revision, "wrong engine checkout")
                shutil.copytree(ROOT / EXAMPLE, tree / EXAMPLE)
            dev = prepare("development")
            dev["cases"] = dev["cases"][:2]
            target = root / "m8-abc-target"
            measure(dev, trees, target, out / "development-smoke", proof, paths[:3], pins)
            if plan["campaign"] != "development-smoke":
                partition = "validation" if plan["campaign"] == "validation-after-smoke" else "qualification"
                measure(prepare(partition, authorized=partition == "qualification"), trees, target, out / partition, proof, paths[:3], pins)
        finally:
            for tree in reversed(added):
                git("worktree", "remove", "--force", str(tree))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="command", required=True)
    prep = subs.add_parser("prepare")
    prep.add_argument("--partition", choices=SOURCE, default="development")
    prep.add_argument("--out", type=Path, required=True)
    subs.add_parser("hosted")
    args = parser.parse_args()
    if args.command == "prepare":
        write(args.out, prepare(args.partition))
    else:
        hosted()


if __name__ == "__main__":
    main()
