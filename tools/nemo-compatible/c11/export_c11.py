"""Experimental, locally gated C11 export. Never opens documents, VAL or TEST."""
import argparse
import hashlib
import importlib.metadata
import importlib.util
import json
import math
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

REV = "7b005274e82da37dcf1f5fd9d6a2ef413c6a004c"
PLAN = "33bca90c67da062624bf2e5f2c3ffb3c6e0d7bb7ff07a87e4fa2923c133caeb0"
EXPORTER = "766a513133846f0727a38dc465d9e3c81912bb048a9b74930fd231c0654eee1e"
LABELS = "4da59e2992f11d377fcf3ce92397ebb2a2fcd59e128d722398a3f36b21964192"
KIT = {
    "__init__.py": "34c93494bc1e1a20708d6ecf0de0697a76acf9243fa52ca2a94df38a49541a50",
    "assets.py": "f290c50a26983d380457788a4ab35f78b22061f062ce76c37f081a2067041a94",
    "g25.py": "4779e5ef6f33699515f524acc95a6d99f52070a54e4b5a2fcfb9c97664a320c9",
    "merge25.py": "1914fc2bbe707a925aaadee4a9b7c6af3a7c884552ce1333499b53743230189f",
}
BUCKETS = (64, 128, 256)
BASE8 = "person organization_name email phone_number address date_of_birth iban employee_id".split()
ENCODER_QV = r"encoder\..*\.(?:query|value|query_proj|value_proj|q_proj|v_proj)"
C11_PEFT_SUFFIXES = {"query_proj", "value_proj"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, sort_keys=True) + "\n", encoding="utf-8")


def pin(path, digest, what):
    require(path.is_file() and not path.is_symlink() and sha(path) == digest, what)


def lora_targets(cfg):
    for field, expected in (("peft_type", "LORA"), ("r", 4), ("lora_alpha", 8), ("bias", "none")):
        require(type(cfg.get(field)) is type(expected) and cfg[field] == expected, f"C11 : {field} non conforme")
    require(not cfg.get("modules_to_save"), "C11 : modules_to_save non autorisé")
    modules = cfg.get("target_modules")
    require(isinstance(modules, list) and modules and all(isinstance(m, str) for m in modules)
            and len(set(modules)) == len(modules), "C11 : liste target_modules invalide")
    targets = set(modules)
    require(targets == C11_PEFT_SUFFIXES or all(re.fullmatch(ENCODER_QV, m) for m in targets),
            "C11 : target_modules hors projections Q/V attendues")
    return targets


def validate_lora_keys(targets, keys):
    # PEFT may save only unique suffixes. The actual tensor names still carry
    # the complete module paths and must prove that no head was adapted.
    prefix = "base_model.model."
    by_module = {}
    for key in keys:
        module, separator, side = key.removeprefix(prefix).rpartition(".lora_")
        require(key.startswith(prefix) and separator and side in {"A.weight", "B.weight"}
                and re.fullmatch(ENCODER_QV, module), "C11 : tenseur LoRA hors encodeur Q/V")
        by_module.setdefault(module, set()).add(side)
    require(by_module and all(sides == {"A.weight", "B.weight"} for sides in by_module.values()),
            "C11 : paire de tenseurs LoRA A/B manquante")
    if targets == C11_PEFT_SUFFIXES:
        by_parent = {}
        for module in by_module:
            parent, suffix = module.rsplit(".", 1)
            by_parent.setdefault(parent, set()).add(suffix)
        require(all(suffixes == targets for suffixes in by_parent.values()),
                "C11 : paire de projections query_proj/value_proj manquante ou inattendue")
    else:
        require(set(by_module) == targets, "C11 : cibles PEFT et tenseurs LoRA divergents")


def source_adapter(run):
    plan = run.parent / "plan.json"
    pin(plan, PLAN, "plan C11 non reconnu")
    rows = [r for r in read(plan)["runs"] if r.get("id") == "g25-C11"]
    spec = dict(architecture="g25", rank=4, seed=42, updates=200,
                loss_balance="cell_mean", negative_pool="hard")
    require(len(rows) == 1 and all(rows[0].get(k) == v for k, v in spec.items()),
            "plan C11 incohérent")
    summary, best = read(run / "run-summary.json"), read(run / "best.json")
    step = best.get("step")
    require(summary.get("binding") == {"plan_sha256": PLAN, "run": "g25-C11"}
            and summary.get("updates") == 200 and summary.get("best_restored") is True
            and type(step) is int and step in (25, 50, 100, 200) and step == summary.get("best_update")
            and best.get("score") == summary.get("best") and best.get("metric") == "micro/exact/f1"
            and best.get("adapter") == f"adapter-{step:06}", "signature d’exécution C11/best invalide")
    adapter = run / best["adapter"]
    manifest = run / (adapter.name + ".json")
    require(not adapter.is_symlink() and not manifest.is_symlink(), "lien symbolique C11")
    record = read(manifest)
    needed = {"adapter_model.safetensors", "adapter_config.json"}
    require(record.get("base_revision") == REV and needed <= set(record["files"]) <= needed | {"README.md"}
            and set(p.name for p in adapter.iterdir()) == set(record["files"]), "inventaire local C11 invalide")
    for name, info in record["files"].items():
        pin(adapter / name, info["sha256"], "fichier C11 non conforme")
        require((adapter / name).stat().st_size == info["bytes"], "taille C11 non conforme")
    targets = lora_targets(read(adapter / "adapter_config.json"))
    from safetensors import safe_open
    with safe_open(str(adapter / "adapter_model.safetensors"), framework="pt", device="cpu") as weights:
        validate_lora_keys(targets, weights.keys())
    return adapter, manifest, step


