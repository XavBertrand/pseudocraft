use regex::Regex;
use std::collections::BTreeMap;

fn euro_amounts(text: &str) -> BTreeMap<String, usize> {
    let re = Regex::new(r"(?i)(\d(?:[\d\s]*\d)?(?:,\d+)?)\s*(k\s*€|€|euros?)").unwrap();
    let mut amounts = BTreeMap::new();
    for captures in re.captures_iter(text) {
        let number = captures[1]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>();
        let unit = captures[2].to_lowercase().replace(char::is_whitespace, "");
        *amounts.entry(format!("{number} {unit}")).or_insert(0) += 1;
    }
    amounts
}

#[test]
fn m4e_preserves_euro_amounts_in_both_documents() {
    for stem in ["document_A", "document_B"] {
        let source = include_str!("../../../tests/fixtures/m4e/document_A.txt");
        let anonymized = include_str!("../../../tests/fixtures/m4e/document_A.anon.txt");
        let (source, anonymized) = if stem == "document_A" {
            (source, anonymized)
        } else {
            (
                include_str!("../../../tests/fixtures/m4e/document_B.txt"),
                include_str!("../../../tests/fixtures/m4e/document_B.anon.txt"),
            )
        };
        assert_eq!(euro_amounts(source), euro_amounts(anonymized), "{stem}");
    }
}
