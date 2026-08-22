//! v0.1 type checking and lowering from resolved syntax to typed HIR.

use crate::ast::{AssignOp, BinaryOp, NumberKind, UnaryOp};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::hir;
use crate::resolve::{
    FunctionId, LocalId, ResolvedBlock, ResolvedExpr, ResolvedExprKind, ResolvedFunction,
    ResolvedName, ResolvedProgram, ResolvedStmt, ResolvedStmtKind, ResolvedTypeName,
    ResolvedTypeRef,
};
use crate::source::Span;
use crate::types::Type;

pub const TYPE_MISMATCH: DiagnosticCode = DiagnosticCode::new("T0001");
pub const INVALID_UNARY_OPERAND: DiagnosticCode = DiagnosticCode::new("T0002");
pub const INVALID_BINARY_OPERANDS: DiagnosticCode = DiagnosticCode::new("T0003");
pub const INVALID_ASSIGNMENT_TARGET: DiagnosticCode = DiagnosticCode::new("T0004");
pub const IMMUTABLE_ASSIGNMENT: DiagnosticCode = DiagnosticCode::new("T0005");
pub const NOT_CALLABLE: DiagnosticCode = DiagnosticCode::new("T0006");
pub const ARGUMENT_COUNT: DiagnosticCode = DiagnosticCode::new("T0007");
pub const INVALID_RETURN: DiagnosticCode = DiagnosticCode::new("T0008");
pub const INTEGER_LITERAL_RANGE: DiagnosticCode = DiagnosticCode::new("T0009");
pub const FLOAT_LITERAL_RANGE: DiagnosticCode = DiagnosticCode::new("T0010");
pub const CONSTANT_ARITHMETIC_TRAP: DiagnosticCode = DiagnosticCode::new("T0011");
pub const INVALID_ENTRY_POINT: DiagnosticCode = DiagnosticCode::new("T0012");
pub const INVALID_BINDING_TYPE: DiagnosticCode = DiagnosticCode::new("T0013");
pub const INCOMPATIBLE_BRANCHES: DiagnosticCode = DiagnosticCode::new("T0014");

#[derive(Clone, Debug, PartialEq)]
pub struct CheckOutput {
    pub program: hir::Program,
    pub diagnostics: Vec<Diagnostic>,
}

impl CheckOutput {
    #[must_use]
    pub fn has_errors(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

/// Type-checks resolved syntax and produces typed HIR.
///
/// The caller should normally stop before this pass if resolution emitted an
/// error. Recovery nodes are nevertheless handled so tooling never panics.
#[must_use]
pub fn check(program: &ResolvedProgram) -> CheckOutput {
    Checker::new(program).run()
}

#[derive(Clone, Debug)]
struct Signature {
    parameters: Vec<Type>,
    return_type: Type,
}

struct Checker<'resolved> {
    resolved: &'resolved ResolvedProgram,
    signatures: Vec<Signature>,
    local_types: Vec<Option<Type>>,
    diagnostics: Vec<Diagnostic>,
    current_return_type: Type,
    trap_suppression_depth: usize,
}

impl<'resolved> Checker<'resolved> {
    fn new(resolved: &'resolved ResolvedProgram) -> Self {
        let signatures = resolved
            .functions
            .iter()
            .map(|function| Signature {
                parameters: function
                    .parameters
                    .iter()
                    .map(|parameter| resolved_type(&parameter.ty, Type::I32))
                    .collect(),
                return_type: function
                    .return_type
                    .as_ref()
                    .map_or(Type::Unit, |ty| resolved_type(ty, Type::Unit)),
            })
            .collect();
        Self {
            resolved,
            signatures,
            local_types: vec![None; resolved.locals.len()],
            diagnostics: Vec::new(),
            current_return_type: Type::Unit,
            trap_suppression_depth: 0,
        }
    }

    fn run(mut self) -> CheckOutput {
        let entry = self.validate_entry_point();
        let mut functions = Vec::with_capacity(self.resolved.functions.len());
        for function in &self.resolved.functions {
            functions.push(self.check_function(function));
        }

        let locals = self
            .resolved
            .locals
            .iter()
            .map(|local| hir::Local {
                id: local.id,
                owner: local.owner,
                kind: local.kind,
                name: local.name.clone(),
                span: local.span,
                ty: self.local_types[local.id.index()].unwrap_or(Type::I32),
                mutable: local.mutable,
            })
            .collect();

        CheckOutput {
            program: hir::Program {
                span: self.resolved.span,
                functions,
                locals,
                entry,
            },
            diagnostics: self.diagnostics,
        }
    }

    fn validate_entry_point(&mut self) -> Option<FunctionId> {
        let mains: Vec<_> = self
            .resolved
            .functions
            .iter()
            .filter(|function| function.name == "main")
            .collect();
        match mains.as_slice() {
            [] => {
                self.diagnostics.push(
                    Diagnostic::error(
                        INVALID_ENTRY_POINT,
                        "executable has no entry point",
                        self.resolved.span,
                    )
                    .with_primary_label("expected exactly one `fn main() -> i32`"),
                );
                None
            }
            [function] => {
                let signature = &self.signatures[function.id.index()];
                if function.parameters.is_empty() && signature.return_type == Type::I32 {
                    Some(function.id)
                } else {
                    self.diagnostics.push(
                        Diagnostic::error(
                            INVALID_ENTRY_POINT,
                            "invalid executable entry point",
                            function.name_span,
                        )
                        .with_primary_label("`main` must have signature `fn main() -> i32`"),
                    );
                    None
                }
            }
            [first, rest @ ..] => {
                let duplicate = rest[0];
                self.diagnostics.push(
                    Diagnostic::error(
                        INVALID_ENTRY_POINT,
                        "executable has more than one `main` function",
                        duplicate.name_span,
                    )
                    .with_primary_label("duplicate entry point")
                    .with_secondary_label(first.name_span, "first entry point is here"),
                );
                None
            }
        }
    }

