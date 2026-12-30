//! Seeds: written names that propose dictionary keys. Civil titles and
//! particles are structure, never part of a seed.
use super::organizations;
use super::{
    super::ByteSpan,
    admission, lexicon,
    tokens::{self, key, upper_initial},
};
use crate::inference::nominal_evidence::NominalEvidence;
use crate::txt::Origin;
use crate::txt::{TxtError, nominal_context::horizontal};

/// Model observations below this score seed nothing. Chosen on the synthetic
/// fixtures before any measurement on a private reference; changing it needs
/// the owner's agreement.
pub(super) const SEED_MIN_SCORE: f32 = 0.5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SeedSource {
    Model,
    Title,
    GivenName,
    Field,
    Adjacent,
    Added,
}

impl SeedSource {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Title => "civil_title",
            Self::GivenName => "given_name_pattern",
            Self::Field => "document_field",
            Self::Adjacent => "adjacency",
            Self::Added => "user",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Seed {
    /// In written order; a hyphen compound is one entry.
    pub words: Vec<ByteSpan>,
    pub source: SeedSource,
}

impl Seed {
    pub(super) fn deterministic(&self) -> bool {
        self.source != SeedSource::Model
    }
}

fn structural(text: &str, word: ByteSpan) -> bool {
    lexicon::is_particle(&key(&text[word.start..word.end]))
        || tokens::title_end(text, word).is_some()
}

/// The written name starting at `words[from]`: capitalized words and particles
/// on one line, stopped by punctuation or another lowercase word.
fn run(text: &str, words: &[ByteSpan], from: usize, anchor: usize) -> Vec<usize> {
    let mut found = Vec::new();
    let mut previous = anchor;
    for (i, &word) in words.iter().enumerate().skip(from) {
        let gap = &text[previous..word.start];
        // The first word may touch the anchor, as in "M.Xyzor".
        if !(tokens::name_gap(gap) || (previous == anchor && gap.is_empty())) {
            break;
        }
        let surface = &text[word.start..word.end];
        if structural(text, word) {
            previous = tokens::title_end(text, word).unwrap_or(word.end);
            continue;
        }
        // A grammatical word ends a written name, whatever its capital.
        if !upper_initial(surface) || lexicon::is_function_word(&key(surface)) {
            break;
        }
        found.push(i);
        previous = word.end;
    }
    found
}

/// Offset after a field label such as "Nom :" or "née", if `words[i]` opens one.
fn field_anchor(text: &str, words: &[ByteSpan], i: usize) -> Option<usize> {
    let word = words[i];
    let after = |at: usize| &text[at..];
    let skip = |at: usize| at + after(at).len() - after(at).trim_start_matches(horizontal).len();
    let colon = |at: usize| after(skip(at)).starts_with(':').then(|| skip(at) + 1);
    match key(&text[word.start..word.end]).as_str() {
        "nom" => {
            let usage = words
                .get(i + 1)
                .filter(|next| key(&text[next.start..next.end]) == "usage")
                .filter(|next| tokens::name_gap(&text[word.end..next.start]));
            colon(usage.map_or(word.end, |next| next.end))
        }
        "prénom" | "prénoms" => colon(word.end),
        "né" | "née" => {
            let at = if after(word.end).starts_with("(e)") {
                word.end + 3
            } else {
                word.end
            };
            Some(colon(at).unwrap_or(at))
        }
        _ => None,
    }
}

/// Civil title, listed given name and field patterns.
pub(super) fn deterministic(text: &str, words: &[ByteSpan]) -> Vec<Seed> {
    // "Saint" is elsewhere a particle: after a title it is a name.
    let mut seeds: Vec<Seed> = words
        .iter()
        .filter(|&&word| {
            let key = key(&text[word.start..word.end]);
            lexicon::is_hagiographic(&key) && admission::titled_alone(text, &key)
        })
        .map(|&word| Seed {
            words: vec![word],
            source: SeedSource::Title,
        })
        .collect();
    // A pattern never restarts inside a name already read: the second given
    // name of "Jean Martin Xyzor" is not a first position.
    let mut read_until = 0;
    for (i, &word) in words.iter().enumerate() {
        if word.start < read_until {
            continue;
        }
        let surface = &text[word.start..word.end];
        let (found, source) = if let Some(end) = tokens::title_end(text, word) {
            (run(text, words, i + 1, end), SeedSource::Title)
        } else if let Some(end) = field_anchor(text, words, i) {
            let from = words.partition_point(|w| w.start < end);
            (run(text, words, from, end), SeedSource::Field)
        } else if upper_initial(surface) && given_name(text, word) {
            let rest = run(text, words, i + 1, word.end);
            if rest.is_empty() {
                continue;
            }
            let mut found = vec![i];
            found.extend(rest);
            (found, SeedSource::GivenName)
        } else {
            continue;
        };
        let Some(&last) = found.last() else { continue };
        read_until = words[last].end;
        seeds.push(Seed {
            words: found.into_iter().map(|i| words[i]).collect(),
            source,
        });
    }
    seeds
}

pub(super) fn given_name(text: &str, word: ByteSpan) -> bool {
    let listed = |span: ByteSpan| {
        let key = key(&text[span.start..span.end]);
        lexicon::female_share(&key).is_some()
            && !lexicon::is_legal_stopword(&key)
            && !lexicon::is_function_word(&key)
    };
    let parts = tokens::parts(text, word);
    // "RIMa" after a rank is a unit, not "Rima".
    !structural(text, word)
        && !super::report::establishments::is_unit_acronym(
            text,
            word.start,
            &text[word.start..word.end],
        )
        && (listed(word) || (!parts.is_empty() && parts.into_iter().all(listed)))
}

/// The name the user selected, without its titles and particles.
pub(super) fn added(text: &str, words: &[ByteSpan], span: ByteSpan) -> Result<Seed, TxtError> {
    span.slice(text)?;
    let from = words.partition_point(|w| w.end <= span.start);
    let selected: Vec<ByteSpan> = words[from..]
        .iter()
        .take_while(|w| w.start < span.end)
        .copied()
        .filter(|&w| !structural(text, w))
        .collect();
    if selected.is_empty() {
        return Err(TxtError::InvalidSpan);
    }
    Ok(Seed {
        words: selected,
        source: SeedSource::Added,
    })
}

/// Whether `word` opens a line as the label of a field, which names nobody.
fn label_word(text: &str, word: ByteSpan) -> bool {
    let before = &text[..word.start];
    let line_start = before.trim_end_matches(horizontal);
    if !(line_start.is_empty() || line_start.ends_with('\n')) {
        return false;
    }
    let rest = &text[word.start..];
    organizations::opens_a_field(rest.lines().next().unwrap_or_default())
        || matches!(key(&text[word.start..word.end]).as_str(), "né" | "née")
            && rest[word.end - word.start..].split_whitespace().next() == Some("le")
}

/// One seed per written line fragment of each sufficiently scored observation.
pub(super) fn model(
    text: &str,
    words: &[ByteSpan],
    evidence: &NominalEvidence,
) -> Result<Vec<Seed>, TxtError> {
    if !evidence.checked_for_source(text) {
        return Err(TxtError::IntegrityAt(Origin::Observations));
    }
    let mut seeds = Vec::new();
    for row in evidence.observations() {
        if row.score < SEED_MIN_SCORE {
            continue;
        }
        let from = words.partition_point(|w| w.end <= row.start);
        let mut current: Vec<ByteSpan> = Vec::new();
        let mut previous = None;
        for &word in words[from..].iter().take_while(|w| w.start < row.end) {
            // The model may take the label in with the value under it.
            if label_word(text, word) {
                continue;
            }
            if previous.is_some_and(|end| !tokens::name_gap(&text[end..word.start]))
                && !current.is_empty()
            {
                seeds.push(Seed {
                    words: std::mem::take(&mut current),
                    source: SeedSource::Model,
                });
            }
            previous = Some(tokens::title_end(text, word).unwrap_or(word.end));
            if !structural(text, word) {
                current.push(word);
            }
        }
        if !current.is_empty() {
            seeds.push(Seed {
                words: current,
                source: SeedSource::Model,
            });
        }
    }
    Ok(seeds)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::inference::nominal_evidence::{NominalHypothesis, NominalRole};

    /// Synthetic observation of the first occurrence of each surface.
    pub(in super::super) fn evidence(text: &str, seen: &[(&str, f32)]) -> NominalEvidence {
        NominalEvidence::from_source(
            text,
            seen.iter().map(|&(surface, score)| {
                let start = text.find(surface).expect("synthetic surface");
                NominalHypothesis {
                    start,
                    end: start + surface.len(),
                    role: NominalRole::Person,
                    score,
                }
            }),
        )
        .expect("valid synthetic evidence")
    }

    fn surfaces<'a>(text: &'a str, seeds: &[Seed]) -> Vec<(SeedSource, Vec<&'a str>)> {
        seeds
            .iter()
            .map(|seed| {
                let words = seed.words.iter().map(|w| &text[w.start..w.end]).collect();
                (seed.source, words)
            })
            .collect()
    }

