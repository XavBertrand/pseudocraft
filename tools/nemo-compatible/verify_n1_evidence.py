#!/usr/bin/env python3
"""Verify the synthetic N1 evidence without rerunning inference."""
import base64
from collections import Counter
import hashlib
import json
from pathlib import Path
import sys

import n1


def require(ok, message):
    if not ok:
        raise ValueError(message)


def verify(directory):
    manifest = json.loads((directory / "manifest.json").read_bytes())
    proof = manifest["offline_evidence"]
    require(proof["interfaces"] == ["lo"] and proof["loopback_tcp"] is True
            and set(proof["outbound_tcp"]) == {"198.51.100.1", "2001:db8::1"}
            and all(value in {"ENETUNREACH", "EHOSTUNREACH", "EAFNOSUPPORT"}
                    for value in proof["outbound_tcp"].values()), "loopback isolation proof")
    require(manifest["nemo_commit"] == n1.NEMO and manifest["qwen_sha256"] == n1.QWEN
            and manifest["llama_binary_sha256"] == n1.LLAMA_SHA256
            and manifest["fixture_sha256"] == n1.digest(n1.FIXTURE), "unexpected assets or fixture")
    pins = json.loads((Path(n1.__file__).parent / "assets.json").read_bytes())["gliner2"]["files"]
    require(manifest["gliner_files_sha256"] == {key: pair[1] for key, pair in pins.items()}, "GLiNER2 snapshot content mismatch")
    require(manifest["detector_metadata"]["data"][0]["dtype"] == "float32"
            and manifest["detector_metadata"]["data"][0]["device"] == "cpu"
            and manifest["gliner_revision"] == n1.GLINER_REV, "unexpected detector")
    docs = []
    for row in n1.fixture():
        doc = row["id"]
        report_path = directory / f"{doc}.nemo.json"
        result = json.loads(report_path.read_bytes()) if report_path.is_file() else {}
        capture_path = directory / f"{doc}.http.jsonl"
        captures = [json.loads(line) for line in capture_path.read_text(encoding="utf-8").splitlines()] if capture_path.is_file() else []
        completed = (len(result.get("trace", [])) == len(result.get("final_entities", [])) == 1
                     and not result.get("failures"))
        stats = Counter()
        if completed:
            stages = result["trace"][0]
            final = result["final_entities"][0]["final_entities"]["entities"]
            require(stages["text"] == row["text"] and all(
                row["text"][e["start_position"]:e["end_position"]] == e["value"] for e in final
            ), f"{doc}: text or final character offsets differ")
            stats.update(final_entities=len(final), detector_observations=len(stages["_seed_detection_result"]["observations"]),
                         validation_inventories=len(stages["_validation_request_inventories"]),
                         augmentation_attempts=len(stages["_augmentation_attempts"]["attempts"]))
        for i, event in enumerate(captures, 1):
            require(event["document"] == doc and event["attempt_sequence"] == i, f"{doc}: capture gap")
            for key in ("request", "response"):
                raw = base64.b64decode(event[f"{key}_b64"], validate=True)
                require(hashlib.sha256(raw).hexdigest() == event[f"{key}_sha256"], f"{doc}: altered {key}")
            if event["route"] == "detector":
                require(event["status"] == 200 and event["detector_parameters"] == {
                    "threshold": 0.30, "flat_ner": False, "chunk_length": 128, "overlap": 32, "batch_size": 32,
                }, f"{doc}: detector contract mismatch")
                stats["detector_calls"] += 1
            if event["route"] == "qwen":
                stats["qwen_calls"] += 1
                if event["status"] != 200 or event.get("response_envelope_invalid"):
                    stats["qwen_failed_calls"] += 1
                    continue
                if "length" in event.get("finish_reasons", []):
                    stats["qwen_truncated_calls"] += 1
                elif event.get("finish_reasons") != ["stop"]:
                    stats["qwen_unexpected_finish"] += 1
                usage = event["usage"]
                require(usage["prompt_tokens"] == event["prompt_tokens"] and usage["completion_tokens"] <= n1.OUTPUT,
                        f"{doc}: template-tokenizer and runtime usage diverged")
                stats["max_prompt_tokens"] = max(stats["max_prompt_tokens"], usage["prompt_tokens"])
                stats["max_output_tokens"] = max(stats["max_output_tokens"], usage["completion_tokens"])
                request = json.loads(base64.b64decode(event["request_b64"]))
                if request.get("response_format") is not None:
                    stats["qwen_api_schema_calls"] += 1
            require(event["route"] in {"detector", "qwen"}, f"{doc}: unexpected provider")
        if completed:
            require(stats["detector_calls"] > 0 and stats["qwen_calls"] > 1, f"{doc}: incomplete inference route")
        file_hashes = {path.name: n1.digest(path) for path in sorted(directory.glob(f"{doc}.*")) if path.is_file()}
        docs.append(dict(stats, document=doc, files=file_hashes, completed=completed,
                         official_failures=result.get("failures", [])))
    return {"offline": proof, "documents": docs, "source_manifest_sha256": n1.digest(directory / "manifest.json")}


if __name__ == "__main__":
    outcome = verify(Path(sys.argv[1]))
    print(n1.canonical_json(outcome))
    raise SystemExit(int(any(not row["completed"] for row in outcome["documents"])))