    fn check_function(&mut self, function: &ResolvedFunction) -> hir::Function {
        let signature = self.signatures[function.id.index()].clone();
        self.current_return_type = signature.return_type;

        let parameters = function
            .parameters
            .iter()
            .zip(signature.parameters.iter().copied())
            .map(|(parameter, ty)| {
                self.set_local_type(parameter.id, ty);
                hir::Parameter {
                    span: parameter.span,
                    id: parameter.id,
                    name: parameter.name.clone(),
                    name_span: parameter.name_span,
                    ty,
                }
            })
            .collect();
        let body = self.check_block(&function.body, Some(signature.return_type));
        if function.body.tail.is_none()
            && body.ty == Type::Unit
            && signature.return_type != Type::Unit
        {
            self.type_mismatch(function.body.span, signature.return_type, body.ty);
        }

        hir::Function {
            id: function.id,
            span: function.span,
            name: function.name.clone(),
            name_span: function.name_span,
            parameters,
            return_type: signature.return_type,
            body,
        }
    }

    fn check_block(&mut self, block: &ResolvedBlock, expected_tail: Option<Type>) -> hir::Block {
        let mut reachable = true;
        let mut statements = Vec::with_capacity(block.statements.len());
        for statement in &block.statements {
            let (checked, diverges) = if reachable {
                self.check_statement(statement)
            } else {
                self.with_constant_traps_suppressed(|checker| checker.check_statement(statement))
            };
            statements.push(checked);
            if reachable && diverges {
                reachable = false;
            }
        }
        let tail = block.tail.as_ref().map(|expression| {
            let checked = if reachable {
                self.check_expression(expression, expected_tail)
            } else {
                self.with_constant_traps_suppressed(|checker| {
                    checker.check_expression(expression, expected_tail)
                })
            };
            Box::new(checked)
        });
        let ty = if reachable {
            tail.as_ref().map_or(Type::Unit, |expression| expression.ty)
        } else {
            Type::Never
        };
        hir::Block {
            span: block.span,
            statements,
            tail,
            ty,
        }
    }

    fn check_statement(&mut self, statement: &ResolvedStmt) -> (hir::Stmt, bool) {
        let (kind, diverges) = match &statement.kind {
            ResolvedStmtKind::Let {
                id,
                ty,
                initializer,
                ..
            } => {
                let declared = ty.as_ref().map(|ty| resolved_type(ty, Type::I32));
                let initializer = self.check_expression(initializer, declared);
                let local_ty = declared.unwrap_or_else(|| {
                    if initializer.ty.is_user_primitive() {
                        initializer.ty
                    } else {
                        self.diagnostics.push(
                            Diagnostic::error(
                                INVALID_BINDING_TYPE,
                                "cannot infer a value type for this binding",
                                statement.span,
                            )
                            .with_primary_label(
                                "add a primitive type annotation or use a value expression",
                            ),
                        );
                        Type::I32
                    }
                });
                self.set_local_type(*id, local_ty);
                let diverges = initializer.ty == Type::Never;
                (
                    hir::StmtKind::Let {
                        local: *id,
                        initializer,
                    },
                    diverges,
                )
            }
            ResolvedStmtKind::Return(value) => {
                let value = match (value, self.current_return_type) {
                    (Some(value), Type::Unit) => {
                        let checked = self.check_expression(value, None);
                        self.diagnostics.push(
                            Diagnostic::error(
                                INVALID_RETURN,
                                "a no-value function cannot return a value",
                                value.span,
                            )
                            .with_primary_label("remove the return value"),
                        );
                        Some(checked)
                    }
                    (Some(value), expected) => Some(self.check_expression(value, Some(expected))),
                    (None, Type::Unit) => None,
                    (None, expected) => {
                        self.diagnostics.push(
                            Diagnostic::error(
                                INVALID_RETURN,
                                format!("return value of type `{expected}` is required"),
                                statement.span,
                            )
                            .with_primary_label("this return has no value"),
                        );
                        None
                    }
                };
                (hir::StmtKind::Return(value), true)
            }
            ResolvedStmtKind::While { condition, body } => {
                let condition = self.check_expression(condition, Some(Type::Bool));
                let body_is_unreachable =
                    condition.ty == Type::Never || constant_bool(&condition) == Some(false);
                let body = if body_is_unreachable {
                    self.with_constant_traps_suppressed(|checker| checker.check_block(body, None))
                } else {
                    self.check_block(body, None)
                };
                if !assignable(body.ty, Type::Unit) {
                    self.type_mismatch(body.span, Type::Unit, body.ty);
                }
                let diverges = condition.ty == Type::Never || is_true(&condition);
                (hir::StmtKind::While { condition, body }, diverges)
            }
            ResolvedStmtKind::Expr(expression) => {
                let has_no_semicolon = statement.span.end() == expression.span.end();
                let expected =
                    (has_no_semicolon && grammar_delimited_unit(expression)).then_some(Type::Unit);
                let expression = self.check_expression(expression, expected);
                let diverges = expression.ty == Type::Never;
                (hir::StmtKind::Expr(expression), diverges)
            }
        };
        (
            hir::Stmt {
                span: statement.span,
                kind,
            },
            diverges,
        )
    }

