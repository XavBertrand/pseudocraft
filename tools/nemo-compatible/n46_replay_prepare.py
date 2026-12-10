#!/usr/bin/env python3
"""Materialize only the verified synthetic N1 reference and responses for N4–N6."""
import argparse
import base64
import hashlib
from importlib.metadata import version
import json
from pathlib import Path
import tarfile

from n1 import FIXTURE, fixture, verify_checkout

ARCHIVE_SHA256 = "f892332e02a4a1331e15fc6eb26beb713305b946a897c3678f8e1d06a4ede0d5"
DATA_SUMMARY = "Synthetic French legal documents"
STAGES = (
    "_regex_detection_results", "_regex_validation_trace",
    "_validation_request_inventories", "_admission_results", "_admitted_candidates",
    "_augmented_entities", "_augmentation_attempts", "_augmentation_detection_result",
    "_augmentation_admission_results", "_augmented_candidates", "_reconciled_candidates",
    "final_entities",
)


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def read(archive, name):
    member = archive.getmember(name)
    if not member.isfile() or not 0 <= member.size <= 2_000_000:
        raise ValueError(f"Unexpected synthetic archive member: {name}")
    file = archive.extractfile(member)
    if file is None:
        raise ValueError(f"Missing synthetic archive member: {name}")
    return file.read()


def decode(event, field):
    raw = base64.b64decode(event[field + "_b64"], validate=True)
    if sha(raw) != event[field + "_sha256"]:
        raise ValueError(f"Damaged {field} in N1 capture")
    return json.loads(raw)


def prepare(nemo, archive_path):
    lock = verify_checkout(nemo)
    if sha(archive_path.read_bytes()) != ARCHIVE_SHA256:
        raise ValueError("Unexpected N1 archive")
    if version("data-designer-engine") != "1.0.0" or version("json-repair") != "0.64.4":
        raise RuntimeError("Pinned N1 parser runtime required")
    from anonymizer.engine.schemas import AugmentedEntitiesSchema, RawValidationDecisionsSchema
    from data_designer.engine.models.recipes.response_recipes import PydanticResponseRecipe

    recipes = {
        "validation": PydanticResponseRecipe(data_type=RawValidationDecisionsSchema),
        "augmentation": PydanticResponseRecipe(data_type=AugmentedEntitiesSchema),
    }
    suffixes = {kind: recipe.apply_recipe_to_user_prompt("") for kind, recipe in recipes.items()}
    with tarfile.open(archive_path, "r:gz") as archive:
        manifest = json.loads(read(archive, "manifest.json"))
        if manifest["fixture_sha256"] != sha(FIXTURE.read_bytes()) or manifest["nemo_lock_sha256"] != lock:
            raise ValueError("Archive source or reference runtime does not match")
        out = []
        for record in fixture():
            row_id = record["id"]
            original = json.loads(read(archive, row_id + ".nemo.json"))
            if original["failures"] or len(original["trace"]) != 1 or len(original["final_entities"]) != 1:
                raise ValueError(f"N1 original pipeline not complete: {row_id}")
            trace = original["trace"][0]
            if trace["text"] != record["text"] or trace["id"] != row_id:
                raise ValueError("Archive text or ID does not match committed synthetic fixture")
            entries = []
            detector = None
            for line in read(archive, row_id + ".http.jsonl").splitlines():
                capture = json.loads(line)
                if capture["document"] != row_id or capture["status"] != 200:
                    raise ValueError("Unexpected N1 transport state")
                request, response = decode(capture, "request"), decode(capture, "response")
                if capture.get("route") == "detector":
                    if detector is not None:
                        raise ValueError("Unexpected multiple detector calls")
                    detector = request
                    continue
                if capture["attempt_sequence"] == 1:  # Provider health probe, not part of N4/N5.
                    continue
                (message,) = request.pop("messages")
                (part,) = message["content"]
                if message["role"] != "user" or part["type"] != "text":
                    raise ValueError("Unexpected wire message format")
                prompt = part["text"]
                if prompt.startswith("Validate entity tags"):
                    kind = "validation"
                elif prompt.startswith("Task: Find sensitive entities"):
                    kind = "augmentation"
                else:
                    raise ValueError("Unrecognized wire prompt")
                suffix = suffixes[kind]
                if not prompt.endswith(suffix):
                    raise ValueError("Response recipe differs from recorded N1 wire prompt")
                if request != {"model": "pseudocraft-qwen-n1", "temperature": 0.3, "top_p": 0.95, "max_tokens": 2048}:
                    raise ValueError("N1 request parameters differ")
                (choice,) = response["choices"]
                literal = choice["message"]["content"]
                entries.append({
                    "stage": kind,
                    "attempt_sequence": capture["attempt_sequence"],
                    "wire_prompt_sha256": sha(prompt.encode()),
                    "rendered_prompt_sha256": capture["rendered_prompt_sha256"],
                    "finish_reason": choice["finish_reason"],
                    "reply": literal,
                    "parsed": recipes[kind].parse(literal).model_dump(mode="json"),
                })
            if detector is None or [e["stage"] for e in entries] != ["validation", "augmentation", "augmentation"]:
                raise ValueError("Unexpected N1 replay schedule")
            out.append({
                **record, "detector": detector, "llm_responses": entries,
                "seed_detection_result": trace["_seed_detection_result"],
                "tag_notation": trace["_tag_notation"],
                "expected": {key: trace[key] for key in STAGES},
            })
    return {
        "schema": 1, "synthetic": True,
        "n1_archive_sha256": ARCHIVE_SHA256, "data_summary": DATA_SUMMARY,
        "recipe_suffixes": suffixes, "documents": out,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nemo", required=True, type=Path)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    evidence = prepare(args.nemo.resolve(), args.archive)
    with args.out.open("x", encoding="utf-8") as file:
        json.dump(evidence, file, ensure_ascii=False, indent=2)
        file.write("\n")


if __name__ == "__main__":
    main()
