//! Replay bench of the name dictionary plan. Prints aggregated counters only.
//!
//! Inputs come from the environment so that private paths never appear in
//! arguments, logs or the repository:
//! `PSEUDOCRAFT_PRIVATE_NAMES_TXT`, `_CAPTURE` and `_GOLD`, and for `--arm infos`
//! the list in `PSEUDOCRAFT_PRIVATE_INFOS_TSV`.
//! `--local-detail <path>` writes the per component detail outside the tree.
mod arm;
mod infos;
mod metric;

use std::{
    io::Write,
    path::{Path, PathBuf},
};

fn private_input(variable: &str) -> Result<Vec<u8>, String> {
    let path = std::env::var_os(variable).ok_or_else(|| format!("{variable} is not set"))?;
    std::fs::read(path).map_err(|_| format!("{variable} cannot be read"))
}

/// A new file outside the repository, readable by its owner only.
fn private_file(path: &Path) -> Result<std::fs::File, String> {
    let refused = || "local file must be new and outside the repository".to_owned();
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
    options.open(path).map_err(|_| refused())
}

fn write_detail(path: &Path, detail: &metric::Detail) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(detail).map_err(|_| "detail encoding".to_owned())?;
    private_file(path)?
        .write_all(&bytes)
        .map_err(|_| "detail cannot be written".to_owned())
}

/// One line per reference component with an empty role column (P given name,
/// N surname) for the owner to fill in. Prints a count, never a component.
fn write_roles_template(path: &Path, gold: &metric::Gold) -> Result<usize, String> {
    let mut keys: Vec<String> = gold.component_keys().collect();
    keys.sort();
    let mut text = String::from("component\trole\n");
    for key in &keys {
        text.push_str(&format!("{key}\t\n"));
    }
    private_file(path)?
        .write_all(text.as_bytes())
        .map_err(|_| "template cannot be written".to_owned())?;
    Ok(keys.len())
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
    let usage = "usage: names_bench --arm cp4|names|infos [--local-detail <path>] [--roles-reference <path>] \
        | --lexicon-coverage | --roles-template <path>";
    if let [flag, path] = &std::env::args_os().skip(1).collect::<Vec<_>>()[..]
        && flag == "--roles-template"
    {
        let list = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_NAMES_GOLD")?)
            .map_err(|_| "reference list is not UTF-8".to_owned())?;
        let rows = write_roles_template(Path::new(path), &metric::Gold::parse(&list))?;
        println!("{{\"roles_template_rows\": {rows}}}");
        return Ok(());
    }
    if std::env::args_os().skip(1).eq(["--lexicon-coverage"]) {
        let list = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_NAMES_GOLD")?)
            .map_err(|_| "reference list is not UTF-8".to_owned())?;
        println!("{}", lexicon_coverage(&metric::Gold::parse(&list)));
        return Ok(());
    }
    let mut args = std::env::args_os().skip(1);
    let (mut selected, mut detail_path, mut roles_path) = (None, None::<PathBuf>, None::<PathBuf>);
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--arm") => selected = args.next().and_then(|v| v.into_string().ok()),
            Some("--local-detail") => detail_path = args.next().map(PathBuf::from),
            Some("--roles-reference") => roles_path = args.next().map(PathBuf::from),
            _ => return Err(usage.to_owned()),
        }
    }
    let input = private_input("PSEUDOCRAFT_PRIVATE_NAMES_TXT")?;
    let archive = private_input("PSEUDOCRAFT_PRIVATE_NAMES_CAPTURE")?;
    let list = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_NAMES_GOLD")?)
        .map_err(|_| "reference list is not UTF-8".to_owned())?;
    let gold = metric::Gold::parse(&list);
    if selected.as_deref() == Some("infos") {
        let values = String::from_utf8(private_input("PSEUDOCRAFT_PRIVATE_INFOS_TSV")?)
            .map_err(|_| "information list is not UTF-8".to_owned())?;
        let (report, detail) = infos::run(&input, &archive, &gold, &values)?;
        if let Some(path) = detail_path {
            let bytes = serde_json::to_vec_pretty(&detail).map_err(|_| "detail encoding".to_owned())?;
            private_file(&path)?
                .write_all(&bytes)
                .map_err(|_| "detail cannot be written".to_owned())?;
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|_| "report encoding".to_owned())?
        );
        return Ok(());
    }
    let (report, detail) = match selected.as_deref() {
        #[cfg(feature = "lexical-components-v1")]
        Some("cp4") => arm::cp4(&input, &archive, &gold)?,
        Some("names") => {
            let roles = roles_path
                .map(|p| std::fs::read_to_string(p).map_err(|_| "roles reference cannot be read".to_owned()))
                .transpose()?;
            arm::names(&input, &archive, &gold, roles.as_deref())?
        },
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