    fn check_expression(&mut self, expression: &ResolvedExpr, expected: Option<Type>) -> hir::Expr {
        let checked = match &expression.kind {
            ResolvedExprKind::Name(name) => self.check_name(expression.span, name),
            ResolvedExprKind::Number { text, kind } => {
                self.check_number(expression.span, text, *kind, expected)
            }
            ResolvedExprKind::Bool(value) => hir::Expr {
                span: expression.span,
                ty: Type::Bool,
                kind: hir::ExprKind::Bool(*value),
            },
            ResolvedExprKind::Group(inner) => return self.check_expression(inner, expected),
            ResolvedExprKind::Unary { op, operand } => {
                self.check_unary(expression.span, *op, operand, expected)
            }
            ResolvedExprKind::Binary { op, left, right } => {
                self.check_binary(expression.span, *op, left, right, expected)
            }
            ResolvedExprKind::Assign { op, target, value } => {
                self.check_assignment(expression.span, *op, target, value)
            }
            ResolvedExprKind::Call { callee, arguments } => {
                self.check_call(expression.span, callee, arguments)
            }
            ResolvedExprKind::Block(block) => {
                let block = self.check_block(block, expected);
                let has_tail = block.tail.is_some();
                let checked = hir::Expr {
                    span: expression.span,
                    ty: block.ty,
                    kind: hir::ExprKind::Block(block),
                };
                if has_tail {
                    return checked;
                }
                checked
            }
            ResolvedExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let has_else = else_branch.is_some();
                let checked = self.check_if(
                    expression.span,
                    condition,
                    then_branch,
                    else_branch.as_deref(),
                    expected,
                );
                if has_else {
                    return checked;
                }
                checked
            }
        };
        self.enforce_expected(checked, expected)
    }

    fn check_name(&mut self, span: Span, name: &ResolvedName) -> hir::Expr {
        match name {
            ResolvedName::Local(id) => hir::Expr {
                span,
                ty: self.local_type(*id).unwrap_or(Type::I32),
                kind: hir::ExprKind::Local(*id),
            },
            ResolvedName::Function(_) => {
                self.diagnostics.push(
                    Diagnostic::error(
                        NOT_CALLABLE,
                        "functions are not first-class values in v0.1",
                        span,
                    )
                    .with_primary_label("call this function directly with `(...)`"),
                );
                recovery_unit(span)
            }
            ResolvedName::Unresolved(_) => recovery_unit(span),
        }
    }

    fn check_number(
        &mut self,
        span: Span,
        text: &str,
        kind: NumberKind,
        expected: Option<Type>,
    ) -> hir::Expr {
        let normalized = text.replace('_', "");
        match kind {
            NumberKind::Integer => {
                let ty = expected.filter(|ty| ty.is_integer()).unwrap_or(Type::I32);
                let magnitude = normalized.parse::<u128>().unwrap_or_else(|_| {
                    self.literal_range(span, text, ty);
                    0
                });
                if !integer_fits(ty, magnitude, false) {
                    self.literal_range(span, text, ty);
                }
                hir::Expr {
                    span,
                    ty,
                    kind: hir::ExprKind::Integer {
                        magnitude,
                        negative: false,
                    },
                }
            }
            NumberKind::Float => {
                let ty = expected.filter(|ty| ty.is_float()).unwrap_or(Type::F64);
                let bits = match ty {
                    Type::F32 => normalized
                        .parse::<f32>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .map(|value| u64::from(value.to_bits())),
                    Type::F64 => normalized
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .map(f64::to_bits),
                    _ => None,
                }
                .unwrap_or_else(|| {
                    self.diagnostics.push(
                        Diagnostic::error(
                            FLOAT_LITERAL_RANGE,
                            format!("floating literal `{text}` is not representable as `{ty}`"),
                            span,
                        )
                        .with_primary_label(format!("outside the finite `{ty}` range")),
                    );
                    0
                });
                hir::Expr {
                    span,
                    ty,
                    kind: hir::ExprKind::Float { bits },
                }
            }
        }
    }

    fn check_unary(
        &mut self,
        span: Span,
        op: UnaryOp,
        operand: &ResolvedExpr,
        expected: Option<Type>,
    ) -> hir::Expr {
        // The sign is lexically separate, but folding a directly signed
        // literal here allows the minimum value of every signed integer.
        if op == UnaryOp::Negate
            && let Some((_literal_span, text)) = integer_literal(operand)
        {
            let normalized = text.replace('_', "");
            let ty = expected
                .filter(|ty| ty.is_signed_integer())
                .unwrap_or(Type::I32);
            let magnitude = normalized.parse::<u128>().unwrap_or_else(|_| {
                self.literal_range(span, &format!("-{text}"), ty);
                0
            });
            if !integer_fits(ty, magnitude, true) {
                self.literal_range(span, &format!("-{text}"), ty);
            }
            return hir::Expr {
                span,
                ty,
                kind: hir::ExprKind::Integer {
                    magnitude,
                    negative: magnitude != 0,
                },
            };
        }

        match op {
            UnaryOp::Negate => {
                let operand_expected = expected.filter(|ty| {
                    ty.is_float() || ty.is_signed_integer() || ty.is_unsigned_integer()
                });
                let operand = self.check_expression(operand, operand_expected);
                if operand.ty == Type::Never {
                    return hir::Expr {
                        span,
                        ty: Type::Never,
                        kind: hir::ExprKind::Unary {
                            op,
                            operand: Box::new(operand),
                        },
                    };
                }
                if !operand.ty.is_float() && !operand.ty.is_signed_integer() {
                    self.diagnostics.push(
                        Diagnostic::error(
                            INVALID_UNARY_OPERAND,
                            format!("cannot negate a value of type `{}`", operand.ty),
                            span,
                        )
                        .with_primary_label("unary `-` requires a signed integer or float"),
                    );
                }
                let result = hir::Expr {
                    span,
                    ty: operand.ty,
                    kind: hir::ExprKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                };
                self.diagnose_constant_trap(&result);
                result
            }
            UnaryOp::Not => {
                let operand = self.check_expression(operand, Some(Type::Bool));
                hir::Expr {
                    span,
                    ty: if operand.ty == Type::Never {
                        Type::Never
                    } else {
                        Type::Bool
                    },
                    kind: hir::ExprKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                }
            }
        }
    }

