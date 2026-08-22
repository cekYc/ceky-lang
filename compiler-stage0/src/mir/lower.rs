use crate::ast::{AssignOp as HirAssignOp, BinaryOp as HirBinaryOp, UnaryOp as HirUnaryOp};
use crate::hir;
use crate::resolve::{LocalId, LocalKind as ResolvedLocalKind};
use crate::source::Span;
use crate::types::Type;

use super::{
    BasicBlock, BinaryOp, BlockId, Comparison, Constant, Function, Local, LocalKind, MirLocalId,
    Operand, OperandKind, Program, Rvalue, RvalueKind, Statement, StatementKind, Terminator,
    TerminatorKind, UnaryOp,
};

/// Lowers validated typed HIR into typed three-address control-flow MIR.
///
/// Callers must not lower recovery HIR accompanied by type diagnostics.
#[must_use]
pub fn lower(program: &hir::Program) -> Program {
    debug_assert!(
        hir::validate(program).is_ok(),
        "MIR lowering requires valid typed HIR"
    );

    let lowered = Program {
        span: program.span,
        functions: program
            .functions
            .iter()
            .map(|function| FunctionBuilder::new(program, function).lower())
            .collect(),
        entry: program
            .entry
            .unwrap_or_else(|| unreachable!("validated HIR always has an entry point")),
    };

    debug_assert!(
        super::validate(&lowered).is_ok(),
        "MIR lowering produced invalid MIR"
    );
    lowered
}

#[derive(Debug)]
enum Flow {
    Value(Operand),
    Unit,
    Diverged,
}

struct FunctionBuilder<'hir> {
    program: &'hir hir::Program,
    function: &'hir hir::Function,
    locals: Vec<Local>,
    source_locals: Vec<Option<MirLocalId>>,
    blocks: Vec<BasicBlock>,
    terminated: Vec<bool>,
    current: Option<BlockId>,
    entry: BlockId,
}

impl<'hir> FunctionBuilder<'hir> {
    fn new(program: &'hir hir::Program, function: &'hir hir::Function) -> Self {
        let mut locals = Vec::new();
        let mut source_locals = vec![None; program.locals.len()];
        for local in program
            .locals
            .iter()
            .filter(|local| local.owner == function.id)
        {
            let id = local_id(locals.len());
            source_locals[local.id.index()] = Some(id);
            locals.push(Local {
                id,
                source: Some(local.id),
                name: Some(local.name.clone()),
                span: local.span,
                ty: local.ty,
                kind: match local.kind {
                    ResolvedLocalKind::Parameter => LocalKind::Parameter,
                    ResolvedLocalKind::Let => LocalKind::User,
                },
                mutable: local.mutable,
            });
        }

        let entry = BlockId::from_raw(0);
        Self {
            program,
            function,
            locals,
            source_locals,
            blocks: vec![placeholder_block(entry, function.body.span)],
            terminated: vec![false],
            current: Some(entry),
            entry,
        }
    }

    fn lower(mut self) -> Function {
        let body = self.lower_block(&self.function.body);
        match body {
            Flow::Value(value) => {
                self.terminate(self.function.body.span, TerminatorKind::Return(Some(value)));
            }
            Flow::Unit => {
                self.terminate(self.function.body.span, TerminatorKind::Return(None));
            }
            Flow::Diverged => {}
        }

        debug_assert!(self.current.is_none(), "function has an open exit block");
        let parameters = self
            .function
            .parameters
            .iter()
            .map(|parameter| self.source_local(parameter.id))
            .collect();
        Function {
            id: self.function.id,
            span: self.function.span,
            name: self.function.name.clone(),
            name_span: self.function.name_span,
            parameters,
            return_type: self.function.return_type,
            locals: self.locals,
            blocks: self.blocks,
            entry: self.entry,
        }
    }

