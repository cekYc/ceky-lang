//! Portable C11 emission for validated v0.1 MIR.
//!
//! This module is intentionally a pure MIR consumer. Source syntax and HIR
//! decisions have already been made; emission only renders explicit locals,
//! operations, calls, and control-flow edges.

use std::collections::BTreeSet;
use std::error::Error;
use std::fmt::{self, Write as _};

use crate::mir::{
    self, BasicBlock, BinaryOp, Comparison, Constant, Function, Operand, OperandKind, Rvalue,
    RvalueKind, StatementKind, TerminatorKind, UnaryOp,
};
use crate::types::Type;

/// C emission failed because the MIR boundary was invalid.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmitError {
    errors: Vec<mir::ValidationError>,
}

impl EmitError {
    #[must_use]
    pub fn validation_errors(&self) -> &[mir::ValidationError] {
        &self.errors
    }
}

impl fmt::Display for EmitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "cannot emit invalid MIR")?;
        for error in &self.errors {
            write!(formatter, "\n  {error}")?;
        }
        Ok(())
    }
}

impl Error for EmitError {}

/// Emit deterministic, readable C11 from a validated MIR program.
pub fn emit(program: &mir::Program) -> Result<String, EmitError> {
    if let Err(errors) = mir::validate(program) {
        return Err(EmitError { errors });
    }
    Ok(Emitter::new(program).emit_program())
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum CheckedOp {
    Add,
    Subtract,
    Multiply,
    Negate,
    Divide,
    Remainder,
}

struct Emitter<'program> {
    program: &'program mir::Program,
    output: String,
    checked_helpers: BTreeSet<(Type, CheckedOp)>,
    float_helpers: BTreeSet<Type>,
}

impl<'program> Emitter<'program> {
    fn new(program: &'program mir::Program) -> Self {
        let mut emitter = Self {
            program,
            output: String::new(),
            checked_helpers: BTreeSet::new(),
            float_helpers: BTreeSet::new(),
        };
        emitter.scan_requirements();
        emitter
    }

    fn emit_program(mut self) -> String {
        self.emit_prelude();
        self.emit_runtime_helpers();
        self.emit_prototypes();
        for function in &self.program.functions {
            self.emit_function(function);
        }
        self.emit_entry_wrapper();
        self.output
    }

    fn scan_requirements(&mut self) {
        for function in &self.program.functions {
            let reachable = reachable_blocks(function);
            for block in function
                .blocks
                .iter()
                .filter(|block| reachable[block.id.index()])
            {
                for statement in &block.statements {
                    match &statement.kind {
                        StatementKind::Assign { value, .. } => self.scan_rvalue(value),
                        StatementKind::Call { arguments, .. } => {
                            for argument in arguments {
                                self.scan_operand(argument);
                            }
                        }
                    }
                }
                match &block.terminator.kind {
                    TerminatorKind::SwitchBool { condition, .. }
                    | TerminatorKind::Return(Some(condition)) => self.scan_operand(condition),
                    TerminatorKind::Goto(_)
                    | TerminatorKind::Return(None)
                    | TerminatorKind::Unreachable => {}
                }
            }
        }
    }

    fn scan_rvalue(&mut self, value: &Rvalue) {
        match &value.kind {
            RvalueKind::Use(operand) => self.scan_operand(operand),
            RvalueKind::Unary { op, operand } => {
                self.scan_operand(operand);
                if *op == UnaryOp::CheckedNegate {
                    self.checked_helpers.insert((value.ty, CheckedOp::Negate));
                }
            }
            RvalueKind::Binary { op, left, right } => {
                self.scan_operand(left);
                self.scan_operand(right);
                let checked = match op {
                    BinaryOp::CheckedAdd => Some(CheckedOp::Add),
                    BinaryOp::CheckedSubtract => Some(CheckedOp::Subtract),
                    BinaryOp::CheckedMultiply => Some(CheckedOp::Multiply),
                    BinaryOp::CheckedDivide => Some(CheckedOp::Divide),
                    BinaryOp::CheckedRemainder => Some(CheckedOp::Remainder),
                    BinaryOp::FloatAdd
                    | BinaryOp::FloatSubtract
                    | BinaryOp::FloatMultiply
                    | BinaryOp::FloatDivide
                    | BinaryOp::Compare { .. } => None,
                };
                if let Some(op) = checked {
                    self.checked_helpers.insert((value.ty, op));
                }
            }
        }
    }

