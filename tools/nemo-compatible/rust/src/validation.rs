// SPDX-FileCopyrightText: Copyright (c) 2025-2026 NVIDIA CORPORATION & AFFILIATES.
// SPDX-License-Identifier: Apache-2.0
//! Port of the NeMo 9fbf713 validation inventory, prompt and admission stages.
use crate::augmentation::decode_structured_message;
use crate::n6::normalize_candidate_label as norm;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Serialize)]
pub struct Prepared {
    pub inventory: Value,
    pub prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindError {
    InvalidResponse(String),
    DuplicateAssignedAliases(Vec<String>),
}
impl std::fmt::Display for BindError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidResponse(s) => write!(out, "invalid validator response: {s}"),
            Self::DuplicateAssignedAliases(a) => {
                write!(out, "duplicate assigned validator aliases: {a:?}")
            }
        }
    }
}
impl std::error::Error for BindError {}

const TEMPLATE: &str = include_str!("n4_validation_prompt.txt");
const SUMMARY_FIRST: &str = "\nThe data summary may describe the dataset and provide sensitivity rules. Follow its explicit sensitivity rules when they conflict with the generic guidance or examples below. For categories or situations it does not address, use the generic guidance below. Do not infer that a value is non-sensitive merely because the data summary does not mention it. An allowed entity label defines what can be detected; it does not mean every instance of that category is sensitive.\n\nKeep or reclassify a candidate only when its value is sensitive in the context shown, applying explicit sensitivity rules from the data summary where provided and otherwise using the generic guidance below. Drop candidates that the data summary explicitly identifies as not sensitive, even when their entity label is correct.\n\n";
static EXAMPLES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("n4_validation_examples.json")).expect("pinned examples JSON")
});
static NOTATIONS: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("n4_validation_notations.json"))
        .expect("pinned notation fragments")
});
static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"<<[A-Za-z0-9_]+>>").expect("fixed placeholder regex"));
static NONPRINT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\p{C}\p{Z}]$").expect("fixed unicode class"));
static RESERVED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^nagroup_g[1-9][0-9]*$").expect("fixed reservation"));

fn replace(template: &str, values: &[(&str, &str)]) -> String {
    PLACEHOLDER
        .replace_all(template, |captures: &regex::Captures<'_>| {
            let marker = captures.get(0).expect("matched placeholder").as_str();
            values
                .iter()
                .find(|(k, _)| *k == marker)
                .map_or_else(|| marker.to_owned(), |(_, v)| (*v).to_owned())
        })
        .into_owned()
}

fn prompt_safe(value: &str) -> String {
    let encoded = json!(value).to_string();
    encoded[1..encoded.len() - 1]
        .replace('{', r"\u007b")
        .replace('}', r"\u007d")
}

fn label_set(labels: &[String]) -> BTreeSet<String> {
    labels
        .iter()
        .map(|s| norm(s))
        .filter(|s| !s.is_empty())
        .collect()
}

fn validation_examples(labels: &[String], excluded: &BTreeSet<String>) -> String {
    let cases = [
        (None, "drop", "", "placeholder not actual name"),
        (Some("first_name"), "keep", "", "real first name"),
        (Some("age"), "keep", "", "age quasi-identifier"),
        (Some("city"), "reclass", "city", "city not country"),
        (None, "drop", "", "part of the city name, not a person"),
        (Some("state"), "keep", "", "state quasi-identifier"),
    ];
    let mut result = Vec::new();
    let mut all_drop = true;
    for (i, (needs, mut choice, mut label, reason)) in cases.into_iter().enumerate() {
        let why = if let Some(needed) =
            needs.filter(|s| !labels.iter().any(|label| label == s) || excluded.contains(*s))
        {
            choice = "drop";
            label = "";
            format!("{needed} is not an allowed label here")
        } else {
            reason.to_owned()
        };
        all_drop &= choice == "drop";
        result.push(format!(
            "{{\"id\": \"c{}\", \"decision\": {}, \"proposed_label\": {}, \"reason\": {}}}",
            i + 1,
            json!(choice),
            json!(label),
            json!(why)
        ));
    }
    let note = if all_drop {
        "\n(None of these labels is allowed here, so every candidate is dropped.)"
    } else {
        ""
    };
    format!("{{\"decisions\": [{}]}}{note}", result.join(", "))
}