    fn lower_block(&mut self, block: &hir::Block) -> Flow {
        for statement in &block.statements {
            if self.current.is_none() {
                return Flow::Diverged;
            }
            if matches!(self.lower_statement(statement), Flow::Diverged) {
                return Flow::Diverged;
            }
        }

        if self.current.is_none() {
            return Flow::Diverged;
        }
        block
            .tail
            .as_deref()
            .map_or(Flow::Unit, |tail| self.lower_expression(tail))
    }

    fn lower_statement(&mut self, statement: &hir::Stmt) -> Flow {
        match &statement.kind {
            hir::StmtKind::Let { local, initializer } => {
                let value = match self.lower_expression(initializer) {
                    Flow::Value(value) => value,
                    Flow::Diverged => return Flow::Diverged,
                    Flow::Unit => unreachable!("validated binding initializer stores a value"),
                };
                self.assign_use(self.source_local(*local), value, statement.span);
                Flow::Unit
            }
            hir::StmtKind::Return(value) => {
                let value = match value {
                    Some(value) => match self.lower_expression(value) {
                        Flow::Value(value) => Some(value),
                        Flow::Diverged => return Flow::Diverged,
                        Flow::Unit => unreachable!("validated return expression stores a value"),
                    },
                    None => None,
                };
                self.terminate(statement.span, TerminatorKind::Return(value));
                Flow::Diverged
            }
            hir::StmtKind::While { condition, body } => {
                self.lower_while(statement.span, condition, body)
            }
            hir::StmtKind::Expr(expression) => self.lower_expression(expression),
        }
    }

    fn lower_expression(&mut self, expression: &hir::Expr) -> Flow {
        match &expression.kind {
            hir::ExprKind::Local(source) => Flow::Value(Operand {
                span: expression.span,
                ty: expression.ty,
                kind: OperandKind::Copy(self.source_local(*source)),
            }),
            hir::ExprKind::Integer {
                magnitude,
                negative,
            } => Flow::Value(Operand {
                span: expression.span,
                ty: expression.ty,
                kind: OperandKind::Constant(Constant::Integer {
                    magnitude: *magnitude,
                    negative: *negative,
                }),
            }),
            hir::ExprKind::Float { bits } => Flow::Value(Operand {
                span: expression.span,
                ty: expression.ty,
                kind: OperandKind::Constant(Constant::Float { bits: *bits }),
            }),
            hir::ExprKind::Bool(value) => Flow::Value(Operand {
                span: expression.span,
                ty: Type::Bool,
                kind: OperandKind::Constant(Constant::Bool(*value)),
            }),
            hir::ExprKind::Unary { op, operand } => self.lower_unary(expression, *op, operand),
            hir::ExprKind::Binary { op, left, right } => {
                if matches!(op, HirBinaryOp::LogicalAnd | HirBinaryOp::LogicalOr) {
                    self.lower_logical(expression, *op, left, right)
                } else {
                    self.lower_binary(expression, *op, left, right)
                }
            }
            hir::ExprKind::Assign { op, target, value } => {
                self.lower_assignment(expression, *op, *target, value)
            }
            hir::ExprKind::Call {
                function,
                arguments,
            } => self.lower_call(expression, *function, arguments),
            hir::ExprKind::Block(block) => self.lower_block(block),
            hir::ExprKind::If {
                condition,
                then_branch,
                else_branch,
            } => self.lower_if(expression, condition, then_branch, else_branch.as_deref()),
        }
    }

    fn lower_unary(&mut self, expression: &hir::Expr, op: HirUnaryOp, operand: &hir::Expr) -> Flow {
        let operand = match self.lower_expression(operand) {
            Flow::Value(value) => value,
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated unary operand stores a value"),
        };
        let op = match op {
            HirUnaryOp::Negate if expression.ty.is_integer() => UnaryOp::CheckedNegate,
            HirUnaryOp::Negate => UnaryOp::FloatNegate,
            HirUnaryOp::Not => UnaryOp::BoolNot,
        };
        Flow::Value(self.compute(Rvalue {
            span: expression.span,
            ty: expression.ty,
            kind: RvalueKind::Unary { op, operand },
        }))
    }

