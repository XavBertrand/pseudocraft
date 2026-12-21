//! Replay bench of the name dictionary plan. Prints aggregated counters only.
//!
//! Inputs come from the environment so that private paths never appear in
//! arguments, logs or the repository:
//! `PSEUDOCRAFT_PRIVATE_NAMES_TXT`, `_CAPTURE` and `_GOLD`.
//! `--local-detail <path>` writes the per component detail outside the tree.
mod arm;
mod metric;

use std::{
    io::Write,
    path::{Path, PathBuf},
};

fn private_input(variable: &str) -> Result<Vec<u8>, String> {
    let path = std::env::var_os(variable).ok_or_else(|| format!("{variable} is not set"))?;
    std::fs::read(path).map_err(|_| format!("{variable} cannot be read"))
}

fn write_detail(path: &Path, detail: &metric::Detail) -> Result<(), String> {
    let refused = || "local detail must be a new file outside the repository".to_owned();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|_| refused())?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()
        .map_err(|_| refused())?;
    if parent.starts_with(repository) {
        return Err(refused());
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(|_| refused())?;
    let bytes = serde_json::to_vec_pretty(detail).map_err(|_| refused())?;
    file.write_all(&bytes).map_err(|_| refused())
}

/// How many reference components the embedded lists already know.
fn lexicon_coverage(gold: &metric::Gold) -> serde_json::Value {
    use anonym_core::txt::nominal_dictionary::lexicon;
    let keys: Vec<String> = gold.component_keys().collect();
    serde_json::json!({
        "gold_components": keys.len(),
        "in_common_words": keys.iter().filter(|k| lexicon::is_common_word(k)).count(),
        "in_function_words": keys.iter().filter(|k| lexicon::is_function_word(k)).count(),
        "in_given_names": keys.iter().filter(|k| lexicon::female_share(k).is_some()).count(),
    })
}

fn run() -> Result<(), String> {
    let usage = "usage: names_bench --arm cp4|names [--local-detail <path>] | --lexicon-coverage";
    if std::env::args_os().skip(1).eq(["--lexicon-coverage"]) {
        let list = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_NAMES_GOLD")?)
            .map_err(|_| "reference list is not UTF-8".to_owned())?;
        println!("{}", lexicon_coverage(&metric::Gold::parse(&list)));
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let (mut selected, mut detail_path) = (None, None::<PathBuf>);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--arm") => selected = args.next().and_then(|v| v.into_string().ok()),
            Some("--local-detail") => detail_path = args.next().map(PathBuf::from),
            _ => return Err(usage.to_owned()),
        }
    }
    let input = private_input("PSEUDOCRAFT_PRIVATE_NAMES_TXT")?;
    let archive = private_input("PSEUDOCRAFT_PRIVATE_NAMES_CAPTURE")?;
    let list = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_NAMES_GOLD")?)
        .map_err(|_| "reference list is not UTF-8".to_owned())?;
    let gold = metric::Gold::parse(&list);
    let (report, detail) = match selected.as_deref() {
        Some("cp4") => arm::cp4(&input, &archive, &gold)?,
        Some("names") => arm::names(&input, &archive, &gold)?,
        _ => return Err(usage.to_owned()),
    };
    if let Some(path) = detail_path {
        write_detail(&path, &detail)?;
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|_| "report encoding".to_owned())?
    );
    Ok(())
}

fn main() {
    // Slicing panics quote the text being sliced: only report the location.
    std::panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line()));
        eprintln!("panic at {}", at.unwrap_or_default());
    }));
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::exit(1);
    }
}