def windows_dest():
    home = subprocess.check_output(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command",
         "[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); "
         "[Environment]::GetFolderPath('UserProfile')"], encoding="utf-8").strip()
    require(bool(home) and "\n" not in home, "profil Windows introuvable")
    home = subprocess.check_output(["wslpath", "-u", home], text=True).strip()
    require(home.startswith("/") and home != "/", "chemin Windows non converti")
    return Path(home) / ".pseudocraft" / "models" / "gliner25-c11" / "v1"


def reference(merged, labels):
    import torch
    from gliner2 import AutoExtractor

    native = AutoExtractor.from_pretrained(str(merged), local_files_only=True,
                                        map_location="cpu", attention_backend="standard").float().eval()
    settings = native.boundary_settings
    require(native.architecture == "boundary" and settings.candidate_pool == "shared",
            "checkpoint boundary/shared requis")
    params = dict(pair_temperature=float(settings.pair_temperature),
                  abstention_threshold=float(settings.abstention_threshold),
                  adaptive_threshold=settings.adaptive_threshold,
                  token_pooling=str(native.processor.token_pooling))
    require(math.isfinite(params["pair_temperature"]) and params["pair_temperature"] > 0
            and 0 <= params["abstention_threshold"] <= 1
            and type(params["adaptive_threshold"]) is bool and params["token_pooling"] == "first",
            "paramètres boundary incompatibles")
    witnesses = [
        ("Courte : Mme Éloane Meral répond à Noé Bertin.", BASE8),
        ("Dossier 🧪 : Éloane Meral présente Noé Meral.\r\nM. Bertin écrit à marie@example.org.", labels),
        ("Noé est né le 2 février 1964. Siège : 8 rue des Tilleuls. "
         + "Une audience publique est prévue demain. " * 12 + "Mme Jeannette Auriol signe.", labels),
        ("Mme Éloane Meral ouvre la réunion. " + "La salle reste ouverte au public. " * 20
         + "M. Noé Bertin répond.", BASE8),
        ("Aucun nom propre dans cette phrase. Il n'y a pas de numéro.", labels),
    ]
    cases = []
    with torch.inference_mode():
        for text, requested in witnesses:
            prepared = native.processor.collate_fn_inference(
                [(text, {"entities": dict.fromkeys(requested, [])})], max_len=None,
                architecture="boundary", error_policy="raise", build_targets=False,
                on_capacity_exceeded="raise")
            require(prepared.input_ids.shape[-1] <= min(512, int(native.encoder.config.max_position_embeddings)),
                    "témoin hors capacité sous-token")
            offsets = [0]
            for ch in text:
                offsets.append(offsets[-1] + len(ch.encode("utf-8")))
            for threshold in (.2, .5):
                out = native.extract_entities(text, requested, threshold=threshold, include_confidence=True,
                                              include_spans=True, max_len=None, overlap_policy="allow")
                rows = {}
                for label, mentions in out["entities"].items():
                    require(label in requested, "catégorie Python inconnue")
                    for mention in mentions:
                        i, j = mention["start"], mention["end"]
                        score = float(mention["confidence"])
                        floor = 0 if params["adaptive_threshold"] else threshold
                        require(type(i) is int and type(j) is int and 0 <= i < j <= len(text)
                                and mention["text"] == text[i:j] and math.isfinite(score) and floor <= score <= 1,
                                "coordonnée ou score Python invalide")
                        k = (offsets[i], offsets[j], label)
                        require(k not in rows, "prédiction Python dupliquée")
                        rows[k] = dict(start=k[0], end=k[1], label=label, score=score)
                cases.append(dict(text=text, labels=requested, threshold=threshold,
                                  expected=[rows[k] for k in sorted(rows)]))
    require(any(r["label"] == "person" for c in cases for r in c["expected"]), "témoins natifs sans personne")
    return dict(schema=1, cases=cases), params


