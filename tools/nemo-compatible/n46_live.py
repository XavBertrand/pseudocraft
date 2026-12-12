#!/usr/bin/env python3
"""Exercise the native Rust pipeline and exact N1 Qwen in an offline namespace."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess

from n1 import (
    CONTEXT, LOCAL, LLAMA_SHA256, LLM_MODEL, OUTPUT, QWEN, QWEN_SERVER,
    QWEN_SIZE, RESERVE, TIMEOUT, await_ready, configure_env, dump, fixture,
    isolated_network, process,
)

WITNESSES = ("synth-admin", "synth-overlap")


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def run(args):
    evidence = isolated_network()
    args.out.mkdir(mode=0o700)
    configure_env(args.out)
    import onnxruntime as ort

    if args.gguf.stat().st_size != QWEN_SIZE or sha(args.gguf) != QWEN:
        raise ValueError("Unexpected N1 Qwen GGUF")
    if sha(args.llama) != LLAMA_SHA256:
        raise ValueError("Unexpected N1 llama-server executable")
    ab = json.loads((args.graphs / "ab-report.json").read_bytes())
    if not ab.get("qualified_ab_functional") or not ab.get("B_C", {}).get("qualified"):
        raise ValueError("No matching qualified GLiNER2 graphs for this pipeline run")
    for kind in ("encoder", "head"):
        if sha(args.graphs / (kind + ".onnx")) != ab["graphs"][kind]["sha256"]:
            raise ValueError("GLiNER2 graph pin differs")
    if sha(args.tokenizer) != ab["checkpoint"]["assets"]["tokenizer.json"]["sha256"]:
        raise ValueError("GLiNER2 tokenizer pin differs")
    shared = Path(ort.__file__).parent / "capi/libonnxruntime.so.1.24.3"
    if ort.__version__ != "1.24.3" or sha(shared) != ab["B_C"]["ort_shared_library_sha256"]:
        raise ValueError("ONNX Runtime is not the same CPU build as A/B/C")
    if sha(args.rust) != ab["B_C"]["rust_executable_sha256"]:
        raise ValueError("Native command is not the executable qualified by B/C")
    tape = json.loads(args.tape.read_bytes())
    synthetic = {r["id"]: r["text"] for r in fixture()}
    docs = {d["id"]: d for d in tape["documents"]}
    if tape.get("synthetic") is not True or set(docs) != set(synthetic) or any(
        item["text"] != synthetic[key] for key, item in docs.items()
    ):
        raise ValueError("Live harness accepts only the pinned synthetic N1 sources")
    tape["documents"] = [docs[key] for key in WITNESSES]
    dump(args.out / "live-input.json", tape)
    llama = [str(args.llama), "--host", LOCAL, "--port", str(QWEN_SERVER),
             "-m", str(args.gguf), "--alias", LLM_MODEL, "-c", str(CONTEXT),
             "-ngl", "0", "-np", "1", "--jinja", "--seed", "42"]
    with process(llama, args.out / "llama-server.log") as server:
        props = await_ready(server, QWEN_SERVER, "/props")
        meta = {
            "profile": "N1 CPU single-slot", "documents": list(WITNESSES), "network": evidence,
            "tokenizer_sha256": sha(args.tokenizer), "rust_sha256": sha(args.rust),
            "gguf_sha256": QWEN, "llama_sha256": LLAMA_SHA256,
            "ort_sha256": sha(shared),
            "graphs": {kind: ab["graphs"][kind]["sha256"] for kind in ("encoder", "head")},
            "effective_chat_template_sha256": hashlib.sha256(props["chat_template"].encode()).hexdigest(),
            "sampling": {"temperature": 0.3, "top_p": 0.95, "context": CONTEXT,
                         "max_output": OUTPUT, "reserve": RESERVE, "timeout": TIMEOUT,
                         "seed": 42, "top_k": props["default_generation_settings"]["params"]["top_k"],
                         "min_p": props["default_generation_settings"]["params"]["min_p"]},
        }
        dump(args.out / "live-manifest.json", meta)
        subprocess.run([
            str(args.rust), "nemo-live", str(args.out / "live-input.json"),
            str(args.out / "live-result.json"), str(args.tokenizer), str(args.graphs),
            str(shared), str(QWEN_SERVER),
        ], check=True, timeout=3600)
    result = json.loads((args.out / "live-result.json").read_bytes())
    summary = []
    for doc in result["documents"]:
        text = synthetic[doc["id"]]
        final = doc["result"]["final_entities"]["entities"]
        for span in final:
            start, end = span["start_position"], span["end_position"]
            if not (0 <= start < end <= len(text) and text[start:end] == span["value"]):
                raise ValueError("live final entity failed exact source grounding")
        summary.append({
            "id": doc["id"], "raw_detector_observations": len(doc["native_seed_detection_result"]["observations"]),
            "final_entities": len(final), "llm_calls": doc["rust_call_count"],
            "aligned_generation_comparisons": doc["comparison_to_n1_generation"],
            "finish_reasons": [p["completion"]["finish_reason"] for p in doc["result"]["completions"]],
        })
    if len(summary) != len(WITNESSES) or any(s["llm_calls"] == 0 for s in summary):
        raise RuntimeError("live Rust pipeline did not fully complete the selected witnesses")
    dump(args.out / "live-summary.json", {"qualified_live": True, "documents": summary})
    print(json.dumps({"qualified_live": True, "documents": summary}, indent=2, ensure_ascii=False))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("graphs", "tokenizer", "rust", "tape", "llama", "gguf", "out"):
        p.add_argument("--" + name, required=True, type=lambda s: Path(s).resolve())
    run(p.parse_args())
