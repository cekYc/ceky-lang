use std::fmt::{self, Write};

use crate::source::Span;

/// A lexical category. Keyword variants are distinct so the parser never does
/// repeated string comparisons.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TokenKind {
    Error,
    Eof,
    Identifier,
    Integer,
    Float,
    String,
    Fn,
    Let,
    Mut,
    If,
    Else,
    While,
    For,
    Break,
    Continue,
    Return,
    True,
    False,
    LeftParen,
    RightParen,
    LeftBrace,
    RightBrace,
    Comma,
    Colon,
    Semicolon,
    Arrow,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqualEqual,
    BangEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    AmpAmp,
    PipePipe,
    Bang,
    Equal,
    PlusEqual,
    MinusEqual,
    StarEqual,
    SlashEqual,
}

impl TokenKind {
    #[must_use]
    pub fn keyword_or_identifier(text: &str) -> Self {
        match text {
            "fn" => Self::Fn,
            "let" => Self::Let,
            "mut" => Self::Mut,
            "if" => Self::If,
            "else" => Self::Else,
            "while" => Self::While,
            "for" => Self::For,
            "break" => Self::Break,
            "continue" => Self::Continue,
            "return" => Self::Return,
            "true" => Self::True,
            "false" => Self::False,
            _ => Self::Identifier,
        }
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Eof => "EOF",
            Self::Identifier => "IDENTIFIER",
            Self::Integer => "INTEGER",
            Self::Float => "FLOAT",
            Self::String => "STRING",
            Self::Fn => "FN",
            Self::Let => "LET",
            Self::Mut => "MUT",
            Self::If => "IF",
            Self::Else => "ELSE",
            Self::While => "WHILE",
            Self::For => "FOR",
            Self::Break => "BREAK",
            Self::Continue => "CONTINUE",
            Self::Return => "RETURN",
            Self::True => "TRUE",
            Self::False => "FALSE",
            Self::LeftParen => "LEFT_PAREN",
            Self::RightParen => "RIGHT_PAREN",
            Self::LeftBrace => "LEFT_BRACE",
            Self::RightBrace => "RIGHT_BRACE",
            Self::Comma => "COMMA",
            Self::Colon => "COLON",
            Self::Semicolon => "SEMICOLON",
            Self::Arrow => "ARROW",
            Self::Plus => "PLUS",
            Self::Minus => "MINUS",
            Self::Star => "STAR",
            Self::Slash => "SLASH",
            Self::Percent => "PERCENT",
            Self::EqualEqual => "EQUAL_EQUAL",
            Self::BangEqual => "BANG_EQUAL",
            Self::Less => "LESS",
            Self::LessEqual => "LESS_EQUAL",
            Self::Greater => "GREATER",
            Self::GreaterEqual => "GREATER_EQUAL",
            Self::AmpAmp => "AMP_AMP",
            Self::PipePipe => "PIPE_PIPE",
            Self::Bang => "BANG",
            Self::Equal => "EQUAL",
            Self::PlusEqual => "PLUS_EQUAL",
            Self::MinusEqual => "MINUS_EQUAL",
            Self::StarEqual => "STAR_EQUAL",
            Self::SlashEqual => "SLASH_EQUAL",
        }
    }
}

impl fmt::Display for TokenKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub lexeme: String,
}

/// Produce a deterministic token stream dump suitable for inspection and
/// golden tests.
#[must_use]
pub fn dump(tokens: &[Token]) -> String {
    let mut output = String::new();
    for token in tokens {
        let _ = writeln!(
            output,
            "{:<14} @{}:{}..{} {:?}",
            token.kind.name(),
            token.span.file().as_u32(),
            token.span.start(),
            token.span.end(),
            token.lexeme
        );
    }
    output
}
