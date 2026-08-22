use std::fs;
use std::path::{Path, PathBuf};

use langc_stage0::ast;
use langc_stage0::diagnostics::render;
use langc_stage0::lexer;
use langc_stage0::parser;
use langc_stage0::source::SourceMap;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("compiler crate has a workspace parent")
        .to_path_buf()
}

fn source(relative: &str) -> (SourceMap, langc_stage0::source::FileId) {
    let root = root();
    let path = root.join(relative);
    let text = fs::read_to_string(path).expect("golden input loads as UTF-8");
    let mut sources = SourceMap::new();
    let id = sources
        .add(relative, text)
        .expect("golden input fits the source model");
    (sources, id)
}

fn assert_golden(relative: &str, actual: &str) {
    let path = root().join(relative);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, actual).expect("golden file can be updated");
    }
    let expected = fs::read_to_string(&path).expect("golden file exists");
    assert_eq!(
        normalize(&expected),
        normalize(actual),
        "golden mismatch: {}",
        path.display()
    );
}

fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

#[test]
fn token_dump_matches_golden() {
    let (sources, id) = source("tests/pass/v0_0/function.lang");
    let output = lexer::lex(sources.get(id).expect("loaded source"));
    assert!(output.diagnostics.is_empty());
    assert_golden(
        "tests/golden/v0_0/tokens/function.stdout",
        &lexer::dump(&output.tokens),
    );
}

#[test]
fn ast_dump_matches_golden() {
    let (sources, id) = source("tests/pass/v0_0/function.lang");
    let source = sources.get(id).expect("loaded source");
    let lexed = lexer::lex(source);
    let parsed = parser::parse(source, &lexed.tokens);
    assert!(lexed.diagnostics.is_empty());
    assert!(parsed.diagnostics.is_empty());
    assert_golden(
        "tests/golden/v0_0/ast/function.stdout",
        &ast::dump(&parsed.ast),
    );
}

#[test]
fn malformed_diagnostics_match_golden_and_recovery_is_visible() {
    let (sources, id) = source("tests/fail/v0_0/malformed.lang");
    let source = sources.get(id).expect("loaded source");
    let lexed = lexer::lex(source);
    let parsed = parser::parse(source, &lexed.tokens);
    let rendered = parsed
        .diagnostics
        .iter()
        .map(|diagnostic| render(&sources, diagnostic))
        .collect::<String>();
    assert!(!parsed.diagnostics.is_empty());
    assert!(ast::dump(&parsed.ast).contains("Function \"recovered\""));
    assert_golden("tests/golden/v0_0/diagnostics/malformed.stderr", &rendered);
}
