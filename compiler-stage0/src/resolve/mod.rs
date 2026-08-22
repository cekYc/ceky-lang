//! Lexical name resolution for the v0.1 language subset.
//!
//! Resolution is deliberately separate from type checking. This pass assigns
//! stable identities to function and local declarations, replaces expression
//! names with those identities, and validates that type syntax names one of
//! the primitive types available in v0.1.

mod validate;

use std::collections::HashMap;
use std::fmt;

use crate::ast::{
    AssignOp, Ast, BinaryOp, Block, Expr, ExprKind, Function, Item, NumberKind, Stmt, StmtKind,
    TypeRef, UnaryOp,
};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::source::Span;
use crate::types::Type;

pub use validate::{ValidationError, validate};

/// A duplicate top-level function declaration.
pub const DUPLICATE_FUNCTION: DiagnosticCode = DiagnosticCode::new("R0001");
/// A duplicate parameter within one function signature.
pub const DUPLICATE_PARAMETER: DiagnosticCode = DiagnosticCode::new("R0002");
/// A value name that does not resolve to a local or function.
pub const UNRESOLVED_NAME: DiagnosticCode = DiagnosticCode::new("R0003");
/// A type name outside the primitive v0.1 type set.
pub const UNKNOWN_TYPE: DiagnosticCode = DiagnosticCode::new("R0004");

/// Stable identity of a top-level function.
///
/// IDs are assigned monotonically in source declaration order. Even an
/// invalid duplicate declaration receives its own ID, which keeps subsequent
/// diagnostics and compiler dumps deterministic.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FunctionId(u32);

impl FunctionId {
    /// Constructs an ID from its serialized representation.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the stable serialized representation.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Returns an index suitable for [`ResolvedProgram::functions`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for FunctionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FunctionId").field(&self.0).finish()
    }
}

impl fmt::Display for FunctionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// Stable identity of a parameter or `let` binding.
///
/// Local IDs are unique across the whole resolved source file and are
/// assigned in lexical traversal order. They index [`ResolvedProgram::locals`].
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LocalId(u32);

impl LocalId {
    /// Constructs an ID from its serialized representation.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the stable serialized representation.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Returns an index suitable for [`ResolvedProgram::locals`].
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for LocalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("LocalId").field(&self.0).finish()
    }
}

impl fmt::Display for LocalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The declaration category represented by a [`LocalId`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalKind {
    Parameter,
    Let,
}

/// Metadata for a resolved local declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSymbol {
    pub id: LocalId,
    pub owner: FunctionId,
    pub kind: LocalKind,
    pub name: String,
    pub span: Span,
    pub mutable: bool,
}

/// The result of resolving a type name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvedTypeName {
    Primitive(Type),
    /// Preserves an invalid name so later passes can continue without looking
    /// it up again. An [`UNKNOWN_TYPE`] diagnostic accompanies this node.
    Unresolved(String),
}

/// A source type reference classified at the primitive-name boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedTypeRef {
    pub span: Span,
    pub name: ResolvedTypeName,
}

/// The declaration selected by a value-name expression.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolvedName {
    Local(LocalId),
    Function(FunctionId),
    /// Recovery representation emitted together with [`UNRESOLVED_NAME`].
    Unresolved(String),
}

/// A fully name-resolved source file.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedProgram {
    pub span: Span,
    pub functions: Vec<ResolvedFunction>,
    /// Dense metadata table indexed by [`LocalId`].
    pub locals: Vec<LocalSymbol>,
}

impl ResolvedProgram {
    /// Looks up a function by stable identity.
    #[must_use]
    pub fn function(&self, id: FunctionId) -> Option<&ResolvedFunction> {
        self.functions.get(id.index())
    }