    fn lower_binary(
        &mut self,
        expression: &hir::Expr,
        op: HirBinaryOp,
        left: &hir::Expr,
        right: &hir::Expr,
    ) -> Flow {
        let left = match self.lower_expression(left) {
            Flow::Value(value) => self.freeze(value),
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated binary operand stores a value"),
        };
        let right = match self.lower_expression(right) {
            Flow::Value(value) => value,
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated binary operand stores a value"),
        };
        let semantic_op = semantic_binary(op, left.ty);
        Flow::Value(self.compute(Rvalue {
            span: expression.span,
            ty: expression.ty,
            kind: RvalueKind::Binary {
                op: semantic_op,
                left,
                right,
            },
        }))
    }

    fn lower_logical(
        &mut self,
        expression: &hir::Expr,
        op: HirBinaryOp,
        left: &hir::Expr,
        right: &hir::Expr,
    ) -> Flow {
        let known_left = constant_bool(left);
        let left = match self.lower_expression(left) {
            Flow::Value(value) => self.freeze(value),
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated logical operand stores a value"),
        };

        // Preserve semantic reachability for statically known short-circuit conditions.
        // In particular, a statically selected diverging RHS makes the whole
        // expression diverge and must not gain a fictitious join edge.
        if let Some(left_value) = known_left {
            let evaluates_right = match op {
                HirBinaryOp::LogicalAnd => left_value,
                HirBinaryOp::LogicalOr => !left_value,
                _ => unreachable!("logical lowering received an arithmetic operator"),
            };
            if evaluates_right {
                return self.lower_expression(right);
            }
            return Flow::Value(Operand {
                span: expression.span,
                ty: Type::Bool,
                kind: OperandKind::Constant(Constant::Bool(left_value)),
            });
        }

        let result = self.new_temporary(Type::Bool, expression.span);
        let rhs_block = self.new_block(right.span);
        let short_block = self.new_block(expression.span);
        let join_block = self.new_block(expression.span);
        let (if_true, if_false, short_value) = match op {
            HirBinaryOp::LogicalAnd => (rhs_block, short_block, false),
            HirBinaryOp::LogicalOr => (short_block, rhs_block, true),
            _ => unreachable!("logical lowering received an arithmetic operator"),
        };
        self.terminate(
            left.span,
            TerminatorKind::SwitchBool {
                condition: left,
                if_true,
                if_false,
            },
        );

        self.switch_to(short_block);
        self.assign_use(
            result,
            Operand {
                span: expression.span,
                ty: Type::Bool,
                kind: OperandKind::Constant(Constant::Bool(short_value)),
            },
            expression.span,
        );
        self.terminate(expression.span, TerminatorKind::Goto(join_block));

        self.switch_to(rhs_block);
        match self.lower_expression(right) {
            Flow::Value(value) => {
                self.assign_use(result, value, right.span);
                self.terminate(right.span, TerminatorKind::Goto(join_block));
            }
            Flow::Diverged => {}
            Flow::Unit => unreachable!("validated logical operand stores a value"),
        }

        self.switch_to(join_block);
        Flow::Value(Operand {
            span: expression.span,
            ty: Type::Bool,
            kind: OperandKind::Copy(result),
        })
    }

