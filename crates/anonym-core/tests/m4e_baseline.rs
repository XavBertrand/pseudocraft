//! Characterization of the frozen captures. This test never runs inference.
use regex::Regex;
use sha2::{Digest, Sha256};

const A: &str = include_str!("../../../tests/fixtures/m4e/document_A.txt");
const A_OUT: &str = include_str!("../../../tests/fixtures/m4e/document_A.anon.txt");
const B: &str = include_str!("../../../tests/fixtures/m4e/document_B.txt");
const B_OUT: &str = include_str!("../../../tests/fixtures/m4e/document_B.anon.txt");

fn line(text: &str, number: usize) -> &str {
    text.lines().nth(number - 1).unwrap()
}

#[test]
fn frozen_captures_keep_the_original_bytes() {
    for (text, digest) in [
        (
            A,
            "a9114d5049c9533ff0ea9f2e239b498fb66563efe0c97f1ff5dde6750334118d",
        ),
        (
            A_OUT,
            "9fecb44476373c84e70f11a481987a71421fd7cd293606d06970cc73e2ece4d3",
        ),
        (
            B,
            "d93d3c1637a5756c861109a08edf007d22179f208fcda93fa531fb5cb1ec373e",
        ),
        (
            B_OUT,
            "8a32809c869ee3f5a4a3ce740b26fc52f53c159025e1027f0ecd093d8545fdcf",
        ),
    ] {
        assert_eq!(format!("{:x}", Sha256::digest(text.as_bytes())), digest);
    }
}

#[test]
fn frozen_alias_coverage_and_residuals() {
    // All person mentions in the first two explicit alias lists, in source order.
    // 0 means no sensitive characters changed, 1 means partial, 2 means all.
    let expected = [
        (738, "Émilie Jeanne Moreau-Dupont", 2),
        (739, "Emilie Moreau-Dupont", 2),
        (740, "Émilie Moreau Dupont", 2),
        (741, "MOREAU-DUPONT Émilie", 0),
        (742, "MOREAU-DUPONT", 0),
        (743, "Moreau-Dupont", 2),
        (744, "E. Moreau-Dupont", 2),
        (745, "É. Moreau", 2),
        (746, "Emilie M.", 0),
        (747, "Émilie", 0),
        (748, "EMD", 0),
        (752, "Jean-Baptiste Lefèvre", 2),
        (753, "Jean Baptiste Lefevre", 2),
        (754, "J.-B. Lefèvre", 2),
        (755, "J.B. Lefevre", 2),
        (756, "Lefèvre", 2),
        (757, "LEFÈVRE", 2),
        (758, "Jean-Baptiste", 0),
        (759, "JBL", 0),
    ];
    let mut counts = [0; 3];
    let mut characters = [0; 3];
    for (number, original, status) in expected {
        let (prefix, suffix) = line(A, number).split_once(original).unwrap();
        let emitted = line(A_OUT, number)
            .strip_prefix(prefix)
            .unwrap()
            .strip_suffix(suffix)
            .unwrap();
        let actual = if emitted == original {
            0
        } else if original
            .split_whitespace()
            .any(|token| emitted.split_whitespace().any(|word| word == token))
        {
            1
        } else {
            2
        };
        assert_eq!(actual, status, "alias list, line {number}");
        counts[actual] += 1;
        characters[actual] += original.chars().count();
    }
    assert_eq!(counts, [7, 0, 12]);
    assert_eq!(characters, [67, 0, 186]);
}

#[test]
fn frozen_structure_and_identity_checks() {
    let heading = Regex::new(r"(?m)^[\t ]*#{1,6}[\t ]+\d+\.").unwrap();
    let ordinals = |text: &str| {
        heading
            .find_iter(text)
            .map(|m| m.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(ordinals(A), ordinals(A_OUT));
    let before = ordinals(B);
    let after = ordinals(B_OUT);
    assert_eq!(before.len(), 10);
    assert_eq!(after.len(), before.len());
    assert_eq!(
        before
            .iter()
            .zip(&after)
            .filter(|(left, right)| left != right)
            .collect::<Vec<_>>(),
        [(&"## 5.".to_owned(), &"## 204.".to_owned())]
    );
    for (input, output) in [(A, A_OUT), (B, B_OUT)] {
        assert_eq!(
            input.matches("\r\n").count(),
            output.matches("\r\n").count()
        );
        for (original, emitted) in input.lines().zip(output.lines()) {
            assert_eq!(original.is_empty(), emitted.is_empty());
        }
    }

    assert!(line(A_OUT, 7).ends_with("Distribution Distribution  "));
    assert!(line(A_OUT, 738).ends_with("Bérard Bérard  "));
    assert!(line(B, 3).starts_with("Cabinet "));
    assert!(!line(B_OUT, 3).starts_with("Cabinet "));

    // Four reviewed cross-document pairs. Exact full-form emissions are compared.
    let pairs = [
        ((A_OUT, 7, "Cabinet : ", ""), (B_OUT, 3, "", ""), false),
        (
            (A_OUT, 708, "Demanderesse : Madame ", "."),
            (B_OUT, 131, "Titulaire du dossier : ", "."),
            true,
        ),
        (
            (A_OUT, 824, "", ""),
            (
                B_OUT,
                10,
                "La réunion s'est tenue dans les locaux du ",
                ", situés",
            ),
            false,
        ),
        (
            (A_OUT, 825, "Maître ", ""),
            (B_OUT, 187, "Maître ", ""),
            true,
        ),
    ];
    for (
        (left, left_line, left_prefix, left_end),
        (right, right_line, right_prefix, right_end),
        consistent,
    ) in pairs
    {
        assert_eq!(
            emission(left, left_line, left_prefix, left_end)
                == emission(right, right_line, right_prefix, right_end),
            consistent,
            "cross-document pair A:{left_line} B:{right_line}",
        );
    }
    assert!(!line(A_OUT, 743).contains("Bérard"));
    assert!(line(A_OUT, 756).contains("Blanc-Durand"));
    assert!(!line(A_OUT, 766).contains("Gauthier-Mercier"));
}

fn emission<'a>(text: &'a str, number: usize, prefix: &str, end: &str) -> &'a str {
    let value = line(text, number).trim_end().strip_prefix(prefix).unwrap();
    if end.is_empty() {
        value
    } else {
        value.split_once(end).unwrap().0
    }
}