/// Equivalent to _get_validation_prompt, with its three static Jinja branches
/// pre-expanded for the chosen notation. Request-specific fields are still markers.
pub fn validation_template(
    data_summary: Option<&str>,
    labels: &[String],
    resolved_examples: Option<&Value>,
    configured_examples: Option<&Value>,
    excluded_labels: &[String],
    notation: &str,
) -> Result<String> {
    check_notation(notation)?;
    let examples = resolved_examples.unwrap_or(&EXAMPLES);
    let excluded = label_set(excluded_labels);
    let label_examples = labels
        .iter()
        .map(|label| {
            let configured = configured_examples.and_then(|m| m.get(label));
            let rendered = if configured.is_some() {
                prompt_safe(label)
            } else {
                label.clone()
            };
            let values = examples
                .get(label)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            let rendered_examples = values
                .map(|v| {
                    if configured
                        .and_then(Value::as_array)
                        .is_some_and(|p| p.iter().any(|s| s.as_str() == Some(v)))
                    {
                        prompt_safe(v)
                    } else {
                        v.to_owned()
                    }
                })
                .collect::<Vec<_>>();
            if rendered_examples.is_empty() {
                format!("- {rendered}")
            } else {
                format!("- {rendered}: {}", rendered_examples.join(", "))
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let summary = data_summary
        .filter(|s| !s.is_empty())
        .map_or_else(String::new, |s| {
            format!("{SUMMARY_FIRST}Data summary: {s}\n")
        });
    let excluded_drop = if excluded.is_empty() {
        String::new()
    } else {
        format!(
            "- Excluded entity types: drop these and close synonyms of them; do not return keep or reclass for: {}\n",
            excluded
                .iter()
                .map(|label| prompt_safe(label))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    let worked = validation_examples(labels, &excluded);
    let get = |i| {
        NOTATIONS
            .get(i)
            .and_then(|v: &Value| v.get(notation))
            .and_then(Value::as_str)
            .expect("pinned notation fragment")
    };
    Ok(replace(
        TEMPLATE,
        &[
            ("<<DATA_SUMMARY>>", &summary),
            ("<<LABEL_EXAMPLES>>", &label_examples),
            ("<<EXCLUDED_DROP>>", &excluded_drop),
            ("<<VALIDATION_EXAMPLE_OUTPUT>>", &worked),
            ("<<NOTATION_BLOCK_1>>", get(0_usize)),
            ("<<NOTATION_BLOCK_2>>", get(1_usize)),
            ("<<NOTATION_BLOCK_3>>", get(2_usize)),
        ],
    ))
}

fn check_notation(s: &str) -> Result<()> {
    if matches!(s, "xml" | "bracket" | "paren" | "sentinel") {
        Ok(())
    } else {
        Err("unknown tag notation".into())
    }
}

pub fn choose_tag_notation(text: &str) -> &'static str {
    let choices = [
        ("xml", ["<", "</"]),
        ("bracket", ["[[", "]]"]),
        ("paren", ["((SENSITIVE:", "))"]),
        ("sentinel", ["<<SENSITIVE:", "<</SENSITIVE:"]),
    ];
    choices
        .into_iter()
        .min_by_key(|(_, markers)| {
            markers
                .iter()
                .map(|s| text.matches(*s).count())
                .sum::<usize>()
        })
        .expect("nonempty notations")
        .0
}

fn tag(out: &mut String, v: &str, l: &str, notation: &str) {
    use std::fmt::Write as _;
    match notation {
        "xml" => write!(out, "<{l}>{v}</{l}>"),
        "bracket" => write!(out, "[[{v}|{l}]]"),
        "paren" => write!(out, "((SENSITIVE:{l}|{v}))"),
        _ => write!(out, "<<SENSITIVE:{l}>>{v}<</SENSITIVE:{l}>>"),
    }
    .expect("String writes cannot fail");
}

fn repr(s: &str) -> String {
    use std::fmt::Write as _;
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::new();
    result.push(quote);
    for c in s.chars() {
        match c {
            x if x == quote || x == '\\' => {
                result.push('\\');
                result.push(x);
            }
            '\n' => result.push_str(r"\n"),
            '\r' => result.push_str(r"\r"),
            '\t' => result.push_str(r"\t"),
            x if x != ' ' && NONPRINT.is_match(x.encode_utf8(&mut [0; 4])) => {
                let v = u32::from(x);
                if v <= 0xff {
                    write!(result, r"\x{v:02x}")
                } else if v <= 0xffff {
                    write!(result, r"\u{v:04x}")
                } else {
                    write!(result, r"\U{v:08x}")
                }
                .expect("String writes cannot fail");
            }
            x => result.push(x),
        }
    }
    result.push(quote);
    result
}

fn str_<'a>(value: &'a Value, k: &str) -> Result<&'a str> {
    value
        .get(k)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing/invalid string field {k}"))
}
fn int(value: &Value, k: &str) -> Result<usize> {
    value
        .get(k)
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("missing/invalid integer field {k}"))
}
fn array<'a>(value: &'a Value, k: &str) -> Result<&'a [Value]> {
    value
        .get(k)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("missing/invalid array {k}"))
}
fn field<'a>(value: &'a Value, k: &str) -> Result<&'a Value> {
    value.get(k).ok_or_else(|| format!("missing field {k}"))
}
fn key(o: &Value) -> Result<(&str, &str)> {
    Ok((str_(o, "detection_result_id")?, str_(o, "observation_id")?))
}
fn orig(o: &Value) -> Result<Value> {
    let (result, observation) = key(o)?;
    Ok(json!({"detection_result_id":result,"observation_id":observation}))
}

