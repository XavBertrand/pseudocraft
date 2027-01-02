use super::*;
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};

// Written by `scripts/sign-release.sh` with openssl, from a throwaway private
// key which was not kept.
const VECTOR_KEY: &str = "d61d19d246c32567954a23133cbb719e8661550c0e6bbb172534b232f58026b8\n";
const VECTOR_JSON: &[u8] = br#"{"schema":1,"product":"PseudoCraft","version":"1.2.3","file":"PseudoCraft-1.2.3-Windows-x64.zip","size":19,"sha256":"ad001d455d6b2dcb2d7025e38d92523d895857c8e8b73f1854901ef9042461e6"}"#;
const VECTOR_SIGNATURE: &str = "3be92519d84862ac32768ebc82155712f353a08a8dc6ec4be17d1d39cc20a42d8943206643f57ce2b9c0ad9f621186cfe9ea6a40e601f0ac8b1c86d7a415ff00";

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

fn vector_signature() -> Vec<u8> {
    (0..VECTOR_SIGNATURE.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&VECTOR_SIGNATURE[at..at + 2], 16).unwrap())
        .collect()
}

/// A key created for one test run.
pub(in super::super) struct Signer(Ed25519KeyPair);

impl Signer {
    pub(in super::super) fn new() -> Self {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        Self(Ed25519KeyPair::from_pkcs8(document.as_ref()).unwrap())
    }

    pub(in super::super) fn sign(&self, bytes: &[u8]) -> Vec<u8> {
        self.0.sign(bytes).as_ref().to_vec()
    }

    pub(in super::super) fn public(&self) -> PublicKey {
        let hex: String = self
            .0
            .public_key()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        PublicKey::parse(&hex).unwrap()
    }

    fn verify(&self, json: &[u8]) -> Result<Manifest, Error> {
        verify(
            Some(&self.public()),
            json,
            self.0.sign(json).as_ref(),
            version("1.2.3"),
            version("1.2.2"),
        )
    }
}

fn text() -> String {
    String::from_utf8(VECTOR_JSON.to_vec()).unwrap()
}

#[test]
fn a_signature_made_by_openssl_is_accepted() {
    let key = PublicKey::parse(VECTOR_KEY);
    let manifest = verify(
        key.as_ref(),
        VECTOR_JSON,
        &vector_signature(),
        version("1.2.3"),
        version("1.0.0"),
    )
    .unwrap();
    assert_eq!(
        manifest,
        Manifest {
            version: version("1.2.3"),
            file: "PseudoCraft-1.2.3-Windows-x64.zip".into(),
            size: 19,
            sha256: "ad001d455d6b2dcb2d7025e38d92523d895857c8e8b73f1854901ef9042461e6".into(),
        }
    );
}

#[test]
fn any_change_to_the_signed_bytes_or_signature_is_refused() {
    let key = PublicKey::parse(VECTOR_KEY);
    let check = |json: &[u8], signature: &[u8]| {
        verify(
            key.as_ref(),
            json,
            signature,
            version("1.2.3"),
            version("1.0.0"),
        )
    };
    let signature = vector_signature();
    for json in [
        text().replace("\"size\":19", "\"size\":18").into_bytes(),
        // The same values, other bytes.
        format!("{}\n", text()).into_bytes(),
        b"not json".to_vec(),
        Vec::new(),
    ] {
        assert_eq!(check(&json, &signature), Err(Error::Signature));
    }
    let mut changed = signature.clone();
    changed[0] ^= 1;
    for wrong in [&changed[..], &signature[..63], &[], &[0; 64]] {
        assert_eq!(check(VECTOR_JSON, wrong), Err(Error::Signature));
    }
    assert_eq!(
        verify(
            Some(&Signer::new().public()),
            VECTOR_JSON,
            &signature,
            version("1.2.3"),
            version("1.0.0"),
        ),
        Err(Error::Signature)
    );
}