    fn check_binary(
        &mut self,
        span: Span,
        op: BinaryOp,
        left: &ResolvedExpr,
        right: &ResolvedExpr,
        expected: Option<Type>,
    ) -> hir::Expr {
        if matches!(op, BinaryOp::LogicalAnd | BinaryOp::LogicalOr) {
            let left = self.check_expression(left, Some(Type::Bool));
            let right_is_unreachable = left.ty == Type::Never
                || matches!(
                    (op, constant_bool(&left)),
                    (BinaryOp::LogicalAnd, Some(false)) | (BinaryOp::LogicalOr, Some(true))
                );
            let right = if right_is_unreachable {
                self.with_constant_traps_suppressed(|checker| {
                    checker.check_expression(right, Some(Type::Bool))
                })
            } else {
                self.check_expression(right, Some(Type::Bool))
            };
            let right_definitely_runs = matches!(
                (op, constant_bool(&left)),
                (BinaryOp::LogicalAnd, Some(true)) | (BinaryOp::LogicalOr, Some(false))
            );
            return hir::Expr {
                span,
                ty: if left.ty == Type::Never || (right_definitely_runs && right.ty == Type::Never)
                {
                    Type::Never
                } else {
                    Type::Bool
                },
                kind: hir::ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }

        let result_is_bool = matches!(
            op,
            BinaryOp::Equal
                | BinaryOp::NotEqual
                | BinaryOp::Less
                | BinaryOp::LessEqual
                | BinaryOp::Greater
                | BinaryOp::GreaterEqual
        );
        let outer_hint = (!result_is_bool)
            .then_some(expected)
            .flatten()
            .filter(|ty| ty.is_numeric());
        let pair_hint = outer_hint
            .or_else(|| {
                self.type_hint(left)
                    .filter(|ty| ty.is_numeric() || *ty == Type::Bool)
            })
            .or_else(|| {
                self.type_hint(right)
                    .filter(|ty| ty.is_numeric() || *ty == Type::Bool)
            });

        // When only the right operand constrains a leading literal, check the
        // right first but retain source order in HIR. Type checking has no
        // observable runtime effects.
        let left_requires_context = requires_numeric_context(left);
        let right_requires_context = requires_numeric_context(right);
        let (left, right) = if pair_hint.is_none()
            && left_requires_context
            && !right_requires_context
        {
            let right = self.check_expression(right, None);
            let left_expected = right.ty.is_numeric().then_some(right.ty);
            let left = self.check_expression(left, left_expected);
            (left, right)
        } else {
            let left = self.check_expression(left, pair_hint);
            let right = if left.ty == Type::Never {
                self.with_constant_traps_suppressed(|checker| checker.check_expression(right, None))
            } else {
                self.check_expression(right, Some(left.ty))
            };
            (left, right)
        };

        let valid = match op {
            BinaryOp::Add | BinaryOp::Subtract | BinaryOp::Multiply | BinaryOp::Divide => {
                same_non_never(left.ty, right.ty) && left.ty.is_numeric()
            }
            BinaryOp::Remainder => same_non_never(left.ty, right.ty) && left.ty.is_integer(),
            BinaryOp::Equal | BinaryOp::NotEqual => {
                same_non_never(left.ty, right.ty) && (left.ty.is_numeric() || left.ty == Type::Bool)
            }
            BinaryOp::Less | BinaryOp::LessEqual | BinaryOp::Greater | BinaryOp::GreaterEqual => {
                same_non_never(left.ty, right.ty) && left.ty.is_numeric()
            }
            BinaryOp::LogicalAnd | BinaryOp::LogicalOr => unreachable!(),
        };
        if !valid && left.ty != Type::Never && right.ty != Type::Never {
            self.diagnostics.push(
                Diagnostic::error(
                    INVALID_BINARY_OPERANDS,
                    format!(
                        "operator `{}` does not accept `{}` and `{}`",
                        binary_symbol(op),
                        left.ty,
                        right.ty
                    ),
                    span,
                )
                .with_primary_label("incompatible operand types")
                .with_note("v0.1 performs no implicit numeric conversions"),
            );
        }

        let ty = if left.ty == Type::Never || right.ty == Type::Never {
            Type::Never
        } else if result_is_bool {
            Type::Bool
        } else {
            left.ty
        };
        let result = hir::Expr {
            span,
            ty,
            kind: hir::ExprKind::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
            },
        };
        self.diagnose_constant_trap(&result);
        result
    }

