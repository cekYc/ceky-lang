//! Hand-written recursive-descent and Pratt parser.

mod recovery;

use crate::ast::{
    AssignOp, Ast, BinaryOp, Block, Expr, ExprKind, Function, Ident, Item, NumberKind, Parameter,
    Stmt, StmtKind, TypeRef, UnaryOp,
};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::lexer::{Token, TokenKind};
use crate::source::{SourceFile, Span};

const EXPECTED_DECLARATION: DiagnosticCode = DiagnosticCode::new("P0001");
const EXPECTED_IDENTIFIER: DiagnosticCode = DiagnosticCode::new("P0002");
const EXPECTED_TOKEN: DiagnosticCode = DiagnosticCode::new("P0003");
const EXPECTED_EXPRESSION: DiagnosticCode = DiagnosticCode::new("P0004");
const UNSUPPORTED_SYNTAX: DiagnosticCode = DiagnosticCode::new("P0005");
const NESTING_LIMIT: DiagnosticCode = DiagnosticCode::new("P0006");

// Keeps ordinary malformed input from exhausting the Rust bootstrap
// compiler's call stack. The limit is deliberately implementation-defined in
// v0.0; a later phase may make resource limits configurable.
const MAX_NESTING_DEPTH: usize = 128;
const MAX_EXPRESSION_NODES: usize = 1_024;

#[derive(Clone, Debug)]
pub struct ParseOutput {
    pub ast: Ast,
    pub diagnostics: Vec<Diagnostic>,
}

impl ParseOutput {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

/// Parse a token stream from `source`. The result always contains an AST for
/// declarations that were structurally valid enough to retain.
#[must_use]
pub fn parse(source: &SourceFile, tokens: &[Token]) -> ParseOutput {
    Parser::new(source, tokens).parse()
}

struct Parser<'tokens> {
    tokens: &'tokens [Token],
    cursor: usize,
    eof: Token,
    diagnostics: Vec<Diagnostic>,
    nesting_depth: usize,
    expression_nodes: usize,
    expression_limit_reported: bool,
}

impl<'tokens> Parser<'tokens> {
    fn new(source: &SourceFile, tokens: &'tokens [Token]) -> Self {
        let eof_span = span(source, source.len(), source.len());
        Self {
            tokens,
            cursor: 0,
            eof: Token {
                kind: TokenKind::Eof,
                span: eof_span,
                lexeme: String::new(),
            },
            diagnostics: Vec::new(),
            nesting_depth: 0,
            expression_nodes: 0,
            expression_limit_reported: false,
        }
    }

    fn parse(mut self) -> ParseOutput {
        let file_span =
            Span::new(self.eof.span.file(), 0, self.eof.span.end()).unwrap_or(self.eof.span);
        let mut items = Vec::new();

        while !self.at(TokenKind::Eof) {
            let start = self.cursor;
            if self.at(TokenKind::Error) {
                self.advance();
                continue;
            }
            if !self.at(TokenKind::Fn) {
                let current = self.current();
                self.diagnostics.push(
                    Diagnostic::error(
                        EXPECTED_DECLARATION,
                        "expected a function declaration",
                        current.span,
                    )
                    .with_primary_label(format!("expected `fn`, found {}", current.kind.name())),
                );
                self.recover_declaration(start);
            } else {
                match self.function() {
                    Ok(function) => items.push(Item::Function(function)),
                    Err(()) => self.recover_declaration(start),
                }
            }
            if self.cursor == start && !self.at(TokenKind::Eof) {
                self.advance();
            }
        }

        ParseOutput {
            ast: Ast {
                span: file_span,
                items,
            },
            diagnostics: self.diagnostics,
        }
    }

    fn function(&mut self) -> Result<Function, ()> {
        let keyword = self.expect(TokenKind::Fn, "`fn`")?;
        let name = self.ident("function name")?;
        self.expect(TokenKind::LeftParen, "`(` after the function name")?;

        let mut parameters = Vec::new();
        if !self.at(TokenKind::RightParen) {
            loop {
                let parameter_name = self.ident("parameter name")?;
                self.expect(TokenKind::Colon, "`:` after the parameter name")?;
                let ty = self.type_ref("parameter type")?;
                let parameter_span = merge(parameter_name.span, ty.span);
                parameters.push(Parameter {
                    span: parameter_span,
                    name: parameter_name,
                    ty,
                });
                if !self.take(TokenKind::Comma) {
                    break;
                }
                if self.at(TokenKind::RightParen) {
                    break;
                }
            }
        }
        self.expect(TokenKind::RightParen, "`)` after the parameter list")?;

        let return_type = if self.take(TokenKind::Arrow) {
            Some(self.type_ref("return type")?)
        } else {
            None
        };
        let body = self.block()?;
        Ok(Function {
            span: merge(keyword.span, body.span),
            name,
            parameters,
            return_type,
            body,
        })
    }