    #[test]
    fn titles_given_names_and_fields_read_the_written_name() {
        let text = "M. Jean de LA XYZOR, avocat.\nPauline Qorvex dit oui.\n\
                    Nom : Zentil\nNom d'usage : Vorlan\nnée Brixam à Lyon, né(e) Daxor.";
        let words = tokens::words(text);
        assert_eq!(
            surfaces(text, &deterministic(text, &words)),
            [
                (SeedSource::Title, vec!["Jean", "XYZOR"]),
                (SeedSource::GivenName, vec!["Pauline", "Qorvex"]),
                (SeedSource::Field, vec!["Zentil"]),
                (SeedSource::Field, vec!["Vorlan"]),
                (SeedSource::Field, vec!["Brixam"]),
                (SeedSource::Field, vec!["Daxor"]),
            ]
        );
    }

    #[test]
    fn a_title_run_stops_at_punctuation_and_lowercase_words() {
        let text = "Mme Xyzor, Directrice. Monsieur Qorvex demande. Maître\nZentil";
        let words = tokens::words(text);
        assert_eq!(
            surfaces(text, &deterministic(text, &words)),
            [
                (SeedSource::Title, vec!["Xyzor"]),
                (SeedSource::Title, vec!["Qorvex"]),
            ]
        );
    }

    #[test]
    fn model_spans_lose_titles_and_particles_and_split_at_punctuation() {
        let text = "Monsieur Xyzor DE Qorvex, Zentil puis Vorlan";
        let words = tokens::words(text);
        let seen = evidence(
            text,
            &[("Monsieur Xyzor DE Qorvex, Zentil", 0.9), ("Vorlan", 0.49)],
        );
        assert_eq!(
            surfaces(text, &model(text, &words, &seen).unwrap()),
            [
                (SeedSource::Model, vec!["Xyzor", "Qorvex"]),
                (SeedSource::Model, vec!["Zentil"]),
            ]
        );
        assert!(model("autre source", &[], &seen).is_err());
    }
}
