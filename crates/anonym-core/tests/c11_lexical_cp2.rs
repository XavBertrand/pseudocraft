#![cfg(all(feature = "lexical-components-v1", feature = "nemo-replay"))]

use anonym_core::{
    nemo_replay::{ProductPhase, c11_archive::replay_c11_before_s2},
    txt::{
        TxtError, TxtSession,
        lexical_components::{LexicalKind, LexicalQualification, qualify},
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn prepare(
    text: &str,
    observed: &[(&str, usize, &str, f32)],
) -> Box<anonym_core::txt::DetectionReport> {
    let rows: Vec<_> = observed.iter().map(|(value, nth, label, score)| {
        let start = text.match_indices(value).nth(*nth).unwrap().0;
        let end = start+value.len();
        json!({"label":label,"utf8":[start,end],"chars":[text[..start].chars().count(),text[..end].chars().count()],"score":score})
    }).collect();
    let capture = serde_json::to_vec(&json!({
        "schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows
    }))
    .unwrap();
    let session = TxtSession::with_seed([42; 32]);
    let ProductPhase::Ready { report, review: _ } =
        replay_c11_before_s2(text.as_bytes(), &capture, &session, &[]).unwrap()
    else {
        panic!("no prepared review")
    };
    report
}

fn measure(text: &str, observed: &[(&str, usize, &str, f32)]) -> LexicalQualification {
    let report = prepare(text, observed);
    let mut stale = text.as_bytes().to_vec();
    stale.push(b'.');
    assert!(matches!(
        qualify(&stale, &report),
        Err(TxtError::StaleReport)
    ));
    let plan = qualify(text.as_bytes(), &report).unwrap();
    assert!(
        plan.segments
            .windows(2)
            .all(|p| p[0].span.end <= p[1].span.start)
    );
    plan
}

fn parts(text: &str, plan: &LexicalQualification, kind: LexicalKind) -> Vec<String> {
    plan.segments
        .iter()
        .filter(|row| row.kind == kind)
        .map(|r| text[r.span.start..r.span.end].to_owned())
        .collect()
}

#[test]
fn cp2_n07_n09_titles_and_role_prose_have_no_nominal_component() {
    let text = "Monsieur a signé.\nMadame répond.\nMme. confirme.\nM. indique.\nLes parents sont entendus.\nLe juge des enfants statue.\nLa Mère parle.\n";
    let p = measure(
        text,
        &[
            ("Monsieur", 0, "person", 0.97),
            ("Madame", 0, "person", 0.97),
            ("Mme.", 0, "person", 0.97),
            ("M.", 0, "person", 0.97),
            ("parents", 0, "first_name", 0.97),
            ("juge", 0, "first_name", 0.97),
            ("Mère", 0, "middle_name", 0.97),
        ],
    );
    assert_eq!(
        parts(text, &p, LexicalKind::CivilTitle),
        ["Monsieur", "Madame", "Mme.", "M."]
    );
    assert_eq!(
        parts(text, &p, LexicalKind::Generic),
        ["parents", "juge", "Mère"]
    );
    assert!(parts(text, &p, LexicalKind::ReviewNature).is_empty());
}

#[test]
fn cp2_n08_n10_n12_structural_homographs_and_compounds() {
    let text = "Mme\r\nLucie Le Juge signe.\nLe juge répond.\nNom complet : Éloïse\u{a0}D’Angelo\nNom de famille : Virel-Martin\n";
    let p = measure(
        text,
        &[
            ("Mme\r\nLucie Le Juge", 0, "person", 0.94),
            ("Lucie Le Juge", 0, "full_name", 0.96),
            ("Lucie", 0, "first_name", 0.96),
            ("Le Juge", 0, "last_name", 0.96),
            ("juge", 0, "person", 0.94),
            ("Éloïse\u{a0}D’Angelo", 0, "full_name", 0.96),
            ("Virel-Martin", 0, "last_name", 0.96),
        ],
    );
    assert_eq!(parts(text, &p, LexicalKind::Given), ["Lucie", "Éloïse"]);
    assert_eq!(
        parts(text, &p, LexicalKind::Surname),
        ["Le Juge", "D’Angelo", "Virel-Martin"]
    );
    assert!(
        !parts(text, &p, LexicalKind::Generic)
            .iter()
            .any(|r| r == "Le" || r == "Le Juge")
    );
}

#[test]
fn cp2_n11_n13_n14_unknown_roles_and_literal_spelling() {
    let text = "Mme Rose Ferval reçoit une rose.\nNom de famille : Henry\nNom de famille : Henri\nNom de famille : Lea\nNom de famille : Léa\nNom de famille : Le\u{301}a\n";
    let p = measure(
        text,
        &[
            ("Rose Ferval", 0, "full_name", 0.96),
            ("rose", 0, "person", 0.80),
            ("Henry", 0, "last_name", 0.96),
            ("Henri", 0, "last_name", 0.96),
            ("Lea", 0, "last_name", 0.96),
            ("Léa", 0, "last_name", 0.96),
            ("Le\u{301}a", 0, "last_name", 0.96),
        ],
    );
    assert_eq!(parts(text, &p, LexicalKind::Given), ["Rose"]);
    let surnames = parts(text, &p, LexicalKind::Surname);
    assert_eq!(
        surnames,
        ["Ferval", "Henry", "Henri", "Lea", "Léa", "Le\u{301}a"]
    );
    assert!(
        p.segments
            .iter()
            .all(|s| &text[s.span.start..s.span.end] != "rose"
                || !matches!(s.kind, LexicalKind::Given | LexicalKind::Surname))
    );
}

#[test]
fn cp2_n16_never_certifies_an_independent_identifier_as_generic() {
    let text = "Madame Virel a écrit à contact@example.test.\n";
    let p = measure(
        text,
        &[
            (
                "Madame Virel a écrit à contact@example.test",
                0,
                "person",
                0.95,
            ),
            ("Virel", 0, "last_name", 0.96),
            ("contact@example.test", 0, "email", 0.94),
        ],
    );
    let start = text.find("contact@example.test").unwrap();
    let end = start + "contact@example.test".len();
    assert!(p.segments.iter().all(|row| row.span.end <= start
        || end <= row.span.start
        || matches!(
            row.kind,
            LexicalKind::AlreadyCovered
                | LexicalKind::CriticalConflict
                | LexicalKind::ReviewBoundary
                | LexicalKind::ReviewNature
        )));
}

#[test]
fn cp2_n18_native_outer_and_inner_signals_do_not_erase_unknown_residue() {
    let text = "Mme Virel menaçait Monsieur Salvan.\nMme Virel cumulus Monsieur Salvan.\n";
    let p = measure(
        text,
        &[
            ("Mme Virel menaçait Monsieur Salvan", 0, "person", 0.97),
            ("Mme Virel cumulus Monsieur Salvan", 0, "person", 0.97),
            ("Virel", 0, "last_name", 0.96),
            ("Salvan", 0, "last_name", 0.96),
            ("Virel", 1, "last_name", 0.96),
            ("Salvan", 1, "last_name", 0.96),
        ],
    );
    assert_eq!(
        parts(text, &p, LexicalKind::Surname),
        ["Virel", "Salvan", "Virel", "Salvan"]
    );
    assert!(p.segments.iter().any(|row| {
        text[row.span.start..row.span.end].contains("cumulus")
            && row.kind == LexicalKind::ReviewBoundary
    }));
}

#[test]
fn cp2_n17_non_nominal_false_labels_and_real_ids_do_not_enter_the_nominal_plan() {
    let source = "Pièce n° 14 : relevé administratif.\nCourriel : contact@example.test.\n";
    let p = measure(
        source,
        &[
            ("Pièce n° 14", 0, "government_id", 0.96),
            ("contact@example.test", 0, "email", 0.96),
        ],
    );
    assert!(
        p.segments.iter().all(|row| matches!(
            row.kind,
            LexicalKind::ReviewNature
                | LexicalKind::ReviewBoundary
                | LexicalKind::CriticalConflict
                | LexicalKind::AlreadyCovered
        )),
        "CP2 cannot use new nominal evidence to clear external obligations"
    );
}

#[test]
fn cp2_initial_inspection_is_not_an_authorization_or_a_non_nominal_waiver() {
    let source = "Monsieur Virel signe.\nMonsieur Virel répond.\nContact : contact@example.test.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let rows = ["Virel", "Virel", "contact@example.test"];
    let mut from = 0;
    let native: Vec<_> = rows.into_iter().enumerate().map(|(i,value)| {
        let start=from+source[from..].find(value).unwrap();
        let end=start+value.len();
        from=end;
        json!({"utf8":[start,end],"chars":[source[..start].chars().count(),source[..end].chars().count()],
               "score":0.97,"label":if i==2 {"email"} else {"last_name"}})
    }).collect();
    let capture = serde_json::to_vec(&json!({"schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(source.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":native.len(),"rows":native}))
    .unwrap();
    let ProductPhase::Ready { report, review: _ } =
        replay_c11_before_s2(source.as_bytes(), &capture, &session, &[]).unwrap()
    else {
        panic!("no prepared review")
    };
    let before = serde_json::to_vec(&report).unwrap();
    let inspect = qualify(source.as_bytes(), &report).unwrap();
    assert_eq!(inspect, qualify(source.as_bytes(), &report).unwrap());
    assert_eq!(before, serde_json::to_vec(&report).unwrap());
    assert!(!report.identifier_reviews().is_empty());
    assert!(matches!(
        session.rewrite(source.as_bytes(), *report),
        Err(TxtError::ReviewRequired)
    ));
}

#[test]
fn cp2_ordinary_homographs_remain_local_and_rare_inverted_fields_keep_their_parts() {
    let source = "Paul Parent témoigne. Les parents répondent.\nMme Rose Ferval reçoit une rose.\nNom, prénom : Savéal, Orelian\n";
    let p = measure(
        source,
        &[
            ("Paul Parent", 0, "full_name", 0.96),
            ("parents", 0, "person", 0.96),
            ("Rose Ferval", 0, "full_name", 0.96),
            ("rose", 0, "person", 0.96),
            ("Savéal, Orelian", 0, "full_name", 0.96),
            ("Savéal", 0, "last_name", 0.96),
            ("Orelian", 0, "first_name", 0.96),
        ],
    );
    assert_eq!(
        parts(source, &p, LexicalKind::Given),
        ["Paul", "Rose", "Orelian"]
    );
    assert_eq!(
        parts(source, &p, LexicalKind::Surname),
        ["Parent", "Ferval", "Savéal"]
    );
    assert!(
        p.segments
            .iter()
            .filter(|s| &source[s.span.start..s.span.end] == "rose"
                || &source[s.span.start..s.span.end] == "parents")
            .all(|s| s.kind == LexicalKind::Generic)
    );
}

#[test]
fn cp3_n01_n02_n03_n04_n05_share_lexemes_even_between_distinct_persons_and_roles() {
    use anonym_core::txt::lexical_components::{ComponentClass, ComponentGender, plan};
    let text = concat!(
        "Monsieur Bertrand Henri signe.\n",
        "Mme Henri Virel signe.\n",
        "Monsieur Henri Virel répond.\n",
        "Mme Rose Virel signe.\n",
        "Mme Rose Marval signe.\n",
        "M. Henri signe.\n",
        "La famille Virel a signé.\n"
    );
    let rows = [
        ("Bertrand Henri", 0, "full_name", 0.97),
        ("Henri Virel", 0, "full_name", 0.97),
        ("Henri Virel", 1, "full_name", 0.97),
        ("Rose Virel", 0, "full_name", 0.97),
        ("Rose Marval", 0, "full_name", 0.97),
        ("Henri", 3, "last_name", 0.97),
    ];
    let report = prepare(text, &rows);
    let p = plan(text.as_bytes(), &report).unwrap();
    let henri = p
        .keys
        .iter()
        .position(|k| k.key == "henri")
        .expect("mixed lexical key");
    assert_eq!(p.keys[henri].class, ComponentClass::Mixed);
    assert_eq!(p.keys[henri].gender, ComponentGender::UnprovenOrConflicting);
    assert_eq!(p.occurrences.iter().filter(|o| o.key == henri).count(), 4);
    let rose = p.keys.iter().position(|k| k.key == "rose").unwrap();
    assert_eq!(p.occurrences.iter().filter(|o| o.key == rose).count(), 2);
    let virel = p.keys.iter().position(|k| k.key == "virel").unwrap();
    assert_eq!(p.occurrences.iter().filter(|o| o.key == virel).count(), 4);
    assert!(p.occurrences.iter().any(|o| o.key == virel && o.propagated));
    assert!(p == plan(text.as_bytes(), &report).unwrap());
    let reversed: Vec<_> = rows.into_iter().rev().collect();
    assert!(p == plan(text.as_bytes(), &prepare(text, &reversed)).unwrap());
}

#[test]
fn cp3_n06_n12_n25_retrieves_exact_missed_surnames_without_touching_longer_words() {
    use anonym_core::txt::lexical_components::plan;
    let text = format!(
        "Monsieur Vidal Carval signe.\n{}La famille Carvalette signe.\nMme Carval-Salvan signe.\n",
        "Monsieur Carval répond.\n".repeat(299)
    );
    let report = prepare(&text, &[("Vidal Carval", 0, "full_name", 0.97)]);
    let p = plan(text.as_bytes(), &report).unwrap();
    let carval = p.keys.iter().position(|k| k.key == "carval").unwrap();
    assert_eq!(
        p.occurrences.iter().filter(|o| o.key == carval).count(),
        300
    );
    assert_eq!(
        p.occurrences
            .iter()
            .filter(|o| o.key == carval && o.propagated)
            .count(),
        299
    );
    assert_eq!(p.review_scopes.len(), 0);
}

#[test]
fn cp3_n14_fold_preserves_accent_distinctions_and_exact_spans() {
    use anonym_core::txt::lexical_components::plan;
    let text = "Nom de famille : Le Verdal\nNom de famille : Lea\nNom de famille : Léa\nNom de famille : LE\u{301}A\n";
    let p = plan(
        text.as_bytes(),
        &prepare(
            text,
            &[
                ("Le Verdal", 0, "last_name", 0.96),
                ("Lea", 0, "last_name", 0.96),
                ("Léa", 0, "last_name", 0.96),
                ("LE\u{301}A", 0, "last_name", 0.96),
            ],
        ),
    )
    .unwrap();
    assert!(p.keys.iter().any(|k| k.key == "lea"));
    let accented = p.keys.iter().position(|k| k.key == "léa").unwrap();
    assert_eq!(
        p.occurrences.iter().filter(|o| o.key == accented).count(),
        2
    );
}

#[test]
fn cp3_n18_uncertain_scope_is_one_decision_not_thirty() {
    use anonym_core::txt::lexical_components::plan;
    let text = format!(
        "Monsieur Alexis Valmor signe.\n{}",
        "Nom déclaré : Valmor\n".repeat(30)
    );
    let mut rows = vec![("Alexis Valmor", 0, "full_name", 0.97)];
    rows.extend((1..=30).map(|i| ("Valmor", i, "person", 0.97)));
    let p = plan(text.as_bytes(), &prepare(&text, &rows)).unwrap();
    assert_eq!(p.review_scopes.len(), 1);
    assert_eq!(p.review_scopes[0].len(), 30);
}

#[test]
fn cp3_n19_one_bound_confirmation_can_be_corrected_and_undone() {
    use anonym_core::txt::lexical_components::{ComponentClass, inspect_revision, with_approvals};
    let text = "Nom déclaré : Virel\nNom déclaré : Virel\n";
    let rows = [("Virel", 0, "person", 0.97), ("Virel", 1, "person", 0.97)];
    let report = prepare(text, &rows);
    let (a, ticket) = inspect_revision(text.as_bytes(), &report).unwrap();
    assert_eq!(a.review_scopes.len(), 1);
    let confirmed = ticket.confirm(0, ComponentClass::Surname);
    let b = with_approvals(text.as_bytes(), &report, &[confirmed]).unwrap();
    assert_eq!(b.occurrences.len(), 2);
    assert_eq!(b.keys.len(), 1);
    assert!(matches!(b.keys[0].class, ComponentClass::Surname));
    assert!(b.review_scopes.is_empty());
    let corrected = with_approvals(
        text.as_bytes(),
        &report,
        &[ticket.confirm(0, ComponentClass::Given)],
    )
    .unwrap();
    assert!(matches!(corrected.keys[0].class, ComponentClass::Given));
    let undo = with_approvals(text.as_bytes(), &report, &[]).unwrap();
    assert!(a == undo);
    let stale = format!("{text}\n");
    assert!(matches!(
        with_approvals(stale.as_bytes(), &prepare(&stale, &rows), &[confirmed]),
        Err(TxtError::StaleReport)
    ));
    assert!(matches!(
        with_approvals(text.as_bytes(), &report, &[confirmed, confirmed]),
        Err(TxtError::StaleReport)
    ));
}

fn lexical_inspect(
    session: &TxtSession,
    text: &str,
    observed: &[(&str, usize, &str)],
) -> anonym_core::txt::DetectionReport {
    use anonym_core::nemo_replay::c11_archive::replay_c11_lexical_before_s2;
    let body = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rows: Vec<_> = observed.iter().map(|(value,nth,label)| {
        let start = body.match_indices(value).nth(*nth).unwrap().0;
        let end = start+value.len();
        json!({"label":label,"utf8":[start,end],"chars":[body[..start].chars().count(),body[..end].chars().count()],"score":0.97})
    }).collect();
    let capture = serde_json::to_vec(&json!({"schema":1,"contract":"c11-decoded-pre-s2-exact-v1",
        "source_sha256":format!("{:x}",Sha256::digest(text.as_bytes())),
        "complete":true,"window_count":1,"decoded_unique_rows":rows.len(),"rows":rows}))
    .unwrap();
    replay_c11_lexical_before_s2(text.as_bytes(), &capture, session, &[]).unwrap()
}

#[test]
fn cp4_lexical_export_is_reversible_and_never_uses_an_owner() {
    use anonym_core::txt::lexical_components::prepare_export;
    let text = "\u{feff}Monsieur Armand Varnel signe.\r\nM. Nicolas Varnel répond.\r\nMr Varnel conteste.\r\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let input = text.as_bytes();
    let capture = [
        ("Armand Varnel", 0, "full_name"),
        ("Nicolas Varnel", 0, "full_name"),
        ("Varnel", 2, "last_name"),
    ];
    let report = lexical_inspect(&session, text, &capture);
    assert!(matches!(
        session.rewrite(input, report.clone()),
        Err(TxtError::ReviewRequired)
    ));
    let prepared = prepare_export(&session, input, &report, &[], &[]).unwrap();
    let out = session.rewrite(input, prepared).unwrap();
    let transformed = std::str::from_utf8(&out.bytes).unwrap();
    let rows: Vec<_> = transformed
        .lines()
        .map(|line| line.split_ascii_whitespace().collect::<Vec<_>>())
        .collect();
    assert_eq!(rows[0][2], rows[1][2]);
    assert_eq!(rows[0][2], rows[2][1]);
    assert_ne!(rows[0][1], rows[1][1]);
    assert!(!transformed.contains("Varnel"));
    let snap = session.snapshot();
    let state = serde_json::to_value(&snap).unwrap();
    assert_eq!(state["version"], 7);
    assert_eq!(state["lexical_bases"].as_object().unwrap().len(), 3);
    assert!(state.get("alias_owners").is_none());
    let mut reopened = TxtSession::from_snapshot(snap).unwrap();
    assert_eq!(reopened.restore(transformed).plain_text.as_bytes(), input);
    let reversed = transformed
        .trim_start_matches('\u{feff}')
        .lines()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(
        reopened.restore(&reversed).plain_text,
        text.trim_start_matches('\u{feff}')
            .lines()
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    );
    let updated = lexical_inspect(&reopened, text, &capture);
    let second = prepare_export(&reopened, input, &updated, &[], &[]).unwrap();
    assert_eq!(reopened.rewrite(input, second).unwrap().bytes, out.bytes);
}

#[test]
fn cp4_unapproved_scope_and_critical_review_both_block_direct_export() {
    use anonym_core::txt::{
        ReviewDecision,
        lexical_components::{ComponentClass, inspect_revision, prepare_export},
    };
    let text =
        "Nom déclaré : Virel\nNom déclaré : Virel\nIBAN : FR76 8419 2978 9175 8031 3145 8120\n";
    let input = text.as_bytes();
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Virel", 0, "person"),
            ("Virel", 1, "person"),
            ("FR76 8419 2978 9175 8031 3145 8120", 0, "iban"),
        ],
    );
    let (plan, ticket) = inspect_revision(input, &report).unwrap();
    assert_eq!(plan.review_scopes.len(), 1);
    assert!(matches!(
        prepare_export(&session, input, &report, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    let approval = ticket.confirm(0, ComponentClass::Surname);
    assert!(matches!(
        prepare_export(&session, input, &report, &[approval], &[]),
        Err(TxtError::ReviewRequired)
    ));
    assert!(matches!(
        prepare_export(
            &session,
            input,
            &report,
            &[approval],
            &[ReviewDecision::Keep]
        ),
        Err(TxtError::UnmaskedCritical)
    ));
    let staged = prepare_export(
        &session,
        input,
        &report,
        &[approval],
        &[ReviewDecision::Substitute],
    )
    .unwrap();
    let out = session.rewrite(input, staged).unwrap();
    let redacted = std::str::from_utf8(&out.bytes).unwrap();
    assert!(!redacted.contains("FR76 8419 2978 9175 8031 3145 8120"));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(redacted).plain_text.as_bytes(), input);
}

#[test]
fn cp4_mixed_reuse_and_variant_keys_restore_each_emitted_spelling() {
    use anonym_core::txt::lexical_components::prepare_export;
    let text = concat!(
        "M. Bertrand Henri signe.\n",
        "Mme Henri Virel signe.\n",
        "M. Henri Virel répond.\n",
        "Mme Rose Virel signe.\n",
        "Mme Rose Salvan signe.\n",
        "Nom de famille : Lauran-Martel\n",
        "Nom de famille : Lauran‑Martel\n"
    );
    let observations = [
        ("Bertrand Henri", 0, "full_name"),
        ("Henri Virel", 0, "full_name"),
        ("Henri Virel", 1, "full_name"),
        ("Rose Virel", 0, "full_name"),
        ("Rose Salvan", 0, "full_name"),
        ("Lauran-Martel", 0, "last_name"),
        ("Lauran‑Martel", 0, "last_name"),
    ];
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(&session, text, &observations);
    let output = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let redacted = std::str::from_utf8(&output.bytes).unwrap();
    let words: Vec<_> = redacted
        .lines()
        .map(|line| line.split_ascii_whitespace().collect::<Vec<_>>())
        .collect();
    assert_eq!(words[0][2], words[1][1]);
    assert_eq!(words[1][1], words[2][1]);
    assert_eq!(words[3][1], words[4][1]);
    assert_ne!(words[3][2], words[4][2]);
    assert_ne!(words[5][4], words[6][4]);
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(words[5][4]).plain_text, "Lauran-Martel");
    assert_eq!(reopened.restore(words[6][4]).plain_text, "Lauran‑Martel");
    assert_eq!(reopened.restore(redacted).plain_text, text);
}

#[test]
fn cp4_removing_an_approved_component_or_reusing_a_stale_plan_fails_closed() {
    use anonym_core::txt::lexical_components::prepare_export;
    let source = "M. Armand Virel signe.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(&session, source, &[("Armand Virel", 0, "full_name")]);
    let mut staged = prepare_export(&session, source.as_bytes(), &report, &[], &[]).unwrap();
    staged.entities.remove(0);
    assert!(matches!(
        session.rewrite(source.as_bytes(), staged),
        Err(TxtError::UnmaskedSensitive)
    ));
    let out = session
        .rewrite(
            source.as_bytes(),
            prepare_export(&session, source.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let reader = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reader
            .restore(std::str::from_utf8(&out.bytes).unwrap())
            .plain_text,
        source
    );
    assert!(matches!(
        prepare_export(&session, source.as_bytes(), &report, &[], &[]),
        Err(TxtError::StaleReport)
    ));
}

#[test]
fn cp4_n15_retained_natural_alias_does_not_restore_as_a_name() {
    use anonym_core::txt::lexical_components::prepare_export;
    let initial = "M. Armand Solvaret signe.\n";
    let obs = [("Armand Solvaret", 0, "full_name")];
    let mut baseline = TxtSession::with_seed([42; 32]);
    let first = lexical_inspect(&baseline, initial, &obs);
    let output = baseline
        .rewrite(
            initial.as_bytes(),
            prepare_export(&baseline, initial.as_bytes(), &first, &[], &[]).unwrap(),
        )
        .unwrap();
    let alias = std::str::from_utf8(&output.bytes)
        .unwrap()
        .split_ascii_whitespace()
        .nth(2)
        .unwrap();
    let text = format!("{initial}Le terme « {alias} » est cité littéralement.\n");
    let mut session = TxtSession::with_seed([42; 32]);
    let next = lexical_inspect(&session, &text, &obs);
    let output = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &next, &[], &[]).unwrap(),
        )
        .unwrap();
    let rendered = std::str::from_utf8(&output.bytes).unwrap();
    assert_ne!(rendered.split_ascii_whitespace().nth(2), Some(alias));
    assert!(rendered.contains(&format!("« {alias} »")));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(reopened.restore(alias).plain_text, alias);
    assert_eq!(reopened.restore(rendered).plain_text, text);
}

