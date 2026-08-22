use langc_stage0::diagnostics::render;
use langc_stage0::lexer::{self, TokenKind};
use langc_stage0::parser;
use langc_stage0::source::{SourceFile, SourceMap, Span};

fn exercise(text: &str) {
    let mut sources = SourceMap::new();
    let file_id = sources
        .add("malformed.lang", text)
        .expect("generated source fits the source model");
    let source = sources.get(file_id).expect("generated source was added");

    let lexed = lexer::lex(source);
    assert_eq!(
        lexed.tokens.last().map(|token| token.kind),
        Some(TokenKind::Eof),
        "lexer did not terminate for {text:?}"
    );
    for token in &lexed.tokens {
        assert_located(source, token.span, text);
    }
    assert_renderable(source, &sources, &lexed.diagnostics, text);

    let parsed = parser::parse(source, &lexed.tokens);
    assert_located(source, parsed.ast.span, text);
    assert_renderable(source, &sources, &parsed.diagnostics, text);
}

fn assert_renderable(
    source: &SourceFile,
    sources: &SourceMap,
    diagnostics: &[langc_stage0::diagnostics::Diagnostic],
    input: &str,
) {
    for diagnostic in diagnostics {
        assert_located(source, diagnostic.primary_span, input);
        let rendered = render(sources, diagnostic);
        assert!(
            rendered.contains(" --> malformed.lang:"),
            "diagnostic was not rendered with a source location for {input:?}: {rendered:?}"
        );
    }
}

fn assert_located(source: &SourceFile, span: Span, input: &str) {
    assert_eq!(span.file(), source.id(), "wrong file ID for {input:?}");
    assert!(
        source.slice(span).is_ok(),
        "invalid span {span} for {input:?}"
    );
}

#[test]
fn exhaustive_short_malformed_inputs_terminate_with_valid_locations() {
    const ALPHABET: [char; 14] = [
        'f', 'n', '{', '}', '(', ')', '"', '/', '*', '0', '_', '@', ';', 'é',
    ];

    let mut input = String::new();
    let mut count = 0usize;
    generate(&ALPHABET, 4, &mut input, &mut |candidate| {
        exercise(candidate);
        count += 1;
    });

    assert_eq!(count, 41_371);
}

fn generate(alphabet: &[char], remaining: usize, input: &mut String, visit: &mut impl FnMut(&str)) {
    visit(input);
    if remaining == 0 {
        return;
    }

    for character in alphabet {
        input.push(*character);
        generate(alphabet, remaining - 1, input, visit);
        input.pop();
    }
}

#[test]
fn every_utf8_boundary_prefix_of_realistic_sources_is_safe() {
    let programs = [
        "fn main() -> i32 { let value = 1 + 2 * 3 return value }",
        "/* outer /* nested */ comment */ fn choose(flag: bool) { if flag { 1 } else { 2 } }",
        "// şehir remains valid UTF-8 in a comment\r\nfn run() { while true { call(1, 2); } }\r\n",
        "fn broken(left: i32, right: i32) -> i32 { (((left + right))) } fn later() { 0 }",
    ];

    for program in programs {
        for boundary in program
            .char_indices()
            .map(|(offset, _)| offset)
            .chain(std::iter::once(program.len()))
        {
            exercise(&program[..boundary]);
        }
    }
}