#[test]
fn without_a_public_key_nothing_is_accepted() {
    let uppercase = VECTOR_KEY.to_uppercase();
    for content in [
        "absente",
        "absente\n",
        "",
        &VECTOR_KEY[1..],
        uppercase.as_str(),
        &format!("0{VECTOR_KEY}"),
        &format!(" {VECTOR_KEY}"),
        &format!("{VECTOR_KEY}{VECTOR_KEY}"),
        &format!("zz{}", &VECTOR_KEY[2..]),
    ] {
        let key = PublicKey::parse(content);
        assert!(key.is_none(), "{content:?}");
        assert_eq!(
            verify(
                key.as_ref(),
                VECTOR_JSON,
                &vector_signature(),
                version("1.2.3"),
                version("1.0.0"),
            ),
            Err(Error::Unavailable)
        );
    }
    assert!(PublicKey::parse(&VECTOR_KEY.replace('\n', "\r\n")).is_some());
}

#[cfg(not(feature = "update-trial"))]
#[test]
fn the_built_in_key_is_absent_or_well_formed() {
    let file = include_str!("../../../update-public-key.txt");
    assert_eq!(
        PublicKey::embedded().is_none(),
        file.trim_end() == "absente"
    );
}

#[test]
fn a_signed_but_unexpected_description_is_refused() {
    let signer = Signer::new();
    assert!(signer.verify(VECTOR_JSON).is_ok());
    let hash = "ad001d455d6b2dcb2d7025e38d92523d895857c8e8b73f1854901ef9042461e6";
    for (from, to) in [
        ("{", "{\"extra\":1,"),
        ("{", "{\"size\":19,"),
        ("\"schema\":1,", ""),
        ("\"schema\":1", "\"schema\":2"),
        ("\"product\":\"PseudoCraft\"", "\"product\":\"Other\""),
        ("\"version\":\"1.2.3\"", "\"version\":\"1.2.03\""),
        ("\"version\":\"1.2.3\"", "\"version\":\"v1.2.3\""),
        ("1.2.3-Windows", "1.2.4-Windows"),
        ("\"file\":\"", "\"file\":\"../"),
        ("\"size\":19", "\"size\":0"),
        ("\"size\":19", "\"size\":-1"),
        ("\"size\":19", "\"size\":314572801"),
        ("\"size\":19", "\"size\":\"19\""),
        (hash, &hash.to_uppercase()),
        (hash, &hash[1..]),
        (hash, &format!("g{}", &hash[1..])),
        ("\"}", "\"} {}"),
    ] {
        let json = text().replacen(from, to, 1);
        assert_ne!(json, text());
        assert_eq!(
            signer.verify(json.as_bytes()),
            Err(Error::Manifest),
            "{json}"
        );
    }
    let largest = text().replace("\"size\":19", "\"size\":314572800");
    assert_eq!(
        signer.verify(largest.as_bytes()).unwrap().size,
        ARCHIVE_LIMIT
    );
    let padded = format!("{}{}", text(), " ".repeat(MANIFEST_LIMIT));
    assert_eq!(signer.verify(padded.as_bytes()), Err(Error::Manifest));
}

#[test]
fn only_the_newer_version_of_its_own_release_is_accepted() {
    let key = PublicKey::parse(VECTOR_KEY);
    for (release, current) in [
        ("1.2.4", "1.0.0"),
        ("1.2.2", "1.0.0"),
        ("1.2.3", "1.2.3"),
        ("1.2.3", "1.2.4"),
        ("1.2.3", "2.0.0"),
    ] {
        assert_eq!(
            verify(
                key.as_ref(),
                VECTOR_JSON,
                &vector_signature(),
                version(release),
                version(current),
            ),
            Err(Error::Version),
            "{release} {current}"
        );
    }
}

#[test]
fn versions_are_canonical_and_ordered_by_number() {
    for text in ["0.0.0", "0.1.0", "10.20.30"] {
        assert_eq!(version(text).to_string(), text);
    }
    for text in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "01.2.3",
        "1.02.3",
        "1.2.00",
        "v1.2.3",
        "1.2.3-rc1",
        "1.2.3+1",
        " 1.2.3",
        "1.2.3\n",
        "+1.2.3",
        "1..3",
        "1.2.18446744073709551616",
    ] {
        assert_eq!(Version::parse(text), None, "{text:?}");
    }
    assert!(version("0.10.0") > version("0.9.9"));
    assert!(version("1.0.0") > version("0.99.99"));
    assert!(version("0.1.10") > version("0.1.9"));
}