    fn check_assignment(
        &mut self,
        span: Span,
        op: AssignOp,
        target: &ResolvedExpr,
        value: &ResolvedExpr,
    ) -> hir::Expr {
        let Some(local_id) = assignment_local(target) else {
            // Preserve the specified target-before-value analysis order.
            let _target = self.check_expression(target, None);
            let value = self.check_expression(value, None);
            self.diagnostics.push(
                Diagnostic::error(
                    INVALID_ASSIGNMENT_TARGET,
                    "assignment target is not a local binding",
                    target.span,
                )
                .with_primary_label("v0.1 assignment targets must be local names"),
            );
            return hir::Expr {
                span,
                ty: if value.ty == Type::Never {
                    Type::Never
                } else {
                    Type::Unit
                },
                kind: hir::ExprKind::Assign {
                    op,
                    target: LocalId::from_raw(0),
                    value: Box::new(value),
                },
            };
        };

        let local_ty = self.local_type(local_id).unwrap_or(Type::I32);
        let mutable = self
            .resolved
            .local(local_id)
            .is_some_and(|local| local.mutable);
        if !mutable {
            let declaration_span = self
                .resolved
                .local(local_id)
                .map_or(target.span, |local| local.span);
            self.diagnostics.push(
                Diagnostic::error(
                    IMMUTABLE_ASSIGNMENT,
                    "cannot assign to an immutable binding",
                    target.span,
                )
                .with_primary_label("assignment requires `let mut`")
                .with_secondary_label(declaration_span, "binding declared here"),
            );
        }

        let value = self.check_expression(value, Some(local_ty));
        if op != AssignOp::Assign && !local_ty.is_numeric() {
            self.diagnostics.push(
                Diagnostic::error(
                    INVALID_BINARY_OPERANDS,
                    format!(
                        "compound operator `{}` requires a numeric binding",
                        assign_symbol(op)
                    ),
                    span,
                )
                .with_primary_label(format!("binding has type `{local_ty}`")),
            );
        }
        if op == AssignOp::Divide
            && local_ty.is_integer()
            && matches!(evaluate_integer(&value), ConstEvaluation::Value(value) if value.is_zero())
        {
            self.constant_trap(span, "integer division by zero is guaranteed to trap");
        }

        hir::Expr {
            span,
            ty: if value.ty == Type::Never {
                Type::Never
            } else {
                Type::Unit
            },
            kind: hir::ExprKind::Assign {
                op,
                target: local_id,
                value: Box::new(value),
            },
        }
    }

    fn check_call(
        &mut self,
        span: Span,
        callee: &ResolvedExpr,
        arguments: &[ResolvedExpr],
    ) -> hir::Expr {
        let Some(function_id) = direct_function(callee) else {
            let _callee = self.check_expression(callee, None);
            let arguments: Vec<_> = arguments
                .iter()
                .map(|argument| self.check_expression(argument, None))
                .collect();
            self.diagnostics.push(
                Diagnostic::error(
                    NOT_CALLABLE,
                    "v0.1 calls require a top-level function name",
                    callee.span,
                )
                .with_primary_label("this is not a direct function"),
            );
            return hir::Expr {
                span,
                ty: Type::Unit,
                kind: hir::ExprKind::Call {
                    function: FunctionId::from_raw(0),
                    arguments,
                },
            };
        };
        let Some(signature) = self.signatures.get(function_id.index()).cloned() else {
            let arguments = arguments
                .iter()
                .map(|argument| self.check_expression(argument, None))
                .collect();
            return hir::Expr {
                span,
                ty: Type::Unit,
                kind: hir::ExprKind::Call {
                    function: function_id,
                    arguments,
                },
            };
        };

        if arguments.len() != signature.parameters.len() {
            self.diagnostics.push(
                Diagnostic::error(
                    ARGUMENT_COUNT,
                    format!(
                        "function expects {} argument{}, but {} {} provided",
                        signature.parameters.len(),
                        plural(signature.parameters.len()),
                        arguments.len(),
                        if arguments.len() == 1 { "was" } else { "were" }
                    ),
                    span,
                )
                .with_primary_label("wrong number of arguments"),
            );
        }
        let mut arguments_checked = Vec::with_capacity(arguments.len());
        let mut arguments_reachable = true;
        for (index, argument) in arguments.iter().enumerate() {
            let expected = signature.parameters.get(index).copied();
            let checked = if arguments_reachable {
                self.check_expression(argument, expected)
            } else {
                self.with_constant_traps_suppressed(|checker| {
                    checker.check_expression(argument, expected)
                })
            };
            arguments_reachable &= checked.ty != Type::Never;
            arguments_checked.push(checked);
        }
        let arguments = arguments_checked;
        let diverges = arguments.iter().any(|argument| argument.ty == Type::Never);
        hir::Expr {
            span,
            ty: if diverges {
                Type::Never
            } else {
                signature.return_type
            },
            kind: hir::ExprKind::Call {
                function: function_id,
                arguments,
            },
        }
    }