struct Span<'a> {
    obs: &'a Value,
    start: usize,
    end: usize,
    label: &'a str,
    normalized: String,
    key: (&'a str, &'a str),
}

fn make_skeleton(entries: &[Value], context_start: usize) -> Result<String> {
    let rows = entries.iter().map(|e| Ok(format!(
        "{{'id': {}, 'conflict_group_id': {}, 'value': {}, 'label': {}, 'start_position': {}, 'end_position': {}, 'decision': None, 'proposed_label': None, 'reason': None}}",
        repr(str_(e,"alias")?),
        e["conflict_group_id"].as_str().map_or_else(||"None".into(), repr),
        repr(str_(e,"value")?),repr(str_(e,"label")?),
        int(e,"start_position")? - context_start,int(e,"end_position")? - context_start,
    ))).collect::<Result<Vec<_>>>()?;
    Ok(format!("{{'decisions': [{}]}}", rows.join(", ")))
}

#[allow(clippy::too_many_arguments)]
pub fn prepare_validation_requests(
    observations: &[Value],
    source_view: &Value,
    canonical_text: &str,
    policy: &Value,
    max_entities: usize,
    excerpt_chars: usize,
    single_full: bool,
    notation: &str,
    template: &str,
) -> Result<Vec<Prepared>> {
    if max_entities == 0 || excerpt_chars == 0 {
        return Err("invalid positive chunk limit".into());
    }
    check_notation(notation)?;
    let offsets: Vec<_> = canonical_text
        .char_indices()
        .map(|(i, _)| i)
        .chain([canonical_text.len()])
        .collect();
    let view_start = int(source_view, "start_position")?;
    let view_end = int(source_view, "end_position")?;
    let source_ref = field(source_view, "source_text_ref")?;
    if view_start > view_end || view_end >= offsets.len() {
        return Err("source view outside canonical text".into());
    }
    let mut spans = Vec::new();
    for obs in observations {
        match str_(obs, "admission_route")? {
            "direct_acceptance" => continue,
            "llm_validation" => (),
            _ => return Err("unknown admission route".into()),
        }
        let start = int(obs, "start_position")?;
        let end = int(obs, "end_position")?;
        if start < view_start
            || end > view_end
            || end <= start
            || field(obs, "source_text_ref")? != source_ref
            || str_(obs, "value")? != &canonical_text[offsets[start]..offsets[end]]
        {
            return Err("observation is not grounded in the canonical source view".into());
        }
        let label = str_(obs, "label")?;
        spans.push(Span {
            obs,
            start,
            end,
            label,
            normalized: norm(label),
            key: key(obs)?,
        });
    }
    spans.sort_by(|a, b| {
        (a.start, a.end, &a.normalized, a.key).cmp(&(b.start, b.end, &b.normalized, b.key))
    });
    let mut groups: Vec<Vec<Span<'_>>> = Vec::new();
    let mut group_end = 0;
    for span in spans {
        if groups.is_empty() || span.start >= group_end {
            groups.push(Vec::new());
            group_end = 0;
        }
        group_end = group_end.max(span.end);
        groups.last_mut().expect("group was initialized").push(span);
    }
    let mut chunks: Vec<Vec<Vec<Span<'_>>>> = Vec::new();
    let mut current: Vec<Vec<Span<'_>>> = Vec::new();
    let mut size = 0;
    for g in groups {
        if !current.is_empty() && g.len() > max_entities.saturating_sub(size) {
            chunks.push(std::mem::take(&mut current));
            size = 0;
        }
        if g.len() > max_entities {
            chunks.push(vec![g]);
        } else {
            size += g.len();
            current.push(g);
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    let full = chunks.len() == 1 && single_full;
    chunks.into_iter().enumerate().map(|(i,chunk)| {
        let first = chunk.first().and_then(|g|g.first()).expect("nonempty chunk").start;
        let last = chunk.iter().flatten().map(|s|s.end).max().expect("nonempty chunk");
        let s=if full {view_start} else {view_start.max(first.saturating_sub(excerpt_chars))};
        let e=if full {view_end} else {view_end.min(last.saturating_add(excerpt_chars))};
        let mut entries=Vec::new();
        let mut cursor=s;
        let mut n=1;
        let mut tagged=String::new();
        for gr in chunk {
            let from=gr[0].start;
            let to=gr.iter().map(|s|s.end).max().expect("nonempty group");
            let group = if gr.len()>1 { let id=format!("g{n}"); n+=1; Some(id) } else { None };
            let marker_label=group.as_ref().map(|id|format!("NAGROUP_{id}"));
            tagged.push_str(&canonical_text[offsets[cursor]..offsets[from]]);
            tag(&mut tagged, &canonical_text[offsets[from]..offsets[to]], marker_label.as_deref().unwrap_or(gr[0].label), notation);
            cursor=to;
            for span in gr {
                entries.push(json!({"alias":format!("c{}",entries.len()+1), "conflict_group_id": group,
                    "observation_ref":orig(span.obs)?, "value":str_(span.obs,"value")?, "label":span.label,
                    "start_position":span.start, "end_position":span.end}));
            }
        }
        tagged.push_str(&canonical_text[offsets[cursor]..offsets[e]]);
        let skeleton=make_skeleton(&entries,s)?;
        Ok(Prepared{
            inventory:json!({"request_id":format!("validation-request-{}",i+1), "source_text_ref":source_ref,
                "context_view":{"source_text_ref":source_ref,"start_position":s,"end_position":e},
                "source_context":&canonical_text[offsets[s]..offsets[e]],"effective_label_policy":policy,"entries":entries}),
            prompt:replace(template,&[("<<TAGGED_TEXT>>",&tagged),("<<VALIDATION_SKELETON>>",&skeleton)]),
        })
    }).collect()
}

fn nullable_string(o: &Value, name: &str) -> Result<Value> {
    match o.get(name) {
        None | Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(s)) => Ok(json!(s)),
        _ => Err(format!("invalid response field {name}")),
    }
}

fn string_default(o: &Value, name: &str, null_default: bool) -> Result<Value> {
    match o.get(name) {
        None => Ok(json!("")),
        Some(Value::Null) if null_default => Ok(json!("")),
        Some(Value::String(s)) => Ok(json!(s)),
        _ => Err(format!("invalid response field {name}")),
    }
}

fn parse_decisions(payload: &Value) -> Result<Vec<Value>> {
    if !payload.is_object() {
        return Err("validator response must be an object".into());
    }
    let raw = if payload.get("decisions").is_some() {
        array(payload, "decisions")?
    } else {
        &[]
    };
    raw.iter().map(|d| {
        if !d.is_object() {return Err("validator decision must be an object".into());}
        let decision=nullable_string(d,"decision")?;
        if decision.as_str().is_some_and(|c| !matches!(c,"keep"|"reclass"|"drop")) {
            return Err("invalid validator decision choice".into());
        }
        Ok(json!({"id":string_default(d,"id",false)?, "decision":decision,
            "proposed_label":string_default(d,"proposed_label",true)?,"reason":nullable_string(d,"reason")?}))
    }).collect()
}

#[cfg(feature = "qualification-diagnostics")]
pub fn qualification_decision_count(raw: &str) -> Option<usize> {
    let payload = decode_structured_message(raw).ok()?;
    Some(parse_decisions(&payload).ok()?.len())
}

fn assigned(inventory: &Value) -> Result<BTreeSet<&str>> {
    let entries = array(inventory, "entries")?;
    let mut keys = BTreeSet::new();
    for entry in entries {
        let id = str_(entry, "alias")?;
        if !keys.insert(id) {
            return Err("duplicate alias in validation inventory".into());
        }
    }
    Ok(keys)
}

fn duplicates<'a>(decisions: &'a [Value], assigned: &BTreeSet<&str>) -> Result<BTreeSet<&'a str>> {
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for decision in decisions {
        let alias = str_(decision, "id")?;
        if assigned.contains(alias) && !seen.insert(alias) {
            repeated.insert(alias);
        }
    }
    Ok(repeated)
}