    fn type_ref(&mut self, context: &str) -> Result<TypeRef, ()> {
        let token = self.expect_identifier(context)?;
        Ok(TypeRef {
            span: token.span,
            name: token.lexeme,
        })
    }

    fn ident(&mut self, context: &str) -> Result<Ident, ()> {
        let token = self.expect_identifier(context)?;
        Ok(Ident {
            span: token.span,
            text: token.lexeme,
        })
    }

    fn expect_identifier(&mut self, context: &str) -> Result<Token, ()> {
        if self.at(TokenKind::Identifier) {
            Ok(self.advance())
        } else {
            let current = self.current();
            self.diagnostics.push(
                Diagnostic::error(
                    EXPECTED_IDENTIFIER,
                    format!("expected {context}"),
                    current.span,
                )
                .with_primary_label(format!(
                    "expected an identifier, found {}",
                    current.kind.name()
                )),
            );
            Err(())
        }
    }

    fn block(&mut self) -> Result<Block, ()> {
        self.with_nesting(|parser| parser.block_inner())
    }

    fn block_inner(&mut self) -> Result<Block, ()> {
        let open = self.expect(TokenKind::LeftBrace, "`{` to begin a block")?;
        let mut statements = Vec::new();
        let mut tail = None;

        while !self.at(TokenKind::RightBrace) && !self.at(TokenKind::Eof) {
            let start = self.cursor;
            let result = match self.current().kind {
                TokenKind::Let => self.let_statement().map(|statement| {
                    statements.push(statement);
                }),
                TokenKind::Return => self.return_statement().map(|statement| {
                    statements.push(statement);
                }),
                TokenKind::While => self.while_statement().map(|statement| {
                    statements.push(statement);
                }),
                TokenKind::Break | TokenKind::Continue | TokenKind::For => {
                    let token = self.advance();
                    self.diagnostics.push(
                        Diagnostic::error(
                            UNSUPPORTED_SYNTAX,
                            format!("`{}` syntax is not available in v0.1", token.lexeme),
                            token.span,
                        )
                        .with_primary_label("this control-flow form is reserved for a later phase"),
                    );
                    Err(())
                }
                TokenKind::Error => {
                    self.advance();
                    Err(())
                }
                _ => match self.expression(0) {
                    Ok(expression) if self.at(TokenKind::Semicolon) => {
                        let semicolon = self.advance();
                        let statement_span = merge(expression.span, semicolon.span);
                        statements.push(Stmt {
                            span: statement_span,
                            kind: StmtKind::Expr(expression),
                        });
                        Ok(())
                    }
                    Ok(expression) if self.at(TokenKind::RightBrace) => {
                        tail = Some(Box::new(expression));
                        Ok(())
                    }
                    Ok(expression)
                        if matches!(&expression.kind, ExprKind::If { .. } | ExprKind::Block(_)) =>
                    {
                        let statement_span = expression.span;
                        statements.push(Stmt {
                            span: statement_span,
                            kind: StmtKind::Expr(expression),
                        });
                        Ok(())
                    }
                    Ok(expression) => {
                        let current = self.current();
                        self.diagnostics.push(
                            Diagnostic::error(
                                EXPECTED_TOKEN,
                                "expected `;` after expression",
                                current.span,
                            )
                            .with_primary_label("an expression statement must end with `;`")
                            .with_secondary_label(expression.span, "expression starts here"),
                        );
                        Err(())
                    }
                    Err(()) => Err(()),
                },
            };

            if result.is_err() {
                self.recover_statement();
            }
            if self.cursor == start && !self.at(TokenKind::RightBrace) && !self.at(TokenKind::Eof) {
                self.advance();
            }
            if tail.is_some() {
                break;
            }
        }

        if self.at(TokenKind::Eof) {
            let eof = self.current();
            self.diagnostics.push(
                Diagnostic::error(EXPECTED_TOKEN, "unterminated block", eof.span)
                    .with_primary_label("expected `}` before end of file")
                    .with_secondary_label(open.span, "block starts here"),
            );
            return Err(());
        }
        let close = self.expect(TokenKind::RightBrace, "`}` to end the block")?;
        Ok(Block {
            span: merge(open.span, close.span),
            statements,
            tail,
        })
    }