    fn check_if(
        &mut self,
        span: Span,
        condition: &ResolvedExpr,
        then_branch: &ResolvedBlock,
        else_branch: Option<&ResolvedExpr>,
        expected: Option<Type>,
    ) -> hir::Expr {
        let condition = self.check_expression(condition, Some(Type::Bool));
        let known_condition = constant_bool(&condition);
        let then_is_unreachable = condition.ty == Type::Never || known_condition == Some(false);
        let else_is_unreachable = condition.ty == Type::Never || known_condition == Some(true);
        let then_literal = block_requires_numeric_context(then_branch);
        let else_literal = else_branch.is_some_and(branch_requires_numeric_context);
        // With no enclosing expectation, an exact non-literal branch may
        // contextualize its lone literal peer. Check that branch first so a
        // compound expression that actually diverges yields `Never` and does
        // not leak its merely nominal type into the continuing branch.
        let (then_branch, else_branch) = match (expected, then_literal, else_literal, else_branch) {
            (None, true, false, Some(raw_else)) => {
                let checked_else = self.check_if_expression(raw_else, None, else_is_unreachable);
                let hint = checked_else
                    .ty
                    .is_numeric()
                    .then_some(checked_else.ty)
                    .filter(|ty| *ty != Type::Never);
                let checked_then = self.check_if_block(then_branch, hint, then_is_unreachable);
                (checked_then, Some(Box::new(checked_else)))
            }
            (None, false, true, Some(raw_else)) => {
                let checked_then = self.check_if_block(then_branch, None, then_is_unreachable);
                let hint = checked_then
                    .ty
                    .is_numeric()
                    .then_some(checked_then.ty)
                    .filter(|ty| *ty != Type::Never);
                let checked_else = self.check_if_expression(raw_else, hint, else_is_unreachable);
                (checked_then, Some(Box::new(checked_else)))
            }
            _ => {
                let checked_then = self.check_if_block(then_branch, expected, then_is_unreachable);
                let checked_else = else_branch.map(|branch| {
                    Box::new(self.check_if_expression(branch, expected, else_is_unreachable))
                });
                (checked_then, checked_else)
            }
        };
        let else_ty = else_branch.as_ref().map_or(Type::Unit, |branch| branch.ty);
        let joined = join_types(then_branch.ty, else_ty);
        if joined.is_none() {
            self.diagnostics.push(
                Diagnostic::error(
                    INCOMPATIBLE_BRANCHES,
                    format!(
                        "`if` branches have incompatible types `{}` and `{else_ty}`",
                        then_branch.ty
                    ),
                    span,
                )
                .with_primary_label("both reachable branches must produce the same type"),
            );
        }
        let ty = if condition.ty == Type::Never {
            Type::Never
        } else if known_condition == Some(true) {
            then_branch.ty
        } else if known_condition == Some(false) {
            else_ty
        } else {
            joined.unwrap_or(then_branch.ty)
        };
        hir::Expr {
            span,
            ty,
            kind: hir::ExprKind::If {
                condition: Box::new(condition),
                then_branch,
                else_branch,
            },
        }
    }

    fn check_if_block(
        &mut self,
        block: &ResolvedBlock,
        expected: Option<Type>,
        unreachable: bool,
    ) -> hir::Block {
        if unreachable {
            self.with_constant_traps_suppressed(|checker| checker.check_block(block, expected))
        } else {
            self.check_block(block, expected)
        }
    }

    fn check_if_expression(
        &mut self,
        expression: &ResolvedExpr,
        expected: Option<Type>,
        unreachable: bool,
    ) -> hir::Expr {
        if unreachable {
            self.with_constant_traps_suppressed(|checker| {
                checker.check_expression(expression, expected)
            })
        } else {
            self.check_expression(expression, expected)
        }
    }

    fn enforce_expected(&mut self, expression: hir::Expr, expected: Option<Type>) -> hir::Expr {
        if let Some(expected) = expected
            && !assignable(expression.ty, expected)
        {
            self.type_mismatch(expression.span, expected, expression.ty);
        }
        expression
    }

    fn type_hint(&self, expression: &ResolvedExpr) -> Option<Type> {
        match &expression.kind {
            ResolvedExprKind::Name(ResolvedName::Local(id)) => self.local_type(*id),
            ResolvedExprKind::Name(ResolvedName::Function(_) | ResolvedName::Unresolved(_))
            | ResolvedExprKind::Number { .. } => None,
            ResolvedExprKind::Bool(_) => Some(Type::Bool),
            ResolvedExprKind::Group(inner) => self.type_hint(inner),
            ResolvedExprKind::Unary {
                op: UnaryOp::Negate,
                operand,
            } => self.type_hint(operand),
            // Compound expressions can diverge before producing their nominal
            // result, so they are not safe peer-literal constraints. Their
            // exact type is established by normal checking instead.
            ResolvedExprKind::Unary {
                op: UnaryOp::Not, ..
            }
            | ResolvedExprKind::Binary { .. }
            | ResolvedExprKind::Assign { .. }
            | ResolvedExprKind::Call { .. }
            | ResolvedExprKind::Block(_)
            | ResolvedExprKind::If { .. } => None,
        }
    }

    fn local_type(&self, id: LocalId) -> Option<Type> {
        self.local_types.get(id.index()).copied().flatten()
    }

    fn set_local_type(&mut self, id: LocalId, ty: Type) {
        if let Some(slot) = self.local_types.get_mut(id.index()) {
            *slot = Some(ty);
        }
    }

    fn type_mismatch(&mut self, span: Span, expected: Type, actual: Type) {
        self.diagnostics.push(
            Diagnostic::error(
                TYPE_MISMATCH,
                format!("expected `{expected}`, found `{actual}`"),
                span,
            )
            .with_primary_label(format!("this expression has type `{actual}`")),
        );
    }

    fn literal_range(&mut self, span: Span, text: &str, ty: Type) {
        self.diagnostics.push(
            Diagnostic::error(
                INTEGER_LITERAL_RANGE,
                format!("integer literal `{text}` is not representable as `{ty}`"),
                span,
            )
            .with_primary_label(format!("outside the `{ty}` range")),
        );
    }

    fn diagnose_constant_trap(&mut self, expression: &hir::Expr) {
        if let ConstEvaluation::Trap(reason) = evaluate_integer(expression) {
            self.constant_trap(expression.span, reason);
        }
    }

    fn constant_trap(&mut self, span: Span, reason: impl Into<String>) {
        if self.trap_suppression_depth != 0 {
            return;
        }
        self.diagnostics.push(
            Diagnostic::error(
                CONSTANT_ARITHMETIC_TRAP,
                "constant integer expression is guaranteed to trap",
                span,
            )
            .with_primary_label(reason),
        );
    }

    fn with_constant_traps_suppressed<T>(&mut self, operation: impl FnOnce(&mut Self) -> T) -> T {
        self.trap_suppression_depth += 1;
        let output = operation(self);
        self.trap_suppression_depth -= 1;
        output
    }
}