    fn lower_assignment(
        &mut self,
        expression: &hir::Expr,
        op: HirAssignOp,
        target: LocalId,
        value: &hir::Expr,
    ) -> Flow {
        let target = self.source_local(target);
        if op == HirAssignOp::Assign {
            let value = match self.lower_expression(value) {
                Flow::Value(value) => value,
                Flow::Diverged => return Flow::Diverged,
                Flow::Unit => unreachable!("validated assignment value stores a value"),
            };
            self.assign_use(target, value, expression.span);
            return Flow::Unit;
        }

        // Capture the target before evaluating the RHS. This is observable
        // when the RHS mutates the same local through a nested block or call.
        let target_type = self.locals[target.index()].ty;
        let old_value = self.freeze(Operand {
            span: expression.span,
            ty: target_type,
            kind: OperandKind::Copy(target),
        });
        let value = match self.lower_expression(value) {
            Flow::Value(value) => value,
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated assignment value stores a value"),
        };
        let semantic_op = match op {
            HirAssignOp::Add => semantic_binary(HirBinaryOp::Add, value.ty),
            HirAssignOp::Subtract => semantic_binary(HirBinaryOp::Subtract, value.ty),
            HirAssignOp::Multiply => semantic_binary(HirBinaryOp::Multiply, value.ty),
            HirAssignOp::Divide => semantic_binary(HirBinaryOp::Divide, value.ty),
            HirAssignOp::Assign => unreachable!(),
        };
        let result = self.compute(Rvalue {
            span: expression.span,
            ty: value.ty,
            kind: RvalueKind::Binary {
                op: semantic_op,
                left: old_value,
                right: value,
            },
        });
        self.assign_use(target, result, expression.span);
        Flow::Unit
    }

    fn lower_call(
        &mut self,
        expression: &hir::Expr,
        function: crate::resolve::FunctionId,
        arguments: &[hir::Expr],
    ) -> Flow {
        let mut lowered_arguments = Vec::with_capacity(arguments.len());
        for argument in arguments {
            let value = match self.lower_expression(argument) {
                Flow::Value(value) => value,
                Flow::Diverged => return Flow::Diverged,
                Flow::Unit => unreachable!("validated call argument stores a value"),
            };
            // Each argument's value is frozen before evaluating the next one.
            lowered_arguments.push(self.freeze(value));
        }

        let return_type = self
            .program
            .function(function)
            .unwrap_or_else(|| unreachable!("validated call target exists"))
            .return_type;
        let destination = return_type
            .is_user_primitive()
            .then(|| self.new_temporary(return_type, expression.span));
        self.push_statement(Statement {
            span: expression.span,
            kind: StatementKind::Call {
                destination,
                function,
                arguments: lowered_arguments,
            },
        });
        destination.map_or(Flow::Unit, |destination| {
            Flow::Value(Operand {
                span: expression.span,
                ty: return_type,
                kind: OperandKind::Copy(destination),
            })
        })
    }

    fn lower_if(
        &mut self,
        expression: &hir::Expr,
        condition: &hir::Expr,
        then_branch: &hir::Block,
        else_branch: Option<&hir::Expr>,
    ) -> Flow {
        let known_condition = constant_bool(condition);
        let condition = match self.lower_expression(condition) {
            Flow::Value(value) => value,
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated if condition stores a value"),
        };
        if let Some(selected_then) = known_condition {
            let selected_span = if selected_then {
                then_branch.span
            } else {
                else_branch.map_or(expression.span, |branch| branch.span)
            };
            let selected_block = self.new_block(selected_span);
            self.terminate(condition.span, TerminatorKind::Goto(selected_block));
            self.switch_to(selected_block);
            return if selected_then {
                self.lower_block(then_branch)
            } else {
                else_branch.map_or(Flow::Unit, |branch| self.lower_expression(branch))
            };
        }
        let result = expression
            .ty
            .is_user_primitive()
            .then(|| self.new_temporary(expression.ty, expression.span));
        let then_block = self.new_block(then_branch.span);
        let else_block = self.new_block(else_branch.map_or(expression.span, |branch| branch.span));
        let join_block = self.new_block(expression.span);
        self.terminate(
            condition.span,
            TerminatorKind::SwitchBool {
                condition,
                if_true: then_block,
                if_false: else_block,
            },
        );

        self.switch_to(then_block);
        let then_flow = self.lower_block(then_branch);
        let then_continues = self.finish_if_branch(then_flow, result, join_block, then_branch.span);

        self.switch_to(else_block);
        let else_flow = else_branch.map_or(Flow::Unit, |branch| self.lower_expression(branch));
        let else_continues = self.finish_if_branch(
            else_flow,
            result,
            join_block,
            else_branch.map_or(expression.span, |branch| branch.span),
        );

        if then_continues || else_continues {
            self.switch_to(join_block);
            result.map_or(Flow::Unit, |result| {
                Flow::Value(Operand {
                    span: expression.span,
                    ty: expression.ty,
                    kind: OperandKind::Copy(result),
                })
            })
        } else {
            Flow::Diverged
        }
    }

