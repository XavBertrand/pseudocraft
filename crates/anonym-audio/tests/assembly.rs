//! Properties of the assembly, on many invented meetings.

use std::collections::HashMap;

use anonym_audio::{
    Assembly, Content, Format, Speaker, Transcript, VoiceSpan, Word, assemble, render,
};

struct Random(u64);

impl Random {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit.max(1)
    }
}

fn word(text: &str, start_ms: u64, end_ms: u64) -> Word {
    Word {
        text: text.into(),
        start_ms,
        end_ms,
    }
}

fn span(voice: u32, start_ms: u64, end_ms: u64) -> VoiceSpan {
    VoiceSpan {
        voice,
        start_ms,
        end_ms,
    }
}

/// Words and voices that need not agree: overlaps, holes, odd times, many voices.
fn meeting(random: &mut Random) -> (Vec<Word>, Vec<VoiceSpan>) {
    let mut words = Vec::new();
    let mut at = 0;
    for index in 0..random.below(200) {
        let long = random.below(20) == 0;
        at += random.below(if long { 30_000 } else { 400 });
        let start = at.saturating_sub(random.below(200));
        let end = (start + random.below(900)).saturating_sub(random.below(50));
        words.push(word(&format!("m{index}"), start, end));
    }
    let voices = 1 + random.below(7);
    let spans = (0..random.below(40))
        .map(|_| {
            let start = random.below(at + 10_000);
            span(
                random.below(voices) as u32,
                start,
                start + random.below(20_000),
            )
        })
        .collect();
    (words, spans)
}

fn written(transcript: &Transcript) -> Vec<Word> {
    transcript
        .paragraphs
        .iter()
        .filter_map(|p| match &p.content {
            Content::Words(words) => Some(words.iter().map(|w| w.word.clone())),
            Content::NotTranscribed { .. } => None,
        })
        .flatten()
        .collect()
}

#[test]
fn no_word_is_lost_or_moved() {
    let mut random = Random(1);
    for _ in 0..3_000 {
        let (words, spans) = meeting(&mut random);
        let transcript = assemble(&words, &spans, Assembly::default());
        assert_eq!(written(&transcript), words);
        for format in [Format::Text, Format::Markdown] {
            let rendered = render(&transcript, &HashMap::new(), format);
            let tokens: Vec<&str> = rendered
                .text
                .split_whitespace()
                .filter(|t| t.starts_with('m') && t[1..].parse::<u32>().is_ok())
                .collect();
            assert_eq!(tokens, words.iter().map(|w| &w.text).collect::<Vec<_>>());
            for range in &rendered.protected {
                assert!(rendered.text.get(range.clone()).is_some());
            }
        }
    }
}

#[test]
fn voices_are_numbered_by_appearance_and_at_most_four() {
    let mut random = Random(2);
    for _ in 0..3_000 {
        let (words, spans) = meeting(&mut random);
        let mut highest = 0;
        for paragraph in assemble(&words, &spans, Assembly::default()).paragraphs {
            if let Speaker::Voice(number) = paragraph.speaker {
                assert!(number <= highest + 1 && (1..=4).contains(&number));
                highest = highest.max(number);
            }
        }
    }
}

/// Speech left without words is reported, whatever surrounds it.
#[test]
fn a_skipped_passage_is_never_silent() {
    let mut random = Random(3);
    let options = Assembly::default();
    for _ in 0..3_000 {
        // Twenty-second turns, fully written except one hole.
        let length = 40_000 + random.below(60_000);
        let lost = 2_700 + random.below(10_000);
        let from = random.below(length - lost);
        let spans: Vec<VoiceSpan> = (0..length.div_ceil(20_000))
            .map(|turn| {
                span(
                    (turn % 2) as u32,
                    turn * 20_000,
                    ((turn + 1) * 20_000).min(length),
                )
            })
            .collect();
        let words: Vec<Word> = (0..length / 400)
            .map(|i| word("oui", i * 400, i * 400 + 350))
            .filter(|w| w.end_ms <= from || w.start_ms >= from + lost)
            .collect();
        let found = assemble(&words, &spans, options)
            .paragraphs
            .iter()
            .any(|p| {
                matches!(p.content, Content::NotTranscribed { end_ms }
                if p.start_ms < from + lost && end_ms > from)
            });
        assert!(found, "length {length}, lost {lost} from {from}");
    }
}

#[test]
fn a_fully_written_meeting_reports_nothing() {
    let words: Vec<Word> = (0..100)
        .map(|i| word("oui", i * 500, i * 500 + 300))
        .collect();
    let spans = [span(0, 0, 50_000)];
    let transcript = assemble(&words, &spans, Assembly::default());
    assert_eq!(transcript.paragraphs.len(), 1);
    // A stretched word must not hide what was lost after it.
    let words = [word("alors", 0, 60_000), word("voilà", 60_000, 60_300)];
    let spans = [span(0, 0, 60_300)];
    let transcript = assemble(&words, &spans, Assembly::default());
    assert!(
        transcript
            .paragraphs
            .iter()
            .any(|p| matches!(p.content, Content::NotTranscribed { .. }))
    );
}