def export(exporter, merged, pack, params):
    import onnx
    from onnx.external_data_helper import _get_all_tensors

    spec = importlib.util.spec_from_file_location("pinned_boundary_export", exporter)
    require(spec is not None and spec.loader is not None, "exporteur C11 invalide")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    mod._both_fp16 = lambda *_a, **_kw: None
    mod.export_boundary(str(merged), pack, BUCKETS)
    for name in ("classifier_fp32.onnx", "classifier_fp32.onnx.data"):
        (pack / name).unlink(missing_ok=True)
    required = {"boundary_manifest.json", "tokenizer.json", "encoder_fp32.onnx", "routed_gather_fp32.onnx",
                *(f"boundary_head_L{b}_fp32.onnx" for b in BUCKETS)}
    names = {p.name for p in pack.iterdir()}
    require(required <= names <= required | {n + ".data" for n in required if n.endswith(".onnx")},
            "sorties ONNX inattendues")
    for name in sorted(required):
        if not name.endswith(".onnx"):
            continue
        graph = onnx.load(pack / name, load_external_data=False)
        for tensor in _get_all_tensors(graph):
            if tensor.external_data:
                loc = [entry.value for entry in tensor.external_data if entry.key == "location"]
                require(loc == [name + ".data"] and loc[0] in names,
                        "dépendance ONNX externe inattendue")
    manifest = read(pack / "boundary_manifest.json")
    require(manifest.get("architecture") == "boundary" and manifest.get("opset") == 18
            and manifest.get("length_buckets") == list(BUCKETS)
            and manifest.get("token_pooling") == "first", "ABI boundary inattendue")
    write(pack / "boundary_manifest.json", {**manifest, **params})
    return {f.name: dict(bytes=f.stat().st_size, sha256=sha(f)) for f in pack.iterdir()}


def main():
    home = Path.home()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--base", type=Path, default=home / "dataset2/artefacts/gliner25")
    p.add_argument("--run", type=Path, default=home / "dataset2/lora-base-screen-v1/g25-C11")
    p.add_argument("--kit", type=Path, default=home / "dataset2/pc-lora-screen")
    for name in ("exporter", "s2-labels", "parity-runner", "ort"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--out", type=Path)
    a = p.parse_args()
    require(importlib.metadata.version("gliner2") == "2.2.0", "utiliser l’environnement WSL GLiNER2.5 épinglé")
    require(all(importlib.util.find_spec(m) for m in ("onnx", "onnxscript")),
            "onnx/onnxscript manquant : environnement d’export incomplet")
    os.environ.update(HF_HUB_OFFLINE="1", TRANSFORMERS_OFFLINE="1", HF_HUB_DISABLE_TELEMETRY="1", DO_NOT_TRACK="1")
    pin(a.exporter, EXPORTER, "exporteur boundary non épinglé")
    source = a.kit / "src"
    for name, digest in KIT.items():
        pin(source / "pseudocraft_ft" / name, digest, "code du kit C11 non conforme")
    adapter, manifest, step = source_adapter(a.run)
    adapter_sha = sha(manifest)
    pin(a.s2_labels, LABELS, "ordre S2 non épinglé")
    labels = read(a.s2_labels)
    require(isinstance(labels, list) and len(labels) == len(set(labels)) == 54 and set(BASE8) <= set(labels),
            "inventaire S2 invalide")
    out = a.out or windows_dest()
    require(not out.exists() and not out.is_symlink(), "pack déjà présent : aucun écrasement")
    out.parent.mkdir(parents=True, exist_ok=True)
    env = {**os.environ, "PYTHONPATH": str(source.resolve()), "PYTHONDONTWRITEBYTECODE": "1"}
    with tempfile.TemporaryDirectory(prefix="c11-local-") as tmp, tempfile.TemporaryDirectory(prefix=".staging-c11-", dir=out.parent) as stage:
        merged, ref, pack = Path(tmp) / "merged", Path(tmp) / "reference.json", Path(stage) / "pack"
        subprocess.run(
            [sys.executable, "-m", "pseudocraft_ft.merge25", "--base", str(a.base.resolve()),
             "--adapter", str(adapter.resolve()), "--manifest", str(manifest.resolve()),
             "--manifest-sha256", adapter_sha, "--out", str(merged)], check=True, env=env)
        cases, params = reference(merged, labels)
        write(ref, cases)
        files = export(a.exporter.resolve(), merged, pack, params)
        subprocess.run([str(a.parity_runner.resolve()), "--pack", str(pack), "--reference", str(ref),
                        "--ort", str(a.ort.resolve())], check=True)
        for name, info in files.items():
            pin(pack / name, info["sha256"], "pack modifié pendant la qualification")
        require({f.name for f in pack.iterdir()} == set(files), "inventaire pack modifié")
        write(pack / "pseudocraft-c11.json", dict(schema=1, model="gliner25-c11", precision="fp32",
              base_revision=REV, adapter_manifest_sha256=adapter_sha, step=step, plan_sha256=PLAN,
              exporter_sha256=EXPORTER, parity={"status": "passed", "reference_sha256": sha(ref)}, files=files))
        require(not out.exists() and not out.is_symlink(), "pack apparu pendant la qualification")
        pack.rename(out)
    print("C11 FP32 : parité sur témoins synthétiques, pack installé :", out)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"Export C11 refusé ({type(exc).__name__}) : {exc}", file=sys.stderr)
        sys.exit(2)
