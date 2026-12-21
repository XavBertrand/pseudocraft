//! CP4 local-only worksheet and adjudicated A/B replay. Never sends private evidence.
#[cfg(all(feature = "lexical-temporal-hybrid", feature = "nemo-replay", feature = "identity-diagnostics"))]
mod cp4_transitions;

#[cfg(all(feature = "lexical-review-cp4-v2", feature = "nemo-replay"))]
mod local {
    use anonym_core::{
        nemo_replay::{
            ProductPhase,
            c11_archive::{replay_c11_before_s2, replay_c11_lexical_before_s2},
        },
        txt::{
            ByteSpan, DetectionReport, ReplacementSpan, ReviewDecision, ReviewPlan, TxtError,
            TxtSession,
            lexical_components::{
                ComponentClass, LexicalKind, inspect_revision, inspect_standard_review,
                prepare_export_with_protections,
            },
        },
    };
    use serde::Deserialize;
    use serde_json::{Value, json};
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path};

    type Failure = &'static str;

    fn read(path: &Path, limit: u64) -> Result<Vec<u8>, Failure> {
        use std::io::Read;
        let file = fs::File::open(path).map_err(|_| "input unreadable")?;
        if !file.metadata().map_err(|_| "invalid input")?.is_file() {
            return Err("input is not a regular file");
        }
        let mut bytes = Vec::new();
        file.take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "input unreadable")?;
        if bytes.len() as u64 > limit {
            return Err("input too large");
        }
        Ok(bytes)
    }

    fn sha(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn sealed(source: &[u8], reference: &Path) -> Result<Vec<u8>, Failure> {
        let reference = reference.join("acquisition");
        let bytes = read(&reference.join("capture.json"), 64 << 20)?;
        let seal: Value =
            serde_json::from_slice(&read(&reference.join("capture.provenance.json"), 16384)?)
                .map_err(|_| "invalid seal")?;
        let marker: Value =
            serde_json::from_slice(&read(&reference.join(".c11-capture.started"), 16384)?)
                .map_err(|_| "invalid marker")?;
        let hex = |field: &str, len| {
            seal[field].as_str().is_some_and(|s| {
                s.len() == len && s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            })
        };
        if seal["schema"] != 1
            || marker["schema"] != 1
            || seal["c11_profile"] != "c11_experimental_s2_cpu_fp32"
            || seal["source_sha256"] != sha(source)
            || seal["capture_sha256"] != sha(&bytes)
            || seal["capture_bytes"] != bytes.len()
            || seal["labels_sha256"] != sha(include_bytes!("../src/nemo_s2_labels.json"))
            || !hex("capture_build_sha", 40)
            || !hex("capture_executable_sha256", 64)
            || !hex("model_manifest_sha256", 64)
            || !hex("ort_sha256", 64)
            || [
                "capture_build_sha",
                "source_sha256",
                "model_manifest_sha256",
                "ort_sha256",
            ]
            .iter()
            .any(|k| seal[k] != marker[k])
        {
            return Err("seal does not bind source, capture, configuration and one-shot marker");
        }
        Ok(bytes)
    }

    fn text(bytes: &[u8]) -> Result<&str, Failure> {
        std::str::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
            .map_err(|_| "source is not UTF-8")
    }

    fn context(text: &str, span: ByteSpan) -> Result<Value, Failure> {
        let value = text
            .get(span.start..span.end)
            .filter(|s| !s.is_empty())
            .ok_or("invalid review span")?;
        let mut before = span.start.saturating_sub(100);
        let mut after = span.end.saturating_add(100).min(text.len());
        while !text.is_char_boundary(before) {
            before += 1;
        }
        while !text.is_char_boundary(after) {
            after -= 1;
        }
        Ok(
            json!({"span":span,"before":&text[before..span.start],"selection":value,
            "after":&text[span.end..after]}),
        )
    }

    fn standard_rows(
        body: &str,
        report: &DetectionReport,
        review: &ReviewPlan,
    ) -> Result<Vec<Value>, Failure> {
        if review.pending.len() != report.identifier_reviews().len() {
            return Err("review rows and plan disagree");
        }
        report.identifier_reviews().iter().zip(&review.pending).enumerate()
            .map(|(index, (row, pending))| Ok(json!({
                "index":index,"category":row.category(), "reason":pending.reason,
                "context":context(body,row.span())?,
                "capabilities": {
                    "mask_ambiguous_person": serde_json::to_value(pending).map_err(|_| "review not serializable")?["canMaskAmbiguousPerson"],
                    "exclude_false_positive": serde_json::to_value(pending).map_err(|_| "review not serializable")?["canExcludeAsFalsePositive"],
                },
                "candidates":pending.candidates.iter().enumerate().map(|(index,c)| json!({"index":index,"id":c.id,
                    "original":c.original,"compatible":c.compatible,"individual_only":c.individual_only})).collect::<Vec<_>>(),
                "decision":null
            }))).collect()
    }

    fn nonnominal_audit(
        report: &DetectionReport,
        review: &ReviewPlan,
        body: &str,
    ) -> Result<Value, Failure> {
        use std::collections::BTreeMap;
        #[derive(Default)]
        struct Bucket<'a> {
            rows: usize,
            candidate_rows: usize,
            allow_false_positive: usize,
            allow_reclassify: usize,
            category_requires_protection: usize,
            repeated: BTreeMap<&'a str, usize>,
        }
        let rows = report.identifier_reviews();
        if rows.len() != review.pending.len() {
            return Err("review rows and plan disagree");
        }
        let mut counts = BTreeMap::<(String, String), Bucket<'_>>::new();
        for (row, pending) in rows.iter().zip(&review.pending) {
            if row.category() == anonym_core::txt::Category::Person {
                continue;
            }
            let category = serde_json::to_value(row.category()).map_err(|_| "invalid category")?;
            let reason = serde_json::to_value(pending.reason).map_err(|_| "invalid reason")?;
            let features =
                serde_json::to_value(pending).map_err(|_| "invalid review capabilities")?;
            let span = row.span();
            let spelling = body
                .get(span.start..span.end)
                .filter(|s| !s.is_empty())
                .ok_or("invalid review span")?;
            let count = counts
                .entry((
                    category.as_str().ok_or("invalid category")?.to_owned(),
                    reason.as_str().ok_or("invalid reason")?.to_owned(),
                ))
                .or_default();
            count.rows += 1;
            count.category_requires_protection += usize::from(row.category().requires_masking());
            count.candidate_rows += usize::from(pending.candidates.iter().any(|c| c.compatible));
            count.allow_false_positive +=
                usize::from(features["canExcludeAsFalsePositive"] == true);
            count.allow_reclassify += usize::from(features["canReclassifyIdentity"] == true);
            *count.repeated.entry(spelling).or_default() += 1;
        }
        let total = counts.values().map(|b| b.rows).sum::<usize>();
        let breakdown = counts
            .into_iter()
            .map(|((category, reason), b)| {
                json!({"category":category,"reason":reason,"rows":b.rows,
                "with_compatible_candidate":b.candidate_rows,
                "with_false_positive_action":b.allow_false_positive,
                "with_reclassify_action":b.allow_reclassify,
                "category_requires_protection":b.category_requires_protection,
                "exact_repeat_sets":b.repeated.values().filter(|&&n| n>1).count(),
                "rows_in_exact_repeat_sets":b.repeated.values().filter(|&&n| n>1).sum::<usize>()})
            })
            .collect::<Vec<_>>();
        Ok(json!({"rows":total,"breakdown":breakdown,
            "repetition_measure":"exact_original_surface_within_category_and_reason_not_groupability",
            "rust_validations_unchanged":true}))
    }

    #[derive(Deserialize)]
    struct FrozenRow {
        label: String,
        utf8: [usize; 2],
    }

    #[derive(Deserialize)]
    struct FrozenRows {
        rows: Vec<FrozenRow>,
    }

    fn geometric_relation(review: ByteSpan, observed: ByteSpan) -> Option<&'static str> {
        if review == observed {
            Some("exact")
        } else if observed.start <= review.start && review.end <= observed.end {
            Some("observation_contains_review")
        } else if review.start <= observed.start && observed.end <= review.end {
            Some("review_contains_observation")
        } else if overlap(review, observed) {
            Some("partial_overlap")
        } else {
            None
        }
    }

    fn disposition_code(disposition: &impl serde::Serialize) -> Result<String, Failure> {
        let value =
            serde_json::to_value(disposition).map_err(|_| "invalid projection disposition")?;
        value
            .as_str()
            .map(str::to_owned)
            .or_else(|| value.as_object()?.keys().next().cloned())
            .ok_or("invalid projection disposition")
    }

    fn nonnominal_provenance(
        standard: &DetectionReport,
        projected: &DetectionReport,
        frozen: &FrozenRows,
        body: &str,
    ) -> Result<Value, Failure> {
        use anonym_core::txt::Category;
        use std::collections::{BTreeMap, BTreeSet};

        type RawKey<'a> = (&'a str, &'static str);
        type ProjectedKey<'a> = (&'a str, &'a str, String, String, ValueCode, &'static str);
        type ValueCode = Option<String>;
        let mut rust_sources = BTreeMap::<(String, String), usize>::new();
        let mut raw = BTreeMap::<(String, RawKey), usize>::new();
        let mut links = BTreeMap::<(String, ProjectedKey), usize>::new();
        let mut no_raw_overlap = 0;
        let mut no_projection_overlap = 0;
        let mut dispositions = BTreeMap::<(&str, String, ValueCode), usize>::new();
        let mut modeled = Vec::new();
        for obs in projected.nemo_product_observations() {
            let code = disposition_code(&obs.disposition)?;
            let meaning = serde_json::to_value(obs.semantic_meaning(body))
                .map_err(|_| "invalid local semantic evidence")?;
            let meaning = meaning.as_str().map(str::to_owned);
            if obs.mapped_category != Some(Category::Person) {
                *dispositions
                    .entry((obs.raw.label.as_str(), code.clone(), meaning.clone()))
                    .or_default() += 1;
            }
            modeled.push((obs, code, meaning));
        }
        for row in standard
            .identifier_reviews()
            .iter()
            .filter(|row| row.category() != Category::Person)
        {
            let category =
                serde_json::to_value(row.category()).map_err(|_| "invalid Rust category")?;
            let category = category.as_str().ok_or("invalid Rust category")?;
            let source = serde_json::to_value(row.source()).map_err(|_| "invalid Rust source")?;
            let source = source.as_str().ok_or("invalid Rust source")?;
            *rust_sources
                .entry((category.to_owned(), source.to_owned()))
                .or_default() += 1;

            let raw_keys = frozen
                .rows
                .iter()
                .filter_map(|obs| {
                    let relation = geometric_relation(
                        row.span(),
                        ByteSpan {
                            start: obs.utf8[0],
                            end: obs.utf8[1],
                        },
                    )?;
                    Some((obs.label.as_str(), relation))
                })
                .collect::<BTreeSet<_>>();
            no_raw_overlap += usize::from(raw_keys.is_empty());
            for key in raw_keys {
                *raw.entry((category.to_owned(), key)).or_default() += 1;
            }

            let mut projected_keys = BTreeSet::new();
            for (obs, disposition, meaning) in &modeled {
                let Some(relation) = geometric_relation(
                    row.span(),
                    ByteSpan {
                        start: obs.raw.start,
                        end: obs.raw.end,
                    },
                ) else {
                    continue;
                };
                let mapped = serde_json::to_value(obs.mapped_category)
                    .map_err(|_| "invalid mapped category")?;
                projected_keys.insert((
                    obs.raw.label.as_str(),
                    obs.raw.source.as_str(),
                    mapped.as_str().unwrap_or("unmapped").to_owned(),
                    disposition.clone(),
                    meaning.clone(),
                    relation,
                ));
            }
            no_projection_overlap += usize::from(projected_keys.is_empty());
            for key in projected_keys {
                *links.entry((category.to_owned(), key)).or_default() += 1;
            }
        }
        let rust_sources = rust_sources.into_iter().map(|((category,source),rows)| {
            json!({"rust_category":category,"rust_source":source,"review_rows":rows})
        }).collect::<Vec<_>>();
        let raw = raw.into_iter().map(|((category,(label,geometry)),rows)| {
            json!({"rust_category":category,"raw_c11_label":label,"geometry":geometry,"review_rows":rows})
        }).collect::<Vec<_>>();
        let links = links.into_iter().map(|((category,(label,source,mapped,disposition,meaning,geometry)),rows)| {
            json!({"rust_category":category,"projected_label":label,"projection_source":source,
                "mapped_category":mapped,"projection_disposition":disposition,"semantic_evidence":meaning,"geometry":geometry,
                "review_rows":rows})
        }).collect::<Vec<_>>();
        let dispositions = dispositions
            .into_iter()
            .map(|((label, disposition, meaning), observations)| {
                json!({"projected_label":label,"projection_disposition":disposition,
                "semantic_evidence":meaning,"observations":observations})
            })
            .collect::<Vec<_>>();
        Ok(
            json!({"product_observations_excluding_mapped_person_by_disposition":dispositions,
                "nonperson_accepted_rust_ranges":standard.entities.iter().filter(|row| row.category()!=Category::Person).count(),
                "rust_sources":rust_sources,"raw_capture_geometry":raw,"s2_projection_geometry":links,
            "no_raw_overlap":no_raw_overlap,"no_projection_overlap":no_projection_overlap,
            "geometric_matches_are_not_causal":true,"per_rule_id_available":false,
            "semantic_evidence_scope":"source-bound product classifier only, not a human adjudication",
            "semantic_ground_truth":"not_adjudicated"}),
        )
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Oracle {
        schema: u32,
        source_sha256: String,
        capture_sha256: String,
        #[serde(default)]
        must_protect: Vec<ByteSpan>,
        #[serde(default)]
        must_preserve: Vec<ByteSpan>,
    }

    fn overlap(a: ByteSpan, b: ByteSpan) -> bool {
        a.start < b.end && b.start < a.end
    }

    fn covered(span: ByteSpan, actual: &[ReplacementSpan]) -> bool {
        let mut cursor = span.start;
        for edit in actual.iter().filter(|x| overlap(span, x.source)) {
            if edit.source.start > cursor {
                return false;
            }
            cursor = cursor.max(edit.source.end);
        }
        cursor >= span.end
    }

    fn byte_edits_match(input: &str, output: &str, actual: &[ReplacementSpan]) -> bool {
        let (mut source_cursor, mut output_cursor) = (0, 0);
        for edit in actual {
            let Some(source_gap) = input.get(source_cursor..edit.source.start) else {
                return false;
            };
            let Some(output_gap) = output.get(output_cursor..edit.output.start) else {
                return false;
            };
            let Some(original) = input.get(edit.source.start..edit.source.end) else {
                return false;
            };
            let Some(replacement) = output.get(edit.output.start..edit.output.end) else {
                return false;
            };
            if source_gap != output_gap
                || original.is_empty()
                || replacement.is_empty()
                || original == replacement
            {
                return false;
            }
            source_cursor = edit.source.end;
            output_cursor = edit.output.end;
        }
        input.get(source_cursor..) == output.get(output_cursor..)
    }

    struct Acts {
        standard: usize,
        lexical: usize,
        protections: usize,
        remaining_after_confirmations: usize,
    }

    fn outcome(
        session: &mut TxtSession,
        input: &[u8],
        result: Result<DetectionReport, TxtError>,
        oracle: Option<&Oracle>,
        acts: Acts,
    ) -> Value {
        let Acts {
            standard,
            lexical,
            protections,
            remaining_after_confirmations,
        } = acts;
        let total = standard + lexical + protections;
        let staged = match result {
            Ok(report) => report,
            Err(error) => {
                return json!({"status":"review_or_guard_blocked","rust_error":format!("{error:?}"),
                "rust_decisions_applied":null,"standard_choices_supplied":standard,
                "lexical_confirmations_supplied":lexical,"lexical_protections_supplied":protections,"nominal_remaining_after_confirmations":remaining_after_confirmations});
            }
        };
        let (_, guard) = staged.guard_additions();
        let exported = match session.rewrite(input, staged) {
            Ok(out) => out,
            Err(error) => {
                return json!({"status":"rewrite_blocked","rust_error":format!("{error:?}"),
                "rust_decisions_applied":total,"export_guard_additions":guard});
            }
        };
        let restored = TxtSession::from_snapshot(session.snapshot())
            .ok()
            .zip(std::str::from_utf8(&exported.bytes).ok())
            .is_some_and(|(reader, pseudonymized)| {
                reader.restore(pseudonymized).plain_text.as_bytes() == input
            });
        let actual = exported.replacement_spans();
        let exact_edits = text(input)
            .ok()
            .zip(text(&exported.bytes).ok())
            .is_some_and(|(source, output)| byte_edits_match(source, output, actual));
        let coverage = oracle.map(|o| {
            let protected = o
                .must_protect
                .iter()
                .filter(|span| covered(**span, actual))
                .count();
            let preserved = o
                .must_preserve
                .iter()
                .filter(|span| !actual.iter().any(|e| overlap(e.source, **span)))
                .count();
            json!({"must_protect":o.must_protect.len(),"protected":protected,
                "must_preserve":o.must_preserve.len(),"preserved":preserved,
                "passed":exact_edits && protected == o.must_protect.len() && preserved == o.must_preserve.len()})
        });
        json!({"status":"export_in_memory","rust_decisions_applied":total,
            "standard_choices_applied":standard,"lexical_confirmations_applied":lexical,"lexical_protections_applied":protections,
            "export_guard_additions":guard,"replacement_spans":actual.len(),
            "replacement_source_bytes":actual.iter().map(|r|r.source.end-r.source.start).sum::<usize>(),
            "restored_exact_after_snapshot_reopen":restored,"actual_byte_edits_verified":exact_edits,"independent_oracle":coverage,
            "windows_gestures":null})
    }

    fn private_save(path: &Path, sheet: &Value) -> Result<(), Failure> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(path)
            .map_err(|_| "private worksheet exists or cannot be opened")?;
        serde_json::to_writer_pretty(&file, sheet).map_err(|_| "private worksheet write failed")
    }

    fn standard_choices(rows: &[Value]) -> Result<(usize, Vec<ReviewDecision>), Failure> {
        let mut answers = Vec::new();
        let mut missing = 0;
        for row in rows {
            if row["decision"].is_null() {
                missing += 1;
                continue;
            }
            let decision: ReviewDecision = serde_json::from_value(row["decision"].clone())
                .map_err(|_| "invalid Rust decision in worksheet")?;
            if matches!(decision, ReviewDecision::Automatic) {
                return Err("worksheet accepts explicit decisions only, never automatic");
            }
            answers.push(decision);
        }
        Ok((missing, answers))
    }

    #[cfg(feature = "lexical-temporal-hybrid")]
    fn compare_hybrid(input: &[u8], capture: &[u8]) -> Result<Value, Failure> {
        use anonym_core::{
            nemo_replay::c11_archive::replay_c11_hybrid_before_s2,
            txt::{Category, NemoDisposition},
        };
        use std::collections::{BTreeMap, BTreeSet};
        let session = TxtSession::with_seed([42;32]);
        let before = replay_c11_lexical_before_s2(input, capture, &session, &[])
            .map_err(|_| "v5 replay error")?;
        let after = replay_c11_hybrid_before_s2(input, capture, &session, &[])
            .map_err(|_| "hybrid replay error")?;
        let counts = |raw: &DetectionReport| -> Result<Value, Failure> {
            let (plan, _) = inspect_revision(input,raw).map_err(|_| "invalid nominal plan")?;
            let (staged, _) = inspect_standard_review(&session,input,raw)
                .map_err(|_| "invalid standard plan")?;
            let nominal = plan.review_scopes.len()
                + staged.identifier_reviews().iter().filter(|r| r.category()==Category::Person).count();
            let nonnominal = staged.identifier_reviews().iter().filter(|r| r.category()!=Category::Person).count();
            let accepted = staged.entities.iter().filter(|r| r.category()!=Category::Person).count();
            Ok(json!({
                "composants_uniques":plan.keys.len(),
                "occurrences_nominales_planifiees":plan.occurrences.len(),
                "substitutions_automatiques_standard_preparees":accepted,
                "decisions_nominales":nominal,
                "decisions_non_nominales":nonnominal,
                "decisions_obligatoires_total":nominal+nonnominal,
            }))
        };
        let old_reviews: BTreeSet<_> = before.identifier_reviews().iter()
            .filter(|r|r.category()!=Category::Person).map(|r|r.span()).collect();
        let new_reviews: BTreeSet<_> = after.identifier_reviews().iter()
            .filter(|r|r.category()!=Category::Person).map(|r|r.span()).collect();
        let mut removed_by_query = BTreeMap::<&str,usize>::new();
        let mut certified = BTreeSet::new();
        for r in after.nemo_product_observations().iter().filter(|r|r.disposition==NemoDisposition::PreservedHybridTemporal) {
            let span = ByteSpan{ start:r.raw.start, end:r.raw.end };
            certified.insert(span);
            if old_reviews.contains(&span) && !new_reviews.contains(&span) {
                *removed_by_query.entry(r.raw.label.as_str()).or_default() += 1;
            }
        }
        let old_independent: BTreeSet<_> = before.entities.iter()
            .filter(|r|r.category().requires_masking()).map(|r|r.span()).collect();
        let new_protection = after.entities.iter().chain(after.identifier_reviews().iter())
            .filter(|r|r.category().requires_masking()).map(|r|r.span()).collect::<BTreeSet<_>>();
        let outside_temporal_not_exact_after = old_independent.difference(&new_protection)
            .filter(|r|!certified.contains(r)).count();
        let unexpected_removed = old_reviews.difference(&new_reviews).filter(|r|!certified.contains(r)).count();
        Ok(json!({
            "schema":1,"inferences":0,
            "v5":counts(&before)?,"hybride":counts(&after)?,
            "temporales_certifiees":certified.len(),
            "decisions_temporelles_supprimees":removed_by_query.values().sum::<usize>(),
            "decisions_temporelles_supprimees_par_requete":removed_by_query,
            "revues_non_nominales_supprimees_sans_certificat_exact":unexpected_removed,
            "protections_obligatoires_initialement_automatiques_sans_plage_exacte_hors_certificats_temporels":outside_temporal_not_exact_after,
            "export":null,"restauration":null,
            "note":"Plan et comparaison géométrique uniquement : export et restauration nécessitent les décisions réelles et un oracle local."
        }))
    }

    pub fn run() -> Result<(), Failure> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        #[cfg(all(feature = "lexical-temporal-hybrid", feature = "identity-diagnostics"))]
        if args.first().is_some_and(|s|s=="transitions-hybrid") && args.len()==3 {
            let input=read(Path::new(&args[1]),16<<20)?;
            let capture=sealed(&input,Path::new(&args[2]))?;
            println!("{}",super::cp4_transitions::run(&input,&capture)?);
            return Ok(());
        }
        #[cfg(feature = "lexical-temporal-hybrid")]
        if args.first().is_some_and(|s|s=="compare-hybrid") && args.len()==3 {
            let input=read(Path::new(&args[1]),16<<20)?;
            let capture=sealed(&input,Path::new(&args[2]))?;
            println!("{}",compare_hybrid(&input,&capture)?);
            return Ok(());
        }
        let hybrid = cfg!(feature="lexical-temporal-hybrid")
            && args.first().is_some_and(|s| s=="worksheet-hybrid" || s=="run-hybrid");
        let audit = args.first().is_some_and(|s| s == "audit");
        let generate = args.first().is_some_and(|s| s == "worksheet" || s == "worksheet-hybrid" && hybrid);
        let replay = args.first().is_some_and(|s| s == "run" || s == "run-hybrid" && hybrid);
        if !(audit && args.len() == 3
            || generate && args.len() == 4
            || replay && (4..=5).contains(&args.len()))
        {
            return Err(
                "usage: audit TXT REFERENCE | worksheet TXT REFERENCE NEW_WORKSHEET.json | run TXT REFERENCE ADJUDICATED.json [ORACLE.json]",
            );
        }
        let input = read(Path::new(&args[1]), 16 << 20)?;
        let capture = sealed(&input, Path::new(&args[2]))?;
        let body = text(&input)?;
        let mut a_session = TxtSession::with_seed([42; 32]);
        let mut b_session = TxtSession::with_seed([42; 32]);
        let ProductPhase::Ready {
            report: a,
            review: a_review,
        } = replay_c11_before_s2(&input, &capture, &a_session, &[])
            .map_err(|_| "A replay error")?
        else {
            return Err("A blocked before review");
        };
        let b = {
            #[cfg(feature = "lexical-temporal-hybrid")]
            if hybrid {
                anonym_core::nemo_replay::c11_archive::replay_c11_hybrid_before_s2(&input,&capture,&b_session,&[])
            } else {
                replay_c11_lexical_before_s2(&input,&capture,&b_session,&[])
            }
            #[cfg(not(feature = "lexical-temporal-hybrid"))]
            replay_c11_lexical_before_s2(&input,&capture,&b_session,&[])
        }.map_err(|_| "B blocked before review")?;
        let (p, revision) = inspect_revision(&input, &b).map_err(|_| "B plan error")?;
        let (b_ordinary, b_review) = inspect_standard_review(&b_session, &input, &b)
            .map_err(|_| "B blocked before standard review")?;
        if audit {
            let frozen: FrozenRows =
                serde_json::from_slice(&capture).map_err(|_| "invalid frozen capture rows")?;
            let mut residual = std::collections::BTreeMap::new();
            for row in &p.residual {
                *residual.entry(row.kind).or_insert(0usize) += 1;
            }
            let kinds = p
                .residual
                .iter()
                .map(|r| (r.span, r.kind))
                .collect::<std::collections::BTreeMap<_, _>>();
            let mut scope_kinds = std::collections::BTreeMap::new();
            for scope in &p.review_scopes {
                let reason = if scope
                    .iter()
                    .any(|span| kinds.get(span) == Some(&LexicalKind::CriticalConflict))
                {
                    "critical_conflict"
                } else if scope
                    .iter()
                    .any(|span| kinds.get(span) == Some(&LexicalKind::ReviewBoundary))
                {
                    "review_boundary"
                } else if !scope.is_empty()
                    && scope
                        .iter()
                        .all(|span| kinds.get(span) == Some(&LexicalKind::ReviewNature))
                {
                    "review_nature"
                } else {
                    "other_or_inconsistent"
                };
                *scope_kinds.entry(reason).or_insert(0usize) += 1;
            }
            println!(
                "{}",
                json!({
                    "schema": 1, "measurement":"CP4_read_only_standard_review",
                    "a_nonnominal":nonnominal_audit(&a,&a_review,body)?,
                    "b_nonnominal":nonnominal_audit(&b_ordinary,&b_review,body)?,
                "a_nonnominal_provenance":nonnominal_provenance(&a,&a,&frozen,body)?,
                "b_nonnominal_provenance":nonnominal_provenance(&b_ordinary,&b,&frozen,body)?,
                    "b_lexical_residual_occurrences_by_kind":residual,
                    "b_lexical_review_scopes":p.review_scopes.len(),
                    "b_lexical_scopes_by_priority_kind":scope_kinds
                })
            );
            return Ok(());
        }
        let kind_by_span = p
            .residual
            .iter()
            .map(|r| (r.span, r.kind))
            .collect::<std::collections::BTreeMap<_, _>>();
        let technical = a
            .entities
            .iter()
            .map(|d| (d.span(), d.category()))
            .collect::<Vec<_>>();
        let lexical = (
            &p.keys
                .iter()
                .map(|k| (&k.key, k.class, k.gender))
                .collect::<Vec<_>>(),
            &p.occurrences
                .iter()
                .map(|r| (r.span, r.key, r.propagated))
                .collect::<Vec<_>>(),
            &p.certified_generic,
            &p.title_repairs.iter().collect::<Vec<_>>(),
        );
        let plan_digest =
            sha(&serde_json::to_vec(&(&technical, &lexical)).map_err(|_| "plan encoding failed")?);
        let mut scopes = Vec::new();
        for (index, group) in p.review_scopes.iter().enumerate() {
            let mut rows = Vec::new();
            for span in group {
                rows.push(json!({"context":context(body,*span)?,"kind":kind_by_span.get(span)}));
            }
            scopes.push(json!({"index":index,"members":rows,"can_nominal_confirm":
                group.iter().all(|span| kind_by_span.get(span)==Some(&LexicalKind::ReviewNature)),
                "can_request_protection":group.iter().all(|span| kind_by_span.get(span)!=Some(&LexicalKind::CriticalConflict)),
                "decision":null}));
        }
        let mut sheet = json!({"schema":1,"private":true,"source_sha256":sha(&input),
            "capture_sha256":sha(&capture),"plan_sha256":plan_digest,
            "instructions":{
                "rows":"Change only decision fields. null means unresolved. For an adjudicated non-identity replacement, use {\"action\":\"substitute\"}; for an identity, where applicable, {\"action\":\"mask\"}, {\"action\":\"separate\"} or {\"action\":\"link\",\"candidate\":0} (candidate index). Confirm preservation only where justified, via {\"action\":\"exclude_false_positive\"} or {\"action\":\"keep\"}. Rust validates all choices and may block export.",
                "scopes":"For a thoroughly validated lexical scope, replace null with \"given\" or \"surname\". Inspect every member; do not confirm a mixed or doubtful scope. Use \"protect\" only when the reviewed range must be protected without assigning a nominal role. Rust rejects unsafe boundaries and conflicting protections."},
            "a_standard": standard_rows(body,&a,&a_review)?,
            "b_standard": standard_rows(body,&b_ordinary,&b_review)?,
            "b_scopes": scopes});
        if hybrid { sheet["policy"] = json!("cp4_explicit_clear_temporal"); }
        sheet["worksheet_sha256"] = json!(sha(
            &serde_json::to_vec(&sheet).map_err(|_| "worksheet encoding failed")?
        ));
        let path = Path::new(&args[3]);
        if generate {
            private_save(path, &sheet)?;
            println!(
                "{}",
                json!({"status":"private_worksheet_written","a_standard":a_review.pending.len(),
                "b_standard":b_review.pending.len(),"b_scopes":p.review_scopes.len()})
            );
            return Ok(());
        }
        let filled: Value = serde_json::from_slice(&read(path, 64 << 20)?)
            .map_err(|_| "invalid adjudicated worksheet JSON")?;
        let mut pinned = filled.clone();
        for list in ["a_standard", "b_standard", "b_scopes"] {
            let rows = pinned[list]
                .as_array_mut()
                .ok_or("missing worksheet section")?;
            for row in rows {
                *row.get_mut("decision").ok_or("missing decision field")? = Value::Null;
            }
        }
        if pinned != sheet {
            return Err("worksheet is stale or a field other than decision was edited");
        }
        let oracle: Option<Oracle> = args
            .get(4)
            .map(|name| -> Result<_, Failure> {
                let oracle: Oracle = serde_json::from_slice(&read(Path::new(name), 16 << 20)?)
                    .map_err(|_| "invalid independent oracle")?;
                if oracle.schema != 1
                    || oracle.source_sha256 != sha(&input)
                    || oracle.capture_sha256 != sha(&capture)
                {
                    return Err("independent oracle belongs to a different source or capture");
                }
                if oracle.must_protect.is_empty() && oracle.must_preserve.is_empty() {
                    return Err("independent oracle declares no expected spans");
                }
                for &s in oracle.must_protect.iter().chain(&oracle.must_preserve) {
                    if body.get(s.start..s.end).is_none_or(str::is_empty) {
                        return Err("invalid oracle span");
                    }
                }
                if oracle
                    .must_protect
                    .iter()
                    .any(|a| oracle.must_preserve.iter().any(|b| overlap(*a, *b)))
                {
                    return Err("independent oracle has contradictory spans");
                }
                Ok(oracle)
            })
            .transpose()?;

        let (a_missing, a_choices) = standard_choices(filled["a_standard"].as_array().unwrap())?;
        let (b_missing, b_choices) = standard_choices(filled["b_standard"].as_array().unwrap())?;
        let mut approvals = Vec::new();
        let mut protections = Vec::new();
        for (index, row) in filled["b_scopes"].as_array().unwrap().iter().enumerate() {
            if row["decision"].is_null() {
                continue;
            }
            if row["decision"] == "protect" {
                if row["can_request_protection"] != true {
                    return Err(
                        "lexical protection cannot dismiss an unresolved critical conflict",
                    );
                }
                protections.push(revision.protect(index));
                continue;
            }
            if row["can_nominal_confirm"] != true {
                return Err(
                    "nominal confirmation cannot dismiss an unresolved boundary or critical conflict",
                );
            }
            let class = match row["decision"].as_str() {
                Some("given") => ComponentClass::Given,
                Some("surname") => ComponentClass::Surname,
                _ => return Err("invalid nominal role in worksheet"),
            };
            approvals.push(revision.confirm(index, class));
        }
        let a_export = if a_missing > 0 {
            json!({"status":"not_adjudicated","unanswered_standard_choices":a_missing,"rust_decisions_applied":null})
        } else {
            let mut known = (*a).clone();
            let prepared = known
                .resolve_export_review(&input, &a_review, &a_choices, &a)
                .map(|_| known);
            outcome(
                &mut a_session,
                &input,
                prepared,
                oracle.as_ref(),
                Acts {
                    standard: a_choices.len(),
                    lexical: 0,
                    protections: 0,
                    remaining_after_confirmations: 0,
                },
            )
        };
        let b_post = anonym_core::txt::lexical_components::with_approvals(&input, &b, &approvals);
        let b_remaining = b_post.as_ref().ok().map(|plan| plan.residual.len());
        let b_remaining_kinds = b_post.as_ref().ok().map(|plan| {
            plan.residual
                .iter()
                .fold(std::collections::BTreeMap::new(), |mut by_kind, row| {
                    *by_kind.entry(row.kind).or_insert(0usize) += 1;
                    by_kind
                })
        });
        let b_occurrences_confirmed = b_post
            .as_ref()
            .ok()
            .map(|after| p.residual.len().saturating_sub(after.residual.len()));
        let b_export = if b_missing > 0 {
            json!({"status":"not_adjudicated","unanswered_standard_choices":b_missing,
                "nominal_remaining_after_confirmations":b_remaining,"rust_decisions_applied":null})
        } else {
            let prepared = prepare_export_with_protections(
                &b_session,
                &input,
                &b,
                &approvals,
                &protections,
                &b_choices,
            );
            outcome(
                &mut b_session,
                &input,
                prepared,
                oracle.as_ref(),
                Acts {
                    standard: b_choices.len(),
                    lexical: approvals.len(),
                    protections: protections.len(),
                    remaining_after_confirmations: b_remaining.unwrap_or(p.residual.len()),
                },
            )
        };
        println!(
            "{}",
            json!({"schema":1,"measurement":"CP4_adjudicated_api_replay_not_UI_gestures",
            "a":{"automatic_rows":a_review.proposed.iter().filter(|x|x.pseudonym.is_some()).count(),
                "initial_standard_rows":a_review.pending.len(),"outcome":a_export},
            "b":{"initial_standard_rows":b_review.pending.len(),"initial_automatic_components":p.occurrences.len(),
                "initial_nominal_scopes":p.review_scopes.len(),"nominal_occurrences_resolved_by_confirmations":b_occurrences_confirmed,
                "nominal_remaining_by_kind":b_remaining_kinds,"outcome":b_export}})
        );
        Ok(())
    }
}

fn main() {
    #[cfg(all(feature = "lexical-review-cp4-v2", feature = "nemo-replay"))]
    if let Err(message) = local::run() {
        eprintln!("{message}");
        std::process::exit(2);
    }
    #[cfg(not(all(feature = "lexical-review-cp4-v2", feature = "nemo-replay")))]
    {
        eprintln!("requires lexical-review-cp4-v2 and nemo-replay");
        std::process::exit(2);
    }
}
