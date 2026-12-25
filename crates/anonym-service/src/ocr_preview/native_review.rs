//! Reuse positioned native text only where the rendered page corroborates it.
//! One output per OCR occurrence; disagreement never introduces a second
//! hypothesis into the transcript or claims complete native coverage.
use super::structure::{self, Notice, PageStructure, Source, SourceLine, StructuredLine};
use anonym_core::txt::{CHECK_NUMBER_NOTE, UNREAD_NUMBER_NOTE};
use unicode_normalization::UnicodeNormalization;

type Bounds = [f32; 4];
const MAX_LINES: usize = 512;
const MAX_RECHECKS: usize = 6;

fn valid([l, t, r, b]: Bounds) -> bool {
    l >= 0. && t >= 0. && l < r && t < b && r <= 1. && b <= 1.
}

fn area([l, t, r, b]: Bounds) -> f32 {
    (r - l) * (b - t)
}

fn overlap(a: Bounds, b: Bounds) -> f32 {
    (a[2].min(b[2]) - a[0].max(b[0])).max(0.) * (a[3].min(b[3]) - a[1].max(b[1])).max(0.)
}

fn union(a: Bounds, b: Bounds) -> Bounds {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn exact(a: &str, b: &str) -> bool {
    // Whitespace and NFC only. No fuzzy matching of names, digits or punctuation.
    a.nfc()
        .collect::<String>()
        .split_whitespace()
        .eq(b.nfc().collect::<String>().split_whitespace())
}

/// Replaces a rendered line only with native text accounting for the entire
/// occurrence, or for a one-to-one conflict corroborated by a fresh read of
/// the complete combined region. Initial OCR remains the coverage backstop.
pub(super) fn prefer(
    mut page: PageStructure,
    native: &[SourceLine],
    mut recheck: impl FnMut(Bounds, &str) -> bool,
) -> (PageStructure, usize) {
    if native.is_empty()
        || page.lines.is_empty()
        || native.len() > MAX_LINES
        || page.lines.len() > MAX_LINES
        || page.lines.iter().any(|l| !valid(l.bounds))
    {
        return (page, 0);
    }
    let mut groups = vec![Vec::new(); page.lines.len()];
    let mut blocked = vec![false; page.lines.len()];
    let mut unresolved = false;
    for n in native
        .iter()
        .filter(|n| valid(n.bounds) && !n.text.trim().is_empty())
    {
        let owners = page
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| overlap(n.bounds, l.bounds) >= 0.20 * area(n.bounds))
            .collect::<Vec<_>>();
        match owners.as_slice() {
            [(i, l)] if overlap(n.bounds, l.bounds) >= 0.65 * area(n.bounds) => groups[*i].push(n),
            _ => {
                unresolved = true;
                for (i, _) in owners {
                    blocked[i] = true;
                }
            }
        }
    }

    let mut output = Vec::with_capacity(page.lines.len());
    let mut count = 0;
    let mut rechecks = 0;
    for (i, line) in std::mem::take(&mut page.lines).into_iter().enumerate() {
        let g = &mut groups[i];
        g.sort_by(|a, b| a.bounds[0].total_cmp(&b.bounds[0]));
        let same_row = g.windows(2).all(|p| {
            let [_, a, right, b] = p[0].bounds;
            let [left, c, _, d] = p[1].bounds;
            // Do not turn adjacent text objects within a name or other
            // field into separate transcript lines.
            left - right >= 0.008 && b.min(d) - a.max(c) >= 0.5 * (b - a).min(d - c)
        });
        let eligible = !blocked[i] && !g.is_empty() && same_row && !line.text.trim().is_empty();
        let agreed = eligible
            && exact(
                &line.text,
                &g.iter()
                    .map(|n| n.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
        let confirmed = if eligible
            && !agreed
            && let [n] = g.as_slice()
            && overlap(n.bounds, line.bounds) >= 0.75 * area(n.bounds).max(area(line.bounds))
            && rechecks < MAX_RECHECKS
        {
            rechecks += 1;
            recheck(union(n.bounds, line.bounds), &n.text)
        } else {
            false
        };
        if (agreed || confirmed) && output.len() + g.len() + (blocked.len() - i - 1) <= MAX_LINES {
            count += g.len();
            output.extend(g.iter().map(|n| StructuredLine {
                text: n.text.clone(),
                bounds: n.bounds,
                source: Source::Native,
                start: 0,
                end: 0,
            }));
        } else {
            unresolved |= !g.is_empty();
            output.push(line);
        }
    }
    page.lines = output;
    if count > 0 {
        // Preserve the established reading order. Expand only locally within
        // a corroborated row and discard indices into the old line list.
        page.table_candidate = None;
        page.text.clear();
        for (i, line) in page.lines.iter_mut().enumerate() {
            if i != 0 {
                page.text.push('\n');
            }
            line.start = page.text.len();
            page.text.push_str(&line.text);
            line.end = page.text.len();
        }
    }
    if unresolved {
        page.notices.push(Notice::ConflictingSources);
    }
    if count > 0 || unresolved {
        page.coverage = structure::Coverage::NeedsReview;
    }
    (page, count)
}

/// Numbers read again, at most, on one page.
const MAX_REREADS: usize = 12;

/// Where the text of the PDF holds a number which the line read at its place
/// does not, that place is read once more, wider. The number is taken only if
/// this read finds it: otherwise the line says so. The text of the PDF is never
/// copied, it may be a hidden layer.
pub(super) fn flag_numbers(
    page: &mut PageStructure,
    native: &[SourceLine],
    mut reread: impl FnMut([f32; 4]) -> Option<String>,
) -> usize {
    let mut reads = 0;
    let mut corrected = false;
    let mut flagged = vec![false; page.lines.len()];
    for n in native.iter().filter(|n| valid(n.bounds)) {
        let wanted = numbers(&n.text);
        let owners: Vec<_> = page
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| valid(l.bounds))
            .map(|(i, l)| (i, overlap(n.bounds, l.bounds)))
            .filter(|&(_, shared)| shared >= 0.20 * area(n.bounds))
            .collect();
        let read: Vec<String> = owners
            .iter()
            .flat_map(|&(i, _)| numbers(&page.lines[i].text))
            .collect();
        if wanted.iter().all(|number| read.contains(number)) {
            continue;
        }
        let Some(&(at, _)) = owners.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else {
            continue;
        };
        // One number of the PDF missing, and one number read which it lacks.
        let missing: Vec<_> = wanted.iter().filter(|n| !read.contains(n)).collect();
        let line = &mut page.lines[at];
        let extra: Vec<_> = numbers_at(&line.text)
            .into_iter()
            .filter(|(_, number)| !wanted.contains(number))
            .collect();
        if let ([missing], [(range, extra)]) = (&missing[..], &extra[..])
            && line.source == Source::Ocr
            && reads < MAX_REREADS
        {
            reads += 1;
            if let Some(again) = reread(around(line.bounds, n.bounds)) {
                let found = numbers_at(&again);
                if found.iter().all(|(_, number)| number != extra)
                    && let Some((place, _)) = found.iter().find(|(_, number)| number == *missing)
                {
                    line.text
                        .replace_range(range.clone(), &again[place.clone()]);
                    corrected = true;
                    continue;
                }
            }
        }
        flagged[at] = true;
    }
    let count = flagged.iter().filter(|&&f| f).count();
    if count == 0 && !corrected {
        return 0;
    }
    page.text.clear();
    for (i, line) in page.lines.iter_mut().enumerate() {
        if flagged[i] {
            if line.text.trim().is_empty() {
                // Nothing to check: say what is missing, never the number.
                line.text = UNREAD_NUMBER_NOTE.into();
            } else {
                line.text.push(' ');
                line.text.push_str(CHECK_NUMBER_NOTE);
            }
        }
        if i != 0 {
            page.text.push('\n');
        }
        line.start = page.text.len();
        page.text.push_str(&line.text);
        line.end = page.text.len();
    }
    if count > 0 && !page.notices.contains(&Notice::ConflictingSources) {
        page.notices.push(Notice::ConflictingSources);
    }
    page.coverage = structure::Coverage::NeedsReview;
    count
}

/// The place of the line read, widened to the place of the PDF's text and by a
/// little more, where a first digit may have been left out.
fn around(read: [f32; 4], native: [f32; 4]) -> [f32; 4] {
    let height = read[3] - read[1];
    let (mut left, mut right) = (read[0], read[2]);
    // A whole row of the PDF's text is not a place.
    if native[2] - native[0] <= 2.0 * (right - left) + 4.0 * height {
        (left, right) = (left.min(native[0]), right.max(native[2]));
    }
    [
        (left - 2.0 * height).max(0.0),
        (read[1] - 0.25 * height).max(0.0),
        (right + height).min(1.0),
        (read[3] + 0.25 * height).min(1.0),
    ]
}

/// The numbers written in `text`, without the spaces of their thousands.
fn numbers(text: &str) -> Vec<String> {
    numbers_at(text)
        .into_iter()
        .map(|(_, number)| number)
        .collect()
}

/// The numbers of `text` and where they are written, each with its minus:
/// an amount taken back is written with one, before or after.
fn numbers_at(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let (offsets, chars): (Vec<usize>, Vec<char>) = text.char_indices().unzip();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let minus = |i: usize| {
        chars
            .get(i)
            .is_some_and(|c| matches!(c, '-' | '\u{2013}' | '\u{2212}'))
    };
    let joined = |i: usize| chars.get(i).is_some_and(|c| c.is_alphanumeric());
    let offset = |i: usize| offsets.get(i).copied().unwrap_or(text.len());
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        if !digit(at) {
            at += 1;
            continue;
        }
        let mut first = at;
        let mut number = String::new();
        let mut decimal = false;
        while at < chars.len() {
            if digit(at) {
                number.push(chars[at]);
            } else if !decimal && matches!(chars[at], ',' | '.') && digit(at + 1) {
                decimal = true;
                number.push(chars[at]);
            } else if !decimal
                && matches!(chars[at], ' ' | '\u{a0}' | '\u{202f}')
                && (at + 1..at + 4).all(digit)
                && !digit(at + 4)
            {
                // Thousands.
            } else {
                break;
            }
            at += 1;
        }
        let mut end = at;
        // A dash between two numbers or words is no sign.
        let before = first > 0 && minus(first - 1) && !(first > 1 && joined(first - 2));
        if before {
            first -= 1;
        }
        let after = if minus(at) && !joined(at + 1) {
            Some(at + 1)
        } else {
            // Spaced, it is a sign only where the line ends.
            (chars.get(at).is_some_and(|c| c.is_whitespace())
                && minus(at + 1)
                && at + 2 == chars.len())
            .then_some(at + 2)
        };
        if let Some(after) = after {
            end = after;
        }
        if before || after.is_some() {
            number.insert(0, '-');
        }
        found.push((offset(first)..offset(end), number));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure::{Coverage, PageKind};

    fn line(text: &str, bounds: Bounds) -> SourceLine {
        SourceLine {
            text: text.into(),
            bounds,
            source: Source::Ocr,
        }
    }

    #[test]
    fn splits_only_the_complete_verified_row_and_preserves_raster_and_offsets() {
        let row = [0.1, 0.2, 0.8, 0.25];
        let scan = line("Annexe OCR", [0.1, 0.7, 0.6, 0.75]);
        let page = structure::analyze(vec![line("Épreuve 14,25", row), scan], PageKind::Unknown);
        let native = [
            line("Épreuve", [0.1, 0.2, 0.4, 0.25]),
            line("14,25", [0.6, 0.2, 0.8, 0.25]),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("already corroborated"));
        assert_eq!(n, 2);
        assert_eq!(page.text, "Épreuve\n14,25\nAnnexe OCR");
        assert_eq!(page.lines[2].source, Source::Ocr);
        assert_eq!(page.coverage, Coverage::NeedsReview);
        assert!(
            page.lines
                .iter()
                .all(|l| page.text.get(l.start..l.end) == Some(l.text.as_str()))
        );
    }

    #[test]
    fn unmatched_text_and_an_unreadable_region_are_not_dropped() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let unknown = [0.1, 0.7, 0.5, 0.75];
        let page = structure::analyze(
            vec![line("Épreuve 14,25", bounds), line("", unknown)],
            PageKind::Unknown,
        );
        let native = [
            line("Épreuve", [0.1, 0.2, 0.4, 0.25]),
            line("Aléatoire", unknown),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("not a complete match"));
        assert_eq!(n, 0);
        assert_eq!(page.lines[0].text, "Épreuve 14,25");
        assert_eq!(page.lines[1].text, "");
        assert!(page.notices.contains(&Notice::ConflictingSources));
    }

    #[test]
    fn a_numeric_conflict_needs_an_independent_read_of_the_combined_region() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let original = || structure::analyze(vec![line("14,25", bounds)], PageKind::Unknown);
        let native = [line("14,75", bounds)];
        let (kept, n) = prefer(original(), &native, |_, _| false);
        assert_eq!((kept.text.as_str(), n), ("14,25", 0));
        let (corrected, n) = prefer(original(), &native, |b, t| b == bounds && t == "14,75");
        assert_eq!((corrected.text.as_str(), n), ("14,75", 1));
    }

    #[test]
    fn neighbouring_text_objects_do_not_split_a_name() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let page = structure::analyze(vec![line("Nora Rivière", bounds)], PageKind::Unknown);
        let native = [
            line("Nora", [0.1, 0.2, 0.40, 0.25]),
            line("Rivière", [0.404, 0.2, 0.8, 0.25]),
        ];
        let (page, n) = prefer(page, &native, |_, _| panic!("not separated"));
        assert_eq!((page.text.as_str(), n), ("Nora Rivière", 0));
    }

    #[test]
    fn equal_text_elsewhere_is_not_a_match_and_duplicate_boxes_are_ambiguous() {
        let bounds = [0.1, 0.2, 0.8, 0.25];
        let other = [0.1, 0.3, 0.8, 0.35];
        let original = || {
            structure::analyze(
                vec![line("Nora", bounds), line("Nora", other)],
                PageKind::Unknown,
            )
        };
        let (page, n) = prefer(original(), &[line("Nora", other)], |_, _| false);
        assert_eq!(n, 1);
        assert_eq!(page.lines[0].source, Source::Ocr);
        assert_eq!(page.lines[1].source, Source::Native);
        let (page, n) = prefer(
            original(),
            &[line("Nora", other), line("Nora", other)],
            |_, _| false,
        );
        assert_eq!(n, 0);
        assert_eq!(page.text, "Nora\nNora");
    }

    #[test]
    fn a_number_the_read_line_lost_is_flagged_where_it_is() {
        let at = [0.2, 0.2, 0.5, 0.25];
        let wider = [0.17, 0.2, 0.5, 0.25];
        for (read, native) in [
            ("469,50", "2 469,50"),
            ("8.5375", "18,5375"),
            ("Total 285,19", "Total 288,57"),
        ] {
            let mut page = structure::analyze(vec![line(read, at)], PageKind::Unknown);
            assert_eq!(
                flag_numbers(&mut page, &[line(native, wider)], |_| None),
                1,
                "{read}"
            );
            assert_eq!(page.lines[0].text, format!("{read} {CHECK_NUMBER_NOTE}"));
            assert_eq!(page.text, page.lines[0].text);
            assert!(page.notices.contains(&Notice::ConflictingSources));
        }
    }

    #[test]
    fn a_minus_the_read_line_lost_is_read_again_then_flagged() {
        let at = [0.2, 0.2, 0.5, 0.25];
        for (read, native) in [
            ("Absence 14,35", "Absence 14,35-"),
            ("Absence 14,35", "Absence 14,35 \u{2013}"),
            ("Retenue 14,35", "Retenue \u{2212}14,35"),
            ("Retenue 14,35-", "Retenue 14,35"),
        ] {
            let page = || structure::analyze(vec![line(read, at)], PageKind::Unknown);
            let mut lost = page();
            assert_eq!(
                flag_numbers(&mut lost, &[line(native, at)], |_| None),
                1,
                "{native}"
            );
            assert_eq!(lost.lines[0].text, format!("{read} {CHECK_NUMBER_NOTE}"));
            let mut found = page();
            let again = |_| Some(native.to_owned());
            assert_eq!(flag_numbers(&mut found, &[line(native, at)], again), 0);
            assert_eq!(found.lines[0].text, native);
        }
        // Dashes which are no sign of an amount.
        for text in [
            "Période 01/12-31/12",
            "Du 1 - 31 mars",
            "Tranche 2 - plafonnée",
            "Réf 2026-12",
        ] {
            let read = text.replace('-', "\u{2013}");
            let mut page = structure::analyze(vec![line(&read, at)], PageKind::Unknown);
            assert_eq!(flag_numbers(&mut page, &[line(text, at)], unread), 0);
        }
    }

    #[test]
    fn a_number_where_nothing_was_read_is_said_without_it() {
        let at = [0.2, 0.2, 0.5, 0.25];
        let mut page = structure::analyze(vec![line("", at)], PageKind::Unknown);
        assert_eq!(
            flag_numbers(&mut page, &[line("2 469,50", at)], |_| None),
            1
        );
        assert_eq!(page.text, anonym_core::txt::UNREAD_NUMBER_NOTE);
    }

    fn unread(_: [f32; 4]) -> Option<String> {
        panic!("nothing to read again")
    }

    #[test]
    fn a_wider_read_which_finds_the_number_replaces_the_one_it_cut() {
        let at = [0.2, 0.2, 0.5, 0.25];
        let wider = [0.17, 0.2, 0.5, 0.25];
        let original = || structure::analyze(vec![line("CSG 427,00 6,800", at)], PageKind::Unknown);
        let native = [line("CSG 2 427,00 6,800", wider)];
        let mut page = original();
        let mut asked = Vec::new();
        let flagged = flag_numbers(&mut page, &native, |bounds| {
            asked.push(bounds);
            Some("G 2 427,00 6,8".into())
        });
        assert_eq!(flagged, 0);
        assert_eq!(page.lines[0].text, "CSG 2 427,00 6,800");
        assert_eq!(page.text, page.lines[0].text);
        assert!(page.notices.is_empty());
        // One read, wider than both the line read and the place of the PDF's.
        let [[left, top, right, bottom]] = asked[..] else {
            panic!("{asked:?}")
        };
        assert!(left < wider[0] && top < at[1] && right > at[2] && bottom > at[3]);
        // Another number, the same cut one, or nothing: the line and its note.
        for again in [
            Some("12 427,00"),
            Some("427,00"),
            Some("2 427,00 427,00"),
            None,
        ] {
            let mut page = original();
            assert_eq!(
                flag_numbers(&mut page, &native, |_| again.map(Into::into)),
                1
            );
            assert_eq!(
                page.lines[0].text,
                format!("CSG 427,00 6,800 {CHECK_NUMBER_NOTE}")
            );
        }
    }

    #[test]
    fn numbers_read_as_the_pdf_has_them_are_not_flagged() {
        let row = [0.1, 0.2, 0.8, 0.25];
        let left = [0.1, 0.2, 0.4, 0.25];
        let right = [0.5, 0.2, 0.8, 0.25];
        // One native line over two read boxes, thousands written without space.
        let mut page = structure::analyze(
            vec![line("Période 2469,50", left), line("2 001,12", right)],
            PageKind::Unknown,
        );
        let before = page.text.clone();
        assert_eq!(
            flag_numbers(&mut page, &[line("Période 2 469,50 2 001,12", row)], unread),
            0
        );
        assert_eq!(page.text, before);
        // Text with no number, and a number far from any line.
        let native = [line("Rubrique", left), line("99,03", [0.1, 0.8, 0.4, 0.85])];
        assert_eq!(flag_numbers(&mut page, &native, unread), 0);
    }
}