    fn let_statement(&mut self) -> Result<Stmt, ()> {
        let keyword = self.expect(TokenKind::Let, "`let`")?;
        let mutable = self.take(TokenKind::Mut);
        let name = self.ident("binding name")?;
        let ty = if self.take(TokenKind::Colon) {
            Some(self.type_ref("binding type")?)
        } else {
            None
        };
        self.expect(TokenKind::Equal, "`=` in a binding declaration")?;
        let initializer = self.expression(0)?;
        let end = self
            .take_token(TokenKind::Semicolon)
            .map_or(initializer.span, |semicolon| semicolon.span);
        Ok(Stmt {
            span: merge(keyword.span, end),
            kind: StmtKind::Let {
                mutable,
                name,
                ty,
                initializer,
            },
        })
    }

    fn return_statement(&mut self) -> Result<Stmt, ()> {
        let keyword = self.expect(TokenKind::Return, "`return`")?;
        if let Some(semicolon) = self.take_token(TokenKind::Semicolon) {
            return Ok(Stmt {
                span: merge(keyword.span, semicolon.span),
                kind: StmtKind::Return(None),
            });
        }
        if self.at(TokenKind::RightBrace) {
            return Ok(Stmt {
                span: keyword.span,
                kind: StmtKind::Return(None),
            });
        }

        let value = self.expression(0)?;
        let end = self
            .take_token(TokenKind::Semicolon)
            .map_or(value.span, |semicolon| semicolon.span);
        Ok(Stmt {
            span: merge(keyword.span, end),
            kind: StmtKind::Return(Some(value)),
        })
    }

    fn while_statement(&mut self) -> Result<Stmt, ()> {
        let keyword = self.expect(TokenKind::While, "`while`")?;
        let condition = self.expression(0)?;
        let body = self.block()?;
        let end = self
            .take_token(TokenKind::Semicolon)
            .map_or(body.span, |semicolon| semicolon.span);
        Ok(Stmt {
            span: merge(keyword.span, end),
            kind: StmtKind::While { condition, body },
        })
    }

    fn expression(&mut self, minimum_binding_power: u8) -> Result<Expr, ()> {
        self.with_nesting(|parser| parser.expression_inner(minimum_binding_power))
    }

    fn expression_inner(&mut self, minimum_binding_power: u8) -> Result<Expr, ()> {
        let mut left = self.prefix()?;

        loop {
            if self.at(TokenKind::LeftParen) {
                if 15 < minimum_binding_power {
                    break;
                }
                left = self.call(left)?;
                self.record_expression_node(left.span)?;
                continue;
            }

            let Some((left_power, right_power, infix)) = infix(self.current().kind) else {
                break;
            };
            if left_power < minimum_binding_power {
                break;
            }
            self.advance();
            let right = self.expression(right_power)?;
            let expression_span = merge(left.span, right.span);
            left = match infix {
                Infix::Binary(op) => Expr {
                    span: expression_span,
                    kind: ExprKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                },
                Infix::Assign(op) => Expr {
                    span: expression_span,
                    kind: ExprKind::Assign {
                        op,
                        target: Box::new(left),
                        value: Box::new(right),
                    },
                },
            };
            self.record_expression_node(left.span)?;
        }
        Ok(left)
    }

