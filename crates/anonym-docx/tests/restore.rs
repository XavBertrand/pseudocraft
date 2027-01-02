//! Every document and value here is invented and assembled by the test.

use std::collections::BTreeMap;

use anonym_docx::{DocxError, Place, Restoration, RestoreError, Search, Untreated, read, restore};
use craft_zip::{Archive, Compression, Limits, Writer};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// Pseudonym and real value.
const NAMES: [(&str, &str); 4] = [
    ("Zarvil Quenot", "Paul Vernet"),
    ("SARL Brumelle", "SARL Orvale & <Fils>"),
    (
        "3 rue des Ormes\n74200 Valombre\nCedex 9",
        "17 rue des Tilleuls\n74210 Vornelles\nCedex 2",
    ),
    ("quenot@exemple.invalid", "p.vernet@cabinet.invalid"),
];

/// What the final control looks for: each fake name and its words.
fn marks() -> Vec<String> {
    let words = ["Zarvil", "Quenot", "Brumelle", "Ormes", "Valombre"];
    NAMES
        .iter()
        .flat_map(|(fake, _)| fake.lines())
        .chain(words)
        .map(str::to_owned)
        .collect()
}

/// Longest first, at word boundaries; "ZARVIL QUENOT" is only proposed.
fn find(text: &str) -> Search {
    let mut search = Search::default();
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    let mut pairs = NAMES.to_vec();
    pairs.sort_by_key(|(fake, _)| std::cmp::Reverse(fake.len()));
    let shouted = [("ZARVIL QUENOT", "Paul Vernet")];
    for (list, sure) in [(pairs.as_slice(), true), (&shouted[..], false)] {
        for &(fake, real) in list {
            for (start, _) in text.match_indices(fake) {
                let range = start..start + fake.len();
                let free = !search
                    .places
                    .iter()
                    .any(|p| p.range.start < range.end && range.start < p.range.end);
                if free
                    && edge(text[..start].chars().next_back())
                    && edge(text[range.end..].chars().next())
                {
                    let place = Place {
                        range,
                        original: real.into(),
                        others: Vec::new(),
                        links: Vec::new(),
                    };
                    if sure {
                        search.places.push(place);
                    } else {
                        search.doubtful.push(place);
                    }
                }
            }
        }
    }
    search.places.sort_by_key(|p| p.range.start);
    search
}

