use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use langc_stage0::diagnostics::Diagnostic;
use langc_stage0::source::SourceMap;
use langc_stage0::{check, hir, lexer, parser, resolve};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("compiler crate has a workspace parent")
        .to_path_buf()
}

fn language_files(directory: &str) -> Vec<PathBuf> {
    let mut files = fs::read_dir(workspace().join(directory))
        .expect("corpus directory exists")
        .map(|entry| entry.expect("read corpus entry").path())
        .filter(|path| path.extension() == Some(OsStr::new("lang")))
        .collect::<Vec<_>>();
    files.sort();
    files
}

fn semantic_diagnostics(path: &Path) -> Vec<Diagnostic> {
    let mut sources = SourceMap::new();
    let file = sources.load(path).expect("valid UTF-8 corpus source");
    let source = sources.get(file).expect("loaded source remains available");
    let lexed = lexer::lex(source);
    assert!(
        lexed.diagnostics.is_empty(),
        "{} has lexical errors: {:?}",
        path.display(),
        lexed.diagnostics
    );
    let parsed = parser::parse(source, &lexed.tokens);
    assert!(
        parsed.diagnostics.is_empty(),
        "{} has syntax errors: {:?}",
        path.display(),
        parsed.diagnostics
    );
    let resolved = resolve::resolve(&parsed.ast);
    resolve::validate(&resolved).unwrap_or_else(|errors| {
        panic!(
            "{} produced invalid resolved IR: {errors:?}",
            path.display()
        )
    });
    if !resolved.diagnostics.is_empty() {
        return resolved.diagnostics;
    }
    let checked = check::check(&resolved.program);
    if checked.diagnostics.is_empty() {
        hir::validate(&checked.program)
            .unwrap_or_else(|errors| panic!("{} produced invalid HIR: {errors:?}", path.display()));
    }
    checked.diagnostics
}

#[test]
fn v0_1_examples_and_run_fixtures_are_semantically_valid() {
    let mut files = language_files("examples/v0_1");
    files.extend(language_files("tests/pass/v0_1"));
    files.extend(language_files("tests/run-fail/v0_1"));
    assert!(!files.is_empty());

    for path in files {
        let diagnostics = semantic_diagnostics(&path);
        assert!(
            diagnostics.is_empty(),
            "{} failed semantic checking: {diagnostics:?}",
            path.display()
        );
    }
}

#[test]
fn v0_1_compile_fail_corpus_reaches_resolution_or_typing_diagnostics() {
    let files = language_files("tests/fail/v0_1");
    assert!(!files.is_empty());

    for path in files {
        let diagnostics = semantic_diagnostics(&path);
        assert!(
            diagnostics.iter().any(|diagnostic| {
                let code = diagnostic.code.as_str();
                code.starts_with('R') || code.starts_with('T')
            }),
            "{} did not produce a semantic diagnostic: {diagnostics:?}",
            path.display()
        );
    }
}
