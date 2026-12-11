#!/usr/bin/env python3
"""Independent acceptance witnesses: execute pinned NeMo at injected detector/LLM boundaries."""
import argparse
import asyncio
import hashlib
import json
from pathlib import Path

from n1 import verify_checkout
from n46_replay_prepare import STAGES

DATA_SUMMARY = "Controlled synthetic qualification. Responses below are test inputs, not annotations."


def hash_prompt(prompt):
    return hashlib.sha256(prompt.encode()).hexdigest()


class Scripted:
    def __init__(self, outcomes, stage, tape):
        self.outcomes = iter(outcomes)
        self.stage = stage
        self.tape = tape

    def generate(self, *, prompt, parser, **_):
        try:
            choice = next(self.outcomes)
        except StopIteration:
            raise RuntimeError(f"Unexpected extra call for {self.stage}") from None
        raw = json.dumps(choice, ensure_ascii=False)
        parsed = parser(raw)
        self.tape.append({
            "stage": self.stage,
            "wire_prompt_sha256": hash_prompt(prompt),
            "rendered_prompt_sha256": "",
            "finish_reason": "stop",
            "reply": raw,
            "parsed": parsed.model_dump(mode="json"),
        })
        return parsed, []

    async def agenerate(self, **kwargs):
        return self.generate(**kwargs)

    def verify_complete(self):
        if next(self.outcomes, None) is not None:
            raise RuntimeError(f"Unconsumed scripted response: {self.stage}")


def seed_entities(text, mentions):
    rows = []
    for value, label, score in mentions:
        start = text.index(value)
        rows.append({"text": value, "label": label, "score": score, "start": start, "end": start + len(value)})
    return {"entities": rows}