fn resolved_type(reference: &ResolvedTypeRef, recovery: Type) -> Type {
    match reference.name {
        ResolvedTypeName::Primitive(ty) => ty,
        ResolvedTypeName::Unresolved(_) => recovery,
    }
}

fn recovery_unit(span: Span) -> hir::Expr {
    hir::Expr {
        span,
        ty: Type::Unit,
        kind: hir::ExprKind::Block(hir::Block {
            span,
            statements: Vec::new(),
            tail: None,
            ty: Type::Unit,
        }),
    }
}

fn integer_literal(expression: &ResolvedExpr) -> Option<(Span, &str)> {
    match &expression.kind {
        ResolvedExprKind::Number {
            text,
            kind: NumberKind::Integer,
        } => Some((expression.span, text)),
        ResolvedExprKind::Group(inner) => integer_literal(inner),
        _ => None,
    }
}

fn assignment_local(expression: &ResolvedExpr) -> Option<LocalId> {
    match &expression.kind {
        ResolvedExprKind::Name(ResolvedName::Local(id)) => Some(*id),
        ResolvedExprKind::Group(inner) => assignment_local(inner),
        _ => None,
    }
}

fn direct_function(expression: &ResolvedExpr) -> Option<FunctionId> {
    match &expression.kind {
        ResolvedExprKind::Name(ResolvedName::Function(id)) => Some(*id),
        ResolvedExprKind::Group(inner) => direct_function(inner),
        _ => None,
    }
}

fn requires_numeric_context(expression: &ResolvedExpr) -> bool {
    match &expression.kind {
        ResolvedExprKind::Number { .. } => true,
        ResolvedExprKind::Group(inner) => requires_numeric_context(inner),
        ResolvedExprKind::Unary {
            op: UnaryOp::Negate,
            operand,
        } => requires_numeric_context(operand),
        ResolvedExprKind::Binary {
            op:
                BinaryOp::Add
                | BinaryOp::Subtract
                | BinaryOp::Multiply
                | BinaryOp::Divide
                | BinaryOp::Remainder,
            left,
            right,
        } => requires_numeric_context(left) && requires_numeric_context(right),
        ResolvedExprKind::Block(block) => block_requires_numeric_context(block),
        ResolvedExprKind::If {
            condition,
            then_branch,
            else_branch: Some(else_branch),
        } => {
            guaranteed_to_continue(condition)
                && block_requires_numeric_context(then_branch)
                && branch_requires_numeric_context(else_branch)
        }
        _ => false,
    }
}

fn branch_requires_numeric_context(expression: &ResolvedExpr) -> bool {
    match &expression.kind {
        ResolvedExprKind::Block(block) => block_requires_numeric_context(block),
        ResolvedExprKind::Group(inner) => branch_requires_numeric_context(inner),
        _ => requires_numeric_context(expression),
    }
}

fn block_requires_numeric_context(block: &ResolvedBlock) -> bool {
    block.statements.is_empty() && block.tail.as_deref().is_some_and(requires_numeric_context)
}

fn guaranteed_to_continue(expression: &ResolvedExpr) -> bool {
    match &expression.kind {
        ResolvedExprKind::Name(_) | ResolvedExprKind::Number { .. } | ResolvedExprKind::Bool(_) => {
            true
        }
        ResolvedExprKind::Group(inner) | ResolvedExprKind::Unary { operand: inner, .. } => {
            guaranteed_to_continue(inner)
        }
        ResolvedExprKind::Binary { left, right, .. } => {
            guaranteed_to_continue(left) && guaranteed_to_continue(right)
        }
        ResolvedExprKind::Assign { target, value, .. } => {
            guaranteed_to_continue(target) && guaranteed_to_continue(value)
        }
        ResolvedExprKind::Call { callee, arguments } => {
            guaranteed_to_continue(callee) && arguments.iter().all(guaranteed_to_continue)
        }
        ResolvedExprKind::Block(block) => {
            block.statements.is_empty() && block.tail.as_deref().is_none_or(guaranteed_to_continue)
        }
        ResolvedExprKind::If {
            condition,
            then_branch,
            else_branch,
        } => {
            guaranteed_to_continue(condition)
                && then_branch.statements.is_empty()
                && then_branch
                    .tail
                    .as_deref()
                    .is_none_or(guaranteed_to_continue)
                && else_branch.as_deref().is_none_or(guaranteed_to_continue)
        }
    }
}

fn grammar_delimited_unit(expression: &ResolvedExpr) -> bool {
    matches!(
        expression.kind,
        ResolvedExprKind::If { .. } | ResolvedExprKind::Block(_)
    )
}

fn assignable(actual: Type, expected: Type) -> bool {
    actual == expected || actual == Type::Never
}

fn same_non_never(left: Type, right: Type) -> bool {
    left == right && left != Type::Never
}

