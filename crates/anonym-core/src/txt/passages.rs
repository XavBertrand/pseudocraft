//! A document read as separate passages (paragraphs, cells): no proposal may
//! run from one into the next.

use super::{ByteSpan, Category, Detection, DetectionReport, TxtError};
#[cfg(feature = "spoken")]
use super::{Confidence, DetectionSource};
#[cfg(feature = "nominal-dictionary")]
use super::{staging, staging::ExportStaging};
use std::ops::Range;

/// The parts of `span` inside each passage, without their outer white space.
fn parts(text: &str, span: ByteSpan, passages: &[Range<usize>]) -> Vec<ByteSpan> {
    passages
        .iter()
        .filter_map(|passage| {
            let start = span.start.max(passage.start);
            let end = span.end.min(passage.end);
            let value = text.get(start..end)?;
            let start = start + (value.len() - value.trim_start().len());
            let value = value.trim();
            value.chars().any(char::is_alphanumeric).then(|| ByteSpan {
                start,
                end: start + value.len(),
            })
        })
        .collect()
}

fn cut(text: &str, items: &mut Vec<Detection>, passages: &[Range<usize>]) {
    let inside = |span: ByteSpan| {
        passages
            .iter()
            .any(|p| p.start <= span.start && span.end <= p.end)
    };
    if items.iter().all(|item| inside(item.span)) {
        return;
    }
    *items = std::mem::take(items)
        .into_iter()
        .flat_map(|item| {
            if inside(item.span) {
                return vec![item];
            }
            // A fragment of a number or an address is no longer one: it takes
            // the neutral mask, which any text accepts.
            let category = match item.category {
                Category::Person | Category::Organization => item.category,
                _ => Category::SensitiveData,
            };
            parts(text, item.span, passages)
                .into_iter()
                .map(|span| Detection {
                    span,
                    category,
                    identity: None,
                    ..item.clone()
                })
                .collect()
        })
        .collect();
    items.sort_by_key(Detection::span);
}

impl DetectionReport {
    /// Cuts every replacement and every question at the edges of the passages:
    /// each part stays hidden or asked about. `passages` are in text order,
    /// as ranges of `input`, which holds no byte order mark.
    ///
    /// A sealed inspection is sealed again, only if it was intact before.
    pub fn split_at_passages(
        &mut self,
        input: &[u8],
        passages: &[Range<usize>],
    ) -> Result<(), TxtError> {
        let text = std::str::from_utf8(input).map_err(|_| TxtError::InvalidEncoding)?;
        #[cfg(feature = "nominal-dictionary")]
        let sealed = match self.lexical_staging {
            Some(ExportStaging::Unprepared(seal)) => {
                if seal != staging::seal(self)? {
                    return Err(TxtError::StaleReport);
                }
                true
            }
            Some(_) => return Err(TxtError::StaleReport),
            None => false,
        };
        self.passages = passages
            .iter()
            .map(|p| ByteSpan {
                start: p.start,
                end: p.end,
            })
            .collect();
        cut(text, &mut self.entities, passages);
        cut(text, &mut self.identifier_reviews, passages);
        #[cfg(feature = "nominal-dictionary")]
        if sealed {
            self.lexical_staging = Some(ExportStaging::Unprepared(staging::seal(self)?));
        }
        Ok(())
    }
}

