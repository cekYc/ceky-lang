//! Explicit parser synchronization policies.

use crate::lexer::{Token, TokenKind};

/// Find the next `fn` at brace depth zero, or the end of the token stream.
pub(super) fn declaration_boundary(
    tokens: &[Token],
    declaration_start: usize,
    cursor: usize,
) -> usize {
    let cursor = cursor.min(tokens.len());
    let mut depth = 0usize;
    for token in tokens
        .get(declaration_start.min(cursor)..cursor)
        .unwrap_or_default()
    {
        update_depth(token.kind, &mut depth);
    }

    let mut index = cursor;
    while let Some(token) = tokens.get(index) {
        if token.kind == TokenKind::Fn && depth == 0 {
            break;
        }
        if token.kind == TokenKind::Eof {
            break;
        }
        update_depth(token.kind, &mut depth);
        index += 1;
    }
    index
}

/// Find a local `;` or `}` boundary. A semicolon is consumed; the closing
/// brace is left for the enclosing block parser.
pub(super) fn statement_boundary(tokens: &[Token], cursor: usize) -> usize {
    let mut index = cursor.min(tokens.len());
    let mut depth = 0usize;
    while let Some(token) = tokens.get(index) {
        match token.kind {
            TokenKind::LeftBrace => {
                depth += 1;
                index += 1;
            }
            TokenKind::RightBrace if depth == 0 => break,
            TokenKind::RightBrace => {
                depth -= 1;
                index += 1;
            }
            TokenKind::Semicolon if depth == 0 => {
                index += 1;
                break;
            }
            TokenKind::Eof => break,
            _ => index += 1,
        }
    }
    index
}

fn update_depth(kind: TokenKind, depth: &mut usize) {
    match kind {
        TokenKind::LeftBrace => *depth = depth.saturating_add(1),
        TokenKind::RightBrace => *depth = depth.saturating_sub(1),
        _ => {}
    }
}
