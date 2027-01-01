//! The Markdown copy of a Word document, checked as written: every paragraph
//! reads back as the approved text, and nothing else in the file comes from the
//! document.
use super::ExportError;
use anonym_core::txt::{ReplacementSpan, TxtError};
use anonym_docx::{Document, Rendered, Replacement, passage_text, render};

pub(super) fn markdown(
    document: &Document,
    approved: &str,
    edits: &[ReplacementSpan],
) -> Result<String, ExportError> {
    let replacements = edits
        .iter()
        .map(|edit| {
            Some(Replacement {
                range: edit.source.start..edit.source.end,
                with: approved.get(edit.output.start..edit.output.end)?,
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or(TxtError::Integrity)?;
    let written = render(document, &replacements).map_err(|_| ExportError::AcrossPassages)?;
    let plain = render(document, &[]).map_err(|_| TxtError::Integrity)?;

    // Where each paragraph of the reviewed text is in the approved one.
    let moved = |at: usize| {
        edits
            .iter()
            .take_while(|edit| edit.source.end <= at)
            .last()
            .map_or(Some(at), |edit| {
                (at - edit.source.end).checked_add(edit.output.end)
            })
    };
    let expected = plain
        .passages
        .iter()
        .map(|p| approved.get(moved(p.text.start)?..moved(p.text.end)?))
        .collect::<Option<Vec<_>>>()
        .ok_or(TxtError::Integrity)?;
    if expected.join("\n\n") != approved {
        return Err(TxtError::Integrity.into());
    }

    // The same document with every paragraph blanked: only fixed text is left.
    let blank: Vec<_> = plain
        .passages
        .iter()
        .filter(|p| !p.text.is_empty())
        .map(|p| Replacement {
            range: p.text.clone(),
            with: "x",
        })
        .collect();
    let blank = render(document, &blank).map_err(|_| TxtError::Integrity)?;
    check(&written, &expected, &frame(&blank))?;
    Ok(written.markdown)
}

/// Everything of the file outside its paragraphs.
fn frame(rendered: &Rendered) -> String {
    let mut frame = String::new();
    let mut at = 0;
    for passage in &rendered.passages {
        frame.push_str(
            rendered
                .markdown
                .get(at..passage.markdown.start)
                .unwrap_or(""),
        );
        frame.push('\0');
        at = passage.markdown.end;
    }
    frame.push_str(rendered.markdown.get(at..).unwrap_or(""));
    frame
}

fn check(written: &Rendered, expected: &[&str], fixed: &str) -> Result<(), ExportError> {
    let paragraphs = written.passages.len() == expected.len()
        && written.passages.iter().zip(expected).all(|(p, expected)| {
            written
                .markdown
                .get(p.markdown.clone())
                .is_some_and(|shown| passage_text(shown, p.context) == *expected)
        });
    if !paragraphs || frame(written) != fixed {
        return Err(TxtError::Integrity.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anonym_docx::{Block, Paragraph};

    #[test]
    fn a_file_which_shows_anything_else_is_refused() {
        let document = Document {
            blocks: vec![Block::Paragraph(Paragraph {
                label: None,
                text: "Mme Vorzan est là.".into(),
                notes: Vec::new(),
            })],
            warnings: Vec::new(),
        };
        let written = render(&document, &[]).unwrap();
        let expected = ["Mme Vorzan est là."];
        let fixed = frame(&written);
        assert!(check(&written, &expected, &fixed).is_ok());
        assert!(check(&written, &["Mme X est là."], &fixed).is_err());
        for (from, to) in [
            ("est là", "est là, Vorzan"),
            ("pseudonymisé\n", "pseudonymisé Vorzan\n"),
        ] {
            let mut altered = render(&document, &[]).unwrap();
            altered.markdown = altered.markdown.replacen(from, to, 1);
            // Keep the positions true, as a faulty writer would.
            let grown = altered.markdown.len() - written.markdown.len();
            let place = &mut altered.passages[0].markdown;
            if from == "est là" {
                place.end += grown;
            } else {
                *place = place.start + grown..place.end + grown;
            }
            assert!(check(&altered, &expected, &fixed).is_err(), "{to}");
        }
    }
}