/// What a transcript needs beyond what is read in it.
#[cfg(feature = "spoken")]
impl DetectionReport {
    /// Adds what speech calls for, on an inspection not yet cut into passages:
    /// `names` the user gave are replaced as names found by the model are, and
    /// each of `asked` is a question unless something already decides of it.
    pub fn add_speech(
        &mut self,
        input: &[u8],
        names: &[ByteSpan],
        asked: &[(ByteSpan, Category)],
    ) -> Result<(), TxtError> {
        let text = std::str::from_utf8(input).map_err(|_| TxtError::InvalidEncoding)?;
        for &span in names.iter().chain(asked.iter().map(|(span, _)| span)) {
            span.slice(text)?;
        }
        self.resealed(|report| {
            for &span in names {
                if apart(&report.entities, span) {
                    report
                        .identifier_reviews
                        .retain(|d| d.span.end <= span.start || span.end <= d.span.start);
                    report.entities.push(spoken_row(span, Category::Person));
                }
            }
            report.entities.sort_by_key(Detection::span);
            for &(span, category) in asked {
                if !apart(&report.entities, span) {
                    continue;
                }
                // A longer question takes the place of those it holds.
                let holds = |d: &Detection| {
                    span.start <= d.span.start && d.span.end <= span.end && d.span != span
                };
                if report
                    .identifier_reviews
                    .iter()
                    .filter(|d| !(d.span.end <= span.start || span.end <= d.span.start))
                    .all(holds)
                {
                    report.identifier_reviews.retain(|d| !holds(d));
                    report.keepable_remainders.retain(|held| {
                        held.end <= span.start || span.end <= held.start || *held == span
                    });
                }
                if apart(&report.identifier_reviews, span) {
                    report.keepable_remainders.insert(span);
                    report.identifier_reviews.push(spoken_row(span, category));
                }
            }
            report.identifier_reviews.sort_by_key(Detection::span);
        })
    }

    /// Asks about `spans` in place of whatever was read there. Those also in
    /// `voiced` are the names typed for voices.
    pub fn ask_instead(
        &mut self,
        input: &[u8],
        spans: &[ByteSpan],
        category: Category,
        voiced: &[ByteSpan],
    ) -> Result<(), TxtError> {
        let text = std::str::from_utf8(input).map_err(|_| TxtError::InvalidEncoding)?;
        for &span in spans {
            span.slice(text)?;
        }
        self.resealed(|report| {
            report
                .voiced
                .extend(spans.iter().filter(|span| voiced.contains(span)));
            for &span in spans {
                let other = |d: &Detection| d.span.end <= span.start || span.end <= d.span.start;
                report.entities.retain(other);
                report.identifier_reviews.retain(other);
                report.keepable_remainders.insert(span);
                report.identifier_reviews.push(spoken_row(span, category));
            }
            report.identifier_reviews.sort_by_key(Detection::span);
        })
    }

    /// Changes an inspection nothing was prepared from, and seals it again.
    fn resealed(&mut self, change: impl FnOnce(&mut Self)) -> Result<(), TxtError> {
        #[cfg(feature = "nominal-dictionary")]
        let sealed = match self.lexical_staging {
            Some(ExportStaging::Unprepared(seal)) => {
                if seal != staging::seal(self)? {
                    return Err(TxtError::StaleReport);
                }
                true
            }
            Some(_) => return Err(TxtError::StaleReport),
            None => false,
        };
        change(self);
        #[cfg(feature = "nominal-dictionary")]
        if sealed {
            self.lexical_staging = Some(ExportStaging::Unprepared(staging::seal(self)?));
        }
        Ok(())
    }

    /// Where the inspection reads the name of a person.
    pub fn person_spans(&self) -> impl Iterator<Item = ByteSpan> + '_ {
        self.entities
            .iter()
            .filter(|d| d.category == Category::Person)
            .map(Detection::span)
    }

    /// The passages the inspection was cut into.
    pub fn passages(&self) -> &[ByteSpan] {
        &self.passages
    }
}

#[cfg(feature = "spoken")]
fn spoken_row(span: ByteSpan, category: Category) -> Detection {
    Detection {
        span,
        category,
        confidence: Confidence(1.0),
        source: DetectionSource::Rule,
        identity: None,
    }
}

#[cfg(feature = "spoken")]
fn apart(rows: &[Detection], span: ByteSpan) -> bool {
    rows.iter()
        .all(|d| d.span.end <= span.start || span.end <= d.span.start)
}