/// Decode and bind the provider response to the request that authorized it.
/// Unknown aliases remain in the serialized decision set but have no authority.
pub fn bind_validation_response(
    raw: &str,
    inventory: &Value,
) -> std::result::Result<Value, BindError> {
    let invalid = BindError::InvalidResponse;
    let payload = decode_structured_message(raw).map_err(invalid)?;
    let decisions = parse_decisions(&payload).map_err(invalid)?;
    let aliases = assigned(inventory).map_err(invalid)?;
    let repeated = duplicates(&decisions, &aliases).map_err(invalid)?;
    if !repeated.is_empty() {
        return Err(BindError::DuplicateAssignedAliases(
            repeated.into_iter().map(str::to_owned).collect(),
        ));
    }
    Ok(json!({"request_id":str_(inventory,"request_id").map_err(invalid)?, "decisions":decisions}))
}

fn admission(obs: &Value, status: &str, label: Option<&str>, reason: &str) -> Result<Value> {
    Ok(
        json!({"observation_ref":orig(obs)?, "route":str_(obs,"admission_route")?,
        "status":status, "effective_label":label, "reason":reason}),
    )
}

fn admit_validated(obs: &Value, decision: Option<&Value>) -> Result<Value> {
    let original = str_(obs, "label")?;
    match decision
        .and_then(|v| v.get("decision"))
        .and_then(Value::as_str)
    {
        None => admission(
            obs,
            "fallback_protected",
            Some(original),
            "missing_decision_fallback",
        ),
        Some("drop") => admission(obs, "rejected", None, "validator_drop"),
        Some("reclass") => {
            // Python strip() includes the four information separators.
            let label = decision
                .and_then(|d| d["proposed_label"].as_str())
                .unwrap_or_default()
                .trim_matches(|c: char| c.is_whitespace() || matches!(c, '\u{001c}'..='\u{001f}'));
            if label.is_empty() {
                admission(
                    obs,
                    "fallback_protected",
                    Some(original),
                    "unusable_reclass_fallback",
                )
            } else {
                admission(obs, "accepted", Some(label), "validator_reclass")
            }
        }
        Some("keep") => admission(obs, "accepted", Some(original), "validator_keep"),
        _ => Err("unrecognized validator decision choice".into()),
    }
}

