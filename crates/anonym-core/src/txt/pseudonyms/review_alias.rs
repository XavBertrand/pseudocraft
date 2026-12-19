use super::{
    ByteSpan, Category, Detection, DetectionReport, Form, Identity, Sha256, TxtError, TxtSession,
    assign_reviewed, canonical, decode, fold_name, given_name, given_name_gender, name,
    organization_name_candidate, random, surname,
};
use crate::txt::{
    SuggestedReviewAlias,
    review::{IdentityChoice, mapping_category, valid_custom_alias},
};
use sha2::Digest;
use std::collections::BTreeSet;

impl TxtSession {
    /// Propose the base of a new explicit review identity. The real assignment
    /// code validates it on a scratch dictionary; this makes no persistent
    /// changes and does not settle any other decisions on the document.
    pub fn suggest_review_alias(
        &self,
        input: &[u8],
        report: &DetectionReport,
        span: ByteSpan,
        category: Category,
        current_aliases: &[String],
    ) -> Result<SuggestedReviewAlias, TxtError> {
        self.check_inspection(report)?;
        if report.source_digest != <[u8; 32]>::from(Sha256::digest(input)) {
            return Err(TxtError::StaleReport);
        }
        let (text, _) = decode(input)?;
        let surface = span.slice(text)?;
        if surface.trim() != surface
            || !mapping_category(category)
            || current_aliases.len() > 4096
            || current_aliases.iter().any(|alias| alias.len() > 512)
        {
            return Err(TxtError::InvalidSpan);
        }
        let original = canonical(text);
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(
                [
                    b"review-alias-suggestion-v1".as_slice(),
                    &report.source_digest,
                    &(span.start as u64).to_le_bytes(),
                    &(span.end as u64).to_le_bytes(),
                ]
                .concat()
            )
        );
        let owner = format!("\0review-{fingerprint}");
        let gender = (category == Category::Person)
            .then(|| {
                given_name(surface)
                    .map(fold_name)
                    .as_deref()
                    .and_then(given_name_gender)
            })
            .flatten();
        let prior = &self.revision.dictionary;
        let unavailable = current_aliases
            .iter()
            .map(|alias| canonical(alias))
            .collect::<BTreeSet<_>>();
        let families = current_aliases
            .iter()
            .map(|alias| canonical(surname(alias)))
            .collect::<BTreeSet<_>>();
        let detection = Detection::manual(span, category);
        let form = report
            .entities
            .iter()
            .chain(&report.identifier_reviews)
            .find(|item| item.span == span && item.category == category)
            .and_then(|item| item.identity.as_ref())
            .map_or(Form::Full, |identity| identity.form);
        let organization_roots = (category == Category::Organization).then(|| {
            let mut used = prior.organization_roots_in_use();
            // The UI can send a rendered single-token alias (e.g. ROOT-CONSEIL)
            // as well as a canonical base.
            used.extend(current_aliases.iter().filter_map(|alias| {
                alias
                    .split(|c: char| c.is_whitespace() || c == '-')
                    .next()
                    .filter(|root| !root.is_empty())
                    .map(canonical)
            }));
            used
        });
        let root_start = random(&self.seed, category, &owner, 0);
        for attempt in 0..512 {
            let number = random(&self.seed, category, &owner, attempt);
            let base = if let Some(roots) = &organization_roots {
                let Some(base) = organization_name_candidate(number, root_start, attempt, roots)
                else {
                    continue;
                };
                base
            } else {
                name(category, number, gender, root_start, attempt)
            };
            if !valid_custom_alias(&base, category)
                || unavailable.contains(&canonical(&base))
                || (category == Category::Person && families.contains(&canonical(surname(&base))))
            {
                continue;
            }
            let mut probe = prior.clone();
            let choice = IdentityChoice::Custom {
                identity: Identity {
                    canonical: owner.clone(),
                    form,
                },
                base: base.clone(),
                anchor: true,
            };
            match assign_reviewed(
                &self.seed,
                &mut probe,
                text,
                &original,
                &detection,
                &choice,
                &mut unavailable.clone(),
            ) {
                Ok(rendered) => {
                    return Ok(SuggestedReviewAlias {
                        alias: base,
                        rendered,
                    });
                }
                Err(TxtError::PseudonymCollision | TxtError::PseudonymExhausted) => continue,
                Err(error) => return Err(error),
            }
        }
        Err(TxtError::PseudonymExhausted)
    }
}