    /// Looks up a local declaration by stable identity.
    #[must_use]
    pub fn local(&self, id: LocalId) -> Option<&LocalSymbol> {
        self.locals.get(id.index())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedFunction {
    pub id: FunctionId,
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub parameters: Vec<ResolvedParameter>,
    pub return_type: Option<ResolvedTypeRef>,
    pub body: ResolvedBlock,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedParameter {
    pub span: Span,
    pub id: LocalId,
    pub name: String,
    pub name_span: Span,
    pub ty: ResolvedTypeRef,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedBlock {
    pub span: Span,
    pub statements: Vec<ResolvedStmt>,
    pub tail: Option<Box<ResolvedExpr>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedStmt {
    pub span: Span,
    pub kind: ResolvedStmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedStmtKind {
    Let {
        mutable: bool,
        id: LocalId,
        name: String,
        name_span: Span,
        ty: Option<ResolvedTypeRef>,
        initializer: ResolvedExpr,
    },
    Return(Option<ResolvedExpr>),
    While {
        condition: ResolvedExpr,
        body: ResolvedBlock,
    },
    Expr(ResolvedExpr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedExpr {
    pub span: Span,
    pub kind: ResolvedExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedExprKind {
    Name(ResolvedName),
    Number {
        text: String,
        kind: NumberKind,
    },
    Bool(bool),
    Group(Box<ResolvedExpr>),
    Unary {
        op: UnaryOp,
        operand: Box<ResolvedExpr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<ResolvedExpr>,
        right: Box<ResolvedExpr>,
    },
    Assign {
        op: AssignOp,
        target: Box<ResolvedExpr>,
        value: Box<ResolvedExpr>,
    },
    Call {
        callee: Box<ResolvedExpr>,
        arguments: Vec<ResolvedExpr>,
    },
    Block(ResolvedBlock),
    If {
        condition: Box<ResolvedExpr>,
        then_branch: ResolvedBlock,
        else_branch: Option<Box<ResolvedExpr>>,
    },
}

/// Result of resolution, including recovery output when diagnostics exist.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolveOutput {
    pub program: ResolvedProgram,
    pub diagnostics: Vec<Diagnostic>,
}

impl ResolveOutput {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

/// Resolves all declarations and value/type names in `ast`.
///
/// Top-level functions are predeclared before bodies are visited, so forward
/// calls and recursion work without ordering restrictions.
#[must_use]
pub fn resolve(ast: &Ast) -> ResolveOutput {
    let output = Resolver::new().resolve(ast);
    debug_assert!(
        validate(&output).is_ok(),
        "resolver produced structurally invalid output"
    );
    output
}

#[derive(Clone, Copy)]
struct ScopeBinding {
    id: LocalId,
    span: Span,
}

struct Resolver {
    function_names: HashMap<String, (FunctionId, Span)>,
    scopes: Vec<HashMap<String, ScopeBinding>>,
    locals: Vec<LocalSymbol>,
    diagnostics: Vec<Diagnostic>,
    current_function: Option<FunctionId>,
}

impl Resolver {
    fn new() -> Self {
        Self {
            function_names: HashMap::new(),
            scopes: Vec::new(),
            locals: Vec::new(),
            diagnostics: Vec::new(),
            current_function: None,
        }
    }

    fn resolve(mut self, ast: &Ast) -> ResolveOutput {
        self.predeclare_functions(ast);

        let mut functions = Vec::with_capacity(ast.items.len());
        for item in &ast.items {
            match item {
                Item::Function(function) => {
                    let id = function_id(functions.len());
                    functions.push(self.resolve_function(function, id));
                }
            }
        }

        ResolveOutput {
            program: ResolvedProgram {
                span: ast.span,
                functions,
                locals: self.locals,
            },
            diagnostics: self.diagnostics,
        }
    }

    fn predeclare_functions(&mut self, ast: &Ast) {
        let mut next_id = 0;
        for item in &ast.items {
            match item {
                Item::Function(function) => {
                    let id = function_id(next_id);
                    next_id += 1;
                    if let Some((_, first_span)) = self.function_names.get(&function.name.text) {
                        self.diagnostics.push(
                            Diagnostic::error(
                                DUPLICATE_FUNCTION,
                                format!(
                                    "function `{}` is defined more than once",
                                    function.name.text
                                ),
                                function.name.span,
                            )
                            .with_primary_label("duplicate function declaration")
                            .with_secondary_label(*first_span, "first declared here"),
                        );
                    } else {
                        self.function_names
                            .insert(function.name.text.clone(), (id, function.name.span));
                    }
                }
            }
        }
    }

    fn resolve_function(&mut self, function: &Function, id: FunctionId) -> ResolvedFunction {
        self.current_function = Some(id);
        self.scopes.clear();
        self.push_scope();

        let mut parameters = Vec::with_capacity(function.parameters.len());
        for parameter in &function.parameters {
            let ty = self.resolve_type_ref(&parameter.ty);
            let local_id = self.allocate_local(
                id,
                LocalKind::Parameter,
                &parameter.name.text,
                parameter.name.span,
                false,
            );
            let previous = self.current_scope().get(&parameter.name.text).copied();
            if let Some(previous) = previous {
                self.diagnostics.push(
                    Diagnostic::error(
                        DUPLICATE_PARAMETER,
                        format!(
                            "parameter `{}` is declared more than once",
                            parameter.name.text
                        ),
                        parameter.name.span,
                    )
                    .with_primary_label("duplicate parameter")
                    .with_secondary_label(previous.span, "first declared here"),
                );
            } else {
                self.current_scope_mut().insert(
                    parameter.name.text.clone(),
                    ScopeBinding {
                        id: local_id,
                        span: parameter.name.span,
                    },
                );
            }
            parameters.push(ResolvedParameter {
                span: parameter.span,
                id: local_id,
                name: parameter.name.text.clone(),
                name_span: parameter.name.span,
                ty,
            });
        }

        let return_type = function
            .return_type
            .as_ref()
            .map(|ty| self.resolve_type_ref(ty));
        // Parameters and top-level body declarations share the function body's
        // lexical lifetime. A `let` may intentionally shadow a parameter.
        let body = self.resolve_block_contents(&function.body);

        self.pop_scope();
        self.current_function = None;
        ResolvedFunction {
            id,
            span: function.span,
            name: function.name.text.clone(),
            name_span: function.name.span,
            parameters,
            return_type,
            body,
        }
    }

    fn resolve_type_ref(&mut self, ty: &TypeRef) -> ResolvedTypeRef {
        let name = if let Some(primitive) = Type::from_name(&ty.name) {
            ResolvedTypeName::Primitive(primitive)
        } else {
            self.diagnostics.push(
                Diagnostic::error(
                    UNKNOWN_TYPE,
                    format!("unknown type `{}`", ty.name),
                    ty.span,
                )
                .with_primary_label("this is not a v0.1 primitive type")
                .with_note(
                    "supported types: i8, i16, i32, i64, u8, u16, u32, u64, isize, usize, f32, f64, bool",
                ),
            );
            ResolvedTypeName::Unresolved(ty.name.clone())
        };
        ResolvedTypeRef {
            span: ty.span,
            name,
        }
    }

    fn resolve_block(&mut self, block: &Block) -> ResolvedBlock {
        self.push_scope();
        let resolved = self.resolve_block_contents(block);
        self.pop_scope();
        resolved
    }

    fn resolve_block_contents(&mut self, block: &Block) -> ResolvedBlock {
        let statements = block
            .statements
            .iter()
            .map(|statement| self.resolve_statement(statement))
            .collect();
        let tail = block
            .tail
            .as_ref()
            .map(|expression| Box::new(self.resolve_expression(expression)));
        ResolvedBlock {
            span: block.span,
            statements,
            tail,
        }
    }

    fn resolve_statement(&mut self, statement: &Stmt) -> ResolvedStmt {
        let kind = match &statement.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                initializer,
            } => {
                // The old environment is deliberately used for the initializer.
                let initializer = self.resolve_expression(initializer);
                let ty = ty.as_ref().map(|ty| self.resolve_type_ref(ty));
                let owner = self
                    .current_function
                    .unwrap_or_else(|| unreachable!("local resolved outside a function"));
                let id =
                    self.allocate_local(owner, LocalKind::Let, &name.text, name.span, *mutable);
                // Every `let` is a fresh binding. Replacing an entry in the
                // current map implements legal same-block shadowing.
                self.current_scope_mut().insert(
                    name.text.clone(),
                    ScopeBinding {
                        id,
                        span: name.span,
                    },
                );
                ResolvedStmtKind::Let {
                    mutable: *mutable,
                    id,
                    name: name.text.clone(),
                    name_span: name.span,
                    ty,
                    initializer,
                }
            }
            StmtKind::Return(value) => ResolvedStmtKind::Return(
                value
                    .as_ref()
                    .map(|expression| self.resolve_expression(expression)),
            ),
            StmtKind::While { condition, body } => ResolvedStmtKind::While {
                condition: self.resolve_expression(condition),
                body: self.resolve_block(body),
            },
            StmtKind::Expr(expression) => {
                ResolvedStmtKind::Expr(self.resolve_expression(expression))
            }
        };
        ResolvedStmt {
            span: statement.span,
            kind,
        }
    }

    fn resolve_expression(&mut self, expression: &Expr) -> ResolvedExpr {
        let kind = match &expression.kind {
            ExprKind::Name(name) => {
                ResolvedExprKind::Name(self.resolve_name(name, expression.span))
            }
            ExprKind::Number { text, kind } => ResolvedExprKind::Number {
                text: text.clone(),
                kind: *kind,
            },
            ExprKind::Bool(value) => ResolvedExprKind::Bool(*value),
            ExprKind::Group(inner) => {
                ResolvedExprKind::Group(Box::new(self.resolve_expression(inner)))
            }
            ExprKind::Unary { op, operand } => ResolvedExprKind::Unary {
                op: *op,
                operand: Box::new(self.resolve_expression(operand)),
            },
            ExprKind::Binary { op, left, right } => ResolvedExprKind::Binary {
                op: *op,
                left: Box::new(self.resolve_expression(left)),
                right: Box::new(self.resolve_expression(right)),
            },
            ExprKind::Assign { op, target, value } => ResolvedExprKind::Assign {
                op: *op,
                // Preserve the language's specified left-to-right traversal.
                target: Box::new(self.resolve_expression(target)),
                value: Box::new(self.resolve_expression(value)),
            },
            ExprKind::Call { callee, arguments } => ResolvedExprKind::Call {
                callee: Box::new(self.resolve_expression(callee)),
                arguments: arguments
                    .iter()
                    .map(|argument| self.resolve_expression(argument))
                    .collect(),
            },
            ExprKind::Block(block) => ResolvedExprKind::Block(self.resolve_block(block)),
            ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => ResolvedExprKind::If {
                condition: Box::new(self.resolve_expression(condition)),
                then_branch: self.resolve_block(then_branch),
                else_branch: else_branch
                    .as_ref()
                    .map(|branch| Box::new(self.resolve_expression(branch))),
            },
        };
        ResolvedExpr {
            span: expression.span,
            kind,
        }
    }

    fn resolve_name(&mut self, name: &str, span: Span) -> ResolvedName {
        for scope in self.scopes.iter().rev() {
            if let Some(binding) = scope.get(name) {
                return ResolvedName::Local(binding.id);
            }
        }
        if let Some((id, _)) = self.function_names.get(name) {
            return ResolvedName::Function(*id);
        }

        self.diagnostics.push(
            Diagnostic::error(
                UNRESOLVED_NAME,
                format!("cannot find `{name}` in this scope"),
                span,
            )
            .with_primary_label("unresolved name"),
        );
        ResolvedName::Unresolved(name.to_owned())
    }

    fn allocate_local(
        &mut self,
        owner: FunctionId,
        kind: LocalKind,
        name: &str,
        span: Span,
        mutable: bool,
    ) -> LocalId {
        let id = local_id(self.locals.len());
        self.locals.push(LocalSymbol {
            id,
            owner,
            kind,
            name: name.to_owned(),
            span,
            mutable,
        });
        id
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        let popped = self.scopes.pop();
        debug_assert!(popped.is_some(), "resolver scope stack underflow");
    }

    fn current_scope(&self) -> &HashMap<String, ScopeBinding> {
        self.scopes
            .last()
            .unwrap_or_else(|| unreachable!("resolver has no current scope"))
    }

    fn current_scope_mut(&mut self) -> &mut HashMap<String, ScopeBinding> {
        self.scopes
            .last_mut()
            .unwrap_or_else(|| unreachable!("resolver has no current scope"))
    }
}

fn function_id(index: usize) -> FunctionId {
    FunctionId::from_raw(u32::try_from(index).unwrap_or_else(|_| {
        unreachable!("a source file cannot contain more than u32::MAX functions")
    }))
}

fn local_id(index: usize) -> LocalId {
    LocalId::from_raw(
        u32::try_from(index).unwrap_or_else(|_| {
            unreachable!("a source file cannot contain more than u32::MAX locals")
        }),
    )
}

#[cfg(test)]
mod tests;