def build(nemo):
    verify_checkout(nemo)
    from data_designer.engine.models.recipes.response_recipes import PydanticResponseRecipe
    from anonymizer.config.regex import BuiltinRegex
    from anonymizer.engine.constants import (
        COL_TEXT, RECORD_ID_COLUMN, COL_REGEX_DETECTION_RESULTS, COL_RAW_DETECTED,
        COL_VALIDATION_DECISIONS, COL_VALIDATION_INVENTORIES, COL_DETECTED_ENTITIES,
    )
    from anonymizer.engine.detection.admission import find_duplicate_assigned_aliases
    from anonymizer.engine.detection.augmentation import augment_row
    from anonymizer.engine.detection.chunked_validation import _dispatch_chunk_async, prepare_validation_requests
    from anonymizer.engine.detection.backend import load_seed_detection_results
    from anonymizer.engine.detection.custom_columns import (
        parse_detected_entities, admit_validation_decisions, apply_validation_to_seed_entities,
        merge_and_build_candidates, finalize_entities,
    )
    from anonymizer.engine.detection.detection_workflow import (
        _get_validation_prompt, _get_augment_prompt, _materialize_final_entities,
    )
    from anonymizer.engine.detection.entity_label_examples import resolve_entity_label_config
    from anonymizer.engine.detection.postprocess import TagNotation
    from anonymizer.engine.detection.regex_detection import (
        build_regex_detection_results, detect_regex_entities, resolve_regex_constrained_labels, resolve_regex_rules,
    )
    from anonymizer.engine.schemas import (
        EffectiveLabelPolicy, SourceTextRef, AugmentedEntitiesSchema, RawValidationDecisionsSchema,
    )

    recipe_suffixes = {
        kind: PydanticResponseRecipe(data_type=schema).apply_recipe_to_user_prompt("")
        for kind, schema in [("validation", RawValidationDecisionsSchema), ("augmentation", AugmentedEntitiesSchema)]
    }
    specs = [
        {
            "id": "controlled-reclass-ground",
            "text": "🧪 Ici Zoé signe. Ici Zoé signe. Contact : avis@example.test. Atelier Orion reçoit.",
            "mentions": [("Ici Zoé", "organization_name", .82), ("Zoé", "organization_name", .70)],
            "labels": ["first_name", "organization_name", "email"],
            "overrides": {"email": {"validate_matches_with_llm": False, "detect_additional_matches": False}},
            "max_entities": 100, "context": 500, "whole": True,
            "aug": [
                {"entities": [
                    {"value":"Zoé","label":"first_name","context_before":"Ici ","context_after":" signe."},
                    {"value":"Mia","label":"first_name","context_before":"Ici ","context_after":" signe."},
                ]},
                {"entities": [
                    {"value":"Orion","label":"organization_name","context_before":"Atelier ","context_after":" reçoit."},
                ]},
            ],
        },
        {
            "id": "controlled-chunks-fallback",
            "text": "Texte <balise> : Maître Léo Durand signe. " + "Texte neutre. " * 7 + "À la fin, Éva Martin reçoit.",
            "mentions": [
                ("Maître Léo", "first_name", .65), ("Léo", "first_name", .72),
                ("Léo Durand", "organization_name", .85), ("Éva", "first_name", .73), ("Martin", "last_name", .71),
            ],
            "labels": ["first_name", "last_name", "organization_name"],
            "overrides": {},
            "max_entities": 2, "context": 18, "whole": False,
            "aug": [{"entities": []}],
        },
    ]
    outputs = []
    for spec in specs:
        text, id_, labels = spec["text"], spec["id"], spec["labels"]
        policy = EffectiveLabelPolicy.from_labels(allowed_labels=labels, excluded_labels=[])
        rules = [BuiltinRegex(label=label, **overrides) for label, overrides in spec["overrides"].items()]
        constrained = sorted(resolve_regex_constrained_labels(labels=labels, builtin_regexes=True, rules=rules))
        regex_config = resolve_regex_rules(labels=labels, builtin_regexes=True, rules=rules)
        regex_detected = detect_regex_entities(text, rules=regex_config)
        ref = SourceTextRef(record_id=id_, field_id=COL_TEXT)
        row = {
            COL_TEXT: text, RECORD_ID_COLUMN: id_,
            COL_RAW_DETECTED: seed_entities(text, spec["mentions"]),
            COL_REGEX_DETECTION_RESULTS: [
                v.model_dump(mode="json")
                for v in build_regex_detection_results(text=text, source_text_ref=ref, matches=regex_detected)
            ],
            "_regex_validation_trace": [entry.as_dict() for entry in regex_detected.validation_trace],
        }
        row = parse_detected_entities(
            row, detection_result_id="r1", source_instance="gliner-pii-detector",
            regex_constrained_entity_labels=constrained,
        )
        proposal = load_seed_detection_results(row)
        templates = resolve_entity_label_config(entity_labels=labels)
        requests = prepare_validation_requests(
            detection_result=proposal, canonical_text=text, max_entities_per_call=spec["max_entities"],
            excerpt_window_chars=spec["context"], single_chunk_full_text=spec["whole"],
            notation=TagNotation(row["_tag_notation"]),
            prompt_template=_get_validation_prompt(
                data_summary=DATA_SUMMARY, labels=labels, examples_by_label=templates.validator_examples,
                configured_examples=templates.augmenter_examples, excluded_entity_labels=[],
            ), effective_label_policy=policy,
        )
        responses, tape = [], []
        for i, request in enumerate(requests):
            entries = request.inventory.entries
            if id_ == "controlled-reclass-ground":
                assert [e.value for e in entries] == ["Ici Zoé", "Zoé"]
                correct = {"decisions": [
                    {"id": entries[0].alias, "decision": "drop"},
                    {"id": entries[1].alias, "decision": "reclass", "proposed_label": "first_name"},
                ]}
                duplicate = {"decisions": [correct["decisions"][0]] * 2}
                scripted = Scripted([duplicate, correct], "validation", tape)
            elif i == 0:
                assert len(entries) == 3   # the transitive group exceeds the nominal size
                scripted = Scripted([{"decisions": [
                    {"id":entries[0].alias,"decision":"reclass","proposed_label":"  "},
                    {"id":entries[1].alias,"decision":"keep"},
                    {"id":"unknown-id","decision":"drop"},
                ]}], "validation", tape)
            else:
                scripted = Scripted([{"decisions": [{"id":e.alias,"decision":"keep"} for e in entries]}], "validation", tape)
            assigned = tuple(e.alias for e in entries)
            parsed = asyncio.run(_dispatch_chunk_async(
                facades=[("gpt-oss-120b", scripted)], prompt=request.prompt, system_prompt=None,
                chunk_index=i, max_conversation_restarts=0, max_correction_steps=0, assigned_aliases=assigned,
            ))
            scripted.verify_complete()
            assert not find_duplicate_assigned_aliases(decisions=parsed.decisions, assigned_aliases=assigned)
            responses.append({"request_id":request.inventory.request_id,"decisions":parsed.model_dump(mode="json")["decisions"]})

        row[COL_VALIDATION_DECISIONS] = {"responses": responses}
        row[COL_VALIDATION_INVENTORIES] = [r.inventory.model_dump(mode="json") for r in requests]
        row = admit_validation_decisions(row, allowed_entity_labels=labels, regex_constrained_entity_labels=constrained)
        row = apply_validation_to_seed_entities(row)
        model_labels = [label for label in labels if label not in set(constrained)]
        aug = Scripted(spec["aug"], "augmentation", tape)
        row = augment_row(
            row=row, model_alias="gpt-oss-120b", facade=aug, allowed_entity_labels=labels, excluded_entity_labels=[],
            prompt_template=_get_augment_prompt(
                data_summary=DATA_SUMMARY, labels=model_labels, strict_labels=True,
                configured_examples=templates.augmenter_examples, excluded_entity_labels=[],
            ), regex_constrained_entity_labels=constrained,
        )
        aug.verify_complete()
        row = finalize_entities(merge_and_build_candidates(row))
        row["final_entities"] = _materialize_final_entities(row[COL_DETECTED_ENTITIES], allowed_labels=set(labels))
        outputs.append({
            "id":id_, "text":text, "detector":{"labels":model_labels}, "llm_responses":tape,
            "seed_detection_result":row["_seed_detection_result"],"allowed_labels":labels,
            "regex_overrides":spec["overrides"], "max_entities_per_call":spec["max_entities"],
            "excerpt_window_chars":spec["context"], "single_chunk_full_text":spec["whole"], "validator_restarts":0,
            "expected":{key:row[key] for key in STAGES},
        })
    return {"schema":1,"synthetic":True,"data_summary":DATA_SUMMARY,"recipe_suffixes":recipe_suffixes,"documents":outputs}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nemo",required=True,type=Path)
    parser.add_argument("--out",required=True,type=Path)
    args = parser.parse_args()
    evidence = build(args.nemo.resolve())
    with args.out.open("x",encoding="utf-8") as file:
        json.dump(evidence,file,ensure_ascii=False,indent=2)
        file.write("\n")