fn string_set(v: &Value) -> Result<BTreeSet<String>> {
    let mut output = BTreeSet::new();
    for s in v.as_array().ok_or("label scope must be an array")? {
        output.insert(norm(s.as_str().ok_or("label scope must contain strings")?));
    }
    Ok(output)
}

fn eligible(
    obs: &Value,
    mut result: Value,
    allow: Option<&BTreeSet<String>>,
    deny: &BTreeSet<String>,
) -> Result<Value> {
    if result["status"] == "rejected" {
        return Ok(result);
    }
    let label = norm(str_(&result, "effective_label")?);
    if label.is_empty()
        || RESERVED.is_match(&label)
        || deny.contains(&label)
        || allow.is_some_and(|s| !s.contains(&label))
    {
        admission(obs, "rejected", None, "ineligible_label")
    } else {
        result["effective_label"] = json!(label);
        Ok(result)
    }
}

fn is_regex(o: &Value) -> bool {
    matches!(
        o.get("source_kind").and_then(Value::as_str),
        Some("regex_user" | "regex_builtin")
    )
}

fn span_label(o: &Value, label: &str) -> Result<(usize, usize, String)> {
    Ok((
        int(o, "start_position")?,
        int(o, "end_position")?,
        norm(label),
    ))
}

#[allow(clippy::too_many_arguments)]
pub fn apply_validation_admission(
    observations: &[Value],
    source_view: &Value,
    inventories: &[Value],
    decision_sets: &Value,
    policy: &Value,
    constrained_labels: &[String],
    regex_evidence_candidates: &[Value],
) -> Result<Vec<Value>> {
    let source_ref = field(source_view, "source_text_ref")?;
    let mut by_ref = BTreeMap::new();
    for o in observations {
        if field(o, "source_text_ref")? != source_ref || by_ref.insert(key(o)?, o).is_some() {
            return Err("foreign or duplicate detector observation".into());
        }
    }
    let mut responses = BTreeMap::new();
    for response in array(decision_sets, "responses")? {
        let id = str_(response, "request_id")?;
        if responses.insert(id, response).is_some() {
            return Err("duplicate validator response request ID".into());
        }
    }
    let mut admitted = BTreeMap::new();
    for inventory in inventories {
        if field(inventory, "effective_label_policy")? != policy {
            return Err("inventory label policy mismatch".into());
        }
        let id = str_(inventory, "request_id")?;
        let response = responses
            .remove(id)
            .ok_or("validation responses do not match request inventories")?;
        let decisions = parse_decisions(response)?;
        let assigned = assigned(inventory)?;
        if !duplicates(&decisions, &assigned)?.is_empty() {
            return Err("duplicate assigned validator aliases".into());
        }
        let by_alias = decisions
            .iter()
            .map(|d| Ok((str_(d, "id")?, d)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        for entry in array(inventory, "entries")? {
            let k = key(field(entry, "observation_ref")?)?;
            let obs = by_ref
                .get(&k)
                .ok_or("inventory references unknown observation")?;
            for f in ["value", "label", "start_position", "end_position"] {
                if field(entry, f)? != field(obs, f)? {
                    return Err("inventory entry conflicts with authoritative observation".into());
                }
            }
            if str_(obs, "admission_route")? != "llm_validation" {
                return Err("approval inventory references direct observation".into());
            }
            let admission = admit_validated(obs, by_alias.get(str_(entry, "alias")?).copied())?;
            if admitted.insert(k, admission).is_some() {
                return Err("observation was assigned to multiple requests".into());
            }
        }
    }
    if !responses.is_empty() {
        return Err("validation responses do not match request inventories".into());
    }
    finish_admission(
        observations,
        source_view,
        policy,
        constrained_labels,
        regex_evidence_candidates,
        |obs| match str_(obs, "admission_route")? {
            "direct_acceptance" => admit_direct(obs),
            "llm_validation" => admitted
                .remove(&key(obs)?)
                .ok_or("LLM observation did not receive a validation inventory".into()),
            _ => Err("unknown admission route".into()),
        },
    )
}

fn admit_direct(obs: &Value) -> Result<Value> {
    let reason = if str_(obs, "source_kind")? == "augmenter" {
        "augmenter_output"
    } else {
        "direct_acceptance"
    };
    admission(obs, "accepted", Some(str_(obs, "label")?), reason)
}

pub(crate) fn apply_without_llm(
    observations: &[Value],
    source_view: &Value,
    policy: &Value,
    constrained_labels: &[String],
) -> Result<Vec<Value>> {
    let source_ref = field(source_view, "source_text_ref")?;
    let mut keys = BTreeSet::new();
    for obs in observations {
        if field(obs, "source_text_ref")? != source_ref || !keys.insert(key(obs)?) {
            return Err("foreign or duplicate detector observation".into());
        }
    }
    finish_admission(
        observations,
        source_view,
        policy,
        constrained_labels,
        &[],
        |obs| match str_(obs, "admission_route")? {
            "direct_acceptance" => admit_direct(obs),
            "llm_validation" => admission(
                obs,
                "fallback_protected",
                Some(str_(obs, "label")?),
                "llm_disabled_review",
            ),
            _ => Err("unknown admission route".into()),
        },
    )
}

fn finish_admission<'a>(
    observations: &'a [Value],
    source_view: &Value,
    policy: &Value,
    constrained_labels: &[String],
    regex_evidence_candidates: &[Value],
    mut admit: impl FnMut(&'a Value) -> Result<Value>,
) -> Result<Vec<Value>> {
    let source_ref = field(source_view, "source_text_ref")?;
    let allow = policy
        .get("allowed_labels")
        .filter(|p| !p.is_null())
        .map(string_set)
        .transpose()?;
    let deny = policy
        .get("excluded_labels")
        .map(string_set)
        .transpose()?
        .unwrap_or_default();
    let mut results = Vec::new();
    for obs in observations {
        let decision = admit(obs)?;
        results.push(eligible(obs, decision, allow.as_ref(), &deny)?);
    }
    let constrained = label_set(constrained_labels);
    if constrained.is_empty() {
        return Ok(results);
    }
    let mut evidence = BTreeSet::new();
    for (obs, ad) in observations.iter().zip(&results) {
        if ad["status"] == "accepted" && is_regex(obs) {
            let label = str_(ad, "effective_label")?;
            if norm(str_(obs, "label")?) == norm(label) {
                evidence.insert(span_label(obs, label)?);
            }
        }
    }
    for candidate in regex_evidence_candidates {
        if field(candidate, "source_text_ref")? == source_ref
            && array(candidate, "accepted_origins")?.iter().any(is_regex)
        {
            evidence.insert(span_label(candidate, str_(candidate, "label")?)?);
        }
    }
    for (obs, ad) in observations.iter().zip(&mut results) {
        if ad["status"] == "rejected" {
            continue;
        }
        let label = str_(ad, "effective_label")?;
        let own_regex_fallback = ad["status"] == "fallback_protected"
            && is_regex(obs)
            && norm(label) == norm(str_(obs, "label")?);
        if constrained.contains(&norm(label))
            && !evidence.contains(&span_label(obs, label)?)
            && !own_regex_fallback
        {
            *ad = admission(obs, "rejected", None, "missing_regex_evidence")?;
        }
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> Value {
        json!({"record_id":"r","field_id":"f"})
    }
    fn view(e: usize) -> Value {
        json!({"start_position":0,"end_position":e,"source_text_ref":source()})
    }
    fn obs(
        id: &str,
        (s, e): (usize, usize),
        val: &str,
        label: &str,
        kind: &str,
        route: &str,
    ) -> Value {
        json!({"detection_result_id":"r1","observation_id":id,"start_position":s,"end_position":e,"value":val,
            "label":label,"source_text_ref":source(),"source_kind":kind,"source_instance":"fixture","admission_route":route})
    }
    const L: &str = "llm_validation";
    #[test]
    fn disabled_llm_retains_the_regex_gate_and_marks_fallback_without_keep() {
        let observations = [
            obs(
                "critical",
                (0, 3),
                "abc",
                "email",
                "regex_builtin",
                "direct_acceptance",
            ),
            obs(
                "unverified",
                (4, 7),
                "def",
                "email",
                "initial_detector",
                "llm_validation",
            ),
            obs(
                "name",
                (8, 11),
                "Eve",
                "first_name",
                "initial_detector",
                "llm_validation",
            ),
        ];
        let result = apply_without_llm(
            &observations,
            &view(11),
            &json!({"allowed_labels": ["email","first_name"]}),
            &["email".to_owned()],
        )
        .unwrap();
        assert_eq!(result[0]["status"], "accepted");
        assert_eq!(result[1]["reason"], "missing_regex_evidence");
        assert_eq!(result[2]["status"], "fallback_protected");
        assert_eq!(result[2]["reason"], "llm_disabled_review");
    }

    #[test]
    fn conflict_group_is_not_split_and_view_positions_are_python_chars() {
        let o = vec![
            obs("o3", (3, 4), "z", "last_name", "initial_detector", L),
            obs("o2", (1, 3), "éy", "first_name", "initial_detector", L),
            obs("o1", (0, 2), "🧪é", "city", "initial_detector", L),
        ];
        let policy = json!({"allowed_labels":null,"excluded_labels":[]});
        let p = prepare_validation_requests(
            &o,
            &view(4),
            "🧪éyz",
            &policy,
            1,
            1,
            true,
            "xml",
            "<<TAGGED_TEXT>>\n<<VALIDATION_SKELETON>>",
        )
        .unwrap();
        assert_eq!(p.len(), 2);
        assert!(p[0].prompt.starts_with("<NAGROUP_g1>🧪éy</NAGROUP_g1>z\n"));
        assert!(p[1].prompt.starts_with("y<last_name>z</last_name>\n"));
        assert!(
            p[1].prompt
                .contains("'start_position': 1, 'end_position': 2")
        );
        assert_eq!(p[0].inventory["entries"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn request_binding_is_scoped_and_admission_preserves_regex_fallback() {
        let o = vec![
            obs("a", (0, 1), "a", "token", "initial_detector", L),
            obs("b", (0, 1), "a", "token", "regex_user", L),
            obs("c", (1, 2), "b", "postal", "initial_detector", L),
            obs(
                "d",
                (2, 3),
                "c",
                "postal",
                "regex_builtin",
                "direct_acceptance",
            ),
            obs("e", (3, 4), "d", "first_name", "initial_detector", L),
        ];
        let policy = json!({"allowed_labels":["token","postal","first_name"],"excluded_labels":[]});
        let p = prepare_validation_requests(
            &o,
            &view(4),
            "abcd",
            &policy,
            12,
            1,
            true,
            "xml",
            "<<TAGGED_TEXT>>",
        )
        .unwrap();
        let d=bind_validation_response(r#"{"decisions":[{"id":"c1","decision":"keep"},{"id":"c3","decision":"reclass","proposed_label":"postal"},{"id":"c4","decision":"drop"},{"id":"unknown","decision":"keep"},{"id":"unknown","decision":"drop"}]}"#,&p[0].inventory).unwrap();
        let ad = apply_validation_admission(
            &o,
            &view(4),
            &[p[0].inventory.clone()],
            &json!({"responses":[d]}),
            &policy,
            &["token".into(), "postal".into()],
            &[],
        )
        .unwrap();
        let reasons = ad
            .iter()
            .map(|r| r["reason"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            reasons,
            [
                "missing_regex_evidence",
                "missing_decision_fallback",
                "missing_regex_evidence",
                "direct_acceptance",
                "validator_drop"
            ]
        );
        assert!(matches!(
            bind_validation_response(
                r#"{"decisions":[{"id":"c1"},{"id":"c1"}]}"#,
                &p[0].inventory
            ),
            Err(BindError::DuplicateAssignedAliases(_))
        ));
        assert!(matches!(
            bind_validation_response(
                r#"{"decisions":[{"id":"c1","decision":"reject"}]}"#,
                &p[0].inventory
            ),
            Err(BindError::InvalidResponse(_))
        ));
    }
}
