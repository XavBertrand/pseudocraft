use anonym_core::inference::InferenceError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    path::Path,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Fingerprint {
    bytes: u64,
    pub sha256: String,
}

pub fn fingerprint(path: &Path) -> Result<Fingerprint, InferenceError> {
    let mut file = File::open(path).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => InferenceError::MissingAsset,
        _ => InferenceError::InvalidAsset,
    })?;
    let mut hasher = Sha256::new();
    let bytes = io::copy(&mut file, &mut hasher).map_err(|_| InferenceError::InvalidAsset)?;
    Ok(Fingerprint {
        bytes,
        sha256: format!("{:x}", hasher.finalize()),
    })
}

pub fn checked_assets(root: &Path) -> Result<BTreeMap<String, Fingerprint>, InferenceError> {
    let manifest = fs::read(root.join("integrity.json")).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => InferenceError::MissingAsset,
        _ => InferenceError::InvalidAsset,
    })?;
    let expected: BTreeMap<String, Fingerprint> =
        serde_json::from_slice(&manifest).map_err(|_| InferenceError::InvalidAsset)?;
    let mut verified = BTreeMap::new();
    for name in ["model.onnx", "tokenizer.json"] {
        let actual = fingerprint(&root.join(name))?;
        if expected.get(name) != Some(&actual) {
            return Err(InferenceError::InvalidAsset);
        }
        verified.insert(name.to_string(), actual);
    }
    Ok(verified)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupted_and_missing_assets_fail_before_onnx_load() {
        let root =
            std::env::temp_dir().join(format!("pseudocraft-gliner-test-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        assert_eq!(checked_assets(&root), Err(InferenceError::MissingAsset));
        fs::write(root.join("model.onnx"), b"expected").unwrap();
        fs::write(root.join("tokenizer.json"), b"verified tokenizer").unwrap();
        let expected = BTreeMap::from([
            ("model.onnx", fingerprint(&root.join("model.onnx")).unwrap()),
            (
                "tokenizer.json",
                fingerprint(&root.join("tokenizer.json")).unwrap(),
            ),
        ]);
        fs::write(
            root.join("integrity.json"),
            serde_json::to_vec(&expected).unwrap(),
        )
        .unwrap();
        assert!(checked_assets(&root).is_ok());
        fs::write(root.join("model.onnx"), b"tampered").unwrap();
        assert_eq!(checked_assets(&root), Err(InferenceError::InvalidAsset));
        fs::remove_dir_all(root).unwrap();
    }
}
