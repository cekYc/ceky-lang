use std::collections::HashMap;
use std::error::Error;
use std::fmt;

use crate::source::Span;

use super::{
    FunctionId, LocalId, LocalKind, ResolveOutput, ResolvedBlock, ResolvedExpr, ResolvedExprKind,
    ResolvedFunction, ResolvedName, ResolvedParameter, ResolvedProgram, ResolvedStmt,
    ResolvedStmtKind, ResolvedTypeName, ResolvedTypeRef,
};

/// A violated compiler invariant at the resolved-IR boundary.
///
/// These are internal consistency failures, not user-facing language
/// diagnostics. The source span identifies the malformed IR node to make a
/// compiler bug actionable.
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

/// Validates the resolved-IR pass boundary.
///
/// Structural invariants are checked for both successful and recovery output.
/// Recovery sentinels and duplicate source declarations are permitted only
/// when resolution emitted diagnostics; a clean result must be fully resolved
/// and unambiguous.
pub fn validate(output: &ResolveOutput) -> Result<(), Vec<ValidationError>> {
    let mut validator = Validator {
        program: &output.program,
        clean: output.diagnostics.is_empty(),
        declarations: vec![0; output.program.locals.len()],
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
    program: &'program ResolvedProgram,
    clean: bool,
    declarations: Vec<usize>,
    scopes: Vec<HashMap<String, LocalId>>,
    errors: Vec<ValidationError>,
}

impl Validator<'_> {
    fn validate_program(&mut self) {
        for (index, local) in self.program.locals.iter().enumerate() {
            if local.id.index() != index {
                self.error(local.span, "local metadata table is not dense");
            }
            if !self.function_exists(local.owner) {
                self.error(local.span, "local owner does not name a function");
            }
            if local.kind == LocalKind::Parameter && local.mutable {
                self.error(local.span, "parameter metadata is mutable");
            }
        }

        let mut function_names = HashMap::<&str, Span>::new();
        for (index, function) in self.program.functions.iter().enumerate() {
            if function.id.index() != index {
                self.error(function.span, "function table is not dense");
            }
            if self.clean
                && let Some(first_span) = function_names.insert(&function.name, function.name_span)
            {
                self.error(
                    function.name_span,
                    format!(
                        "clean output contains duplicate function `{}` first declared at {first_span}",
                        function.name
                    ),
                );
            }
            self.validate_function(function);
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

    fn validate_function(&mut self, function: &ResolvedFunction) {
        self.scopes.clear();
        self.push_scope();
        let mut parameter_names = HashMap::<&str, Span>::new();
        for parameter in &function.parameters {
            if self.clean
                && let Some(first_span) =
                    parameter_names.insert(&parameter.name, parameter.name_span)
            {
                self.error(
                    parameter.name_span,
                    format!(
                        "clean output contains duplicate parameter `{}` first declared at {first_span}",
                        parameter.name
                    ),
                );
            }
            self.validate_parameter(parameter, function.id);
            // Recovery output for duplicate parameters preserves the first
            // declaration as the active binding, exactly like the resolver.
            self.current_scope_mut()
                .entry(parameter.name.clone())
                .or_insert(parameter.id);
        }
        if let Some(return_type) = &function.return_type {
            self.validate_type(return_type);
        }
        // Parameters and declarations in the function's outer body share one
        // lexical scope.
        self.validate_block_contents(&function.body, function.id);
        self.pop_scope();
    }

    fn validate_parameter(&mut self, parameter: &ResolvedParameter, owner: FunctionId) {
        self.record_declaration(parameter.id);
        self.validate_type(&parameter.ty);
        let Some(local) = self.program.local(parameter.id) else {
            self.error(parameter.name_span, "parameter local does not exist");
            return;
        };
        if local.id != parameter.id {
            self.error(
                parameter.name_span,
                "parameter metadata records a different local identity",
            );
        }
        if local.owner != owner {
            self.error(parameter.name_span, "parameter belongs to another function");
        }
        if local.kind != LocalKind::Parameter {
            self.error(parameter.name_span, "parameter metadata has the wrong kind");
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
            self.error(parameter.name_span, "parameter metadata is mutable");
        }
    }

    fn validate_block(&mut self, block: &ResolvedBlock, owner: FunctionId) {
        self.push_scope();
        self.validate_block_contents(block, owner);
        self.pop_scope();
    }

    fn validate_block_contents(&mut self, block: &ResolvedBlock, owner: FunctionId) {
        for statement in &block.statements {
            self.validate_statement(statement, owner);
        }
        if let Some(tail) = &block.tail {
            self.validate_expression(tail, owner);
        }
    }

    fn validate_statement(&mut self, statement: &ResolvedStmt, owner: FunctionId) {
        match &statement.kind {
            ResolvedStmtKind::Let {
                mutable,
                id,
                name,
                name_span,
                ty,
                initializer,
            } => {
                // Initializers are traversed before declaration metadata to
                // mirror the resolver's visibility and evaluation order.
                self.validate_expression(initializer, owner);
                if let Some(ty) = ty {
                    self.validate_type(ty);
                }
                self.record_declaration(*id);
                let Some(local) = self.program.local(*id) else {
                    self.error(*name_span, "let local does not exist");
                    return;
                };
                if local.id != *id {
                    self.error(
                        *name_span,
                        "let metadata records a different local identity",
                    );
                }
                if local.owner != owner {
                    self.error(*name_span, "let binding belongs to another function");
                }
                if local.kind != LocalKind::Let {
                    self.error(*name_span, "let metadata has the wrong kind");
                }
                if local.name != *name {
                    self.error(*name_span, "let metadata has a different name");
                }
                if local.span != *name_span {
                    self.error(*name_span, "let metadata has a different span");
                }
                if local.mutable != *mutable {
                    self.error(*name_span, "let metadata has different mutability");
                }
                // A declaration becomes visible only after its initializer.
                // Inserting replaces a same-scope binding, implementing legal
                // `let` shadowing and allowing stale-ID references to be found.
                self.current_scope_mut().insert(name.clone(), *id);
            }
            ResolvedStmtKind::Return(value) => {
                if let Some(value) = value {
                    self.validate_expression(value, owner);
                }
            }
            ResolvedStmtKind::While { condition, body } => {
                self.validate_expression(condition, owner);
                self.validate_block(body, owner);
            }
            ResolvedStmtKind::Expr(expression) => self.validate_expression(expression, owner),
        }
    }

    fn validate_expression(&mut self, expression: &ResolvedExpr, owner: FunctionId) {
        match &expression.kind {
            ResolvedExprKind::Name(name) => self.validate_name(name, expression.span, owner),
            ResolvedExprKind::Number { .. } | ResolvedExprKind::Bool(_) => {}
            ResolvedExprKind::Group(inner) | ResolvedExprKind::Unary { operand: inner, .. } => {
                self.validate_expression(inner, owner);
            }
            ResolvedExprKind::Binary { left, right, .. }
            | ResolvedExprKind::Assign {
                target: left,
                value: right,
                ..
            } => {
                self.validate_expression(left, owner);
                self.validate_expression(right, owner);
            }
            ResolvedExprKind::Call { callee, arguments } => {
                self.validate_expression(callee, owner);
                for argument in arguments {
                    self.validate_expression(argument, owner);
                }
            }
            ResolvedExprKind::Block(block) => self.validate_block(block, owner),
            ResolvedExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.validate_expression(condition, owner);
                self.validate_block(then_branch, owner);
                if let Some(branch) = else_branch {
                    self.validate_expression(branch, owner);
                }
            }
        }
    }

    fn validate_name(&mut self, name: &ResolvedName, span: Span, owner: FunctionId) {
        match name {
            ResolvedName::Local(id) => match self.program.local(*id) {
                Some(local) if local.id != *id => {
                    self.error(span, "local reference resolves through a non-dense ID")
                }
                Some(local) if local.owner != owner => {
                    self.error(span, "expression refers to a foreign local")
                }
                Some(local) => {
                    let selected = self.lookup_local(&local.name);
                    if selected != Some(*id) {
                        self.error(
                            span,
                            "local reference is not selected by the current lexical scope",
                        );
                    }
                }
                None => self.error(span, "expression refers to a missing local"),
            },
            ResolvedName::Function(id) => match self.program.function(*id) {
                Some(function) if function.id != *id => {
                    self.error(span, "function reference resolves through a non-dense ID");
                }
                Some(function) if self.lookup_local(&function.name).is_some() => {
                    self.error(span, "function reference is shadowed by a lexical local");
                }
                Some(_) => {}
                None => self.error(span, "expression refers to a missing function"),
            },
            ResolvedName::Unresolved(_) if self.clean => {
                self.error(span, "clean output contains an unresolved value name");
            }
            ResolvedName::Unresolved(_) => {}
        }
    }

    fn validate_type(&mut self, ty: &ResolvedTypeRef) {
        match &ty.name {
            ResolvedTypeName::Primitive(primitive) if !primitive.is_user_primitive() => {
                self.error(ty.span, "source type uses a compiler-internal type");
            }
            ResolvedTypeName::Primitive(_) => {}
            ResolvedTypeName::Unresolved(_) if self.clean => {
                self.error(ty.span, "clean output contains an unresolved type name");
            }
            ResolvedTypeName::Unresolved(_) => {}
        }
    }

    fn record_declaration(&mut self, id: LocalId) {
        if let Some(count) = self.declarations.get_mut(id.index()) {
            *count += 1;
        }
    }

    fn function_exists(&self, id: FunctionId) -> bool {
        self.program
            .function(id)
            .is_some_and(|function| function.id == id)
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        let popped = self.scopes.pop();
        debug_assert!(popped.is_some(), "resolved-IR validator scope underflow");
    }

    fn current_scope_mut(&mut self) -> &mut HashMap<String, LocalId> {
        self.scopes
            .last_mut()
            .unwrap_or_else(|| unreachable!("resolved-IR validator has no current scope"))
    }

    fn lookup_local(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(ValidationError {
            span,
            message: message.into(),
        });
    }
}
