//! Forward-only lexer for the bootstrap grammar.

mod token;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::source::{SourceFile, Span};

pub use token::{Token, TokenKind, dump};

const INVALID_CHARACTER: DiagnosticCode = DiagnosticCode::new("L0001");
const MALFORMED_NUMBER: DiagnosticCode = DiagnosticCode::new("L0002");
const UNTERMINATED_STRING: DiagnosticCode = DiagnosticCode::new("L0003");
const UNTERMINATED_COMMENT: DiagnosticCode = DiagnosticCode::new("L0004");
const COMMENT_NESTING_LIMIT: DiagnosticCode = DiagnosticCode::new("L0005");

const MAX_COMMENT_NESTING: usize = 1_024;

/// The complete result of lexing one source file. Lexical errors do not discard
/// the token stream, which lets the parser and inspection command make progress.
#[derive(Clone, Debug)]
pub struct LexOutput {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

impl LexOutput {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

/// Tokenize a validated UTF-8 source file. Every path through the scanner
/// consumes input or terminates, including malformed-input paths.
#[must_use]
pub fn lex(source: &SourceFile) -> LexOutput {
    Lexer::new(source).run()
}

struct Lexer<'source> {
    source: &'source SourceFile,
    bytes: &'source [u8],
    cursor: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl<'source> Lexer<'source> {
    fn new(source: &'source SourceFile) -> Self {
        Self {
            source,
            bytes: source.text().as_bytes(),
            cursor: 0,
            tokens: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    fn run(mut self) -> LexOutput {
        while !self.at_end() {
            self.scan_one();
        }
        self.push(TokenKind::Eof, self.cursor, self.cursor);
        LexOutput {
            tokens: self.tokens,
            diagnostics: self.diagnostics,
        }
    }

    fn scan_one(&mut self) {
        let start = self.cursor;
        match self.current() {
            Some(b' ' | b'\t' | b'\r' | b'\n') => {
                self.cursor += 1;
            }
            Some(byte) if byte.is_ascii_alphabetic() || byte == b'_' => {
                self.identifier(start);
            }
            Some(byte) if byte.is_ascii_digit() => self.number(start),
            Some(b'"') => self.string(start),
            Some(b'/') if self.peek(1) == Some(b'/') => self.line_comment(),
            Some(b'/') if self.peek(1) == Some(b'*') => self.block_comment(start),
            Some(b'(') => self.single(TokenKind::LeftParen, start),
            Some(b')') => self.single(TokenKind::RightParen, start),
            Some(b'{') => self.single(TokenKind::LeftBrace, start),
            Some(b'}') => self.single(TokenKind::RightBrace, start),
            Some(b',') => self.single(TokenKind::Comma, start),
            Some(b':') => self.single(TokenKind::Colon, start),
            Some(b';') => self.single(TokenKind::Semicolon, start),
            Some(b'%') => self.single(TokenKind::Percent, start),
            Some(b'+') => self.one_or_two(start, b'=', TokenKind::Plus, TokenKind::PlusEqual),
            Some(b'-') => {
                if self.peek(1) == Some(b'>') {
                    self.cursor += 2;
                    self.push(TokenKind::Arrow, start, self.cursor);
                } else {
                    self.one_or_two(start, b'=', TokenKind::Minus, TokenKind::MinusEqual);
                }
            }
            Some(b'*') => self.one_or_two(start, b'=', TokenKind::Star, TokenKind::StarEqual),
            Some(b'/') => self.one_or_two(start, b'=', TokenKind::Slash, TokenKind::SlashEqual),
            Some(b'=') => self.one_or_two(start, b'=', TokenKind::Equal, TokenKind::EqualEqual),
            Some(b'!') => self.one_or_two(start, b'=', TokenKind::Bang, TokenKind::BangEqual),
            Some(b'<') => self.one_or_two(start, b'=', TokenKind::Less, TokenKind::LessEqual),
            Some(b'>') => self.one_or_two(start, b'=', TokenKind::Greater, TokenKind::GreaterEqual),
            Some(b'&') if self.peek(1) == Some(b'&') => {
                self.cursor += 2;
                self.push(TokenKind::AmpAmp, start, self.cursor);
            }
            Some(b'|') if self.peek(1) == Some(b'|') => {
                self.cursor += 2;
                self.push(TokenKind::PipePipe, start, self.cursor);
            }
            Some(_) => self.invalid_character(start),
            None => {}
        }
    }

    fn identifier(&mut self, start: usize) {
        self.cursor += 1;
        while matches!(self.current(), Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_') {
            self.cursor += 1;
        }
        let text = &self.source.text()[start..self.cursor];
        self.push(TokenKind::keyword_or_identifier(text), start, self.cursor);
    }

    fn number(&mut self, start: usize) {
        let mut valid = self.digit_sequence();
        let mut is_float = false;

        if self.current() == Some(b'.') {
            is_float = true;
            self.cursor += 1;
            if self.current().is_some_and(|byte| byte.is_ascii_digit()) {
                valid &= self.digit_sequence();
            } else {
                valid = false;
            }
        }

        if matches!(self.current(), Some(b'e' | b'E')) {
            is_float = true;
            self.cursor += 1;
            if matches!(self.current(), Some(b'+' | b'-')) {
                self.cursor += 1;
            }
            if !self.current().is_some_and(|byte| byte.is_ascii_digit()) {
                valid = false;
            } else {
                valid &= self.digit_sequence();
            }
        }

        // Adjacent identifier characters would be a forbidden suffix. Consume
        // them into one error token so recovery never silently changes meaning.
        if matches!(self.current(), Some(byte) if byte.is_ascii_alphabetic() || byte == b'_') {
            valid = false;
            while matches!(self.current(), Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_')
            {
                self.cursor += 1;
            }
        }

        if valid {
            let kind = if is_float {
                TokenKind::Float
            } else {
                TokenKind::Integer
            };
            self.push(kind, start, self.cursor);
        } else {
            let span = self.span(start, self.cursor);
            self.diagnostics.push(
                Diagnostic::error(MALFORMED_NUMBER, "malformed numeric literal", span)
                    .with_primary_label("this is not a valid decimal literal")
                    .with_note(
                        "underscores are allowed only between digits; suffixes are not supported",
                    ),
            );
            self.push(TokenKind::Error, start, self.cursor);
        }
    }

    /// Consume digits and underscores, returning whether every underscore was
    /// surrounded by digits. The caller establishes that the first byte is a
    /// digit.
    fn digit_sequence(&mut self) -> bool {
        let mut valid = true;
        let mut previous_was_digit = false;
        while let Some(byte) = self.current() {
            if byte.is_ascii_digit() {
                previous_was_digit = true;
                self.cursor += 1;
            } else if byte == b'_' {
                if !previous_was_digit || !self.peek(1).is_some_and(|next| next.is_ascii_digit()) {
                    valid = false;
                }
                previous_was_digit = false;
                self.cursor += 1;
            } else {
                break;
            }
        }
        valid && previous_was_digit
    }

    fn string(&mut self, start: usize) {
        self.cursor += 1;
        while !self.at_end() {
            match self.current() {
                Some(b'"') => {
                    self.cursor += 1;
                    self.push(TokenKind::String, start, self.cursor);
                    return;
                }
                Some(b'\\') => {
                    self.cursor += 1;
                    if !self.at_end() {
                        self.advance_char();
                    }
                }
                Some(_) => self.advance_char(),
                None => break,
            }
        }

        let span = self.span(start, self.cursor);
        self.diagnostics.push(
            Diagnostic::error(UNTERMINATED_STRING, "unterminated string", span)
                .with_primary_label("string starts here but has no closing quote"),
        );
        self.push(TokenKind::Error, start, self.cursor);
    }

    fn line_comment(&mut self) {
        self.cursor += 2;
        while !matches!(self.current(), None | Some(b'\r' | b'\n')) {
            self.advance_char();
        }
    }

    fn block_comment(&mut self, start: usize) {
        self.cursor += 2;
        let mut depth = 1usize;
        let mut overflow_depth = 0usize;
        while depth > 0 && !self.at_end() {
            if self.current() == Some(b'/') && self.peek(1) == Some(b'*') {
                self.cursor += 2;
                if depth == MAX_COMMENT_NESTING && overflow_depth == 0 {
                    let span = self.span(start, self.cursor);
                    self.diagnostics.push(
                        Diagnostic::error(
                            COMMENT_NESTING_LIMIT,
                            "block comment nesting limit exceeded",
                            span,
                        )
                        .with_primary_label(format!(
                            "Stage-0 accepts at most {MAX_COMMENT_NESTING} nested block comments"
                        )),
                    );
                    overflow_depth = 1;
                } else if overflow_depth > 0 {
                    overflow_depth += 1;
                } else {
                    depth += 1;
                }
            } else if self.current() == Some(b'*') && self.peek(1) == Some(b'/') {
                self.cursor += 2;
                if overflow_depth > 0 {
                    overflow_depth -= 1;
                } else {
                    depth -= 1;
                }
            } else {
                self.advance_char();
            }
        }
        if depth != 0 {
            let span = self.span(start, self.cursor);
            self.diagnostics.push(
                Diagnostic::error(UNTERMINATED_COMMENT, "unterminated block comment", span)
                    .with_primary_label("comment starts here but is not closed"),
            );
        }
    }

    fn invalid_character(&mut self, start: usize) {
        self.advance_char();
        let span = self.span(start, self.cursor);
        let text = &self.source.text()[start..self.cursor];
        self.diagnostics.push(
            Diagnostic::error(
                INVALID_CHARACTER,
                format!("invalid character {text:?}"),
                span,
            )
            .with_primary_label("this character is not part of the bootstrap grammar"),
        );
        self.push(TokenKind::Error, start, self.cursor);
    }

    fn single(&mut self, kind: TokenKind, start: usize) {
        self.cursor += 1;
        self.push(kind, start, self.cursor);
    }

    fn one_or_two(&mut self, start: usize, second: u8, one: TokenKind, two: TokenKind) {
        self.cursor += 1;
        let kind = if self.current() == Some(second) {
            self.cursor += 1;
            two
        } else {
            one
        };
        self.push(kind, start, self.cursor);
    }

    fn push(&mut self, kind: TokenKind, start: usize, end: usize) {
        let lexeme = self.source.text()[start..end].to_owned();
        self.tokens.push(Token {
            kind,
            span: self.span(start, end),
            lexeme,
        });
    }

    fn span(&self, start: usize, end: usize) -> Span {
        // SourceMap bounds file sizes to u32 and every scanner transition keeps
        // start <= end, so this is an internal invariant rather than a response
        // to user syntax.
        Span::new(self.source.id(), start, end)
            .unwrap_or_else(|error| unreachable!("lexer produced an invalid span: {error}"))
    }

    fn advance_char(&mut self) {
        if let Some(character) = self.source.text()[self.cursor..].chars().next() {
            self.cursor += character.len_utf8();
        }
    }

    fn current(&self) -> Option<u8> {
        self.bytes.get(self.cursor).copied()
    }

    fn peek(&self, distance: usize) -> Option<u8> {
        self.bytes.get(self.cursor + distance).copied()
    }

    fn at_end(&self) -> bool {
        self.cursor == self.bytes.len()
    }
}

#[cfg(test)]
mod tests;
