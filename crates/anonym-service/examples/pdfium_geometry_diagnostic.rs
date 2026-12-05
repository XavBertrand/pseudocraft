//! Local M6C.4 geometry diagnostic. The PDF is never parsed by this process.
use std::process::ExitCode;

#[cfg(all(windows, feature = "ocr-preview"))]
fn main() -> ExitCode {
    // An unexpected failure must not print a panic payload, a path or a document.
    std::panic::set_hook(Box::new(|_| {}));
    let outcome = std::panic::catch_unwind(windows_entry::run).unwrap_or(Err("internal_failure"));
    match outcome {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            println!(
                "{}",
                serde_json::json!({"version": 1, "status": "error", "reason": reason})
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(windows, feature = "ocr-preview")))]
fn main() -> ExitCode {
    println!(r#"{{"version":1,"status":"error","reason":"windows_ocr_preview_required"}}"#);
    ExitCode::FAILURE
}

#[cfg(any(test, all(windows, feature = "ocr-preview")))]
mod markup {
    use anonym_service::document_geometry::{CellContent, Table};
    use std::fmt::{self, Write};

    /// Keep a private local diagnostic bounded, even when escaping expands input.
    const MAX_MARKDOWN_BYTES: usize = 32 * 1024 * 1024;

    #[derive(Default)]
    pub(super) struct Markdown(String);

    impl Markdown {
        pub(super) fn as_bytes(&self) -> &[u8] {
            self.0.as_bytes()
        }
    }

    impl Write for Markdown {
        fn write_str(&mut self, value: &str) -> fmt::Result {
            if value.len() > MAX_MARKDOWN_BYTES.saturating_sub(self.0.len()) {
                return Err(fmt::Error);
            }
            self.0.push_str(value);
            Ok(())
        }
    }

    fn escaped(out: &mut impl Write, value: &str) -> fmt::Result {
        for c in value.chars() {
            if c.is_control()
                || matches!(
                    c,
                    '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}' | '\u{feff}'
                )
            {
                write!(out, "⟦U+{:04X}⟧", c as u32)?;
            } else if c.is_ascii_punctuation() || matches!(c, '·' | '⟦' | '⟧') {
                // Markdown syntax, entity injection, HTML and autolink tokens
                // remain inert. The raw separator " · " cannot originate here.
                write!(out, "&#x{:X};", c as u32)?;
            } else {
                out.write_char(c)?;
            }
        }
        Ok(())
    }

    pub(super) fn table(
        out: &mut Markdown,
        ordinal: usize,
        table: &Table,
        fragments: &[String],
    ) -> fmt::Result {
        writeln!(
            out,
            "### Tableau {ordinal} ({} × {})\n",
            table.rows, table.columns
        )?;
        writeln!(
            out,
            "| Ligne | Colonne | Hauteur | Largeur | État | Texte |\n| ---: | ---: | ---: | ---: | --- | --- |"
        )?;
        for cell in &table.cells {
            let state = match cell.content {
                CellContent::Elements(_) => "texte",
                CellContent::Empty => "vide",
                CellContent::Uncertain => "inconnu",
            };
            write!(
                out,
                "| {} | {} | {} | {} | {state} | ",
                u64::from(cell.row) + 1,
                u64::from(cell.column) + 1,
                cell.row_span,
                cell.column_span
            )?;
            if let CellContent::Elements(ref indices) = cell.content {
                for (i, &id) in indices.iter().enumerate() {
                    if i != 0 {
                        out.write_str(" · ")?;
                    }
                    escaped(out, fragments.get(id).ok_or(fmt::Error)?)?;
                }
            }
            writeln!(out, " |")?;
        }
        writeln!(out)
    }

    pub(super) fn literal(out: &mut Markdown, ids: &[usize], fragments: &[String]) -> fmt::Result {
        if ids.is_empty() {
            return Ok(());
        }
        writeln!(out, "### Fragments sans cellule\n")?;
        for &id in ids {
            out.write_str("- ")?;
            escaped(out, fragments.get(id).ok_or(fmt::Error)?)?;
            writeln!(out)?;
        }
        writeln!(out)
    }

    /// The report only accepts an exact partition of the recognized occurrences.
    /// Identical strings may be separate occurrences and are never deduplicated.
    pub(super) fn exact_partition(tables: &[Table], literal: &[usize], n: usize) -> bool {
        let mut seen = vec![false; n];
        let mut claim = |i| {
            let Some(flag) = seen.get_mut(i) else {
                return false;
            };
            !std::mem::replace(flag, true)
        };
        for cell in tables.iter().flat_map(|table| &table.cells) {
            if let CellContent::Elements(ref ids) = cell.content
                && (ids.is_empty() || !ids.iter().copied().all(&mut claim))
            {
                return false;
            }
        }
        literal.iter().copied().all(claim) && seen.into_iter().all(|value| value)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use anonym_service::document_geometry::Cell;

        fn fixture(content: CellContent) -> Table {
            Table {
                bounds: [0., 0., 80., 30.],
                rows: 1,
                columns: 2,
                cells: vec![
                    Cell {
                        bounds: [0., 0., 40., 30.],
                        row: 0,
                        column: 0,
                        row_span: 1,
                        column_span: 1,
                        content,
                    },
                    Cell {
                        bounds: [40., 0., 80., 30.],
                        row: 0,
                        column: 1,
                        row_span: 1,
                        column_span: 1,
                        content: CellContent::Uncertain,
                    },
                ],
            }
        }

        #[test]
        fn private_text_cannot_create_links_markup_rows_or_fake_sections() {
            let fragments = vec![
                "Éléphante|<script>&#x21; [l](https://a) ·".into(),
                "\n### Faux titre\r\n\\test\u{202e}".into(),
            ];
            let table_value = fixture(CellContent::Elements(vec![0]));
            let mut md = Markdown::default();
            table(&mut md, 1, &table_value, &fragments).unwrap();
            literal(&mut md, &[1], &fragments).unwrap();
            let rendered = std::str::from_utf8(md.as_bytes()).unwrap();
            for forbidden in [
                "<script>",
                "https://",
                "### Faux titre",
                "\r",
                "\u{202e}",
                "&#x21;",
            ] {
                assert!(!rendered.contains(forbidden));
            }
            assert!(rendered.contains("### Tableau 1 (1 × 2)"));
            assert!(rendered.contains("| 1 | 2 | 1 | 1 | inconnu |  |"));
            assert!(rendered.contains("Éléphante&#x7C;&#x3C;script"));
            assert!(rendered.contains("&#xB7;"));
            assert!(rendered.contains("- ⟦U+000A⟧&#x23;&#x23;&#x23; Faux titre"));
            assert!(rendered.contains("⟦U+202E⟧"));
        }

        #[test]
        fn rejects_lost_or_duplicated_occurrences_and_out_of_bound_ids() {
            let tables = [fixture(CellContent::Elements(vec![0]))];
            assert!(exact_partition(&tables, &[1], 2));
            assert!(!exact_partition(&tables, &[], 2));
            assert!(!exact_partition(&tables, &[0, 1], 2));
            assert!(!exact_partition(&tables, &[2], 2));
            assert!(exact_partition(&[fixture(CellContent::Empty)], &[], 0));
        }

        #[test]
        fn distinguishes_literal_separator_from_same_characters_in_input() {
            let table_value = fixture(CellContent::Elements(vec![0, 1]));
            let mut md = Markdown::default();
            table(&mut md, 1, &table_value, &["a · b".into(), "c".into()]).unwrap();
            assert!(
                std::str::from_utf8(md.as_bytes())
                    .unwrap()
                    .contains("a &#xB7; b · c")
            );
        }
    }
}

#[cfg(all(windows, feature = "ocr-preview"))]
mod windows_entry {
    use super::markup;
    use anonym_service::{
        document_geometry::CellContent,
        files,
        ocr_preview::diagnostic::{self, Document, Status},
    };
    use serde_json::{Value, json};
    use std::{
        ffi::OsString,
        fmt::Write as _,
        fs::{self, File, OpenOptions},
        io::{self, Write},
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        path::{Path, PathBuf},
        time::Instant,
    };
    use windows_sys::Win32::{
        Foundation::FILETIME,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_FLAG_WRITE_THROUGH, FILE_LIST_DIRECTORY, FILE_SHARE_READ,
        },
        System::{
            ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
    };

    type Failure = &'static str;

    #[derive(Default)]
    struct Args {
        pdf: Option<PathBuf>,
        assets: Option<PathBuf>,
        markdown: Option<PathBuf>,
    }

    fn local(value: OsString) -> Result<PathBuf, Failure> {
        let path = PathBuf::from(value);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map_err(|_| "invalid_path")?
                .join(path)
        };
        Ok(path)
    }

    fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Args, Failure> {
        let mut result = Args::default();
        while let Some(flag) = args.next() {
            let slot = match flag.to_str() {
                Some("--pdf") => &mut result.pdf,
                Some("--assets") => &mut result.assets,
                Some("--markdown") => &mut result.markdown,
                _ => return Err("invalid_arguments"),
            };
            let value = args.next().ok_or("invalid_arguments")?;
            if slot.is_some() || value.is_empty() {
                return Err("invalid_arguments");
            }
            *slot = Some(local(value)?);
        }
        Ok(result)
    }

    fn ci_enabled(has: impl Fn(&str) -> bool) -> bool {
        [
            "CI",
            "CONTINUOUS_INTEGRATION",
            "GITHUB_ACTIONS",
            "GITLAB_CI",
            "TF_BUILD",
            "BUILD_BUILDID",
            "JENKINS_URL",
            "TEAMCITY_VERSION",
            "APPVEYOR",
            "CIRCLECI",
            "BUILDKITE",
            "DRONE",
            "TRAVIS",
        ]
        .into_iter()
        .any(has)
    }

    struct Output {
        path: PathBuf,
        // Pin every named directory, as for the real export boundary; nothing
        // is redirected through a reparse point or a concurrently renamed dir.
        _ancestors: Vec<File>,
    }

    impl Output {
        fn prepare(path: &Path) -> Result<Self, Failure> {
            if !path
                .extension()
                .and_then(|v| v.to_str())
                .is_some_and(|v| v.eq_ignore_ascii_case("md"))
            {
                return Err("new_markdown_path_required");
            }
            files::validate_local(path, true).map_err(|_| "non_local_output")?;
            let parent = path.parent().ok_or("non_local_output")?;
            let leaf = path.file_name().ok_or("new_markdown_path_required")?;
            let directory = parent.canonicalize().map_err(|_| "non_local_output")?;
            files::validate_local(&directory, false).map_err(|_| "non_local_output")?;

            let mut ancestors: Vec<_> = directory.ancestors().collect();
            ancestors.reverse();
            let mut handles = Vec::with_capacity(ancestors.len());
            for ancestor in ancestors {
                let handle = OpenOptions::new()
                    .access_mode(FILE_LIST_DIRECTORY)
                    .share_mode(FILE_SHARE_READ)
                    .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(ancestor)
                    .map_err(|_| "non_local_output")?;
                let info = handle.metadata().map_err(|_| "non_local_output")?;
                if !info.is_dir() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Err("non_local_output");
                }

                // Users must explicitly choose a directory outside a Git working tree.
                match fs::symlink_metadata(ancestor.join(".git")) {
                    Ok(_) => return Err("output_in_git_tree"),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => return Err("non_local_output"),
                }
                handles.push(handle);
            }
            let path = directory.join(leaf);
            match fs::symlink_metadata(&path) {
                Ok(_) => return Err("output_exists"),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err("non_local_output"),
            }
            Ok(Self {
                path,
                _ancestors: handles,
            })
        }

        fn write(&self, bytes: &[u8]) -> Result<(), Failure> {
            let mut output = OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH)
                .open(&self.path)
                .map_err(|err| {
                    if err.kind() == io::ErrorKind::AlreadyExists {
                        "output_exists"
                    } else {
                        "output_create_failed"
                    }
                })?;
            output
                .write_all(bytes)
                .and_then(|()| output.sync_all())
                .map_err(|_| "output_incomplete")
        }
    }

    fn markdown(doc: &Document) -> Result<markup::Markdown, std::fmt::Error> {
        let mut md = markup::Markdown::default();
        writeln!(
            md,
            "# Diagnostic local de géométrie PDF\n\nDocument **non pseudonymisé**. Les associations et le texte peuvent être incomplets. Ne pas partager.\n"
        )?;
        for (index, page) in doc.pages.iter().enumerate() {
            writeln!(md, "## Page {}\n", index + 1)?;
            if page.text_unverified {
                writeln!(
                    md,
                    "Texte natif non qualifié ; associations éventuelles à vérifier.\n"
                )?;
            }
            match page.status {
                Status::Structured => {
                    for (n, table) in page.tables.iter().enumerate() {
                        markup::table(&mut md, n + 1, table, &page.fragments)?;
                    }
                }
                Status::Literal => writeln!(md, "Aucune structure de tableau retenue.\n")?,
                Status::Unavailable => writeln!(md, "Analyse indisponible pour cette page.\n")?,
            }
            if page.skipped_fragments > 0 {
                writeln!(
                    md,
                    "Fragments écartés ou non qualifiés : {}.\n",
                    page.skipped_fragments
                )?;
            }
            markup::literal(&mut md, &page.literal, &page.fragments)?;
        }
        Ok(md)
    }

    fn resources() -> (Option<usize>, Option<[u64; 2]>) {
        // This is a process pseudo handle owned by Windows, not a handle to
        // LPAC workers. Do not close it or imply these counts include children.
        let process = unsafe { GetCurrentProcess() };
        let cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb,
            ..Default::default()
        };
        // SAFETY: the live output is exactly cb bytes; the handle is valid for this process.
        let ok = unsafe { K32GetProcessMemoryInfo(process, &mut counters, cb) } != 0;
        let peak = ok.then_some(counters.PeakWorkingSetSize);

        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: each output refers to a distinct writable FILETIME, for this live process.
        let ok =
            unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) }
                != 0;
        let micros = |value: FILETIME| {
            ((u64::from(value.dwHighDateTime) << 32) | u64::from(value.dwLowDateTime)) / 10
        };
        (peak, ok.then(|| [micros(user), micros(kernel)]))
    }

    pub(super) fn run() -> Result<Value, Failure> {
        let args = parse(std::env::args_os().skip(1))?;
        let pdf = args.pdf.ok_or("invalid_arguments")?;
        let assets = args.assets.ok_or("invalid_arguments")?;
        if args.markdown.is_some() && ci_enabled(|name| std::env::var_os(name).is_some()) {
            return Err("markdown_disabled_in_ci");
        }
        let output = args.markdown.as_deref().map(Output::prepare).transpose()?;

        files::validate_local(&pdf, false).map_err(|_| "non_local_input")?;
        files::validate_local(&assets, false).map_err(|_| "non_local_assets")?;
        let start = Instant::now();
        let doc = diagnostic::diagnose_pdfium_geometry(&pdf, &assets).map_err(|err| match err {
            diagnostic::Error::WindowsRequired => "windows_ocr_preview_required",
            diagnostic::Error::Source => "invalid_pdf_source",
            diagnostic::Error::WorkerUnavailable => "worker_unavailable",
            diagnostic::Error::Response => "invalid_worker_response",
            diagnostic::Error::TextBudget => "diagnostic_text_budget",
        })?;
        let elapsed_us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);

        let mut pages = Vec::with_capacity(doc.pages.len());
        for (index, page) in doc.pages.iter().enumerate() {
            if !markup::exact_partition(&page.tables, &page.literal, page.fragments.len()) {
                return Err("invalid_projection");
            }
            if !matches!(page.status, Status::Structured) && !page.tables.is_empty() {
                return Err("invalid_projection");
            }
            let mut cells = 0;
            let mut unknown_cells = 0;
            for cell in page.tables.iter().flat_map(|table| &table.cells) {
                cells += 1;
                unknown_cells += usize::from(matches!(cell.content, CellContent::Uncertain));
            }
            pages.push(json!({
                "index": index,
                "kind": page.kind,
                "status": page.status,
                "text_unverified": page.text_unverified,
                "skipped_fragments": page.skipped_fragments,
                "fragments": page.fragments.len(),
                "tables": page.tables.len(),
                "literal_fragments": page.literal.len(),
                "cells": cells,
                "unknown_cells": unknown_cells,
            }));
        }
        if let Some(output) = output {
            let report = markdown(&doc).map_err(|_| "markdown_limit")?;
            output.write(report.as_bytes())?;
        }
        let (peak, cpu) = resources();
        Ok(json!({
            "version": 1,
            "status": "ok",
            "pages": pages,
            "elapsed_us": elapsed_us,
            "peak_working_set_bytes": peak,
            "cpu_user_us": cpu.map(|v| v[0]),
            "cpu_kernel_us": cpu.map(|v| v[1]),
        }))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn all_ci_markers_block_local_plaintext_mode_by_presence() {
            assert!(ci_enabled(|v| v == "GITHUB_ACTIONS"));
            assert!(ci_enabled(|v| v == "CI"));
            assert!(!ci_enabled(|v| v == "TERM"));
        }

        #[test]
        fn local_output_does_not_replace_an_existing_file_or_link() {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let output = root.join("report.md");
            let destination = Output::prepare(&output).unwrap();
            fs::write(&output, "original").unwrap();
            assert_eq!(destination.write(b"confidential"), Err("output_exists"));
            assert_eq!(fs::read(&output).unwrap(), b"original");
            // Release the pinned directory handles before staging the next
            // case: NTFS hard-link creation needs a share denied by that pin.
            drop(destination);
            let hardlink = root.join("hardlink.md");
            fs::hard_link(&output, &hardlink).unwrap();
            assert!(Output::prepare(&hardlink).is_err());
            assert_eq!(fs::read(output).unwrap(), b"original");
        }

        #[test]
        fn rejects_git_work_trees() {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            fs::create_dir(root.join(".git")).unwrap();
            assert!(matches!(
                Output::prepare(&root.join("report.md")),
                Err("output_in_git_tree")
            ));
        }

        #[test]
        fn creates_a_new_markdown_file() {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            let file = root.join("report.md");
            let target = Output::prepare(&file).unwrap();
            target.write("aperçu fictif".as_bytes()).unwrap();
            assert_eq!(fs::read(file).unwrap(), "aperçu fictif".as_bytes());
        }
    }
}
