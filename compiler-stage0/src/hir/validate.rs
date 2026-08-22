use std::collections::HashMap;
use std::error::Error;
use std::fmt;

use crate::ast::{AssignOp, BinaryOp, UnaryOp};
use crate::resolve::{FunctionId, LocalId, LocalKind};
use crate::source::Span;
use crate::types::Type;

use super::{Block, Expr, ExprKind, Function, Program, Stmt, StmtKind};

/// A violated compiler invariant at the typed-HIR boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidationError {
    pub span: Span,
    pub message: String,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.span, self.message)
    }
}

impl Error for ValidationError {}

/// Validates dense IDs, ownership, and all local HIR type invariants.
pub fn validate(program: &Program) -> Result<(), Vec<ValidationError>> {
    let mut validator = Validator {
        program,
        declarations: vec![0; program.locals.len()],
        scopes: Vec::new(),
        errors: Vec::new(),
    };
    validator.validate_program();
    if validator.errors.is_empty() {
        Ok(())
    } else {
        Err(validator.errors)
    }
}

struct Validator<'program> {
    program: &'program Program,
    declarations: Vec<usize>,
    scopes: Vec<HashMap<String, LocalId>>,
    errors: Vec<ValidationError>,
}

impl Validator<'_> {
    fn validate_program(&mut self) {
        let mut function_names = HashMap::<&str, Span>::new();
        let mut main_count = 0_usize;
        match self.program.entry {
            Some(entry) => match self.program.function(entry) {
                Some(function)
                    if function.name == "main"
                        && function.parameters.is_empty()
                        && function.return_type == Type::I32 => {}
                Some(function) => self.error(
                    function.name_span,
                    "entry identity does not name `fn main() -> i32`",
                ),
                None => self.error(self.program.span, "entry identity does not exist"),
            },
            None => self.error(self.program.span, "typed program has no entry identity"),
        }
        for (index, local) in self.program.locals.iter().enumerate() {
            if local.id.index() != index {
                self.error(local.span, "local metadata table is not dense");
            }
            if self.program.function(local.owner).is_none() {
                self.error(local.span, "local owner does not name a function");
            }
            if !local.ty.is_user_primitive() {
                self.error(local.span, "local has a compiler-internal type");
            }
        }

        for (index, function) in self.program.functions.iter().enumerate() {
            if function.id.index() != index {
                self.error(function.span, "function table is not dense");
            }
            if let Some(first_span) = function_names.insert(&function.name, function.name_span) {
                self.error(
                    function.name_span,
                    format!(
                        "duplicate function `{}` (first declaration at {first_span})",
                        function.name
                    ),
                );
            }
            if function.name == "main" {
                main_count += 1;
            }
            self.validate_function(function);
        }
        if main_count != 1 {
            self.error(
                self.program.span,
                format!("typed program must contain exactly one `main`, found {main_count}"),
            );
        }

        for index in 0..self.declarations.len() {
            let count = self.declarations[index];
            if count != 1 {
                let local = &self.program.locals[index];
                self.error(
                    local.span,
                    format!("local metadata must have exactly one declaration, found {count}"),
                );
            }
        }
    }

    fn validate_function(&mut self, function: &Function) {
        if matches!(function.return_type, Type::Never) {
            self.error(function.name_span, "function signature uses `never`");
        }
        self.scopes.clear();
        self.push_scope();
        let mut parameter_names = HashMap::<&str, Span>::new();
        for parameter in &function.parameters {
            if let Some(first_span) = parameter_names.insert(&parameter.name, parameter.name_span) {
                self.error(
                    parameter.name_span,
                    format!(
                        "duplicate parameter `{}` (first declaration at {first_span})",
                        parameter.name
                    ),
                );
            }
            self.record_declaration(parameter.id);
            match self.program.local(parameter.id) {
                Some(local) => {
                    if local.owner != function.id {
                        self.error(parameter.span, "parameter belongs to another function");
                    }
                    if local.ty != parameter.ty {
                        self.error(parameter.span, "parameter metadata has a different type");
                    }
                    if local.kind != LocalKind::Parameter {
                        self.error(parameter.span, "parameter metadata has the wrong kind");
                    }
                    if local.name != parameter.name {
                        self.error(
                            parameter.name_span,
                            "parameter metadata has a different name",
                        );
                    }
                    if local.span != parameter.name_span {
                        self.error(
                            parameter.name_span,
                            "parameter metadata has a different span",
                        );
                    }
                    if local.mutable {
                        self.error(parameter.span, "v0.1 parameters must be immutable");
                    }
                }
                None => self.error(parameter.span, "parameter local does not exist"),
            }
            self.current_scope_mut()
                .insert(parameter.name.clone(), parameter.id);
        }
        let body_ty = self.validate_block(&function.body, function.id, function.return_type);
        if !assignable(body_ty, function.return_type) {
            self.error(
                function.body.span,
                format!(
                    "function body has type `{body_ty}`, expected `{}`",
                    function.return_type
                ),
            );
        }
        self.pop_scope();
    }

    fn validate_block(&mut self, block: &Block, owner: FunctionId, return_type: Type) -> Type {
        self.push_scope();
        let ty = self.validate_block_contents(block, owner, return_type);
        self.pop_scope();
        ty
    }

    fn validate_block_contents(
        &mut self,
        block: &Block,
        owner: FunctionId,
        return_type: Type,
    ) -> Type {
        let mut reachable = true;
        for statement in &block.statements {
            let diverges = self.validate_statement(statement, owner, return_type);
            if reachable && diverges {
                reachable = false;
            }
        }
        if let Some(tail) = &block.tail {
            self.validate_expression(tail, owner);
        }

        let calculated = if !reachable {
            Type::Never
        } else {
            block.tail.as_ref().map_or(Type::Unit, |tail| tail.ty)
        };
        if block.ty != calculated {
            self.error(
                block.span,
                format!(
                    "block records type `{}`, but control flow yields `{calculated}`",
                    block.ty
                ),
            );
        }
        calculated
    }

    fn validate_statement(
        &mut self,
        statement: &Stmt,
        owner: FunctionId,
        return_type: Type,
    ) -> bool {
        match &statement.kind {
            StmtKind::Let { local, initializer } => {
                self.validate_expression(initializer, owner);
                self.record_declaration(*local);
                match self.program.local(*local) {
                    Some(metadata) => {
                        if metadata.owner != owner {
                            self.error(statement.span, "binding belongs to another function");
                        }
                        if !assignable(initializer.ty, metadata.ty) {
                            self.error(
                                initializer.span,
                                "binding initializer does not match its local type",
                            );
                        }
                        if metadata.kind != LocalKind::Let {
                            self.error(statement.span, "let metadata has the wrong kind");
                        }
                    }
                    None => self.error(statement.span, "binding local does not exist"),
                }
                if let Some(metadata) = self.program.local(*local) {
                    // A binding becomes visible only after its initializer.
                    self.current_scope_mut()
                        .insert(metadata.name.clone(), metadata.id);
                }
                initializer.ty == Type::Never
            }
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.validate_expression(value, owner);
                    if return_type == Type::Unit {
                        self.error(value.span, "unit function return must not carry a value");
                    }
                    if !assignable(value.ty, return_type) {
                        self.error(value.span, "return value has the wrong type");
                    }
                } else if return_type != Type::Unit {
                    self.error(statement.span, "value-returning function has bare return");
                }
                true
            }
            StmtKind::While { condition, body } => {
                self.validate_expression(condition, owner);
                if !assignable(condition.ty, Type::Bool) {
                    self.error(condition.span, "while condition is not boolean");
                }
                let body_ty = self.validate_block(body, owner, return_type);
                if !assignable(body_ty, Type::Unit) {
                    self.error(body.span, "while body must have type `unit`");
                }
                condition.ty == Type::Never || is_true(condition)
            }
            StmtKind::Expr(expression) => {
                self.validate_expression(expression, owner);
                expression.ty == Type::Never
            }
        }
    }

    fn validate_expression(&mut self, expression: &Expr, owner: FunctionId) {
        match &expression.kind {
            ExprKind::Local(id) => match self.program.local(*id) {
                Some(local) => {
                    if local.owner != owner {
                        self.error(expression.span, "expression refers to a foreign local");
                    }
                    if expression.ty != local.ty {
                        self.error(expression.span, "local expression has the wrong type");
                    }
                    if self.lookup_local(&local.name) != Some(*id) {
                        self.error(
                            expression.span,
                            "local reference is not selected by the current lexical scope",
                        );
                    }
                }
                None => self.error(expression.span, "local expression refers to a missing ID"),
            },
            ExprKind::Integer {
                magnitude,
                negative,
            } => {
                if !expression.ty.is_integer() {
                    self.error(expression.span, "integer literal has a non-integer type");
                } else if !integer_fits(expression.ty, *magnitude, *negative) {
                    self.error(
                        expression.span,
                        "integer literal is outside its recorded type",
                    );
                } else if *negative && *magnitude == 0 {
                    self.error(
                        expression.span,
                        "integer zero must use canonical non-negative form",
                    );
                }
            }
            ExprKind::Float { bits } => {
                if !expression.ty.is_float() {
                    self.error(expression.span, "floating literal has a non-floating type");
                } else if expression.ty == Type::F32 && *bits > u64::from(u32::MAX) {
                    self.error(expression.span, "f32 literal has nonzero high bits");
                } else {
                    let finite = match expression.ty {
                        Type::F32 => f32::from_bits(*bits as u32).is_finite(),
                        Type::F64 => f64::from_bits(*bits).is_finite(),
                        _ => false,
                    };
                    if !finite {
                        self.error(expression.span, "floating literal is not finite");
                    }
                }
            }
            ExprKind::Bool(_) => {
                if expression.ty != Type::Bool {
                    self.error(expression.span, "boolean literal is not typed `bool`");
                }
            }
            ExprKind::Unary { op, operand } => {
                self.validate_expression(operand, owner);
                let calculated = if operand.ty == Type::Never {
                    Type::Never
                } else {
                    match op {
                        UnaryOp::Negate
                            if operand.ty.is_float() || operand.ty.is_signed_integer() =>
                        {
                            operand.ty
                        }
                        UnaryOp::Not if operand.ty == Type::Bool => Type::Bool,
                        _ => {
                            self.error(expression.span, "invalid typed unary operation");
                            expression.ty
                        }
                    }
                };
                self.expect_recorded(expression, calculated);
            }
            ExprKind::Binary { op, left, right } => {
                self.validate_expression(left, owner);
                self.validate_expression(right, owner);
                let calculated = if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr)
                    && left.ty == Type::Bool
                    && assignable(right.ty, Type::Bool)
                {
                    let right_definitely_runs = matches!(
                        (op, constant_bool(left)),
                        (BinaryOp::LogicalAnd, Some(true)) | (BinaryOp::LogicalOr, Some(false))
                    );
                    if right_definitely_runs && right.ty == Type::Never {
                        Type::Never
                    } else {
                        Type::Bool
                    }
                } else {
                    binary_result(*op, left.ty, right.ty).unwrap_or_else(|| {
                        self.error(expression.span, "invalid typed binary operation");
                        expression.ty
                    })
                };
                self.expect_recorded(expression, calculated);
            }
            ExprKind::Assign { op, target, value } => {
                self.validate_expression(value, owner);
                let calculated = if value.ty == Type::Never {
                    Type::Never
                } else {
                    Type::Unit
                };
                match self.program.local(*target) {
                    Some(local) => {
                        if local.owner != owner {
                            self.error(expression.span, "assignment targets a foreign local");
                        }
                        if self.lookup_local(&local.name) != Some(*target) {
                            self.error(
                                expression.span,
                                "assignment target is not selected by the current lexical scope",
                            );
                        }
                        if !local.mutable {
                            self.error(expression.span, "assignment targets an immutable local");
                        }
                        if !assignable(value.ty, local.ty) {
                            self.error(value.span, "assignment value has the wrong type");
                        }
                        if *op != AssignOp::Assign && !local.ty.is_numeric() {
                            self.error(expression.span, "compound assignment is not numeric");
                        }
                    }
                    None => self.error(expression.span, "assignment target does not exist"),
                }
                self.expect_recorded(expression, calculated);
            }
            ExprKind::Call {
                function,
                arguments,
            } => match self.program.function(*function) {
                Some(callee) => {
                    if arguments.len() != callee.parameters.len() {
                        self.error(expression.span, "call argument count is inconsistent");
                    }
                    let mut diverges = false;
                    for (index, argument) in arguments.iter().enumerate() {
                        self.validate_expression(argument, owner);
                        if let Some(parameter) = callee.parameters.get(index)
                            && !assignable(argument.ty, parameter.ty)
                        {
                            self.error(argument.span, "call argument has the wrong type");
                        }
                        diverges |= argument.ty == Type::Never;
                    }
                    self.expect_recorded(
                        expression,
                        if diverges {
                            Type::Never
                        } else {
                            callee.return_type
                        },
                    );
                }
                None => self.error(expression.span, "call refers to a missing function"),
            },
            ExprKind::Block(block) => {
                let ty = self.validate_block(block, owner, self.owner_return_type(owner));
                self.expect_recorded(expression, ty);
            }
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.validate_expression(condition, owner);
                if !assignable(condition.ty, Type::Bool) {
                    self.error(condition.span, "if condition is not boolean");
                }
                let return_type = self.owner_return_type(owner);
                let then_ty = self.validate_block(then_branch, owner, return_type);
                let else_ty = if let Some(branch) = else_branch {
                    self.validate_expression(branch, owner);
                    branch.ty
                } else {
                    Type::Unit
                };
                let joined = join(then_ty, else_ty);
                if joined.is_none() {
                    self.error(expression.span, "if branches have incompatible types");
                }
                let calculated = if condition.ty == Type::Never {
                    Type::Never
                } else if constant_bool(condition) == Some(true) {
                    then_ty
                } else if constant_bool(condition) == Some(false) {
                    else_ty
                } else {
                    joined.unwrap_or(expression.ty)
                };
                self.expect_recorded(expression, calculated);
            }
        }
    }

    fn owner_return_type(&self, owner: FunctionId) -> Type {
        self.program
            .function(owner)
            .map_or(Type::Unit, |function| function.return_type)
    }

    fn expect_recorded(&mut self, expression: &Expr, calculated: Type) {
        if expression.ty != calculated {
            self.error(
                expression.span,
                format!(
                    "expression records type `{}`, but its node yields `{calculated}`",
                    expression.ty
                ),
            );
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(ValidationError {
            span,
            message: message.into(),
        });
    }

    fn record_declaration(&mut self, id: LocalId) {
        if let Some(count) = self.declarations.get_mut(id.index()) {
            *count += 1;
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        let popped = self.scopes.pop();
        debug_assert!(popped.is_some(), "typed-HIR validator scope underflow");
    }

    fn current_scope_mut(&mut self) -> &mut HashMap<String, LocalId> {
        self.scopes
            .last_mut()
            .unwrap_or_else(|| unreachable!("typed-HIR validator has no current scope"))
    }

    fn lookup_local(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }
}

fn binary_result(op: BinaryOp, left: Type, right: Type) -> Option<Type> {
    if left == Type::Never {
        return Some(Type::Never);
    }
    if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
        return (left == Type::Bool && assignable(right, Type::Bool)).then_some(Type::Bool);
    }
    if right == Type::Never {
        return Some(Type::Never);
    }
    match op {
        BinaryOp::Add | BinaryOp::Subtract | BinaryOp::Multiply | BinaryOp::Divide
            if left == right && left.is_numeric() =>
        {
            Some(left)
        }
        BinaryOp::Remainder if left == right && left.is_integer() => Some(left),
        BinaryOp::Equal | BinaryOp::NotEqual
            if left == right && (left.is_numeric() || left == Type::Bool) =>
        {
            Some(Type::Bool)
        }
        BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual
            if left == right && left.is_numeric() =>
        {
            Some(Type::Bool)
        }
        _ => None,
    }
}

