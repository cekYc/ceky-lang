use std::fmt::Write;

use super::{
    AssignOp, Ast, BinaryOp, Block, Expr, ExprKind, Item, NumberKind, Stmt, StmtKind, TypeRef,
    UnaryOp,
};
use crate::source::Span;

/// Produce a deterministic, human-readable syntax tree dump.
#[must_use]
pub fn dump(ast: &Ast) -> String {
    let mut dumper = Dumper {
        output: String::new(),
    };
    dumper.line(0, "SourceFile", ast.span);
    for item in &ast.items {
        dumper.item(item, 1);
    }
    dumper.output
}

struct Dumper {
    output: String,
}

impl Dumper {
    fn line(&mut self, depth: usize, label: &str, span: Span) {
        let _ = writeln!(
            self.output,
            "{}{} @{}:{}..{}",
            "  ".repeat(depth),
            label,
            span.file().as_u32(),
            span.start(),
            span.end()
        );
    }

    fn item(&mut self, item: &Item, depth: usize) {
        match item {
            Item::Function(function) => {
                self.line(
                    depth,
                    &format!("Function {}", quoted(&function.name.text)),
                    function.span,
                );
                for parameter in &function.parameters {
                    self.line(
                        depth + 1,
                        &format!(
                            "Parameter {}: {}",
                            quoted(&parameter.name.text),
                            quoted(&parameter.ty.name)
                        ),
                        parameter.span,
                    );
                }
                if let Some(return_type) = &function.return_type {
                    self.type_ref("ReturnType", return_type, depth + 1);
                }
                self.block(&function.body, depth + 1);
            }
        }
    }

    fn type_ref(&mut self, prefix: &str, ty: &TypeRef, depth: usize) {
        self.line(depth, &format!("{prefix} {}", quoted(&ty.name)), ty.span);
    }

    fn block(&mut self, block: &Block, depth: usize) {
        self.line(depth, "Block", block.span);
        for statement in &block.statements {
            self.statement(statement, depth + 1);
        }
        if let Some(tail) = &block.tail {
            self.line(depth + 1, "TailExpression", tail.span);
            self.expression(tail, depth + 2);
        }
    }

    fn statement(&mut self, statement: &Stmt, depth: usize) {
        match &statement.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                initializer,
            } => {
                let mut label = if *mutable {
                    format!("Let mut {}", quoted(&name.text))
                } else {
                    format!("Let {}", quoted(&name.text))
                };
                if let Some(ty) = ty {
                    let _ = write!(label, ": {}", quoted(&ty.name));
                }
                self.line(depth, &label, statement.span);
                self.expression(initializer, depth + 1);
            }
            StmtKind::Return(value) => {
                self.line(depth, "Return", statement.span);
                if let Some(value) = value {
                    self.expression(value, depth + 1);
                }
            }
            StmtKind::While { condition, body } => {
                self.line(depth, "While", statement.span);
                self.line(depth + 1, "Condition", condition.span);
                self.expression(condition, depth + 2);
                self.block(body, depth + 1);
            }
            StmtKind::Expr(expression) => {
                self.line(depth, "ExpressionStatement", statement.span);
                self.expression(expression, depth + 1);
            }
        }
    }

    fn expression(&mut self, expression: &Expr, depth: usize) {
        match &expression.kind {
            ExprKind::Name(name) => {
                self.line(depth, &format!("Name {}", quoted(name)), expression.span);
            }
            ExprKind::Number { text, kind } => {
                let kind = match kind {
                    NumberKind::Integer => "Integer",
                    NumberKind::Float => "Float",
                };
                self.line(depth, &format!("{kind} {}", quoted(text)), expression.span);
            }
            ExprKind::Bool(value) => {
                self.line(depth, &format!("Bool {value}"), expression.span);
            }
            ExprKind::Group(inner) => {
                self.line(depth, "Group", expression.span);
                self.expression(inner, depth + 1);
            }
            ExprKind::Unary { op, operand } => {
                self.line(depth, &format!("Unary {}", unary(*op)), expression.span);
                self.expression(operand, depth + 1);
            }
            ExprKind::Binary { op, left, right } => {
                self.line(depth, &format!("Binary {}", binary(*op)), expression.span);
                self.expression(left, depth + 1);
                self.expression(right, depth + 1);
            }
            ExprKind::Assign { op, target, value } => {
                self.line(depth, &format!("Assign {}", assign(*op)), expression.span);
                self.expression(target, depth + 1);
                self.expression(value, depth + 1);
            }
            ExprKind::Call { callee, arguments } => {
                self.line(depth, "Call", expression.span);
                self.expression(callee, depth + 1);
                for argument in arguments {
                    self.line(depth + 1, "Argument", argument.span);
                    self.expression(argument, depth + 2);
                }
            }
            ExprKind::Block(block) => self.block(block, depth),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.line(depth, "If", expression.span);
                self.line(depth + 1, "Condition", condition.span);
                self.expression(condition, depth + 2);
                self.block(then_branch, depth + 1);
                if let Some(else_branch) = else_branch {
                    self.line(depth + 1, "Else", else_branch.span);
                    self.expression(else_branch, depth + 2);
                }
            }
        }
    }
}

fn quoted(text: &str) -> String {
    format!("{text:?}")
}

const fn unary(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Negate => "-",
        UnaryOp::Not => "!",
    }
}

const fn binary(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Subtract => "-",
        BinaryOp::Multiply => "*",
        BinaryOp::Divide => "/",
        BinaryOp::Remainder => "%",
        BinaryOp::Equal => "==",
        BinaryOp::NotEqual => "!=",
        BinaryOp::Less => "<",
        BinaryOp::LessEqual => "<=",
        BinaryOp::Greater => ">",
        BinaryOp::GreaterEqual => ">=",
        BinaryOp::LogicalAnd => "&&",
        BinaryOp::LogicalOr => "||",
    }
}

const fn assign(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "=",
        AssignOp::Add => "+=",
        AssignOp::Subtract => "-=",
        AssignOp::Multiply => "*=",
        AssignOp::Divide => "/=",
    }
}