    fn finish_if_branch(
        &mut self,
        flow: Flow,
        result: Option<MirLocalId>,
        join: BlockId,
        span: Span,
    ) -> bool {
        match flow {
            Flow::Value(value) => {
                self.assign_use(
                    result.unwrap_or_else(|| {
                        unreachable!("value-producing branch has a result slot")
                    }),
                    value,
                    span,
                );
                self.terminate(span, TerminatorKind::Goto(join));
                true
            }
            Flow::Unit => {
                debug_assert!(result.is_none());
                self.terminate(span, TerminatorKind::Goto(join));
                true
            }
            Flow::Diverged => false,
        }
    }

    fn lower_while(&mut self, span: Span, condition: &hir::Expr, body: &hir::Block) -> Flow {
        let statically_infinite = constant_bool(condition) == Some(true);
        let condition_block = self.new_block(condition.span);
        self.terminate(span, TerminatorKind::Goto(condition_block));
        self.switch_to(condition_block);

        let condition = match self.lower_expression(condition) {
            Flow::Value(value) => value,
            Flow::Diverged => return Flow::Diverged,
            Flow::Unit => unreachable!("validated while condition stores a value"),
        };
        let body_block = self.new_block(body.span);
        let exit_block = (!statically_infinite).then(|| self.new_block(span));
        if let Some(exit_block) = exit_block {
            self.terminate(
                condition.span,
                TerminatorKind::SwitchBool {
                    condition,
                    if_true: body_block,
                    if_false: exit_block,
                },
            );
        } else {
            self.terminate(condition.span, TerminatorKind::Goto(body_block));
        }

        self.switch_to(body_block);
        if !matches!(self.lower_block(body), Flow::Diverged) {
            self.terminate(body.span, TerminatorKind::Goto(condition_block));
        }

        if let Some(exit_block) = exit_block {
            self.switch_to(exit_block);
            Flow::Unit
        } else {
            Flow::Diverged
        }
    }

    fn freeze(&mut self, operand: Operand) -> Operand {
        if matches!(operand.kind, OperandKind::Constant(_)) {
            return operand;
        }
        self.compute(Rvalue {
            span: operand.span,
            ty: operand.ty,
            kind: RvalueKind::Use(operand),
        })
    }

    fn compute(&mut self, value: Rvalue) -> Operand {
        let span = value.span;
        let ty = value.ty;
        let target = self.new_temporary(ty, span);
        self.push_statement(Statement {
            span,
            kind: StatementKind::Assign { target, value },
        });
        Operand {
            span,
            ty,
            kind: OperandKind::Copy(target),
        }
    }

    fn assign_use(&mut self, target: MirLocalId, value: Operand, span: Span) {
        let ty = value.ty;
        self.push_statement(Statement {
            span,
            kind: StatementKind::Assign {
                target,
                value: Rvalue {
                    span,
                    ty,
                    kind: RvalueKind::Use(value),
                },
            },
        });
    }

    fn new_temporary(&mut self, ty: Type, span: Span) -> MirLocalId {
        debug_assert!(ty.is_user_primitive());
        let id = local_id(self.locals.len());
        self.locals.push(Local {
            id,
            source: None,
            name: None,
            span,
            ty,
            kind: LocalKind::Temporary,
            mutable: true,
        });
        id
    }

    fn new_block(&mut self, span: Span) -> BlockId {
        let id = block_id(self.blocks.len());
        self.blocks.push(placeholder_block(id, span));
        self.terminated.push(false);
        id
    }

    fn push_statement(&mut self, statement: Statement) {
        let block = self
            .current
            .unwrap_or_else(|| unreachable!("cannot emit a statement after divergence"));
        self.blocks[block.index()].statements.push(statement);
    }

