use std::fmt::Write;

use crate::ast::{AssignOp, BinaryOp, UnaryOp};

use super::{Block, Expr, ExprKind, Program, Stmt, StmtKind};

/// Produces a deterministic, source-independent representation of typed HIR.
#[must_use]
pub fn dump(program: &Program) -> String {
    let mut output = String::new();
    for function in &program.functions {
        let _ = write!(output, "fn @{} {}(", function.id.as_u32(), function.name);
        for (index, parameter) in function.parameters.iter().enumerate() {
            if index != 0 {
                output.push_str(", ");
            }
            let _ = write!(
                output,
                "%{} {}: {}",
                parameter.id.as_u32(),
                parameter.name,
                parameter.ty
            );
        }
        let _ = writeln!(output, ") -> {}", function.return_type);
        dump_block(&mut output, &function.body, 1);
    }
    output
}

fn dump_block(output: &mut String, block: &Block, depth: usize) {
    indent(output, depth);
    let _ = writeln!(output, "block: {}", block.ty);
    for statement in &block.statements {
        dump_statement(output, statement, depth + 1);
    }
    if let Some(tail) = &block.tail {
        indent(output, depth + 1);
        output.push_str("tail ");
        dump_expression(output, tail, depth + 1);
        output.push('\n');
    }
}

fn dump_statement(output: &mut String, statement: &Stmt, depth: usize) {
    indent(output, depth);
    match &statement.kind {
        StmtKind::Let { local, initializer } => {
            let _ = write!(output, "let %{} = ", local.as_u32());
            dump_expression(output, initializer, depth);
            output.push('\n');
        }
        StmtKind::Return(value) => {
            output.push_str("return");
            if let Some(value) = value {
                output.push(' ');
                dump_expression(output, value, depth);
            }
            output.push('\n');
        }
        StmtKind::While { condition, body } => {
            output.push_str("while ");
            dump_expression(output, condition, depth);
            output.push('\n');
            dump_block(output, body, depth + 1);
        }
        StmtKind::Expr(expression) => {
            output.push_str("expr ");
            dump_expression(output, expression, depth);
            output.push('\n');
        }
    }
}

fn dump_expression(output: &mut String, expression: &Expr, depth: usize) {
    let _ = write!(output, "({} ", expression.ty);
    match &expression.kind {
        ExprKind::Local(local) => {
            let _ = write!(output, "%{}", local.as_u32());
        }
        ExprKind::Integer {
            magnitude,
            negative,
        } => {
            if *negative {
                output.push('-');
            }
            let _ = write!(output, "{magnitude}");
        }
        ExprKind::Float { bits } => match expression.ty {
            crate::types::Type::F32 => {
                let _ = write!(output, "{:?}", f32::from_bits(*bits as u32));
            }
            crate::types::Type::F64 => {
                let _ = write!(output, "{:?}", f64::from_bits(*bits));
            }
            _ => {
                let _ = write!(output, "float-bits({bits:#x})");
            }
        },
        ExprKind::Bool(value) => {
            let _ = write!(output, "{value}");
        }
        ExprKind::Unary { op, operand } => {
            output.push_str(unary_name(*op));
            output.push(' ');
            dump_expression(output, operand, depth);
        }
        ExprKind::Binary { op, left, right } => {
            output.push_str(binary_name(*op));
            output.push(' ');
            dump_expression(output, left, depth);
            output.push(' ');
            dump_expression(output, right, depth);
        }
        ExprKind::Assign { op, target, value } => {
            let _ = write!(output, "{} %{} ", assign_name(*op), target.as_u32());
            dump_expression(output, value, depth);
        }
        ExprKind::Call {
            function,
            arguments,
        } => {
            let _ = write!(output, "call @{}", function.as_u32());
            for argument in arguments {
                output.push(' ');
                dump_expression(output, argument, depth);
            }
        }
        ExprKind::Block(block) => {
            output.push_str("block\n");
            dump_block(output, block, depth + 1);
            indent(output, depth);
        }
        ExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            output.push_str("if ");
            dump_expression(output, condition, depth);
            output.push('\n');
            dump_block(output, then_branch, depth + 1);
            if let Some(branch) = else_branch {
                indent(output, depth + 1);
                output.push_str("else ");
                dump_expression(output, branch, depth + 1);
                output.push('\n');
                indent(output, depth);
            } else {
                indent(output, depth);
            }
        }
    }
    output.push(')');
}

fn indent(output: &mut String, depth: usize) {
    for _ in 0..depth {
        output.push_str("  ");
    }
}

const fn unary_name(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Negate => "neg",
        UnaryOp::Not => "not",
    }
}

const fn binary_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "add",
        BinaryOp::Subtract => "sub",
        BinaryOp::Multiply => "mul",
        BinaryOp::Divide => "div",
        BinaryOp::Remainder => "rem",
        BinaryOp::Equal => "eq",
        BinaryOp::NotEqual => "ne",
        BinaryOp::Less => "lt",
        BinaryOp::LessEqual => "le",
        BinaryOp::Greater => "gt",
        BinaryOp::GreaterEqual => "ge",
        BinaryOp::LogicalAnd => "and",
        BinaryOp::LogicalOr => "or",
    }
}

const fn assign_name(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "assign",
        AssignOp::Add => "add_assign",
        AssignOp::Subtract => "sub_assign",
        AssignOp::Multiply => "mul_assign",
        AssignOp::Divide => "div_assign",
    }
}
