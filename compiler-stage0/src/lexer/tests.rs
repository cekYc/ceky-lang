use super::{TokenKind, dump, lex};
use crate::source::SourceMap;

fn lex_text(text: &str) -> super::LexOutput {
    let mut sources = SourceMap::new();
    let id = sources
        .add("test.lang", text)
        .expect("test source is valid");
    lex(sources.get(id).expect("source was just inserted"))
}

fn kinds(text: &str) -> Vec<TokenKind> {
    lex_text(text)
        .tokens
        .into_iter()
        .map(|token| token.kind)
        .collect()
}

#[test]
fn empty_and_whitespace_sources_emit_only_eof() {
    assert_eq!(kinds(""), [TokenKind::Eof]);
    assert_eq!(kinds(" \t\r\n"), [TokenKind::Eof]);
}

#[test]
fn recognizes_keywords_only_as_complete_identifiers() {
    assert_eq!(
        kinds("fn let mut if else while for break continue return true false fnord"),
        [
            TokenKind::Fn,
            TokenKind::Let,
            TokenKind::Mut,
            TokenKind::If,
            TokenKind::Else,
            TokenKind::While,
            TokenKind::For,
            TokenKind::Break,
            TokenKind::Continue,
            TokenKind::Return,
            TokenKind::True,
            TokenKind::False,
            TokenKind::Identifier,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn recognizes_all_punctuation_with_longest_match() {
    assert_eq!(
        kinds("( ) { } , : ; -> + - * / % == != < <= > >= && || ! = += -= *= /="),
        [
            TokenKind::LeftParen,
            TokenKind::RightParen,
            TokenKind::LeftBrace,
            TokenKind::RightBrace,
            TokenKind::Comma,
            TokenKind::Colon,
            TokenKind::Semicolon,
            TokenKind::Arrow,
            TokenKind::Plus,
            TokenKind::Minus,
            TokenKind::Star,
            TokenKind::Slash,
            TokenKind::Percent,
            TokenKind::EqualEqual,
            TokenKind::BangEqual,
            TokenKind::Less,
            TokenKind::LessEqual,
            TokenKind::Greater,
            TokenKind::GreaterEqual,
            TokenKind::AmpAmp,
            TokenKind::PipePipe,
            TokenKind::Bang,
            TokenKind::Equal,
            TokenKind::PlusEqual,
            TokenKind::MinusEqual,
            TokenKind::StarEqual,
            TokenKind::SlashEqual,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn recognizes_decimal_integers_and_floats() {
    let output = lex_text("0 12 1_000 1.25 6e3 7E-2 8_0.2_5e+1_0");
    assert!(output.diagnostics.is_empty());
    assert_eq!(
        output
            .tokens
            .iter()
            .map(|token| token.kind)
            .collect::<Vec<_>>(),
        [
            TokenKind::Integer,
            TokenKind::Integer,
            TokenKind::Integer,
            TokenKind::Float,
            TokenKind::Float,
            TokenKind::Float,
            TokenKind::Float,
            TokenKind::Eof,
        ]
    );
}

#[test]
fn malformed_numbers_are_one_located_error_token() {
    for text in ["1_", "1__2", "1.", "1e", "1e+", "12suffix"] {
        let output = lex_text(text);
        assert_eq!(output.diagnostics.len(), 1, "{text}");
        assert_eq!(output.diagnostics[0].code.as_str(), "L0002", "{text}");
        assert_eq!(output.diagnostics[0].primary_span.start(), 0, "{text}");
        assert_eq!(
            output.diagnostics[0].primary_span.end(),
            text.len(),
            "{text}"
        );
        assert_eq!(output.tokens[0].kind, TokenKind::Error, "{text}");
        assert_eq!(
            output.tokens.last().map(|token| token.kind),
            Some(TokenKind::Eof)
        );
    }
}

#[test]
fn comments_are_discarded_and_block_comments_nest() {
    let output = lex_text("a // line\r\n /* outer /* inner */ end */ b");
    assert!(output.diagnostics.is_empty());
    assert_eq!(
        output
            .tokens
            .iter()
            .map(|token| (token.kind, token.lexeme.as_str()))
            .collect::<Vec<_>>(),
        [
            (TokenKind::Identifier, "a"),
            (TokenKind::Identifier, "b"),
            (TokenKind::Eof, ""),
        ]
    );
}

#[test]
fn reports_unterminated_comment_and_string() {
    let comment = lex_text("/* outer /* inner */");
    assert_eq!(comment.diagnostics[0].code.as_str(), "L0004");
    assert_eq!(
        comment.tokens,
        [super::Token {
            kind: TokenKind::Eof,
            span: comment.tokens[0].span,
            lexeme: String::new()
        }]
    );

    let string = lex_text("\"escaped \\\" quote");
    assert_eq!(string.diagnostics[0].code.as_str(), "L0003");
    assert_eq!(string.tokens[0].kind, TokenKind::Error);
}

#[test]
fn rejects_unicode_identifiers_without_losing_utf8_boundaries() {
    let output = lex_text("café λ");
    assert_eq!(output.diagnostics.len(), 2);
    assert_eq!(output.tokens[0].lexeme, "caf");
    assert_eq!(output.tokens[1].lexeme, "é");
    assert_eq!(output.tokens[1].span.start(), 3);
    assert_eq!(output.tokens[1].span.end(), 5);
    assert_eq!(output.tokens[2].lexeme, "λ");
    assert_eq!(output.tokens[2].span.start(), 6);
    assert_eq!(output.tokens[2].span.end(), 8);
}

#[test]
fn token_spans_and_dump_are_exact_and_deterministic() {
    let output = lex_text("fn add() {}");
    assert_eq!(output.tokens[0].span.start(), 0);
    assert_eq!(output.tokens[0].span.end(), 2);
    assert_eq!(output.tokens.last().expect("EOF").span.start(), 11);
    assert_eq!(output.tokens.last().expect("EOF").span.end(), 11);
    let first = dump(&output.tokens);
    assert_eq!(first, dump(&output.tokens));
    assert!(first.contains("FN"));
    assert!(first.contains("@0:0..2 \"fn\""));
    assert!(first.contains("EOF"));
}

#[test]
fn malformed_corpus_always_reaches_eof() {
    let corpus = [
        "@#$^&|`~",
        "\"",
        "\\",
        "/* /* /*",
        "1e+wat",
        "ééé",
        "\0",
        "}\nfn x( {",
    ];
    for text in corpus {
        let output = lex_text(text);
        assert_eq!(
            output.tokens.last().map(|token| token.kind),
            Some(TokenKind::Eof),
            "scanner did not reach EOF for {text:?}"
        );
    }
}

#[test]
fn deeply_nested_comments_report_a_limit_and_terminate() {
    let source = format!("{}{}", "/*".repeat(2_000), "*/".repeat(2_000));
    let output = lex_text(&source);
    assert!(
        output
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "L0005")
    );
    assert_eq!(
        output.tokens.last().map(|token| token.kind),
        Some(TokenKind::Eof)
    );
}