    fn prefix(&mut self) -> Result<Expr, ()> {
        let token = self.current().clone();
        let expression = match token.kind {
            TokenKind::Identifier => {
                self.advance();
                Ok(Expr {
                    span: token.span,
                    kind: ExprKind::Name(token.lexeme),
                })
            }
            TokenKind::Integer | TokenKind::Float => {
                self.advance();
                Ok(Expr {
                    span: token.span,
                    kind: ExprKind::Number {
                        text: token.lexeme,
                        kind: if token.kind == TokenKind::Integer {
                            NumberKind::Integer
                        } else {
                            NumberKind::Float
                        },
                    },
                })
            }
            TokenKind::True | TokenKind::False => {
                self.advance();
                Ok(Expr {
                    span: token.span,
                    kind: ExprKind::Bool(token.kind == TokenKind::True),
                })
            }
            TokenKind::String => {
                self.advance();
                self.diagnostics.push(
                    Diagnostic::error(
                        UNSUPPORTED_SYNTAX,
                        "string expressions are not available in v0.1",
                        token.span,
                    )
                    .with_primary_label("string semantics are deferred to v0.2"),
                );
                Err(())
            }
            TokenKind::Minus | TokenKind::Bang => {
                self.advance();
                let operand = self.expression(14)?;
                Ok(Expr {
                    span: merge(token.span, operand.span),
                    kind: ExprKind::Unary {
                        op: if token.kind == TokenKind::Minus {
                            UnaryOp::Negate
                        } else {
                            UnaryOp::Not
                        },
                        operand: Box::new(operand),
                    },
                })
            }
            TokenKind::LeftParen => {
                self.advance();
                let expression = self.expression(0)?;
                let close = self.expect(TokenKind::RightParen, "`)` after the expression")?;
                Ok(Expr {
                    span: merge(token.span, close.span),
                    kind: ExprKind::Group(Box::new(expression)),
                })
            }
            TokenKind::LeftBrace => {
                let block = self.block()?;
                Ok(Expr {
                    span: block.span,
                    kind: ExprKind::Block(block),
                })
            }
            TokenKind::If => self.if_expression(),
            TokenKind::Error => {
                self.advance();
                Err(())
            }
            _ => {
                self.diagnostics.push(
                    Diagnostic::error(EXPECTED_EXPRESSION, "expected an expression", token.span)
                        .with_primary_label(format!(
                            "{} cannot begin an expression",
                            token.kind.name()
                        )),
                );
                Err(())
            }
        }?;
        self.record_expression_node(expression.span)?;
        Ok(expression)
    }

    fn call(&mut self, callee: Expr) -> Result<Expr, ()> {
        self.expect(TokenKind::LeftParen, "`(`")?;
        let mut arguments = Vec::new();
        if !self.at(TokenKind::RightParen) {
            loop {
                arguments.push(self.expression(0)?);
                if !self.take(TokenKind::Comma) {
                    break;
                }
                if self.at(TokenKind::RightParen) {
                    break;
                }
            }
        }
        let close = self.expect(TokenKind::RightParen, "`)` after call arguments")?;
        Ok(Expr {
            span: merge(callee.span, close.span),
            kind: ExprKind::Call {
                callee: Box::new(callee),
                arguments,
            },
        })
    }

    fn if_expression(&mut self) -> Result<Expr, ()> {
        let keyword = self.expect(TokenKind::If, "`if`")?;
        let condition = self.expression(0)?;
        let then_branch = self.block()?;
        let else_branch = if self.take(TokenKind::Else) {
            if self.at(TokenKind::If) {
                Some(Box::new(self.expression(0)?))
            } else {
                let block = self.block()?;
                Some(Box::new(Expr {
                    span: block.span,
                    kind: ExprKind::Block(block),
                }))
            }
        } else {
            None
        };
        let end = else_branch
            .as_ref()
            .map_or(then_branch.span, |branch| branch.span);
        Ok(Expr {
            span: merge(keyword.span, end),
            kind: ExprKind::If {
                condition: Box::new(condition),
                then_branch,
                else_branch,
            },
        })
    }

    fn expect(&mut self, kind: TokenKind, description: &str) -> Result<Token, ()> {
        if self.at(kind) {
            Ok(self.advance())
        } else {
            let current = self.current();
            self.diagnostics.push(
                Diagnostic::error(
                    EXPECTED_TOKEN,
                    format!("expected {description}"),
                    current.span,
                )
                .with_primary_label(format!("found {} instead", current.kind.name())),
            );
            Err(())
        }
    }