fn namespaces() -> String {
    format!(
        r#"xmlns:w="{W}" xmlns:r="{R}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:v="urn:schemas-microsoft-com:vml""#
    )
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn run(text: &str) -> String {
    format!(
        r#"<w:r><w:t xml:space="preserve">{}</w:t></w:r>"#,
        esc(text)
    )
}

fn para(inner: &str) -> String {
    format!("<w:p>{inner}</w:p>")
}

fn p(text: &str) -> String {
    para(&run(text))
}

fn cell(inner: &str) -> String {
    format!("<w:tbl><w:tr><w:tc>{inner}</w:tc></w:tr></w:tbl>")
}

struct Doc {
    body: String,
    parts: Vec<(&'static str, &'static str, String)>,
    link: Option<&'static str>,
}

fn doc(body: impl Into<String>) -> Doc {
    Doc {
        body: body.into(),
        parts: Vec::new(),
        link: None,
    }
}

impl Doc {
    fn build(&self) -> Vec<u8> {
        let mut types = String::from(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        );
        let mut rels = String::from(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (i, (name, kind, _)) in self.parts.iter().enumerate() {
            if !kind.is_empty() {
                types += &format!(
                    r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
                );
                let target = name.trim_start_matches("word/");
                rels +=
                    &format!(r#"<Relationship Id="p{i}" Type="{R}/{kind}" Target="{target}"/>"#);
            }
        }
        if let Some(link) = self.link {
            rels += &format!(
                r#"<Relationship Id="l" Type="{R}/hyperlink" Target="{link}" TargetMode="External"/>"#
            );
        }
        types += "</Types>";
        rels += "</Relationships>";
        let mut writer = Writer::new();
        let mut add = |name: &str, data: &str| {
            writer
                .add(name, data.as_bytes(), Compression::Deflated)
                .unwrap();
        };
        add("[Content_Types].xml", &types);
        add(
            "_rels/.rels",
            &format!(
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#
            ),
        );
        add(
            "word/document.xml",
            &format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<w:document {}><w:body>{}</w:body></w:document>",
                namespaces(),
                self.body
            ),
        );
        add("word/_rels/document.xml.rels", &rels);
        for (name, _, content) in &self.parts {
            add(name, content);
        }
        writer.finish().unwrap()
    }
}

fn part(bytes: &[u8], name: &str) -> String {
    let limits = Limits {
        max_entries: 100,
        max_total_bytes: 64 << 20,
    };
    let data = Archive::open(bytes, limits)
        .unwrap()
        .read(name, 16 << 20)
        .unwrap()
        .unwrap();
    String::from_utf8(data).unwrap()
}

fn restored(bytes: &[u8]) -> Restoration {
    restore(bytes, &find, &marks(), &BTreeMap::new()).unwrap()
}

/// The document part, restored.
fn body(source: &str) -> String {
    part(&restored(&doc(source).build()).bytes, "word/document.xml")
}

#[test]
fn a_name_cut_in_three_takes_the_formatting_of_its_first_character() {
    let source = para(
        r#"<w:r><w:t xml:space="preserve">Mme Zar</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>vil Que</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:i/></w:rPr><w:t>not signe.</w:t></w:r>"#,
    );
    let expected = para(
        r#"<w:r><w:t xml:space="preserve">Mme Paul Vernet</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t></w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:i/></w:rPr><w:t xml:space="preserve"> signe.</w:t></w:r>"#,
    );
    let written = body(&source);
    assert!(written.contains(&expected), "{written}");
}

#[test]
fn a_document_without_a_replacement_is_the_very_same() {
    let bytes = doc(p("Rien à rétablir ici.") + &p("Paul Vernet")).build();
    let result = restored(&bytes);
    assert_eq!(result.bytes, bytes);
    assert!(result.values.is_empty() && result.passages == 0 && result.doubts.is_empty());
}

/// What a fake document reads once restored is what the real one reads,
/// however its texts are cut into runs.
#[test]
fn any_cut_into_runs_restores_the_real_texts() {
    let mut seed = 0x9e37_79b9_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let sentences = [
        "Zarvil Quenot signe.",
        "La SARL Brumelle et Zarvil Quenot.",
        "Écrire à quenot@exemple.invalid, merci.",
        "SARL Brumelle",
        "Aucun nom ici — été, cœur & <chevrons>.",
    ];
    for round in 0..300 {
        let (mut fake, mut real) = (String::new(), String::new());
        for _ in 0..1 + random(5) {
            let sentence = sentences[random(sentences.len())];
            let mut true_one = sentence.to_owned();
            for (name, value) in NAMES {
                true_one = true_one.replace(name, value);
            }
            let chars: Vec<char> = sentence.chars().collect();
            let (mut runs, mut at) = (String::new(), 0);
            while at < chars.len() {
                let length = (1 + random(5)).min(chars.len() - at);
                let piece: String = chars[at..at + length].iter().collect();
                at += length;
                let style = ["", "<w:rPr><w:b/></w:rPr>", "<w:rPr><w:i/></w:rPr>"][random(3)];
                runs += &run(&piece).replace("<w:r>", &format!("<w:r>{style}"));
                if random(4) == 0 {
                    runs +=
                        r#"<w:proofErr w:type="spellEnd"/><w:bookmarkStart w:id="1" w:name="b"/>"#;
                }
            }
            let (fake_one, true_one) = (para(&runs), p(&true_one));
            if random(3) == 0 {
                fake += &cell(&fake_one);
                real += &cell(&true_one);
            } else {
                fake += &fake_one;
                real += &true_one;
            }
        }
        let source = doc(fake).build();
        let result = restored(&source);
        assert_eq!(
            read(&result.bytes).unwrap().blocks,
            read(&doc(real).build()).unwrap().blocks,
            "round {round}"
        );
        let (before, after) = (
            part(&source, "word/document.xml"),
            part(&result.bytes, "word/document.xml"),
        );
        for mark in ["<w:p>", "<w:r>", "<w:tc>", "<w:rPr>", "<w:proofErr"] {
            assert_eq!(
                before.matches(mark).count(),
                after.matches(mark).count(),
                "{mark}"
            );
        }
    }
}

#[test]
fn every_place_of_a_name_is_restored() {
    let cut = format!("{}{}", run("Zarvil Que"), run("not"));
    let both = para(&run("Zarvil Quenot")) + &para(&cut);
    let textbox = format!(
        "<w:p><w:r><w:pict><v:shape alt=\"Zarvil Quenot\"><v:textbox><w:txbxContent>{both}</w:txbxContent></v:textbox></v:shape></w:pict></w:r>{}</w:p>",
        run("Zarvil Quenot")
    );
    let tracked = para(&format!(
        r#"<w:ins w:id="1" w:author="Zarvil Quenot">{cut}</w:ins><w:del w:id="2" w:author="X"><w:r><w:delText>SARL Bru</w:delText></w:r><w:r><w:delText>melle</w:delText></w:r></w:del>"#
    ));
    let field = para(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "mailto:quenot@exe</w:instrText></w:r><w:r><w:instrText>mple.invalid" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
    );
    let list = format!(r#"<w:p><w:pPr><w:numPr><w:numId w:val="1"/></w:numPr></w:pPr>{cut}</w:p>"#);
    let mut source = doc(format!(
        "{both}{}{textbox}{tracked}{field}{list}",
        cell(&both)
    ));
    let ns = namespaces();
    for (name, kind, root) in [
        ("word/header1.xml", "header", "hdr"),
        ("word/footer1.xml", "footer", "ftr"),
        ("word/footnotes.xml", "footnotes", "footnotes"),
        ("word/comments.xml", "comments", "comments"),
    ] {
        let inner = match kind {
            "footnotes" => format!(r#"<w:footnote w:id="1">{both}</w:footnote>"#),
            "comments" => {
                format!(r#"<w:comment w:id="0" w:author="Zarvil Quenot">{both}</w:comment>"#)
            }
            _ => both.clone(),
        };
        source
            .parts
            .push((name, kind, format!("<w:{root} {ns}>{inner}</w:{root}>")));
    }
    source.parts.push((
        "docProps/core.xml",
        "",
        r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Dossier Zarvil Quenot</dc:title><dc:subject>SARL Brumelle</dc:subject><cp:keywords>Zarvil Quenot</cp:keywords></cp:coreProperties>"#.into(),
    ));
    source.parts.push((
        "word/charts/chart1.xml",
        "",
        r#"<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:v>Zarvil Quenot</c:v><a:p><a:r><a:rPr b="1"/><a:t>Zarvil Que</a:t></a:r><a:r><a:t>not</a:t></a:r></a:p></c:chartSpace>"#.into(),
    ));
    source.link = Some("mailto:quenot%40exemple.invalid?subject=Dossier%20SARL%20Brumelle");
    let names: Vec<_> = source.parts.iter().map(|p| p.0).collect();
    let result = restored(&source.build());
    for name in names.into_iter().chain(["word/document.xml"]) {
        let written = part(&result.bytes, name);
        assert!(
            !written.contains("Zarvil") && !written.contains("Brumelle"),
            "{name}: {written}"
        );
        assert!(written.contains("Vernet"), "{name}: {written}");
    }
    let links = part(&result.bytes, "word/_rels/document.xml.rels");
    assert!(
        links.contains(
            "mailto:p.vernet@cabinet.invalid?subject=Dossier%20SARL%20Orvale%20%26%20%3CFils%3E"
        ),
        "{links}"
    );
    assert!(result.doubts.is_empty(), "{:?}", result.doubts);
}

const FAKE: [&str; 3] = ["3 rue des Ormes", "74200 Valombre", "Cedex 9"];
const REAL: [&str; 3] = ["17 rue des Tilleuls", "74210 Vornelles", "Cedex 2"];

#[test]
fn an_address_one_paragraph_per_line_is_restored_line_by_line() {
    let styled = |lines: [&str; 3]| {
        format!(
            r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr>{}</w:p>{}<w:bookmarkEnd w:id="1"/><w:p><w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">{}</w:t></w:r></w:p>"#,
            run(lines[0]),
            p(lines[1]),
            lines[2]
        )
    };
    for wrap in [
        |inner: String| inner,
        |inner: String| cell(&inner),
        |inner: String| {
            format!(
                "<w:p><w:r><w:pict><v:shape><v:textbox><w:txbxContent>{inner}</w:txbxContent></v:textbox></v:shape></w:pict></w:r></w:p>"
            )
        },
    ] {
        let result = restored(&doc(wrap(styled(FAKE))).build());
        let written = part(&result.bytes, "word/document.xml");
        assert!(written.contains(&wrap(styled(REAL))), "{written}");
        assert!(result.doubts.is_empty(), "{:?}", result.doubts);
        assert_eq!(result.values.len(), 1);
        assert_eq!(result.values[0].1, 1);
    }
}

#[test]
fn an_address_over_paragraphs_which_do_not_fit_is_asked() {
    for source in [
        p(&format!("Domicile : {}", FAKE[0])) + &p(FAKE[1]) + &p(FAKE[2]),
        p(FAKE[0]) + &p(FAKE[1]) + &p(&format!("{}, France", FAKE[2])),
    ] {
        let bytes = doc(source).build();
        let asked = restored(&bytes);
        assert_eq!(asked.bytes, bytes);
        assert_eq!(asked.doubts.len(), 1, "{:?}", asked.doubts);
        assert_eq!(asked.doubts[0].choices, [NAMES[2].1]);
        let taken = restore(
            &bytes,
            &find,
            &marks(),
            &BTreeMap::from([(asked.doubts[0].id, 0)]),
        )
        .unwrap();
        let written = part(&taken.bytes, "word/document.xml");
        for line in REAL {
            assert!(written.contains(line), "{written}");
        }
        assert!(!written.contains("Valombre"), "{written}");
        assert_eq!(written.matches("<w:p>").count(), 3);
    }
    // Lines apart from each other, or in two cells, are not one address.
    for source in [
        p(FAKE[0]) + &p("autre") + &p(FAKE[1]) + &p(FAKE[2]),
        cell(&p(FAKE[0])) + &p(FAKE[1]) + &p(FAKE[2]),
    ] {
        let bytes = doc(source).build();
        assert_eq!(restored(&bytes).bytes, bytes);
    }
}

#[test]
fn a_break_in_a_value_is_a_word_break_and_breaks_in_a_replacement_leave() {
    let source = para(
        r#"<w:r><w:t>3 rue des Ormes</w:t><w:br/><w:t>74200 Valombre</w:t><w:br/><w:t>Cedex 9</w:t></w:r>"#,
    );
    let written = body(&source);
    assert!(
        written.contains(r#"<w:t xml:space="preserve">17 rue des Tilleuls</w:t><w:br/><w:t xml:space="preserve">74210 Vornelles</w:t><w:br/><w:t xml:space="preserve">Cedex 2</w:t><w:t></w:t>"#),
        "{written}"
    );
    let mut source = doc(p("x"));
    source.parts.push((
        "word/diagrams/data1.xml",
        "",
        r#"<a:p xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:r><a:rPr b="1"/><a:t>3 rue des Ormes</a:t></a:r><a:br/><a:r><a:t>74200 Valombre</a:t></a:r><a:br/><a:r><a:t>Cedex 9</a:t></a:r></a:p>"#.into(),
    ));
    let written = part(&restored(&source.build()).bytes, "word/diagrams/data1.xml");
    assert!(
        written.contains(r#"<a:r><a:rPr b="1"/><a:t>17 rue des Tilleuls</a:t></a:r><a:br/><a:r><a:rPr b="1"/><a:t>74210 Vornelles</a:t></a:r>"#),
        "{written}"
    );
}

#[test]
fn a_doubtful_writing_is_only_taken_on_request() {
    let bytes = doc(p("ZARVIL QUENOT et Zarvil Quenot")).build();
    let asked = restored(&bytes);
    let written = part(&asked.bytes, "word/document.xml");
    assert!(
        written.contains("ZARVIL QUENOT et Paul Vernet"),
        "{written}"
    );
    assert_eq!(asked.doubts.len(), 1);
    assert_eq!(asked.doubts[0].written, "ZARVIL QUENOT");
    assert!(
        format!(
            "{}{}{}",
            asked.doubts[0].before, asked.doubts[0].written, asked.doubts[0].after
        )
        .contains("et Zarvil")
    );
    let taken = restore(&bytes, &find, &marks(), &BTreeMap::from([(0, 0)])).unwrap();
    assert_eq!(taken.values, [("Paul Vernet".to_owned(), 2)]);
}

#[test]
fn a_doubt_in_a_tracked_paragraph_is_asked_once() {
    let source = para(&format!(
        r#"{}<w:ins w:id="1">{}</w:ins>"#,
        run("ZARVIL QUENOT "),
        run("ajout")
    ));
    assert_eq!(restored(&doc(source).build()).doubts.len(), 1);
}

#[test]
fn what_is_not_read_is_said() {
    let mut source = doc(p("Zarvil Quenot"));
    source
        .parts
        .push(("word/media/image1.png", "", "png".into()));
    source
        .parts
        .push(("word/embeddings/classeur.xlsx", "", "PK".into()));
    source.parts.push((
        "customXml/item1.xml",
        "",
        "<a><b>Zarvil Quenot</b></a>".into(),
    ));
    let result = restored(&source.build());
    assert_eq!(
        result.untreated,
        [
            (Untreated::Image, 1),
            (Untreated::ChartWorkbook, 1),
            (Untreated::UnreadPart, 1)
        ]
    );
}

#[test]
fn what_cannot_be_opened_is_refused() {
    for (bytes, error) in [
        (b"texte".to_vec(), DocxError::NotDocx),
        (vec![0xD0, 0xCF, 0x11, 0xE0, 0], DocxError::LegacyFormat),
        (b"PK\x03\x04abime".to_vec(), DocxError::Damaged),
    ] {
        assert_eq!(
            restore(&bytes, &find, &marks(), &BTreeMap::new()),
            Err(RestoreError::Document(error))
        );
    }
}

#[test]
fn a_blank_paragraph_does_not_part_the_lines_of_a_value() {
    let source = p(FAKE[0]) + &p("") + &p(FAKE[1]) + &p(" ") + &p(FAKE[2]);
    let result = restored(&doc(source).build());
    let written = part(&result.bytes, "word/document.xml");
    for line in REAL {
        assert!(written.contains(line), "{written}");
    }
    assert!(
        result.doubts.is_empty() && result.remaining.is_empty(),
        "{result:?}"
    );
}

/// The text a break reopens keeps the name of its element.
#[test]
fn a_value_of_several_lines_in_deleted_text() {
    let source = para(
        r#"<w:del w:id="1"><w:r><w:delText>3 rue des Ormes</w:delText><w:br/><w:delText>74200 Valombre</w:delText><w:br/><w:delText>Cedex 9</w:delText></w:r></w:del>"#,
    );
    let written = body(&source);
    assert!(
        written.contains(r#"<w:delText xml:space="preserve">74210 Vornelles</w:delText><w:br/>"#),
        "{written}"
    );
}

#[test]
fn two_views_which_disagree_are_counted_and_the_leftover_too() {
    // Shown: "Zarvil Quex". Before the change: "Zarvil Quenot".
    let source = para(&format!(
        r#"{}<w:del w:id="1"><w:r><w:delText>not</w:delText></w:r></w:del><w:ins w:id="2">{}</w:ins>"#,
        run("Zarvil Que"),
        run("x")
    ));
    let whole = |text: &str| {
        let mut search = Search::default();
        for (written, value) in [("Zarvil Quenot", "Paul Vernet"), ("Zarvil", "Marc")] {
            if let Some(start) = text.find(written) {
                search.places.push(Place {
                    range: start..start + written.len(),
                    original: value.into(),
                    others: Vec::new(),
                    links: Vec::new(),
                });
                break;
            }
        }
        search
    };
    let result = restore(&doc(source).build(), &whole, &marks(), &BTreeMap::new()).unwrap();
    assert_eq!(result.conflicts, 1, "{result:?}");
    // A search which only proposes on the result leaves its match counted.
    let silent = |text: &str| {
        let mut search = Search::default();
        if let Some(start) = text.find("Zarvil") {
            search.removed.push(start..start);
            search.places.push(Place {
                range: start..start + 6,
                original: "Zarvil".into(),
                others: Vec::new(),
                links: Vec::new(),
            });
        }
        search
    };
    let bytes = doc(p("Zarvil") + &p("Zarvil")).build();
    let result = restore(&bytes, &silent, &marks(), &BTreeMap::new()).unwrap();
    assert!(
        result.remaining.is_empty(),
        "what was put in is not a leftover"
    );
}

#[test]
fn a_replacement_found_only_once_written_is_counted() {
    // The search misses the name until its neighbour has been restored.
    let late = |text: &str| {
        let mut search = Search::default();
        let (written, value) = if text.contains("Zarvil") {
            ("Zarvil", "Paul")
        } else {
            ("Quenot", "Vernet")
        };
        if let Some(start) = text.find(written) {
            search.places.push(Place {
                range: start..start + written.len(),
                original: value.into(),
                others: Vec::new(),
                links: Vec::new(),
            });
        }
        search
    };
    let result = restore(
        &doc(p("Zarvil Quenot")).build(),
        &late,
        &marks(),
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(result.remaining.len(), 1, "{result:?}");
}

#[test]
fn a_replacement_number_left_under_another_punctuation_is_said() {
    let marks = ["00 33 76 38 72", "FR00 0000 0012 3456 7890 123"].map(String::from);
    let nothing = |_: &str| Search::default();
    for written in [
        "00 33 76 38 72",
        "00.33.76.38.72",
        "00-33-76-38-72",
        "0033763872",
        "00\u{a0}33/76 38,72",
        "FR0000000012345678 90123",
    ] {
        let source = doc(p(&format!("Rappeler au {written}."))).build();
        let result = restore(&source, &nothing, &marks, &BTreeMap::new()).unwrap();
        let left: Vec<_> = result
            .remaining
            .iter()
            .map(|l| l.written.as_str())
            .collect();
        assert_eq!(left, [written], "{written}");
    }
    let source = doc(p("Article 33, page 76 sur 38.")).build();
    let result = restore(&source, &nothing, &marks, &BTreeMap::new()).unwrap();
    assert!(result.remaining.is_empty(), "{result:?}");
}

#[test]
fn a_thumbnail_is_its_own_kind() {
    let mut source = doc(p("Zarvil Quenot"));
    source
        .parts
        .push(("docProps/thumbnail.jpeg", "", "jpg".into()));
    assert_eq!(
        restored(&source.build()).untreated,
        [(Untreated::Thumbnail, 1)]
    );
}

#[test]
fn the_chosen_value_of_several_is_applied_and_none_by_default() {
    let find = |text: &str| {
        let mut search = Search::default();
        if let Some(start) = text.find("G. Quex") {
            search.doubtful.push(Place {
                range: start..start + 7,
                original: "S. Vernet".into(),
                others: vec!["Y. Vernet".into()],
                links: Vec::new(),
            });
        }
        search
    };
    let bytes = doc(p("Signé G. Quex.")).build();
    let asked = restore(&bytes, &find, &marks(), &BTreeMap::new()).unwrap();
    assert_eq!(asked.doubts[0].choices, ["S. Vernet", "Y. Vernet"]);
    assert_eq!(asked.bytes, bytes);
    let taken = restore(&bytes, &find, &marks(), &BTreeMap::from([(0, 1)])).unwrap();
    assert!(part(&taken.bytes, "word/document.xml").contains("Y. Vernet."));
    let outside = restore(&bytes, &find, &marks(), &BTreeMap::from([(0, 2)])).unwrap();
    assert_eq!(outside.bytes, bytes);
}

/// Every element a run or a paragraph may hold between two texts: the name
/// before it and the name after it are each put back or told.
const BETWEEN: [&str; 24] = [
    "<w:tab/>",
    r#"<w:ptab w:alignment="right" w:relativeTo="margin" w:leader="none"/>"#,
    "<w:br/>",
    r#"<w:br w:type="page"/>"#,
    "<w:cr/>",
    "<w:noBreakHyphen/>",
    "<w:softHyphen/>",
    r#"<w:sym w:font="Wingdings" w:char="F0E0"/>"#,
    "<w:pgNum/>",
    "<w:dayLong/>",
    r#"<w:footnoteReference w:id="1"/>"#,
    r#"<w:endnoteReference w:id="1"/>"#,
    r#"<w:commentReference w:id="1"/>"#,
    "<w:lastRenderedPageBreak/>",
    r#"<w:drawing><wp:inline><wp:docPr id="1" name="i"/></wp:inline></w:drawing>"#,
    "<w:pict><v:shape/></w:pict>",
    "<w:object/>",
    "<w:ruby/>",
    "<w:unknownThing/>",
    r#"</w:r><w:bookmarkStart w:id="1" w:name="b"/><w:bookmarkEnd w:id="1"/><w:r>"#,
    r#"</w:r><w:proofErr w:type="spellStart"/><w:r>"#,
    r#"</w:r><w:ins w:id="2" w:author="x"></w:ins><w:r>"#,
    r#"</w:r><w:sdt><w:sdtContent><w:r><w:t xml:space="preserve"> </w:t></w:r></w:sdtContent></w:sdt><w:r>"#,
    r#"</w:r><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>x</m:t></m:r></m:oMath><w:r>"#,
];

#[test]
fn a_name_beside_any_element_is_put_back_or_told() {
    for element in BETWEEN {
        for (before, after) in [
            ("Zarvil Quenot", "Page 1"),
            ("Voir", "Zarvil Quenot"),
            ("Zarvil", "Quenot"),
        ] {
            let line =
                format!(r#"<w:p><w:r><w:t>{before}</w:t>{element}<w:t>{after}</w:t></w:r></w:p>"#);
            let part = |root: &str| format!("<w:{root} {}>{line}</w:{root}>", namespaces());
            let mut source = doc(line.clone());
            source.parts = vec![
                ("word/header1.xml", "header", part("hdr")),
                ("word/footer1.xml", "footer", part("ftr")),
                (
                    "word/footnotes.xml",
                    "footnotes",
                    format!(
                        r#"<w:footnotes {}><w:footnote w:id="1">{line}</w:footnote></w:footnotes>"#,
                        namespaces()
                    ),
                ),
                (
                    "word/comments.xml",
                    "comments",
                    format!(
                        r#"<w:comments {}><w:comment w:id="1" w:author="a">{line}</w:comment></w:comments>"#,
                        namespaces()
                    ),
                ),
            ];
            let result = restored(&source.build());
            for name in [
                "word/document.xml",
                "word/header1.xml",
                "word/footer1.xml",
                "word/footnotes.xml",
                "word/comments.xml",
            ] {
                // Left in a part, a fake name is among what is told.
                let written = self::part(&result.bytes, name);
                let left = written.contains("Zarvil") || written.contains("Quenot");
                assert!(
                    !left || !result.remaining.is_empty(),
                    "{element} {before}|{after} {name}: {written}"
                );
            }
        }
    }
}

#[test]
fn a_footer_tab_of_position_parts_the_name_from_the_page() {
    let source = para(
        r#"<w:r><w:t>Zarvil Quenot</w:t><w:ptab w:alignment="right" w:relativeTo="margin" w:leader="none"/><w:t>Page 1</w:t></w:r>"#,
    );
    let result = restored(&doc(source).build());
    let written = part(&result.bytes, "word/document.xml");
    assert!(
        written.contains("Paul Vernet") && written.contains("<w:ptab "),
        "{written}"
    );
    assert!(result.remaining.is_empty(), "{result:?}");
}

#[test]
fn a_name_glued_to_a_word_is_told_in_its_sentence() {
    for glued in [
        "ZarvilQuenotPage",
        "zarvil.quenot",
        "Zarvil QUENOT",
        "Zárvil",
    ] {
        let result = restored(&doc(p(&format!("Voir {glued} ici."))).build());
        assert!(
            result
                .remaining
                .iter()
                .all(|l| l.before.starts_with("Voir ")),
            "{result:?}"
        );
        assert!(!result.remaining.is_empty(), "{glued}: {result:?}");
    }
}

#[test]
fn letters_of_an_ordinary_word_are_no_name_left() {
    let marks = ["St", "Mont", "Laurent", "Grand", "Odette"].map(String::from);
    let nothing = |_: &str| Search::default();
    let left = |text: &str| -> Vec<String> {
        let result = restore(&doc(p(text)).build(), &nothing, &marks, &BTreeMap::new()).unwrap();
        result.remaining.into_iter().map(|l| l.written).collect()
    };
    for ordinary in [
        "Ce lot est vendu en l'état, constaté sur place.",
        "La facture indique un montant ; le PRIX RESTE CONSTANT.",
        "Les Laurentides, sa grand-mère et un grand débat.",
    ] {
        assert!(
            left(ordinary).is_empty(),
            "{ordinary}: {:?}",
            left(ordinary)
        );
    }
    for (text, told) in [
        ("Un échange voisin-Odette a eu lieu.", "Odette"),
        ("Écrire à laurent.x@exemple.invalid.", "laurent"),
        ("Voir Mont, puis ODETTE.", "Mont ODETTE"),
        ("Voir St.", "St"),
    ] {
        assert_eq!(left(text).join(" "), told, "{text}");
    }
}