fn join_types(left: Type, right: Type) -> Option<Type> {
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

fn is_true(expression: &hir::Expr) -> bool {
    constant_bool(expression) == Some(true)
}

fn constant_bool(expression: &hir::Expr) -> Option<bool> {
    match &expression.kind {
        hir::ExprKind::Bool(value) => Some(*value),
        hir::ExprKind::Unary {
            op: UnaryOp::Not,
            operand,
        } => constant_bool(operand).map(|value| !value),
        hir::ExprKind::Binary {
            op: BinaryOp::LogicalAnd,
            left,
            right,
        } => match constant_bool(left) {
            Some(false) => Some(false),
            Some(true) => constant_bool(right),
            None => None,
        },
        hir::ExprKind::Binary {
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

const fn binary_symbol(op: BinaryOp) -> &'static str {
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

const fn assign_symbol(op: AssignOp) -> &'static str {
    match op {
        AssignOp::Assign => "=",
        AssignOp::Add => "+=",
        AssignOp::Subtract => "-=",
        AssignOp::Multiply => "*=",
        AssignOp::Divide => "/=",
    }
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ConstInteger {
    negative: bool,
    magnitude: u128,
}

impl ConstInteger {
    const fn new(negative: bool, magnitude: u128) -> Self {
        Self {
            negative: negative && magnitude != 0,
            magnitude,
        }
    }

    const fn is_zero(self) -> bool {
        self.magnitude == 0
    }
}

enum ConstEvaluation {
    Value(ConstInteger),
    Trap(&'static str),
    NotConstant,
}

fn evaluate_integer(expression: &hir::Expr) -> ConstEvaluation {
    if !expression.ty.is_integer() {
        return ConstEvaluation::NotConstant;
    }
    match &expression.kind {
        hir::ExprKind::Integer {
            magnitude,
            negative,
        } => ConstEvaluation::Value(ConstInteger::new(*negative, *magnitude)),
        hir::ExprKind::Unary {
            op: UnaryOp::Negate,
            operand,
        } => match evaluate_integer(operand) {
            ConstEvaluation::Value(value) => {
                let result = ConstInteger::new(!value.negative, value.magnitude);
                if integer_fits(expression.ty, result.magnitude, result.negative) {
                    ConstEvaluation::Value(result)
                } else {
                    ConstEvaluation::Trap("integer negation overflows")
                }
            }
            ConstEvaluation::Trap(_) | ConstEvaluation::NotConstant => ConstEvaluation::NotConstant,
        },
        hir::ExprKind::Binary { op, left, right } => {
            let left = match evaluate_integer(left) {
                ConstEvaluation::Value(value) => value,
                ConstEvaluation::Trap(_) | ConstEvaluation::NotConstant => {
                    return ConstEvaluation::NotConstant;
                }
            };
            let right = match evaluate_integer(right) {
                ConstEvaluation::Value(value) => value,
                ConstEvaluation::Trap(_) | ConstEvaluation::NotConstant => {
                    return ConstEvaluation::NotConstant;
                }
            };
            evaluate_integer_binary(expression.ty, *op, left, right)
        }
        _ => ConstEvaluation::NotConstant,
    }
}

fn evaluate_integer_binary(
    ty: Type,
    op: BinaryOp,
    left: ConstInteger,
    right: ConstInteger,
) -> ConstEvaluation {
    if !matches!(
        op,
        BinaryOp::Add
            | BinaryOp::Subtract
            | BinaryOp::Multiply
            | BinaryOp::Divide
            | BinaryOp::Remainder
    ) {
        return ConstEvaluation::NotConstant;
    }
    if matches!(op, BinaryOp::Divide | BinaryOp::Remainder) && right.is_zero() {
        return ConstEvaluation::Trap("integer division by zero");
    }
    if ty.is_signed_integer()
        && matches!(op, BinaryOp::Divide | BinaryOp::Remainder)
        && left.negative
        && ty.signed_min_magnitude() == Some(left.magnitude)
        && right == ConstInteger::new(true, 1)
    {
        return ConstEvaluation::Trap("integer division overflows");
    }

    let result = if ty.is_signed_integer() {
        let Some(left) = to_i128(left) else {
            return ConstEvaluation::Trap("integer operand is outside its type");
        };
        let Some(right) = to_i128(right) else {
            return ConstEvaluation::Trap("integer operand is outside its type");
        };
        let value = match op {
            BinaryOp::Add => left.checked_add(right),
            BinaryOp::Subtract => left.checked_sub(right),
            BinaryOp::Multiply => left.checked_mul(right),
            BinaryOp::Divide => left.checked_div(right),
            BinaryOp::Remainder => left.checked_rem(right),
            _ => unreachable!(),
        };
        let Some(value) = value else {
            return ConstEvaluation::Trap(arithmetic_trap_reason(op));
        };
        let negative = value.is_negative();
        let magnitude = value.unsigned_abs();
        ConstInteger::new(negative, magnitude)
    } else {
        if left.negative || right.negative {
            return ConstEvaluation::Trap("unsigned integer expression is negative");
        }
        let value = match op {
            BinaryOp::Add => left.magnitude.checked_add(right.magnitude),
            BinaryOp::Subtract => left.magnitude.checked_sub(right.magnitude),
            BinaryOp::Multiply => left.magnitude.checked_mul(right.magnitude),
            BinaryOp::Divide => left.magnitude.checked_div(right.magnitude),
            BinaryOp::Remainder => left.magnitude.checked_rem(right.magnitude),
            _ => unreachable!(),
        };
        let Some(value) = value else {
            return ConstEvaluation::Trap(arithmetic_trap_reason(op));
        };
        ConstInteger::new(false, value)
    };
    if integer_fits(ty, result.magnitude, result.negative) {
        ConstEvaluation::Value(result)
    } else {
        ConstEvaluation::Trap(arithmetic_trap_reason(op))
    }
}

fn to_i128(value: ConstInteger) -> Option<i128> {
    if value.negative {
        if value.magnitude == (1_u128 << 127) {
            Some(i128::MIN)
        } else {
            i128::try_from(value.magnitude).ok().map(|value| -value)
        }
    } else {
        i128::try_from(value.magnitude).ok()
    }
}

const fn arithmetic_trap_reason(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "integer addition overflows",
        BinaryOp::Subtract => "integer subtraction overflows",
        BinaryOp::Multiply => "integer multiplication overflows",
        BinaryOp::Divide | BinaryOp::Remainder => "integer division overflows",
        _ => "integer arithmetic traps",
    }
}

#[cfg(test)]
mod tests;