fn assignable(actual: Type, expected: Type) -> bool {
    actual == expected || actual == Type::Never
}

fn join(left: Type, right: Type) -> Option<Type> {
    if left == Type::Never {
        Some(right)
    } else if right == Type::Never || left == right {
        Some(left)
    } else {
        None
    }
}

fn integer_fits(ty: Type, magnitude: u128, negative: bool) -> bool {
    if negative {
        ty.signed_min_magnitude()
            .is_some_and(|minimum| magnitude <= minimum)
    } else {
        ty.integer_max_magnitude()
            .is_some_and(|maximum| magnitude <= maximum)
    }
}

fn is_true(expression: &Expr) -> bool {
    constant_bool(expression) == Some(true)
}

fn constant_bool(expression: &Expr) -> Option<bool> {
    match &expression.kind {
        ExprKind::Bool(value) => Some(*value),
        ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => constant_bool(operand).map(|value| !value),
        ExprKind::Binary {
            op: BinaryOp::LogicalAnd,
            left,
            right,
        } => match constant_bool(left) {
            Some(false) => Some(false),
            Some(true) => constant_bool(right),
            None => None,
        },
        ExprKind::Binary {
            op: BinaryOp::LogicalOr,
            left,
            right,
        } => match constant_bool(left) {
            Some(true) => Some(true),
            Some(false) => constant_bool(right),
            None => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests;
