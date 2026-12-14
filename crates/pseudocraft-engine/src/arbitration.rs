//! An overlap is not necessarily a conflict. Only equivalent value spans
//! with a unanimous, independently proven role can leave review together.
use crate::{
    Document, DocumentaryEvidence, Mention, MentionId, NativeEvidence, Observation,
    PreservationReason, Source, Span, business_category,
};
use std::collections::BTreeSet;

type Proof = (PreservationReason, Option<DocumentaryEvidence>);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreservationConsensus {
    /// Union of observation spans, not an instruction to rewrite these bytes.
    pub component: Span,
    pub members: Vec<MentionId>,
    pub reason: PreservationReason,
}

/// At most ignore boundary whitespace. Never normalize punctuation, digits,
/// coordinates, or lexical values into a purportedly equivalent mention.
fn value_span(doc: &Document, span: Span) -> Option<Span> {
    let source = doc.slice(span).ok()?;
    let trim = |c: char| matches!(c, ' ' | '\t' | '\u{a0}' | '\u{202f}');
    let left = source.trim_start_matches(trim);
    let value = left.trim_end_matches(trim);
    let start = span.end() - left.len();
    doc.span(start, start + value.len()).ok()
}

pub(crate) fn unanimous_preservation(
    doc: &Document,
    mentions: &[Mention],
    observations: &[Observation<'_>],
    native: &[NativeEvidence<'_>],
    raw: &[Observation<'_>],
    mut disallowed: impl FnMut(Span) -> bool,
    mut prove: impl FnMut(&Mention) -> Option<Proof>,
) -> (Vec<Option<Proof>>, Vec<PreservationConsensus>) {
    debug_assert!(mentions.windows(2).all(|m| m[0].span <= m[1].span));
    let mut resolved = vec![None; mentions.len()];
    let mut trace = Vec::new();
    let mut first = 0;
    while first < mentions.len() {
        let start = mentions[first].span.start();
        let mut end = mentions[first].span.end();
        let mut next = first + 1;
        while next < mentions.len() && mentions[next].span.start() < end {
            end = end.max(mentions[next].span.end());
            next += 1;
        }
        let begin = first;
        first = next;
        let group = &mentions[begin..next];
        let component = Span { start, end };
        if group.len() < 2 || disallowed(component) {
            continue;
        }
        let Some(value) = value_span(doc, group[0].span) else {
            continue;
        };
        let Some(proof) = prove(&group[0]) else {
            continue;
        };
        if !group.iter().all(|m| {
            value_span(doc, m.span) == Some(value)
                && !m.categories.is_empty()
                && !m.evidence.is_empty()
        }) || !group[1..].iter().all(|m| prove(m) == Some(proof))
        {
            continue;
        }
        let categories: BTreeSet<_> = group
            .iter()
            .flat_map(|m| m.categories.iter().map(String::as_str))
            .collect();
        let compatible = |label: Option<&str>| {
            label
                .map(business_category)
                .is_some_and(|c| categories.contains(c))
        };
        let equivalent_row = |r: &Observation<'_>| {
            r.source == Source::Neural
                && compatible(r.label.as_deref())
                && value_span(doc, r.span) == Some(value)
        };
        let overlaps = |r: &Observation<'_>| r.span.start() < end && start < r.span.end();
        // Inspect original alternatives, not only the surviving projected
        // categories. Unknown or independent evidence vetoes an exception.
        if group.iter().any(|m| {
            m.evidence
                .iter()
                .any(|&i| !equivalent_row(&observations[i]))
        }) || native.iter().any(|r| {
            overlaps(&r.observation)
                && (!equivalent_row(&r.observation)
                    || r.effective_label
                        .as_deref()
                        .is_some_and(|c| !compatible(Some(c))))
        }) || raw.iter().any(|r| overlaps(r) && !equivalent_row(r))
        {
            continue;
        }
        resolved[begin..next].fill(Some(proof));
        trace.push(PreservationConsensus {
            component,
            members: group.iter().map(|m| m.id).collect(),
            reason: proof.0,
        });
    }
    (resolved, trace)
}

#[cfg(test)]
mod tests {
    use crate::{Document, Kind, Sensitivity, Source, analyze_with_signals};

    #[test]
    fn unanimous_geometry_is_order_independent_but_not_sufficient_alone() {
        for (alternate, reverse, expected) in [
            ("state", false, 1),
            ("state", true, 1),
            ("person", false, 0),
        ] {
            let text = "Code départemental 48.";
            let d = Document::new(text.into());
            let start = text.find("48").unwrap();
            let span = d.span(start, start + 2).unwrap();
            let mut first = d
                .observe(span, Kind::Identifier, Source::Neural, None)
                .unwrap();
            first.label = Some("postcode".into());
            let mut second = d.observe(span, Kind::Other, Source::Neural, None).unwrap();
            second.label = Some(alternate.into());
            let rows = if reverse {
                [second, first]
            } else {
                [first, second]
            };
            let res = analyze_with_signals(&d, &rows, &[], &[]).unwrap();
            assert_eq!(res.preservation_consensuses().len(), expected);
            assert_eq!(res.review_items().len(), if expected > 0 { 0 } else { 2 });
            if expected > 0 {
                assert!(
                    res.mentions()
                        .iter()
                        .all(|m| m.sensitivity == Sensitivity::Preserve)
                );
                assert_eq!(res.preservation_consensuses()[0].members.len(), 2);
            }
        }
    }

    #[test]
    fn contrary_upstream_or_independent_evidence_blocks_entire_component() {
        for (source, label) in [(Source::Neural, "employee_id"), (Source::Rule, "state")] {
            let text = "Code départemental 48.";
            let d = Document::new(text.into());
            let start = text.find("48").unwrap();
            let span = d.span(start, start + 2).unwrap();
            let make = |kind, source, label: &str| {
                let mut row = d.observe(span, kind, source, None).unwrap();
                row.label = Some(label.into());
                row
            };
            let rows = [
                make(Kind::Identifier, Source::Neural, "postcode"),
                make(Kind::Other, Source::Neural, "state"),
            ];
            let raw = [make(Kind::Other, source, label)];
            let res = analyze_with_signals(&d, &rows, &[], &raw).unwrap();
            assert!(res.preservation_consensuses().is_empty());
            assert_eq!(res.review_items().len(), 2);
        }
    }

    #[test]
    fn transitive_overlap_never_preserves_a_safe_subset_of_an_ambiguous_component() {
        let text = "Code départemental 48 et code 28.";
        let d = Document::new(text.into());
        let a = text.find("48").unwrap();
        let b = text.find("28").unwrap();
        let make = |start, end, kind, label: &str| {
            let mut row = d
                .observe(d.span(start, end).unwrap(), kind, Source::Neural, None)
                .unwrap();
            row.label = Some(label.into());
            row
        };
        let rows = [
            make(a, a + 2, Kind::Identifier, "postcode"),
            make(a, a + 2, Kind::Other, "state"),
            make(a + 1, b + 1, Kind::Other, "account_id"),
            make(b, b + 2, Kind::Other, "postcode"),
        ];
        let res = analyze_with_signals(&d, &rows, &[], &[]).unwrap();
        assert!(res.preservation_consensuses().is_empty());
        assert_eq!(res.review_items().len(), 4);
    }
}