    fn with_nesting<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<T, ()>,
    ) -> Result<T, ()> {
        if self.nesting_depth >= MAX_NESTING_DEPTH {
            let current = self.current();
            self.diagnostics.push(
                Diagnostic::error(NESTING_LIMIT, "syntax nesting limit exceeded", current.span)
                    .with_primary_label(format!(
                        "Stage-0 accepts at most {MAX_NESTING_DEPTH} nested syntax constructs"
                    ))
                    .with_note("reduce nesting and split the expression or control flow"),
            );
            return Err(());
        }

        self.nesting_depth += 1;
        let result = operation(self);
        self.nesting_depth -= 1;
        result
    }

    fn record_expression_node(&mut self, span: Span) -> Result<(), ()> {
        self.expression_nodes = self.expression_nodes.saturating_add(1);
        if self.expression_nodes <= MAX_EXPRESSION_NODES {
            return Ok(());
        }

        if !self.expression_limit_reported {
            self.expression_limit_reported = true;
            self.diagnostics.push(
                Diagnostic::error(NESTING_LIMIT, "expression complexity limit exceeded", span)
                    .with_primary_label(format!(
                        "Stage-0 accepts at most {MAX_EXPRESSION_NODES} expression nodes per file"
                    ))
                    .with_note("split this source file into smaller functions"),
            );
        }
        Err(())
    }

    fn recover_declaration(&mut self, declaration_start: usize) {
        self.cursor = recovery::declaration_boundary(self.tokens, declaration_start, self.cursor);
    }

    fn recover_statement(&mut self) {
        self.cursor = recovery::statement_boundary(self.tokens, self.cursor);
    }

    fn take(&mut self, kind: TokenKind) -> bool {
        self.take_token(kind).is_some()
    }

    fn take_token(&mut self, kind: TokenKind) -> Option<Token> {
        self.at(kind).then(|| self.advance())
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.current().kind == kind
    }

    fn current(&self) -> &Token {
        self.tokens.get(self.cursor).unwrap_or(&self.eof)
    }

    fn advance(&mut self) -> Token {
        let token = self.current().clone();
        if self.cursor < self.tokens.len() {
            self.cursor += 1;
        }
        token
    }
}

#[derive(Clone, Copy)]
enum Infix {
    Binary(BinaryOp),
    Assign(AssignOp),
}

const fn infix(kind: TokenKind) -> Option<(u8, u8, Infix)> {
    let result = match kind {
        TokenKind::Equal => (1, 1, Infix::Assign(AssignOp::Assign)),
        TokenKind::PlusEqual => (1, 1, Infix::Assign(AssignOp::Add)),
        TokenKind::MinusEqual => (1, 1, Infix::Assign(AssignOp::Subtract)),
        TokenKind::StarEqual => (1, 1, Infix::Assign(AssignOp::Multiply)),
        TokenKind::SlashEqual => (1, 1, Infix::Assign(AssignOp::Divide)),
        TokenKind::PipePipe => (2, 3, Infix::Binary(BinaryOp::LogicalOr)),
        TokenKind::AmpAmp => (4, 5, Infix::Binary(BinaryOp::LogicalAnd)),
        TokenKind::EqualEqual => (6, 7, Infix::Binary(BinaryOp::Equal)),
        TokenKind::BangEqual => (6, 7, Infix::Binary(BinaryOp::NotEqual)),
        TokenKind::Less => (8, 9, Infix::Binary(BinaryOp::Less)),
        TokenKind::LessEqual => (8, 9, Infix::Binary(BinaryOp::LessEqual)),
        TokenKind::Greater => (8, 9, Infix::Binary(BinaryOp::Greater)),
        TokenKind::GreaterEqual => (8, 9, Infix::Binary(BinaryOp::GreaterEqual)),
        TokenKind::Plus => (10, 11, Infix::Binary(BinaryOp::Add)),
        TokenKind::Minus => (10, 11, Infix::Binary(BinaryOp::Subtract)),
        TokenKind::Star => (12, 13, Infix::Binary(BinaryOp::Multiply)),
        TokenKind::Slash => (12, 13, Infix::Binary(BinaryOp::Divide)),
        TokenKind::Percent => (12, 13, Infix::Binary(BinaryOp::Remainder)),
        _ => return None,
    };
    Some(result)
}

fn merge(first: Span, second: Span) -> Span {
    first
        .merge(second)
        .unwrap_or_else(|error| unreachable!("parser combined unrelated spans: {error}"))
}

fn span(source: &SourceFile, start: usize, end: usize) -> Span {
    Span::new(source.id(), start, end)
        .unwrap_or_else(|error| unreachable!("parser constructed an invalid span: {error}"))
}

#[cfg(test)]
mod tests;
