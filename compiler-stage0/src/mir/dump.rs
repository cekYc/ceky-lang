use std::fmt::Write;

use super::{
    BinaryOp, Comparison, Constant, Function, Operand, OperandKind, Program, Rvalue, RvalueKind,
    Statement, StatementKind, TerminatorKind, UnaryOp,
};

/// Produces a deterministic, source-independent textual MIR representation.
#[must_use]
pub fn dump(program: &Program) -> String {
    let mut output = String::new();
    let _ = writeln!(output, "entry @{}", program.entry.as_u32());
    for function in &program.functions {
        dump_function(&mut output, function);
    }
    output
}

fn dump_function(output: &mut String, function: &Function) {
    let _ = write!(output, "fn @{} {}(", function.id.as_u32(), function.name);
    for (index, parameter) in function.parameters.iter().enumerate() {
        if index != 0 {
            output.push_str(", ");
        }
        let local = &function.locals[parameter.index()];
        let _ = write!(output, "{parameter}: {}", local.ty);
    }
    let _ = writeln!(output, ") -> {} {{", function.return_type);
    for local in &function.locals {
        let debug_name = local
            .name
            .as_deref()
            .map_or(String::new(), |name| format!(" // {name}"));
        let _ = writeln!(
            output,
            "  local {}: {} [{:?}]{}",
            local.id, local.ty, local.kind, debug_name
        );
    }
    let _ = writeln!(output, "  entry {}", function.entry);
    for block in &function.blocks {
        let _ = writeln!(output, "  {}:", block.id);
        for statement in &block.statements {
            output.push_str("    ");
            dump_statement(output, statement);
            output.push('\n');
        }
        output.push_str("    -> ");
        match &block.terminator.kind {
            TerminatorKind::Goto(target) => {
                let _ = writeln!(output, "goto {target}");
            }
            TerminatorKind::SwitchBool {
                condition,
                if_true,
                if_false,
            } => {
                output.push_str("switch ");
                dump_operand(output, condition);
                let _ = writeln!(output, " [true: {if_true}, false: {if_false}]");
            }
            TerminatorKind::Return(value) => {
                output.push_str("return");
                if let Some(value) = value {
                    output.push(' ');
                    dump_operand(output, value);
                }
                output.push('\n');
            }
            TerminatorKind::Unreachable => output.push_str("unreachable\n"),
        }
    }
    output.push_str("}\n");
}

fn dump_statement(output: &mut String, statement: &Statement) {
    match &statement.kind {
        StatementKind::Assign { target, value } => {
            let _ = write!(output, "{target} = ");
            dump_rvalue(output, value);
        }
        StatementKind::Call {
            destination,
            function,
            arguments,
        } => {
            if let Some(destination) = destination {
                let _ = write!(output, "{destination} = ");
            }
            let _ = write!(output, "call @{}(", function.as_u32());
            for (index, argument) in arguments.iter().enumerate() {
                if index != 0 {
                    output.push_str(", ");
                }
                dump_operand(output, argument);
            }
            output.push(')');
        }
    }
}

fn dump_rvalue(output: &mut String, value: &Rvalue) {
    let _ = write!(output, "{} ", value.ty);
    match &value.kind {
        RvalueKind::Use(operand) => dump_operand(output, operand),
        RvalueKind::Unary { op, operand } => {
            output.push_str(unary_name(*op));
            output.push(' ');
            dump_operand(output, operand);
        }
        RvalueKind::Binary { op, left, right } => {
            output.push_str(binary_name(*op));
            output.push(' ');
            dump_operand(output, left);
            output.push_str(", ");
            dump_operand(output, right);
        }
    }
}

fn dump_operand(output: &mut String, operand: &Operand) {
    match &operand.kind {
        OperandKind::Copy(local) => {
            let _ = write!(output, "{local}:{}", operand.ty);
        }
        OperandKind::Constant(Constant::Integer {
            magnitude,
            negative,
        }) => {
            if *negative {
                output.push('-');
            }
            let _ = write!(output, "{magnitude}:{}", operand.ty);
        }
        OperandKind::Constant(Constant::Float { bits }) => {
            let _ = write!(output, "float({bits:#018x}):{}", operand.ty);
        }
        OperandKind::Constant(Constant::Bool(value)) => {
            let _ = write!(output, "{value}:bool");
        }
    }
}

const fn unary_name(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::CheckedNegate => "checked_neg",
        UnaryOp::FloatNegate => "float_neg",
        UnaryOp::BoolNot => "bool_not",
    }
}

fn binary_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::CheckedAdd => "checked_add",
        BinaryOp::CheckedSubtract => "checked_sub",
        BinaryOp::CheckedMultiply => "checked_mul",
        BinaryOp::CheckedDivide => "checked_div",
        BinaryOp::CheckedRemainder => "checked_rem",
        BinaryOp::FloatAdd => "float_add",
        BinaryOp::FloatSubtract => "float_sub",
        BinaryOp::FloatMultiply => "float_mul",
        BinaryOp::FloatDivide => "float_div",
        BinaryOp::Compare {
            predicate: Comparison::Equal,
            ..
        } => "eq",
        BinaryOp::Compare {
            predicate: Comparison::NotEqual,
            ..
        } => "ne",
        BinaryOp::Compare {
            predicate: Comparison::Less,
            ..
        } => "lt",
        BinaryOp::Compare {
            predicate: Comparison::LessEqual,
            ..
        } => "le",
        BinaryOp::Compare {
            predicate: Comparison::Greater,
            ..
        } => "gt",
        BinaryOp::Compare {
            predicate: Comparison::GreaterEqual,
            ..
        } => "ge",
    }
}
