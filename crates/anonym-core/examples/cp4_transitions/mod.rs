//! Aggregate-only, two-arm CP4 audit. No authorizations or edits.
use anonym_core::{
    nemo_replay::c11_archive::{replay_c11_hybrid_before_s2, replay_c11_lexical_before_s2},
    txt::{
        ByteSpan, Category, Cp4DecisionTrace, DetectionReport, NemoDisposition, TxtSession,
        collect_cp4_decision_trace,
        lexical_components::{LexicalKind, inspect_revision, inspect_standard_review},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Fail = &'static str;
type Q = Vec<ByteSpan>;

#[derive(Deserialize)]
struct Native {
    label: String,
    utf8: [usize; 2],
}
#[derive(Deserialize)]
struct Frozen {
    rows: Vec<Native>,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum State {
    Review,
    Auto,
    Clear,
}
impl State {
    fn code(self) -> &'static str {
        match self {
            Self::Review => "revue",
            Self::Auto => "substitution_auto_prevue",
            Self::Clear => "conservation_explicite",
        }
    }
}
#[derive(Clone, Debug)]
struct Row {
    span: ByteSpan,
    state: State,
    category: String,
    reason: String,
    source: String,
    facts: Value,
}
struct Arm {
    rows: Vec<Row>,
    scopes: BTreeMap<Q, Value>,
    certificates: BTreeSet<ByteSpan>,
}

fn code(v: &impl serde::Serialize) -> String {
    let v = serde_json::to_value(v).unwrap_or_default();
    if let Some(s) = v.as_str() {
        s.to_owned()
    } else {
        v.as_object()
            .and_then(|o| o.keys().next().cloned())
            .unwrap_or_else(|| "non_expose".into())
    }
}
fn hit(a: ByteSpan, b: ByteSpan) -> bool {
    a.start < b.end && b.start < a.end
}
fn relation(a: ByteSpan, b: ByteSpan) -> Option<&'static str> {
    if a == b {
        Some("exact")
    } else if !hit(a, b) {
        None
    } else if a.start <= b.start && b.end <= a.end {
        Some("plage_contient_observation")
    } else if b.start <= a.start && a.end <= b.end {
        Some("observation_contient_plage")
    } else {
        Some("chevauchement_partiel")
    }
}

fn facts(
    r: &DetectionReport,
    span: ByteSpan,
    src: &str,
    raw: &Frozen,
    trace: &[Cp4DecisionTrace],
) -> Value {
    let mut native = BTreeSet::new();
    for x in &raw.rows {
        if let Some(geometry) = relation(
            span,
            ByteSpan {
                start: x.utf8[0],
                end: x.utf8[1],
            },
        ) {
            native.insert((x.label.as_str(), geometry));
        }
    }
    let raw = native
        .into_iter()
        .map(|(label, g)| json!({"label":label,"geometrie":g}))
        .collect::<Vec<_>>();
    let mut projected = BTreeSet::new();
    for o in r.nemo_product_observations() {
        let obs = ByteSpan {
            start: o.raw.start,
            end: o.raw.end,
        };
        if let Some(g) = relation(span, obs) {
            let rule = trace
                .iter()
                .filter(|t| t.span == obs)
                .map(|t| (t.step, t.rule))
                .collect::<BTreeSet<_>>();
            projected.insert((
                o.raw.label.as_str(),
                o.raw.source.as_str(),
                code(&o.mapped_category),
                code(&o.disposition),
                o.semantic_meaning(src).map(|m| code(&m)),
                g,
                rule,
            ));
        }
    }
    let projected=projected.into_iter().map(|(label,source,cat,d,meaning,g,rules)|json!({
        "label":label,"source":source,"categorie_mappee":cat,"disposition":d,"preuve_documentaire":meaning,
        "geometrie":g,"branches_rust":rules.into_iter().map(|(s,r)|json!({"etape":s,"regle":r})).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let standalone_rule = trace
        .iter()
        .filter(|t| t.span == span && t.step == "independent")
        .map(|t| t.rule)
        .collect::<BTreeSet<_>>();
    json!({"c11_natif":raw,"s2_projection":projected,"regles_independantes_tracees":standalone_rule})
}

fn arm(
    session: &TxtSession,
    input: &[u8],
    src: &str,
    r: &DetectionReport,
    raw: &Frozen,
    trace: &[Cp4DecisionTrace],
) -> Result<Arm, Fail> {
    let (plan, _) = inspect_revision(input, r).map_err(|_| "plan lexical invalide")?;
    let (staged, standard) =
        inspect_standard_review(session, input, r).map_err(|_| "plan standard invalide")?;
    if staged.identifier_reviews().len() != standard.pending.len() {
        return Err("revue et plan divergent");
    }
    let mut rows = Vec::new();
    let mut occupied = BTreeSet::new();
    for (row, pending) in staged.identifier_reviews().iter().zip(&standard.pending) {
        let span = row.span();
        occupied.insert(span);
        rows.push(Row {
            span,
            state: State::Review,
            category: code(&row.category()),
            reason: code(&pending.reason),
            source: code(&row.source()),
            facts: facts(r, span, src, raw, trace),
        });
    }
    for row in &staged.entities {
        let span = row.span();
        occupied.insert(span);
        rows.push(Row {
            span,
            state: State::Auto,
            category: code(&row.category()),
            reason: "entite_du_plan_prepared_non_exportee".into(),
            source: code(&row.source()),
            facts: facts(r, span, src, raw, trace),
        });
    }
    let mut certificates = BTreeSet::new();
    for o in r.nemo_product_observations() {
        let span = ByteSpan {
            start: o.raw.start,
            end: o.raw.end,
        };
        if o.disposition == NemoDisposition::PreservedHybridTemporal {
            certificates.insert(span);
        }
        if !matches!(
            o.disposition,
            NemoDisposition::PreservedHybridTemporal
                | NemoDisposition::PreservedByProfile
                | NemoDisposition::PreservedDocumentaryField
        ) || o.mapped_category == Some(Category::Person)
            || !occupied.insert(span)
        {
            continue;
        }
        rows.push(Row {
            span,
            state: State::Clear,
            category: code(&o.mapped_category),
            reason: code(&o.disposition),
            source: o.raw.source.clone(),
            facts: facts(r, span, src, raw, trace),
        });
    }
    let kinds = plan
        .residual
        .iter()
        .map(|row| (row.span, row.kind))
        .collect::<BTreeMap<_, _>>();
    let scopes=plan.review_scopes.iter().map(|scope|{
        let mut spans=scope.clone(); spans.sort();
        let kind=if spans.iter().any(|a|kinds.get(a)==Some(&LexicalKind::CriticalConflict)){"critical_conflict"}
        else if spans.iter().any(|a|kinds.get(a)==Some(&LexicalKind::ReviewBoundary)){"review_boundary"}
        else if spans.iter().all(|a|kinds.get(a)==Some(&LexicalKind::ReviewNature)){"review_nature"}
        else{"autre_lexical"};
        let mut uniform: BTreeMap<String,usize>=BTreeMap::new();
        for &span in &spans {
            let info=facts(r,span,src,raw,trace);
            *uniform.entry(info.to_string()).or_default()+=1;
        }
        let groups=uniform.into_iter().map(|(key,n)|json!({"provenance":serde_json::from_str::<Value>(&key).unwrap(),"occurrences":n})).collect::<Vec<_>>();
        (spans,json!({"etat":"revue_lexicale","categorie":"person","motif":kind,
            "source":"cp4_lexical_plan","regle":"lexical_components/plan::review_scopes","provenances":groups}))
    }).collect();
    Ok(Arm {
        rows,
        scopes,
        certificates,
    })
}
fn view(row: Option<&Row>) -> Value {
    row.map_or(Value::Null, |r| {
        json!({"etat":r.state.code(),"categorie_rust":r.category,"motif":r.reason,
        "source_rust":r.source,"evidence":r.facts})
    })
}
fn transition(old: Option<&Row>, new: Option<&Row>, changed_geometry: bool) -> &'static str {
    match (old.map(|r| r.state), new.map(|r| r.state)) {
        (Some(State::Review), Some(State::Review)) => {
            if changed_geometry {
                "decision_deplacee"
            } else if old.unwrap().category != new.unwrap().category
                || old.unwrap().reason != new.unwrap().reason
            {
                "decision_reclassee"
            } else {
                "decision_inchangee"
            }
        }
        (Some(State::Review), _) => "decision_supprimee",
        (Some(State::Auto), Some(State::Review)) => "auto_vers_decision",
        (Some(State::Auto), Some(State::Clear)) => "auto_vers_conservation",
        (_, Some(State::Review)) => "decision_ajoutee",
        (Some(State::Auto), Some(State::Auto)) => "auto_maintenue_ou_reclassee",
        (Some(State::Auto), None) => "auto_sans_correspondance",
        (_, Some(State::Auto)) => "auto_ajoutee",
        (_, Some(State::Clear)) => "conservation",
        _ => "sans_decision",
    }
}

fn one_to_one(a: &[Row], b: &[Row]) -> (Vec<(usize, usize)>, BTreeSet<usize>, BTreeSet<usize>) {
    let mut left = (0..a.len()).collect::<BTreeSet<_>>();
    let mut right = (0..b.len()).collect::<BTreeSet<_>>();
    let mut pairs = Vec::new();
    let mut exact = BTreeMap::<(ByteSpan, State, &str, &str), Vec<usize>>::new();
    for (j, r) in b.iter().enumerate() {
        exact
            .entry((r.span, r.state, &r.category, &r.reason))
            .or_default()
            .push(j);
    }
    for (i, r) in a.iter().enumerate() {
        if let Some(j) = exact
            .get_mut(&(r.span, r.state, &r.category, &r.reason))
            .and_then(Vec::pop)
        {
            left.remove(&i);
            right.remove(&j);
            pairs.push((i, j));
        }
    }
    // A changed category/state is assigned only for a unique exact pair.
    // Remaining overlaps are paired only for mutual singleton candidates.
    // When split/merge remains possible, retain unmatched rows in the ledger.
    for exact_only in [true, false] {
        let same = |i: usize, j: usize| {
            if exact_only {
                a[i].span == b[j].span
            } else {
                hit(a[i].span, b[j].span)
                    && (a[i].state == State::Review || b[j].state == State::Review)
            }
        };
        let mut matches = Vec::new();
        for &i in &left {
            let mut candidates = right.iter().copied().filter(|&j| same(i, j));
            let (Some(j), None) = (candidates.next(), candidates.next()) else {
                continue;
            };
            if left.iter().filter(|&&k| same(k, j)).take(2).count() == 1 {
                matches.push((i, j));
            }
        }
        for (i, j) in matches {
            left.remove(&i);
            right.remove(&j);
            pairs.push((i, j));
        }
    }
    (pairs, left, right)
}
fn bump(
    ledger: &mut BTreeMap<(String, String, String, String), usize>,
    k: &str,
    g: &str,
    before: Value,
    after: Value,
) {
    *ledger
        .entry((k.into(), g.into(), before.to_string(), after.to_string()))
        .or_default() += 1;
}
fn row_count(a: &Arm, state: State) -> usize {
    a.rows.iter().filter(|r| r.state == state).count()
}
pub fn run(input: &[u8], capture: &[u8]) -> Result<Value, Fail> {
    let src = std::str::from_utf8(input.strip_prefix(b"\xef\xbb\xbf").unwrap_or(input))
        .map_err(|_| "source non UTF-8")?;
    let frozen: Frozen = serde_json::from_slice(capture).map_err(|_| "capture non lisible")?;
    let session = TxtSession::with_seed([42; 32]);
    let (a, t0) =
        collect_cp4_decision_trace(|| replay_c11_lexical_before_s2(input, capture, &session, &[]));
    let (b, t1) =
        collect_cp4_decision_trace(|| replay_c11_hybrid_before_s2(input, capture, &session, &[]));
    let a = arm(
        &session,
        input,
        src,
        &a.map_err(|_| "branche v5 bloquee")?,
        &frozen,
        &t0,
    )?;
    let b = arm(
        &session,
        input,
        src,
        &b.map_err(|_| "branche hybride bloquee")?,
        &frozen,
        &t1,
    )?;
    let (pairs, left, right) = one_to_one(&a.rows, &b.rows);
    let mut ledger = BTreeMap::new();
    let mut totals = BTreeMap::<&'static str, usize>::new();
    let mut cert_table = BTreeMap::<(&str, &str), usize>::new();
    let mut accounted_standard = [0usize; 2];
    let mut cert_evidence = BTreeMap::<(String, String), usize>::new();
    for s in &b.certificates {
        let state = |arm: &Arm| {
            if arm
                .rows
                .iter()
                .any(|r| r.span == *s && r.state == State::Review)
            {
                "revue"
            } else if arm
                .rows
                .iter()
                .any(|r| r.span == *s && r.state == State::Auto)
            {
                "substitution_auto"
            } else if arm
                .rows
                .iter()
                .any(|r| r.span == *s && r.state == State::Clear)
            {
                "conservation_explicite"
            } else if arm
                .rows
                .iter()
                .any(|r| hit(r.span, *s) && r.state != State::Clear)
            {
                "revue_ou_auto_non_exacte"
            } else {
                "pas_de_ligne_exacte"
            }
        };
        *cert_table.entry((state(&a), state(&b))).or_default() += 1;
        let exact_states = |arm: &Arm| {
            let mut candidates = arm
                .rows
                .iter()
                .filter(|r| r.span == *s)
                .map(|r| view(Some(r)))
                .collect::<Vec<_>>();
            candidates.sort_by_cached_key(Value::to_string);
            candidates
        };
        *cert_evidence
            .entry((
                json!(exact_states(&a)).to_string(),
                json!(exact_states(&b)).to_string(),
            ))
            .or_default() += 1;
    }
    for (o, n, g) in pairs
        .iter()
        .map(|&(i, j)| {
            let o = &a.rows[i];
            let n = &b.rows[j];
            (
                Some(o),
                Some(n),
                if o.span == n.span {
                    "exact"
                } else {
                    "chevauchement_mutuel_unique"
                },
            )
        })
        .chain(left.iter().map(|&i| {
            (
                Some(&a.rows[i]),
                None,
                if right.iter().any(|&j| hit(a.rows[i].span, b.rows[j].span)) {
                    "chevauchement_non_resolu"
                } else {
                    "sans_correspondance"
                },
            )
        }))
        .chain(right.iter().map(|&j| {
            (
                None,
                Some(&b.rows[j]),
                if left.iter().any(|&i| hit(a.rows[i].span, b.rows[j].span)) {
                    "chevauchement_non_resolu"
                } else {
                    "sans_correspondance"
                },
            )
        }))
    {
        accounted_standard[0] += usize::from(o.is_some_and(|r| r.state == State::Review));
        accounted_standard[1] += usize::from(n.is_some_and(|r| r.state == State::Review));
        let k = transition(o, n, g == "chevauchement_mutuel_unique");
        *totals.entry(k).or_default() += 1;
        if o.is_some_and(|r| r.state == State::Review || r.state == State::Auto)
            || n.is_some_and(|r| r.state == State::Review || r.state == State::Auto)
        {
            bump(&mut ledger, k, g, view(o), view(n));
        }
    }
    if accounted_standard != [row_count(&a, State::Review), row_count(&b, State::Review)] {
        return Err("bilan standard non conservatif");
    }
    for (members, v) in &a.scopes {
        let new = b.scopes.get(members);
        let kind = match new {
            Some(next) if next["motif"] != v["motif"] => "decision_lexicale_reclassee",
            Some(_) => "decision_lexicale_inchangee",
            None => "decision_lexicale_sans_scope_exact_avant",
        };
        *totals.entry(kind).or_default() += 1;
        bump(
            &mut ledger,
            kind,
            if new.is_some() {
                "membres_exacts"
            } else {
                "non_apparie"
            },
            v.clone(),
            new.cloned().unwrap_or(Value::Null),
        );
    }
    for (members, v) in &b.scopes {
        if !a.scopes.contains_key(members) {
            let k = "decision_lexicale_sans_scope_exact_apres";
            *totals.entry(k).or_default() += 1;
            bump(&mut ledger, k, "non_apparie", Value::Null, v.clone());
        }
    }
    // Explicit, mutually exclusive census of the remaining exact native
    // date_of_birth review rows. Only product labels and rule codes leave WSL.
    let mut remaining_birth = BTreeMap::<(String, String, String), usize>::new();
    for row in b.rows.iter().filter(|r| r.state == State::Review) {
        let span = row.span;
        if !frozen
            .rows
            .iter()
            .any(|r| r.label == "date_of_birth" && r.utf8 == [span.start, span.end])
        {
            continue;
        }
        let failure = t1
            .iter()
            .filter(|t| t.span == span && t.step == "temporal_qualification")
            .map(|r| r.rule)
            .collect::<BTreeSet<_>>();
        let rule = t1
            .iter()
            .filter(|t| t.span == span && t.step == "product")
            .map(|r| r.rule)
            .collect::<BTreeSet<_>>();
        let failure = if failure.is_empty() {
            "pas_de_qualification_temporelle_finale_exacte".into()
        } else {
            failure.into_iter().collect::<Vec<_>>().join("+")
        };
        let rule = if rule.is_empty() {
            "regle_exacte_non_tracee".into()
        } else {
            rule.into_iter().collect::<Vec<_>>().join("+")
        };
        *remaining_birth
            .entry((row.category.clone(), failure, rule))
            .or_default() += 1;
    }
    let remaining_birth_total = remaining_birth.values().sum::<usize>();
    let stats = |r: &Arm| {
        json!({"decisions_obligatoires_total":r.scopes.len()+row_count(r,State::Review),
        "decisions_lexicales":r.scopes.len(),"revues_standard":row_count(r,State::Review),"substitutions_auto_standard":row_count(r,State::Auto)})
    };
    Ok(json!({
        "schema":1,"inferences":0,"export":null,"restauration":null,"avant":stats(&a),"apres":stats(&b),
        "totaux_transitions":totals,
        "certificats_temporels_total":b.certificates.len(),
        "date_of_birth_revues_exactes_restantes":remaining_birth_total,
        "date_of_birth_motifs_restants":remaining_birth.into_iter().map(|((categorie,motif,regle),nombre)|json!({
            "categorie_rust":categorie,"motif_non_certification":motif,"regle_rust":regle,"nombre":nombre
        })).collect::<Vec<_>>(),
        "certificats_temporels_provenance_par_etat_exact":cert_evidence.into_iter().map(|((v,n),count)|json!({
            "avant":serde_json::from_str::<Value>(&v).unwrap(),
            "apres":serde_json::from_str::<Value>(&n).unwrap(),"nombre":count
        })).collect::<Vec<_>>(),
        "certificats_temporels_par_etat_exact":cert_table.into_iter().map(|((v,n),count)|json!({"avant":v,"apres":n,"nombre":count})).collect::<Vec<_>>(),
        "transitions":ledger.into_iter().map(|((t,g,a,b),n)|json!({"transition":t,"geometrie":g,
            "avant":serde_json::from_str::<Value>(&a).unwrap(),"apres":serde_json::from_str::<Value>(&b).unwrap(),"nombre":n})).collect::<Vec<_>>(),
        "portee":"Les traces couvrent les branches d'arbitrage effectivement prises sur les observations finales S2 ; le recouvrement C11 n'est pas une causalité et les règles historiques indépendantes non instrumentées ne reçoivent pas de nom inventé.",
        "geometrie":"Pas de correspondance forcée pour les fusions, fragmentations ou recouvrements ambigus. Aucune valeur, aucun offset ni contexte privé n'est émis."
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(a: usize, b: usize, state: State, category: &str) -> Row {
        Row {
            span: ByteSpan { start: a, end: b },
            state,
            category: category.into(),
            reason: "witness".into(),
            source: "test".into(),
            facts: Value::Null,
        }
    }
    #[test]
    fn moves_reviews_without_fabricating_split_partners() {
        let a = [
            row(0, 5, State::Review, "one"),
            row(7, 15, State::Review, "two"),
            row(18, 30, State::Auto, "date"),
        ];
        let b = [
            row(0, 5, State::Review, "alt"),
            row(8, 10, State::Review, "two"),
            row(10, 14, State::Review, "two"),
            row(18, 30, State::Clear, "date"),
        ];
        let (pairs, left, right) = one_to_one(&a, &b);
        assert_eq!(pairs, vec![(0, 0), (2, 3)]);
        assert_eq!(left, BTreeSet::from([1]));
        assert_eq!(right, BTreeSet::from([1, 2]));
        assert_eq!(
            transition(Some(&a[0]), Some(&b[0]), false),
            "decision_reclassee"
        );
        assert_eq!(
            transition(Some(&a[2]), Some(&b[3]), false),
            "auto_vers_conservation"
        );
    }
}