    fn scan_operand(&mut self, operand: &Operand) {
        if matches!(operand.kind, OperandKind::Constant(Constant::Float { .. })) {
            self.float_helpers.insert(operand.ty);
        }
    }

    fn emit_prelude(&mut self) {
        self.output.push_str("/* Generated by langc Stage-0. */\n");
        self.output.push_str("#include <stdbool.h>\n");
        self.output.push_str("#include <stdint.h>\n");
        self.output.push_str("#include <limits.h>\n");
        self.output.push_str("#include <float.h>\n");
        if !self.checked_helpers.is_empty() {
            self.output
                .push_str("#include <stdio.h>\n#include <stdlib.h>\n");
        }
        if !self.float_helpers.is_empty() {
            self.output.push_str("#include <string.h>\n");
        }
        self.output.push('\n');
        self.output
            .push_str("_Static_assert(CHAR_BIT == 8, \"langc requires 8-bit bytes\");\n");
        self.output.push_str("_Static_assert(sizeof(int8_t) == 1 && sizeof(int16_t) == 2 && sizeof(int32_t) == 4 && sizeof(int64_t) == 8, \"langc requires exact-width integers\");\n");
        self.output.push_str("_Static_assert(sizeof(intptr_t) == sizeof(void *) && sizeof(uintptr_t) == sizeof(void *), \"langc pointer-sized integers mismatch\");\n");
        self.output.push_str("_Static_assert(FLT_RADIX == 2 && FLT_MANT_DIG == 24 && FLT_MAX_EXP == 128 && sizeof(float) == 4, \"langc requires IEEE-754 binary32\");\n");
        self.output.push_str("_Static_assert(DBL_MANT_DIG == 53 && DBL_MAX_EXP == 1024 && sizeof(double) == 8, \"langc requires IEEE-754 binary64\");\n");
        self.output.push_str("_Static_assert(FLT_ROUNDS == 1, \"langc requires round-to-nearest floating arithmetic\");\n");
        self.output.push_str("_Static_assert(sizeof(int) >= sizeof(int32_t), \"C main cannot represent langc i32\");\n\n");
    }

    fn emit_runtime_helpers(&mut self) {
        if !self.checked_helpers.is_empty() {
            self.output
                .push_str("static _Noreturn void lang_trap(const char *message) {\n");
            self.output
                .push_str("    (void)fputs(\"lang runtime trap: \", stderr);\n");
            self.output.push_str("    (void)fputs(message, stderr);\n");
            self.output.push_str("    (void)fputc('\\n', stderr);\n");
            self.output.push_str("    abort();\n}\n\n");
        }
        if self.float_helpers.contains(&Type::F32) {
            self.output
                .push_str("static float lang_f32_from_bits(uint32_t bits) {\n");
            self.output.push_str("    float value;\n    (void)memcpy(&value, &bits, sizeof(value));\n    return value;\n}\n\n");
        }
        if self.float_helpers.contains(&Type::F64) {
            self.output
                .push_str("static double lang_f64_from_bits(uint64_t bits) {\n");
            self.output.push_str("    double value;\n    (void)memcpy(&value, &bits, sizeof(value));\n    return value;\n}\n\n");
        }
        for (ty, op) in self.checked_helpers.clone() {
            self.emit_checked_helper(ty, op);
        }
    }

