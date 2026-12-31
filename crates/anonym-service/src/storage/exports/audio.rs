//! What only an accepted transcript needs: its inspection, and the recording a
//! correction may do without.
// Reviewing and publishing exist by name, on the platforms which publish.
#![cfg_attr(
    not(all(
        feature = "nominal-dictionary",
        any(windows, all(test, target_os = "linux"))
    )),
    allow(dead_code, unused_imports)
)]
#[cfg(feature = "nominal-dictionary")]
mod carry;
#[cfg(feature = "nominal-dictionary")]
pub use carry::{Carried, Choices};

use super::*;
#[cfg(feature = "nominal-dictionary")]
use crate::audio::AudioReview;
use crate::audio::{Recording, check_recording};

/// The recording behind a draft.
#[derive(Clone, Copy)]
pub(super) struct Recorded {
    /// Its size when it was read.
    pub size: u64,
    /// A copy already published is being corrected.
    pub correction: bool,
    /// As found when the correction was opened.
    pub recording: Recording,
    /// The models which wrote the transcript.
    pub models: u64,
}

impl Recorded {
    #[cfg(any(windows, all(test, target_os = "linux")))]
    pub(super) fn reopened(draft: &TxtDraft, size: u64, models: u64) -> Self {
        Self {
            size,
            correction: true,
            models,
            recording: match check_recording(&draft.source.path, draft.digest) {
                Ok(_) => Recording::Present,
                Err(found) => found,
            },
        }
    }
}

impl TxtDraft {
    /// This draft takes over from `previous`, whose transcript the user
    /// corrected: what `previous` would have replaced, it replaces, and
    /// correcting a copy still does not take the recording.
    pub fn take_over(&mut self, previous: &TxtDraft) {
        self.corrects.clone_from(&previous.corrects);
        self.replacing.clone_from(&previous.replacing);
        if let (Some(now), Some(before)) = (&mut self.audio, &previous.audio)
            && before.correction
        {
            *now = *before;
        }
    }

    /// The accepted transcript of this draft, to be corrected again, and what
    /// became of its recording. `None` for anything but a transcript which
    /// reads back exactly.
    pub fn transcript(
        &self,
    ) -> Option<(
        crate::audio::AudioSession,
        std::collections::HashMap<u8, String>,
        Recording,
    )> {
        let recorded = self.audio.as_ref()?;
        let (session, names) = crate::audio::AudioSession::reread(
            self.text(),
            self.source.clone(),
            self.digest,
            recorded.size,
        )?;
        let recording = match check_recording(&self.source.path, self.digest) {
            Ok(_) => Recording::Present,
            Err(found) => found,
        };
        Some((session, names, recording))
    }
}

#[cfg(feature = "nominal-dictionary")]
impl TxtInspection {
    /// Detects and reviews by name the transcript the user accepted. Labels and
    /// timestamps stay outside every passage; what speech calls to ask is added
    /// as questions, and a name typed for a voice is replaced as a name.
    pub fn inspect_audio(
        self,
        review: AudioReview,
        model: &mut dyn InferenceEngine,
    ) -> Result<TxtDraft, ExportError> {
        use anonym_core::txt::nominal_dictionary::analyze_names;
        use anonym_core::txt::{Category, spoken};

        let known = self.known_names();
        let AudioReview {
            source,
            digest,
            size,
            text,
            passages,
            typed_names,
            labels,
            expected,
        } = review;
        let mut draft =
            self.inspect_projection_mode(source, digest, text.to_vec(), None, model, Route::Names)?;
        let text = std::str::from_utf8(&draft.input).map_err(|_| TxtError::InvalidEncoding)?;
        let inside = |span: &ByteSpan| {
            passages
                .iter()
                .any(|p| p.start <= span.start && span.end <= p.end)
        };

        // The names the user typed for the voices, the surest thing known: in
        // every label, and where speech writes them with a capital. A word
        // said in small letters ("la rose") is not replaced for that.
        let mut typed: Vec<ByteSpan> = labels
            .iter()
            .map(|label| ByteSpan {
                start: label.start,
                end: label.end,
            })
            .collect();
        for name in &typed_names {
            typed.extend(
                writings(text, name).into_iter().filter(|span| {
                    inside(span) && text[span.start..].starts_with(char::is_uppercase)
                }),
            );
        }
        typed.sort_unstable();
        typed.dedup();

        // Every writing of those, and of the names the dossier already holds.
        let mut names = typed.clone();
        for name in &known {
            if name.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                names.extend(writings(text, name).into_iter().filter(&inside));
            }
        }
        names.sort_unstable();
        names.dedup();