#[test]
fn cp4_n21_lexical_mode_cannot_open_an_ordinary_inference_or_an_unmarked_draft() {
    use anonym_core::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput};
    struct EmptyPredictions;
    impl InferenceEngine for EmptyPredictions {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            Ok(vec![])
        }
    }
    use anonym_core::txt::ReviewBasis;
    let source = "M. Armand Solvaret signe.\n";
    let session = TxtSession::with_seed([42; 32]);
    let mut legacy = EmptyPredictions;
    assert!(matches!(
        session.detect_c11_lexical(source.as_bytes(), &mut legacy, &[]),
        Err(TxtError::StaleReport)
    ));
    let report = lexical_inspect(&session, source, &[("Armand Solvaret", 0, "full_name")]);
    assert!(matches!(
        ReviewBasis::capture(&report),
        Err(TxtError::StaleReport)
    ));
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_known_key_uses_one_alias_in_typed_untitled_attributions() {
    use anonym_core::txt::lexical_components::{nature_audit, plan, prepare_export};
    let text = concat!(
        "Mme Lucie Valmor signe.\n",
        "Selon Valmor, ce point reste ouvert.\n",
        "Valmor confirme la décision.\n",
        "La famille Valmor répond.\n"
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Lucie Valmor", 0, "full_name"),
            ("Valmor", 1, "last_name"),
            ("Valmor", 2, "last_name"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    let valmor = p
        .keys
        .iter()
        .position(|k| k.key == "valmor")
        .expect("surname slot");
    assert_eq!(p.occurrences.iter().filter(|o| o.key == valmor).count(), 4);
    assert!(p.residual.is_empty());
    let (a, _) = nature_audit(text.as_bytes(), &report).unwrap();
    assert_eq!(a.automated_repetitions_with_exact_c11_nominal, 2);
    assert_eq!(a.automated_repetitions_without_c11_nominal_overlap, 1);
    let result = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&result.bytes).unwrap();
    assert!(!masked.contains("Valmor"));
    let reopened = TxtSession::from_snapshot(session.snapshot()).unwrap();
    assert_eq!(
        reopened.restore(masked).plain_text.as_bytes(),
        text.as_bytes()
    );
}

// Frozen baseline plan contract. Still executed under v2/v3 with its original
// assertions; v4 intentionally accepts compatible uses across distinct frames.
#[cfg(all(feature = "lexical-review-cp4-v2", not(feature = "lexical-review-cp4-v4")))]
#[test]
fn cp4_v2_scope_groups_repetitions_in_the_same_grammatical_frame_only() {
    use anonym_core::txt::lexical_components::{ComponentClass, inspect_revision, with_approvals};
    let text = format!(
        "{}Dalmar indique une réserve.\nDalmar\n",
        "Selon Dalmar, la question est ouverte.\n".repeat(30)
    );
    let observed: Vec<_> = (0..32).map(|i| ("Dalmar", i, "person")).collect();
    let session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(&session, &text, &observed);
    let (p, r) = inspect_revision(text.as_bytes(), &report).unwrap();
    let index = p
        .review_scopes
        .iter()
        .position(|scope| scope.len() == 30)
        .expect("one subject scope");
    assert_eq!(p.review_scopes.len(), 3);
    let changed = with_approvals(
        text.as_bytes(),
        &report,
        &[r.confirm(index, ComponentClass::Surname)],
    )
    .unwrap();
    assert_eq!(changed.occurrences.len(), 30);
    assert_eq!(changed.review_scopes.len(), 2);
    let undone = with_approvals(text.as_bytes(), &report, &[]).unwrap();
    assert!(p == undone);
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_attested_homograph_is_not_a_blanket_replacement() {
    use anonym_core::txt::lexical_components::{nature_audit, plan};
    let text = "Mme Rose Ferval signe.\nElle offre une rose.\nSelon Rose, le point est clos.\n";
    let report = lexical_inspect(
        &TxtSession::with_seed([42; 32]),
        text,
        &[
            ("Rose Ferval", 0, "full_name"),
            ("rose", 0, "person"),
            ("Rose", 1, "first_name"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    let start = text.rfind("Rose").unwrap();
    assert!(!p.occurrences.iter().any(|o| o.span.start == start));
    let (audit, _) = nature_audit(text.as_bytes(), &report).unwrap();
    assert_eq!(audit.homograph_rows_remaining, 1);
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_context_does_not_clear_a_conflicting_independent_identifier() {
    use anonym_core::txt::lexical_components::plan;
    let text = "Mme Lucie Valmor signe.\nSelon Valmor@example.test, le point est clos.\n";
    let report = lexical_inspect(
        &TxtSession::with_seed([42; 32]),
        text,
        &[
            ("Lucie Valmor", 0, "full_name"),
            ("Valmor", 1, "last_name"),
            ("Valmor@example.test", 0, "email"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    let start = text.find("Valmor@example.test").unwrap();
    assert!(!p.occurrences.iter().any(|o| o.span.start >= start));
    assert!(
        report
            .entities
            .iter()
            .chain(report.identifier_reviews())
            .any(|r| r.category() == anonym_core::txt::Category::Email)
    );
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_title_included_does_not_need_a_separate_native_surname() {
    use anonym_core::txt::lexical_components::{plan, prepare_export};
    let text = concat!(
        "Mme Lucie Virel signe.\n",
        "Madame Virel répond.\n",
        "Mme Virel confirme.\n",
        "M. Virel indique une réserve.\n"
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Madame Virel", 0, "person"),
            ("Mme Virel", 0, "person"),
            ("M. Virel", 0, "person"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    let index = p
        .keys
        .iter()
        .position(|k| k.key == "virel")
        .expect("surname slot exists");
    assert_eq!(p.occurrences.iter().filter(|o| o.key == index).count(), 4);
    assert_eq!(p.title_repairs.len(), 3);
    assert!(p.residual.is_empty());
    let result = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&result.bytes).unwrap();
    assert!(masked.lines().nth(1).unwrap().starts_with("Madame "));
    assert!(masked.lines().nth(2).unwrap().starts_with("Mme "));
    assert!(masked.lines().nth(3).unwrap().starts_with("M. "));
    assert!(!masked.contains("Virel"));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_unknown_titled_surname_needs_only_one_confirmed_role_scope() {
    use anonym_core::txt::lexical_components::{ComponentClass, inspect_revision, prepare_export};
    let text = "Mme Virel répond.\nMadame Virel confirme.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[("Mme Virel", 0, "person"), ("Madame Virel", 0, "person")],
    );
    let (plan, r) = inspect_revision(text.as_bytes(), &report).unwrap();
    assert_eq!(plan.review_scopes.len(), 1);
    assert_eq!(plan.review_scopes[0].len(), 2);
    assert!(matches!(
        prepare_export(&session, text.as_bytes(), &report, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    let out = session
        .rewrite(
            text.as_bytes(),
            prepare_export(
                &session,
                text.as_bytes(),
                &report,
                &[r.confirm(0, ComponentClass::Surname)],
                &[],
            )
            .unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&out.bytes).unwrap();
    assert_eq!(
        masked
            .lines()
            .map(|line| line.split_ascii_whitespace().nth(1).unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1
    );
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v2")]
#[test]
fn cp4_v2_report_role_certificate_does_not_remove_a_true_homograph() {
    use anonym_core::txt::lexical_components::{nature_audit, plan, prepare_export};
    let text = "Mme Louise Parent signe.\nLes Parents ont comparu.\nNom de famille : Parents\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Louise Parent", 0, "full_name"),
            ("Parents", 0, "first_name"),
            ("Parents", 1, "last_name"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    let role = text.find("Parents").unwrap();
    let real = text.rfind("Parents").unwrap();
    assert!(!p.occurrences.iter().any(|o| o.span.start == role));
    assert!(p.occurrences.iter().any(|o| o.span.start == real));
    let (a, _) = nature_audit(text.as_bytes(), &report).unwrap();
    assert_eq!(a.review_nature_now_certified_generic, 1);
    let output = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&output.bytes).unwrap();
    assert!(masked.contains("Les Parents ont comparu."));
    assert!(!masked.contains("Nom de famille : Parents"));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v3")]
#[test]
fn cp4_v3_reuses_an_established_typed_component_without_a_special_speech_verb() {
    use anonym_core::txt::lexical_components::{nature_audit, plan, prepare_export};
    let text = "Mme Louise Virel signe.\nVirel figure au registre administratif.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[("Louise Virel", 0, "full_name"), ("Virel", 1, "last_name")],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    assert!(p.residual.is_empty());
    let (a, _) = nature_audit(text.as_bytes(), &report).unwrap();
    assert_eq!(a.review_nature_now_automatic, 1);
    let output = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&output.bytes).unwrap();
    assert!(!masked.contains("Virel"));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v3")]
#[test]
fn cp4_v3_novel_typed_uses_form_one_confirmable_component_scope() {
    use anonym_core::txt::lexical_components::{ComponentClass, inspect_revision, prepare_export};
    let text = "Selon Belvar, le dossier est ouvert.\nBelvar indique une réserve.\nD’après Belvar, le délai est court.\n";
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Belvar", 0, "person"),
            ("Belvar", 1, "person"),
            ("Belvar", 2, "person"),
            ("Belvar", 0, "last_name"),
            ("Belvar", 1, "last_name"),
            ("Belvar", 2, "last_name"),
        ],
    );
    let (p, r) = inspect_revision(text.as_bytes(), &report).unwrap();
    assert!(p.occurrences.is_empty());
    assert_eq!(p.review_scopes.len(), 1);
    assert_eq!(p.review_scopes[0].len(), 3);
    assert!(matches!(
        prepare_export(&session, text.as_bytes(), &report, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    let out = session
        .rewrite(
            text.as_bytes(),
            prepare_export(
                &session,
                text.as_bytes(),
                &report,
                &[r.confirm(0, ComponentClass::Surname)],
                &[],
            )
            .unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&out.bytes).unwrap();
    assert!(!masked.contains("Belvar"));
    assert_eq!(out.replacement_spans().len(), 3);
    assert_eq!(
        out.replacement_spans()
            .iter()
            .map(|row| &masked[row.output.start..row.output.end])
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1
    );
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v3")]
#[test]
fn cp4_v3_rebuilds_an_overwide_nominal_span_from_existing_components() {
    use anonym_core::txt::lexical_components::{plan, prepare_export};
    let text = concat!(
        "Mme Lucie Virel signe.\n",
        "M. Armand Salvan répond.\n",
        "Mme Virel menaçait Monsieur Salvan.\n"
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Armand Salvan", 0, "full_name"),
            ("Mme Virel menaçait Monsieur Salvan", 0, "person"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    assert_eq!(p.composite_repairs.len(), 1);
    assert!(p.residual.is_empty());
    let out = session
        .rewrite(
            text.as_bytes(),
            prepare_export(&session, text.as_bytes(), &report, &[], &[]).unwrap(),
        )
        .unwrap();
    let masked = std::str::from_utf8(&out.bytes).unwrap();
    assert!(masked.contains("menaçait Monsieur "));
    assert!(!masked.contains("Virel"));
    assert!(!masked.contains("Salvan"));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}

#[cfg(feature = "lexical-review-cp4-v3")]
#[test]
fn cp4_v3_cannot_use_two_known_keys_to_waive_the_unknown_middle() {
    use anonym_core::txt::lexical_components::{LexicalKind, plan, prepare_export};
    let text = concat!(
        "Mme Lucie Virel signe.\n",
        "M. Armand Salvan répond.\n",
        "Mme Virel cumulus Monsieur Salvan.\n"
    );
    let session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Armand Salvan", 0, "full_name"),
            ("Mme Virel cumulus Monsieur Salvan", 0, "person"),
        ],
    );
    let p = plan(text.as_bytes(), &report).unwrap();
    assert!(
        p.residual
            .iter()
            .any(|r| r.kind == LexicalKind::ReviewBoundary
                && text[r.span.start..r.span.end].contains("cumulus"))
    );
    assert!(matches!(
        prepare_export(&session, text.as_bytes(), &report, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
}

#[cfg(feature = "lexical-review-cp4-v3")]
#[test]
fn cp4_v3_validated_mask_of_a_disjoint_unknown_piece_can_complete_review() {
    use anonym_core::txt::lexical_components::{
        ComponentClass, inspect_revision, prepare_export, prepare_export_with_protections,
    };
    let text = concat!(
        "Mme Lucie Virel signe.\n",
        "M. Armand Salvan répond.\n",
        "Mme Virel Orabel Monsieur Salvan.\n"
    );
    let mut session = TxtSession::with_seed([42; 32]);
    let report = lexical_inspect(
        &session,
        text,
        &[
            ("Lucie Virel", 0, "full_name"),
            ("Armand Salvan", 0, "full_name"),
            ("Mme Virel Orabel Monsieur Salvan", 0, "person"),
        ],
    );
    let (p, revision) = inspect_revision(text.as_bytes(), &report).unwrap();
    let group = p
        .review_scopes
        .iter()
        .position(|g| g.iter().any(|r| &text[r.start..r.end] == "Orabel"))
        .unwrap();
    assert!(matches!(
        prepare_export(&session, text.as_bytes(), &report, &[], &[]),
        Err(TxtError::ReviewRequired)
    ));
    let chosen = revision.protect(group);
    assert!(matches!(
        prepare_export_with_protections(
            &session,
            text.as_bytes(),
            &report,
            &[revision.confirm(group, ComponentClass::Surname)],
            &[chosen],
            &[]
        ),
        Err(TxtError::ReviewRequired | TxtError::StaleReport)
    ));
    let r =
        prepare_export_with_protections(&session, text.as_bytes(), &report, &[], &[chosen], &[])
            .unwrap();
    let out = session.rewrite(text.as_bytes(), r).unwrap();
    let masked = std::str::from_utf8(&out.bytes).unwrap();
    assert!(!masked.contains("Orabel"));
    assert_eq!(
        TxtSession::from_snapshot(session.snapshot())
            .unwrap()
            .restore(masked)
            .plain_text,
        text
    );
}