#[test]
fn renders_turns_overlaps_and_markers() {
    let words = [
        word("Bonjour,", 1_000, 1_500),
        word("Madame.", 1_600, 2_000),
        word("Bonjour.", 2_600, 3_000),
        word("Oui", 3_100, 3_400),
        word("Merci.", 754_000, 754_500),
    ];
    let spans = [
        span(7, 900, 2_100),
        span(3, 2_500, 3_500),
        span(7, 3_050, 3_300),
        span(3, 10_000, 20_000),
        span(7, 753_900, 754_600),
    ];
    let transcript = assemble(&words, &spans, Assembly::default());
    let rendered = render(&transcript, &HashMap::new(), Format::Text);
    assert_eq!(
        rendered.text,
        "[00:00:01] Intervenant 1 : Bonjour, Madame.\n\n\
         [00:00:02] Intervenant 2 : Bonjour. Oui\n\n\
         [00:00:10] Intervenant 2 : [passage non transcrit]\n\n\
         [00:12:34] Intervenant 1 : Merci.\n"
    );
    // The word said while two voices were heard is marked, and kept.
    let Content::Words(second) = &transcript.paragraphs[1].content else {
        panic!("words expected");
    };
    assert!(!second[0].uncertain && second[1].uncertain);

    let names = HashMap::from([(1, "M. Test\n[00:00:00] *".to_owned())]);
    let markdown = render(&transcript, &names, Format::Markdown);
    assert!(
        markdown
            .text
            .starts_with("**[00:00:01] M. Test \\[00:00:00\\] \\***")
    );
    // A typed name is reviewed like any other; labels and times are not.
    assert!(
        markdown
            .protected
            .iter()
            .all(|r| !markdown.text[r.clone()].contains("Test"))
    );
}

/// A transcriber can write words over silence: with no voice near they are
/// never dropped unseen, and are shown as a passage to check.
#[test]
fn words_without_any_voice_are_kept() {
    let words = [word("seul", 0, 400)];
    let transcript = assemble(&words, &[], Assembly::default());
    assert!(matches!(
        &transcript.paragraphs[0].content,
        Content::Words(words) if words[0].uncertain
    ));
    assert_eq!(
        render(&transcript, &HashMap::new(), Format::Text).text,
        "[00:00:00] Intervenant inconnu : seul\n"
    );
    assert!(
        assemble(&[], &[], Assembly::default())
            .paragraphs
            .is_empty()
    );
}

/// The separation trims turns: a word just outside a single voice is not doubtful.
#[test]
fn a_word_at_the_edge_of_one_voice_is_certain() {
    let words = [
        word("un", 1_100, 1_300),
        word("deux", 3_000, 3_200),
        word("trois", 9_000, 9_200),
    ];
    let spans = [
        span(0, 0, 1_000),
        span(1, 3_400, 4_000),
        span(0, 3_300, 3_350),
    ];
    let transcript = assemble(&words, &spans, Assembly::default());
    let uncertain: Vec<bool> = transcript
        .paragraphs
        .iter()
        .filter_map(|p| match &p.content {
            Content::Words(words) => Some(words.iter().map(|w| w.uncertain)),
            Content::NotTranscribed { .. } => None,
        })
        .flatten()
        .collect();
    // Near one voice only; between two voices; far from any.
    assert_eq!(uncertain, [false, true, true]);
}

#[test]
fn the_markdown_of_the_plain_text_is_the_markdown_of_the_transcript() {
    let turn = |start_ms, voice, text: Option<&str>| anonym_audio::Turn {
        start_ms,
        voice,
        text: text.map(str::to_owned),
    };
    let names = HashMap::from([(2, "Me Sorel_A".to_owned())]);
    let turns = [
        turn(0, Some(1), Some("Bonjour [ici] : 2*3 <ok>")),
        turn(61_000, Some(2), Some("Oui.\n\nNon.")),
        turn(70_000, None, None),
        turn(80_000, Some(1), Some("   ")),
    ];
    let plain = anonym_audio::render_turns(&turns, &names);
    let written = anonym_audio::markdown(&plain.text).unwrap();
    assert_eq!(
        written,
        "**[00:00:00] Intervenant 1** : Bonjour \\[ici\\] : 2\\*3 \\<ok\\>\n\n\
         **[00:01:01] Me Sorel\\_A** : Oui. Non.\n\n\
         **[00:01:10] Intervenant inconnu** : \\[passage non transcrit\\]\n"
            .replace("\\[passage non transcrit\\]", "\\[passage non transcrit]")
    );
    // Passages are what was said and the typed name, in order, apart from
    // every protected range.
    let shown: Vec<&str> = plain
        .passages
        .iter()
        .map(|p| &plain.text[p.clone()])
        .collect();
    assert_eq!(
        shown,
        ["Bonjour [ici] : 2*3 <ok>", "Me Sorel_A", "Oui. Non."]
    );
    for passage in &plain.passages {
        assert!(
            plain
                .protected
                .iter()
                .all(|p| p.end <= passage.start || passage.end <= p.start)
        );
    }
    assert_eq!(anonym_audio::markdown("sans libellé"), None);
}