    fn emit_checked_helper(&mut self, ty: Type, op: CheckedOp) {
        let c_ty = c_type(ty);
        let name = helper_name(ty, op);
        let minimum = integer_minimum(ty);
        let maximum = integer_maximum(ty);
        let unsigned = ty.is_unsigned_integer();
        let symbol = match op {
            CheckedOp::Add => "+",
            CheckedOp::Subtract => "-",
            CheckedOp::Multiply => "*",
            CheckedOp::Negate => "unary -",
            CheckedOp::Divide => "/",
            CheckedOp::Remainder => "%",
        };
        let arity = if op == CheckedOp::Negate {
            format!("{c_ty} a")
        } else {
            format!("{c_ty} a, {c_ty} b")
        };
        writeln!(self.output, "static inline {c_ty} {name}({arity}) {{")
            .expect("writing to a String cannot fail");

        match op {
            CheckedOp::Add if unsigned => {
                writeln!(self.output, "    if (a > ({c_ty})({maximum} - b)) {{")
                    .expect("writing to a String cannot fail");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Add => {
                writeln!(
                    self.output,
                    "    if ((b > 0 && a > ({c_ty})({maximum} - b)) ||"
                )
                .expect("writing to a String cannot fail");
                writeln!(
                    self.output,
                    "        (b < 0 && a < ({c_ty})({minimum} - b))) {{"
                )
                .expect("writing to a String cannot fail");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Subtract if unsigned => {
                self.output.push_str("    if (a < b) {\n");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Subtract => {
                writeln!(
                    self.output,
                    "    if ((b < 0 && a > ({c_ty})({maximum} + b)) ||"
                )
                .expect("writing to a String cannot fail");
                writeln!(
                    self.output,
                    "        (b > 0 && a < ({c_ty})({minimum} + b))) {{"
                )
                .expect("writing to a String cannot fail");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Multiply if unsigned => {
                writeln!(
                    self.output,
                    "    if (a != 0 && b > ({c_ty})({maximum} / a)) {{"
                )
                .expect("writing to a String cannot fail");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Multiply => {
                self.output.push_str("    if (a > 0) {\n");
                writeln!(
                    self.output,
                    "        if ((b > 0 && a > ({c_ty})({maximum} / b)) ||"
                )
                .expect("writing to a String cannot fail");
                writeln!(
                    self.output,
                    "            (b < 0 && b < ({c_ty})({minimum} / a))) {{"
                )
                .expect("writing to a String cannot fail");
                self.emit_nested_trap(symbol, ty, 3);
                self.output.push_str("        }\n");
                self.output.push_str("    } else if (a < 0) {\n");
                writeln!(
                    self.output,
                    "        if ((b > 0 && a < ({c_ty})({minimum} / b)) ||"
                )
                .expect("writing to a String cannot fail");
                writeln!(
                    self.output,
                    "            (b < 0 && a < ({c_ty})({maximum} / b))) {{"
                )
                .expect("writing to a String cannot fail");
                self.emit_nested_trap(symbol, ty, 3);
                self.output.push_str("        }\n    }\n");
            }
            CheckedOp::Negate => {
                writeln!(self.output, "    if (a == {minimum}) {{")
                    .expect("writing to a String cannot fail");
                self.emit_trap(symbol, ty);
                self.output.push_str("    }\n");
            }
            CheckedOp::Divide | CheckedOp::Remainder => {
                self.output.push_str("    if (b == 0) {\n");
                let operation = if op == CheckedOp::Divide {
                    "division by zero"
                } else {
                    "remainder by zero"
                };
                writeln!(self.output, "        lang_trap(\"{operation}\");")
                    .expect("writing to a String cannot fail");
                self.output.push_str("    }\n");
                if !unsigned {
                    writeln!(self.output, "    if (a == {minimum} && b == ({c_ty})-1) {{")
                        .expect("writing to a String cannot fail");
                    self.emit_trap(symbol, ty);
                    self.output.push_str("    }\n");
                }
            }
        }

        let expression = match op {
            CheckedOp::Add => "a + b",
            CheckedOp::Subtract => "a - b",
            CheckedOp::Multiply => "a * b",
            CheckedOp::Negate => "-a",
            CheckedOp::Divide => "a / b",
            CheckedOp::Remainder => "a % b",
        };
        writeln!(self.output, "    return ({c_ty})({expression});\n}}\n")
            .expect("writing to a String cannot fail");
    }

    fn emit_trap(&mut self, symbol: &str, ty: Type) {
        writeln!(
            self.output,
            "        lang_trap(\"integer overflow in `{symbol}` for {}\");",
            ty.name()
        )
        .expect("writing to a String cannot fail");
    }

    fn emit_nested_trap(&mut self, symbol: &str, ty: Type, indentation: usize) {
        writeln!(
            self.output,
            "{}lang_trap(\"integer overflow in `{symbol}` for {}\");",
            "    ".repeat(indentation),
            ty.name()
        )
        .expect("writing to a String cannot fail");
    }

    fn emit_prototypes(&mut self) {
        for function in &self.program.functions {
            self.emit_signature(function);
            self.output.push_str(";\n");
        }
        self.output.push('\n');
    }

    fn emit_signature(&mut self, function: &Function) {
        write!(
            self.output,
            "{} {}(",
            c_type(function.return_type),
            function_name(function)
        )
        .expect("writing to a String cannot fail");
        if function.parameters.is_empty() {
            self.output.push_str("void");
        } else {
            for (index, parameter) in function.parameters.iter().enumerate() {
                if index != 0 {
                    self.output.push_str(", ");
                }
                let local = function
                    .local(*parameter)
                    .unwrap_or_else(|| unreachable!("validated parameter exists"));
                write!(
                    self.output,
                    "{} {}",
                    c_type(local.ty),
                    local_name(*parameter)
                )
                .expect("writing to a String cannot fail");
            }
        }
        self.output.push(')');
    }

    fn emit_function(&mut self, function: &Function) {
        self.emit_signature(function);
        self.output.push_str(" {\n");
        for local in &function.locals {
            if !function.parameters.contains(&local.id) {
                writeln!(
                    self.output,
                    "    {} {} = {};",
                    c_type(local.ty),
                    local_name(local.id),
                    zero_value(local.ty)
                )
                .expect("writing to a String cannot fail");
            }
            writeln!(self.output, "    (void){};", local_name(local.id))
                .expect("writing to a String cannot fail");
        }
        writeln!(self.output, "    goto {};", block_name(function.entry))
            .expect("writing to a String cannot fail");

        let reachable = reachable_blocks(function);
        for block in function
            .blocks
            .iter()
            .filter(|block| reachable[block.id.index()])
        {
            self.emit_block(block);
        }
        self.output.push_str("}\n\n");
    }

    fn emit_block(&mut self, block: &BasicBlock) {
        writeln!(self.output, "{}:", block_name(block.id))
            .expect("writing to a String cannot fail");
        for statement in &block.statements {
            match &statement.kind {
                StatementKind::Assign { target, value } => {
                    write!(self.output, "    {} = ", local_name(*target))
                        .expect("writing to a String cannot fail");
                    self.emit_rvalue(value);
                    self.output.push_str(";\n");
                }
                StatementKind::Call {
                    destination,
                    function,
                    arguments,
                } => {
                    self.output.push_str("    ");
                    if let Some(destination) = destination {
                        write!(self.output, "{} = ", local_name(*destination))
                            .expect("writing to a String cannot fail");
                    } else {
                        self.output.push_str("(void)");
                    }
                    let callee = self
                        .program
                        .function(*function)
                        .unwrap_or_else(|| unreachable!("validated callee exists"));
                    self.emit_call(callee, arguments);
                    self.output.push_str(";\n");
                }
            }
        }
        match &block.terminator.kind {
            TerminatorKind::Goto(target) => {
                writeln!(self.output, "    goto {};", block_name(*target))
                    .expect("writing to a String cannot fail");
            }
            TerminatorKind::SwitchBool {
                condition,
                if_true,
                if_false,
            } => {
                self.output.push_str("    if (");
                self.emit_operand(condition);
                writeln!(self.output, ") {{ goto {}; }}", block_name(*if_true))
                    .expect("writing to a String cannot fail");
                writeln!(self.output, "    goto {};", block_name(*if_false))
                    .expect("writing to a String cannot fail");
            }
            TerminatorKind::Return(Some(value)) => {
                self.output.push_str("    return ");
                self.emit_operand(value);
                self.output.push_str(";\n");
            }
            TerminatorKind::Return(None) => self.output.push_str("    return;\n"),
            TerminatorKind::Unreachable => {
                unreachable!("MIR validation rejects reachable unreachable terminators")
            }
        }
    }

    fn emit_call(&mut self, function: &Function, arguments: &[Operand]) {
        write!(self.output, "{}(", function_name(function))
            .expect("writing to a String cannot fail");
        for (index, argument) in arguments.iter().enumerate() {
            if index != 0 {
                self.output.push_str(", ");
            }
            self.emit_operand(argument);
        }
        self.output.push(')');
    }

    fn emit_entry_wrapper(&mut self) {
        let entry = self
            .program
            .function(self.program.entry)
            .unwrap_or_else(|| unreachable!("validated entry exists"));
        self.output.push_str("int main(void) {\n    return (int)");
        self.emit_call(entry, &[]);
        self.output.push_str(";\n}\n");
    }

    fn emit_rvalue(&mut self, value: &Rvalue) {
        match &value.kind {
            RvalueKind::Use(operand) => self.emit_operand(operand),
            RvalueKind::Unary { op, operand } => match op {
                UnaryOp::CheckedNegate => {
                    write!(self.output, "{}(", helper_name(value.ty, CheckedOp::Negate))
                        .expect("writing to a String cannot fail");
                    self.emit_operand(operand);
                    self.output.push(')');
                }
                UnaryOp::FloatNegate => {
                    self.output.push_str("(-");
                    self.emit_operand(operand);
                    self.output.push(')');
                }
                UnaryOp::BoolNot => {
                    self.output.push_str("(!");
                    self.emit_operand(operand);
                    self.output.push(')');
                }
            },
            RvalueKind::Binary { op, left, right } => self.emit_binary(*op, value.ty, left, right),
        }
    }

    fn emit_binary(&mut self, op: BinaryOp, ty: Type, left: &Operand, right: &Operand) {
        let checked = match op {
            BinaryOp::CheckedAdd => Some(CheckedOp::Add),
            BinaryOp::CheckedSubtract => Some(CheckedOp::Subtract),
            BinaryOp::CheckedMultiply => Some(CheckedOp::Multiply),
            BinaryOp::CheckedDivide => Some(CheckedOp::Divide),
            BinaryOp::CheckedRemainder => Some(CheckedOp::Remainder),
            _ => None,
        };
        if let Some(op) = checked {
            write!(self.output, "{}(", helper_name(ty, op))
                .expect("writing to a String cannot fail");
            self.emit_operand(left);
            self.output.push_str(", ");
            self.emit_operand(right);
            self.output.push(')');
            return;
        }
        let operator = match op {
            BinaryOp::FloatAdd => "+",
            BinaryOp::FloatSubtract => "-",
            BinaryOp::FloatMultiply => "*",
            BinaryOp::FloatDivide => "/",
            BinaryOp::Compare { predicate, .. } => match predicate {
                Comparison::Equal => "==",
                Comparison::NotEqual => "!=",
                Comparison::Less => "<",
                Comparison::LessEqual => "<=",
                Comparison::Greater => ">",
                Comparison::GreaterEqual => ">=",
            },
            BinaryOp::CheckedAdd
            | BinaryOp::CheckedSubtract
            | BinaryOp::CheckedMultiply
            | BinaryOp::CheckedDivide
            | BinaryOp::CheckedRemainder => unreachable!(),
        };
        self.output.push('(');
        self.emit_operand(left);
        write!(self.output, " {operator} ").expect("writing to a String cannot fail");
        self.emit_operand(right);
        self.output.push(')');
    }

    fn emit_operand(&mut self, operand: &Operand) {
        match operand.kind {
            OperandKind::Copy(local) => self.output.push_str(&local_name(local)),
            OperandKind::Constant(constant) => self.emit_constant(operand.ty, constant),
        }
    }

    fn emit_constant(&mut self, ty: Type, constant: Constant) {
        match constant {
            Constant::Integer {
                magnitude,
                negative,
            } => self
                .output
                .push_str(&integer_constant(ty, magnitude, negative)),
            Constant::Float { bits } if ty == Type::F32 => {
                write!(
                    self.output,
                    "lang_f32_from_bits(UINT32_C(0x{:08X}))",
                    bits as u32
                )
                .expect("writing to a String cannot fail");
            }
            Constant::Float { bits } => {
                write!(self.output, "lang_f64_from_bits(UINT64_C(0x{bits:016X}))")
                    .expect("writing to a String cannot fail");
            }
            Constant::Bool(value) => self.output.push_str(if value { "true" } else { "false" }),
        }
    }
}

fn c_type(ty: Type) -> &'static str {
    match ty {
        Type::Unit => "void",
        Type::Bool => "bool",
        Type::I8 => "int8_t",
        Type::I16 => "int16_t",
        Type::I32 => "int32_t",
        Type::I64 => "int64_t",
        Type::U8 => "uint8_t",
        Type::U16 => "uint16_t",
        Type::U32 => "uint32_t",
        Type::U64 => "uint64_t",
        Type::Isize => "intptr_t",
        Type::Usize => "uintptr_t",
        Type::F32 => "float",
        Type::F64 => "double",
        Type::Never => unreachable!("validated MIR never exposes the never type"),
    }
}

fn zero_value(ty: Type) -> &'static str {
    match ty {
        Type::Bool => "false",
        Type::F32 => "0.0f",
        Type::F64 => "0.0",
        _ => "0",
    }
}

fn function_name(function: &Function) -> String {
    let suffix: String = function
        .name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '_' {
                character
            } else {
                '_'
            }
        })
        .collect();
    format!("lang_fn_{}_{}", function.id.as_u32(), suffix)
}

fn local_name(local: mir::MirLocalId) -> String {
    format!("lang_local_{}", local.as_u32())
}

fn block_name(block: mir::BlockId) -> String {
    format!("lang_bb_{}", block.as_u32())
}

fn helper_name(ty: Type, op: CheckedOp) -> String {
    let op = match op {
        CheckedOp::Add => "add",
        CheckedOp::Subtract => "sub",
        CheckedOp::Multiply => "mul",
        CheckedOp::Negate => "neg",
        CheckedOp::Divide => "div",
        CheckedOp::Remainder => "rem",
    };
    format!("lang_checked_{op}_{}", ty.name())
}

fn reachable_blocks(function: &Function) -> Vec<bool> {
    let mut reachable = vec![false; function.blocks.len()];
    let mut pending = vec![function.entry];
    while let Some(id) = pending.pop() {
        if reachable[id.index()] {
            continue;
        }
        reachable[id.index()] = true;
        match &function.blocks[id.index()].terminator.kind {
            TerminatorKind::Goto(target) => pending.push(*target),
            TerminatorKind::SwitchBool {
                if_true, if_false, ..
            } => {
                pending.push(*if_false);
                pending.push(*if_true);
            }
            TerminatorKind::Return(_) | TerminatorKind::Unreachable => {}
        }
    }
    reachable
}

fn integer_constant(ty: Type, magnitude: u128, negative: bool) -> String {
    let (positive, minimum) = match ty {
        Type::I8 => (format!("INT8_C({magnitude})"), "INT8_MIN"),
        Type::I16 => (format!("INT16_C({magnitude})"), "INT16_MIN"),
        Type::I32 => (format!("INT32_C({magnitude})"), "INT32_MIN"),
        Type::I64 => (format!("INT64_C({magnitude})"), "INT64_MIN"),
        Type::Isize => (format!("((intptr_t)UINT64_C({magnitude}))"), "INTPTR_MIN"),
        Type::U8 => return format!("((uint8_t)UINT8_C({magnitude}))"),
        Type::U16 => return format!("((uint16_t)UINT16_C({magnitude}))"),
        Type::U32 => return format!("UINT32_C({magnitude})"),
        Type::U64 => return format!("UINT64_C({magnitude})"),
        Type::Usize => return format!("((uintptr_t)UINT64_C({magnitude}))"),
        _ => unreachable!("validated integer constant has an integer type"),
    };
    if !negative {
        return format!("(({})({positive}))", c_type(ty));
    }
    if ty.signed_min_magnitude() == Some(magnitude) {
        minimum.to_owned()
    } else {
        format!("(({})(-{positive}))", c_type(ty))
    }
}

fn integer_minimum(ty: Type) -> &'static str {
    match ty {
        Type::I8 => "INT8_MIN",
        Type::I16 => "INT16_MIN",
        Type::I32 => "INT32_MIN",
        Type::I64 => "INT64_MIN",
        Type::Isize => "INTPTR_MIN",
        Type::U8 | Type::U16 | Type::U32 | Type::U64 | Type::Usize => "0",
        _ => unreachable!("checked helper requested for a non-integer type"),
    }
}

fn integer_maximum(ty: Type) -> &'static str {
    match ty {
        Type::I8 => "INT8_MAX",
        Type::I16 => "INT16_MAX",
        Type::I32 => "INT32_MAX",
        Type::I64 => "INT64_MAX",
        Type::Isize => "INTPTR_MAX",
        Type::U8 => "UINT8_MAX",
        Type::U16 => "UINT16_MAX",
        Type::U32 => "UINT32_MAX",
        Type::U64 => "UINT64_MAX",
        Type::Usize => "UINTPTR_MAX",
        _ => unreachable!("checked helper requested for a non-integer type"),
    }
}

#[cfg(test)]
mod tests;