        let mut heard: Vec<String> = typed_names;
        heard.extend(known);
        heard.extend(expected);
        heard.extend(
            draft
                .report
                .person_spans()
                .filter_map(|span| text.get(span.start..span.end))
                .map(str::to_owned),
        );
        heard.sort();
        heard.dedup();

        let mut asked: Vec<(ByteSpan, Category)> = Vec::new();
        let mut variants = Vec::new();
        for passage in &passages {
            let said = &text[passage.clone()];
            let at = |span: ByteSpan| ByteSpan {
                start: span.start + passage.start,
                end: span.end + passage.start,
            };
            asked.extend(spoken::passages(said).into_iter().map(|found| {
                let category = match found.kind {
                    spoken::SpokenKind::Address | spoken::SpokenKind::PostalCode => {
                        Category::Address
                    }
                    // A date row is cut down to what the names review reads
                    // of it: the whole of what was said is asked instead.
                    spoken::SpokenKind::BirthDate => Category::SensitiveData,
                    spoken::SpokenKind::Number | spoken::SpokenKind::Letters => {
                        Category::SensitiveData
                    }
                };
                (at(found.span), category)
            }));
            variants.extend(
                spoken::near(said, &heard)
                    .into_iter()
                    .map(|found| at(found.span)),
            );
        }
        asked.extend(variants.iter().map(|&span| (span, Category::Person)));
        draft.report.add_speech(&draft.input, &names, &asked)?;
        draft.report.split_at_passages(&draft.input, &passages)?;

        // The names review takes what is said to be a person for itself, and
        // may then only list it as possibly forgotten. What it would not
        // replace of a typed name or of a variant is asked, under a category
        // it leaves to the user.
        let (unread, voiced) = {
            let analysis = analyze_names(&draft.input, &draft.report)?;
            let plan = analysis.under(&draft.input, &draft.report, &[])?.plan()?;
            let covered: Vec<ByteSpan> = plan
                .automatic
                .iter()
                .chain(&plan.pending)
                .chain(&plan.masked)
                .copied()
                .chain(plan.values.iter().map(|value| value.span))
                .collect();
            let text = std::str::from_utf8(&draft.input).map_err(|_| TxtError::InvalidEncoding)?;
            let voiced = typed.clone();
            let mut wanted = typed;
            wanted.extend(variants);
            wanted.sort_unstable();
            wanted.dedup();
            let unread: Vec<ByteSpan> = wanted
                .into_iter()
                .filter(|span| {
                    words(text, *span).any(|word| {
                        !covered
                            .iter()
                            .any(|c| c.start <= word.start && word.end <= c.end)
                    })
                })
                .collect();
            (unread, voiced)
        };
        draft
            .report
            .ask_instead(&draft.input, &unread, Category::SensitiveData, &voiced)?;
        draft.audio = Some(Recorded {
            size,
            correction: false,
            models: anonym_audio::models::SET,
            recording: Recording::Present,
        });
        Ok(draft)
    }
}

/// Where `name` is written as such, whole words only, whatever the capitals.
#[cfg(feature = "nominal-dictionary")]
fn writings(text: &str, name: &str) -> Vec<ByteSpan> {
    let wanted: Vec<char> = name.chars().flat_map(char::to_lowercase).collect();
    if !wanted.iter().any(|c| c.is_alphabetic()) {
        return Vec::new();
    }
    let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    text.char_indices()
        .filter_map(|(start, _)| {
            if !boundary(text[..start].chars().next_back()) {
                return None;
            }
            let mut left = wanted.iter().peekable();
            for (at, c) in text[start..].char_indices() {
                for lower in c.to_lowercase() {
                    if left.next() != Some(&lower) {
                        return None;
                    }
                }
                if left.peek().is_none() {
                    let end = start + at + c.len_utf8();
                    return boundary(text[end..].chars().next()).then_some(ByteSpan { start, end });
                }
            }
            None
        })
        .collect()
}

/// The words of `span`.
#[cfg(feature = "nominal-dictionary")]
fn words(text: &str, span: ByteSpan) -> impl Iterator<Item = ByteSpan> + '_ {
    text[span.start..span.end]
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(move |word| {
            let start = word.as_ptr() as usize - text.as_ptr() as usize;
            ByteSpan {
                start,
                end: start + word.len(),
            }
        })
}