    fn terminate(&mut self, span: Span, kind: TerminatorKind) {
        let block = self
            .current
            .take()
            .unwrap_or_else(|| unreachable!("cannot terminate an absent current block"));
        debug_assert!(!self.terminated[block.index()]);
        self.blocks[block.index()].terminator = Terminator { span, kind };
        self.terminated[block.index()] = true;
    }

    fn switch_to(&mut self, block: BlockId) {
        debug_assert!(self.current.is_none());
        debug_assert!(!self.terminated[block.index()]);
        self.current = Some(block);
    }

    fn source_local(&self, source: LocalId) -> MirLocalId {
        self.source_locals[source.index()]
            .unwrap_or_else(|| unreachable!("validated HIR local belongs to this function"))
    }
}

fn constant_bool(expression: &hir::Expr) -> Option<bool> {
    match &expression.kind {
        hir::ExprKind::Bool(value) => Some(*value),
        hir::ExprKind::Unary {
            op: crate::ast::UnaryOp::Not,
            operand,
        } => constant_bool(operand).map(|value| !value),
        hir::ExprKind::Binary {
            op: crate::ast::BinaryOp::LogicalAnd,
            left,
            right,
        } => match constant_bool(left) {
            Some(false) => Some(false),
            Some(true) => constant_bool(right),
            None => None,
        },
        hir::ExprKind::Binary {
            op: crate::ast::BinaryOp::LogicalOr,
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

fn semantic_binary(op: HirBinaryOp, operand_type: Type) -> BinaryOp {
    match op {
        HirBinaryOp::Add if operand_type.is_integer() => BinaryOp::CheckedAdd,
        HirBinaryOp::Subtract if operand_type.is_integer() => BinaryOp::CheckedSubtract,
        HirBinaryOp::Multiply if operand_type.is_integer() => BinaryOp::CheckedMultiply,
        HirBinaryOp::Divide if operand_type.is_integer() => BinaryOp::CheckedDivide,
        HirBinaryOp::Remainder => BinaryOp::CheckedRemainder,
        HirBinaryOp::Add => BinaryOp::FloatAdd,
        HirBinaryOp::Subtract => BinaryOp::FloatSubtract,
        HirBinaryOp::Multiply => BinaryOp::FloatMultiply,
        HirBinaryOp::Divide => BinaryOp::FloatDivide,
        HirBinaryOp::Equal => BinaryOp::Compare {
            predicate: Comparison::Equal,
            operand_type,
        },
        HirBinaryOp::NotEqual => BinaryOp::Compare {
            predicate: Comparison::NotEqual,
            operand_type,
        },
        HirBinaryOp::Less => BinaryOp::Compare {
            predicate: Comparison::Less,
            operand_type,
        },
        HirBinaryOp::LessEqual => BinaryOp::Compare {
            predicate: Comparison::LessEqual,
            operand_type,
        },
        HirBinaryOp::Greater => BinaryOp::Compare {
            predicate: Comparison::Greater,
            operand_type,
        },
        HirBinaryOp::GreaterEqual => BinaryOp::Compare {
            predicate: Comparison::GreaterEqual,
            operand_type,
        },
        HirBinaryOp::LogicalAnd | HirBinaryOp::LogicalOr => {
            unreachable!("logical operators lower structurally")
        }
    }
}

fn placeholder_block(id: BlockId, span: Span) -> BasicBlock {
    BasicBlock {
        id,
        span,
        statements: Vec::new(),
        terminator: Terminator {
            span,
            kind: TerminatorKind::Unreachable,
        },
    }
}

fn local_id(index: usize) -> MirLocalId {
    MirLocalId::from_raw(
        u32::try_from(index)
            .unwrap_or_else(|_| unreachable!("a MIR function cannot contain u32::MAX locals")),
    )
}

fn block_id(index: usize) -> BlockId {
    BlockId::from_raw(
        u32::try_from(index)
            .unwrap_or_else(|_| unreachable!("a MIR function cannot contain u32::MAX blocks")),
    )
}
