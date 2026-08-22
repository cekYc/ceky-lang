use std::collections::{HashMap, VecDeque};
use std::error::Error;
use std::fmt;

use crate::resolve::{FunctionId, LocalId};
use crate::source::Span;
use crate::types::Type;

use super::{
    BinaryOp, BlockId, Comparison, Constant, Function, LocalKind, MirLocalId, Operand, OperandKind,
    Program, Rvalue, RvalueKind, Statement, StatementKind, Terminator, TerminatorKind, UnaryOp,
};

/// A violated invariant at the typed-MIR boundary.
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

/// Validates MIR identity, typing, CFG, call, return, and initialization
/// invariants. The validator deliberately accepts unreachable placeholder
/// blocks, but an `Unreachable` terminator on a reachable path is invalid.
pub fn validate(program: &Program) -> Result<(), Vec<ValidationError>> {
    let mut validator = Validator {
        program,
        errors: Vec::new(),
        source_owners: HashMap::new(),
        source_ids: Vec::new(),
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
    errors: Vec<ValidationError>,
    source_owners: HashMap<LocalId, (FunctionId, Span)>,
    source_ids: Vec<(LocalId, Span)>,
}

impl Validator<'_> {
    fn validate_program(&mut self) {
        match self.program.function(self.program.entry) {
            Some(function)
                if function.name == "main"
                    && function.parameters.is_empty()
                    && function.return_type == Type::I32 => {}
            Some(function) => self.error(
                function.name_span,
                "entry identity does not name `fn main() -> i32`",
            ),
            None => self.error(self.program.span, "entry identity does not exist"),
        }

        for (index, function) in self.program.functions.iter().enumerate() {
            if function.id.index() != index {
                self.error(function.span, "function table is not dense");
            }
            self.validate_function(function);
        }

        self.source_ids.sort_by_key(|(id, _)| id.as_u32());
        for (index, (id, span)) in self.source_ids.clone().into_iter().enumerate() {
            if id.index() != index {
                self.error(span, "source-local debug identities are not globally dense");
            }
        }
    }

    fn validate_function(&mut self, function: &Function) {
        if function.return_type == Type::Never {
            self.error(function.name_span, "function signature uses `never`");
        }
        if function.blocks.is_empty() {
            self.error(function.span, "function has no basic blocks");
            return;
        }
        if function.block(function.entry).is_none() {
            self.error(function.span, "function entry block does not exist");
        }

        let mut parameter_membership = vec![false; function.locals.len()];
        for parameter in &function.parameters {
            let Some(local) = function.local(*parameter) else {
                self.error(function.span, "parameter refers to a missing MIR local");
                continue;
            };
            if parameter_membership[parameter.index()] {
                self.error(local.span, "parameter local is listed more than once");
            }
            parameter_membership[parameter.index()] = true;
            if local.kind != LocalKind::Parameter {
                self.error(local.span, "parameter list contains a non-parameter local");
            }
            if local.mutable {
                self.error(local.span, "v0.1 parameter local is mutable");
            }
        }

        for (index, local) in function.locals.iter().enumerate() {
            if local.id.index() != index {
                self.error(local.span, "MIR local table is not dense");
            }
            if !local.ty.is_user_primitive() {
                self.error(local.span, "MIR local has a unit or never type");
            }
            match local.kind {
                LocalKind::Parameter | LocalKind::User => {
                    let Some(source) = local.source else {
                        self.error(local.span, "source local is missing debug identity");
                        continue;
                    };
                    if local.name.is_none() {
                        self.error(local.span, "source local is missing its debug name");
                    }
                    self.source_ids.push((source, local.span));
                    if let Some((first_owner, first_span)) =
                        self.source_owners.insert(source, (function.id, local.span))
                    {
                        self.error(
                            local.span,
                            format!(
                                "source local %{source} is owned by both functions @{first_owner} and @{} (first at {first_span})",
                                function.id
                            ),
                        );
                    }
                    if local.kind == LocalKind::Parameter
                        && !parameter_membership.get(index).copied().unwrap_or(false)
                    {
                        self.error(local.span, "parameter local is absent from the signature");
                    }
                    if local.kind == LocalKind::User
                        && parameter_membership.get(index).copied().unwrap_or(false)
                    {
                        self.error(local.span, "user local appears in the parameter signature");
                    }
                }
                LocalKind::Temporary => {
                    if local.source.is_some() {
                        self.error(local.span, "temporary claims a source-local identity");
                    }
                }
            }
        }

        for (index, block) in function.blocks.iter().enumerate() {
            if block.id.index() != index {
                self.error(block.span, "basic-block table is not dense");
            }
            for statement in &block.statements {
                self.validate_statement(function, statement);
            }
            self.validate_terminator(function, &block.terminator);
        }

        self.validate_immutable_assignments(function);
        self.validate_control_flow_and_initialization(function);
    }

    fn validate_statement(&mut self, owner: &Function, statement: &Statement) {
        match &statement.kind {
            StatementKind::Assign { target, value } => {
                let target_type = self.local_type(owner, *target, statement.span);
                let value_type = self.validate_rvalue(owner, value);
                if let (Some(target_type), Some(value_type)) = (target_type, value_type)
                    && target_type != value_type
                {
                    self.error(statement.span, "assignment target and rvalue types differ");
                }
            }
            StatementKind::Call {
                destination,
                function,
                arguments,
            } => {
                for argument in arguments {
                    self.validate_operand(owner, argument);
                }

                let signature = self.program.function(*function).map(|callee| {
                    let parameters = callee
                        .parameters
                        .iter()
                        .filter_map(|parameter| callee.local(*parameter).map(|local| local.ty))
                        .collect::<Vec<_>>();
                    (parameters, callee.return_type)
                });
                let Some((parameters, return_type)) = signature else {
                    self.error(statement.span, "call target function does not exist");
                    return;
                };
                if arguments.len() != parameters.len() {
                    self.error(
                        statement.span,
                        "call argument count does not match signature",
                    );
                }
                for (argument, expected) in arguments.iter().zip(parameters) {
                    if argument.ty != expected {
                        self.error(argument.span, "call argument type does not match signature");
                    }
                }

                match (return_type, destination) {
                    (Type::Unit, None) => {}
                    (Type::Unit, Some(_)) => self.error(
                        statement.span,
                        "unit-returning call has a destination local",
                    ),
                    (return_type, Some(destination)) if return_type.is_user_primitive() => {
                        if let Some(destination_type) =
                            self.local_type(owner, *destination, statement.span)
                            && destination_type != return_type
                        {
                            self.error(
                                statement.span,
                                "call destination type does not match return type",
                            );
                        }
                        if let Some(local) = owner.local(*destination)
                            && local.kind != LocalKind::Temporary
                        {
                            self.error(
                                statement.span,
                                "call destination must be a compiler temporary",
                            );
                        }
                    }
                    (_, None) => self.error(
                        statement.span,
                        "value-returning call has no destination local",
                    ),
                    (Type::Never, Some(_)) => {
                        self.error(
                            statement.span,
                            "call target has an invalid never return type",
                        );
                    }
                    (_, Some(_)) => self.error(
                        statement.span,
                        "call target has an invalid compiler-internal return type",
                    ),
                }
            }
        }
    }

    fn validate_rvalue(&mut self, owner: &Function, value: &Rvalue) -> Option<Type> {
        if !value.ty.is_user_primitive() {
            self.error(value.span, "rvalue has a unit or never type");
        }
        match &value.kind {
            RvalueKind::Use(operand) => {
                let operand_type = self.validate_operand(owner, operand);
                if operand_type.is_some_and(|ty| ty != value.ty) {
                    self.error(value.span, "use rvalue records the wrong type");
                }
            }
            RvalueKind::Unary { op, operand } => {
                let operand_type = self.validate_operand(owner, operand);
                let valid = match op {
                    UnaryOp::CheckedNegate => {
                        value.ty.is_signed_integer() && operand_type == Some(value.ty)
                    }
                    UnaryOp::FloatNegate => value.ty.is_float() && operand_type == Some(value.ty),
                    UnaryOp::BoolNot => value.ty == Type::Bool && operand_type == Some(Type::Bool),
                };
                if !valid {
                    self.error(value.span, "illegal typed unary rvalue");
                }
            }
            RvalueKind::Binary { op, left, right } => {
                let left_type = self.validate_operand(owner, left);
                let right_type = self.validate_operand(owner, right);
                let operands_match = left_type == Some(value.ty) && right_type == Some(value.ty);
                let valid = match op {
                    BinaryOp::CheckedAdd
                    | BinaryOp::CheckedSubtract
                    | BinaryOp::CheckedMultiply
                    | BinaryOp::CheckedDivide
                    | BinaryOp::CheckedRemainder => value.ty.is_integer() && operands_match,
                    BinaryOp::FloatAdd
                    | BinaryOp::FloatSubtract
                    | BinaryOp::FloatMultiply
                    | BinaryOp::FloatDivide => value.ty.is_float() && operands_match,
                    BinaryOp::Compare {
                        predicate,
                        operand_type,
                    } => {
                        let comparable = match predicate {
                            Comparison::Equal | Comparison::NotEqual => {
                                operand_type.is_numeric() || *operand_type == Type::Bool
                            }
                            Comparison::Less
                            | Comparison::LessEqual
                            | Comparison::Greater
                            | Comparison::GreaterEqual => operand_type.is_numeric(),
                        };
                        value.ty == Type::Bool
                            && comparable
                            && left_type == Some(*operand_type)
                            && right_type == Some(*operand_type)
                    }
                };
                if !valid {
                    self.error(value.span, "illegal typed binary rvalue");
                }
            }
        }
        Some(value.ty)
    }

    fn validate_operand(&mut self, owner: &Function, operand: &Operand) -> Option<Type> {
        if !operand.ty.is_user_primitive() {
            self.error(operand.span, "operand has a unit or never type");
        }
        match operand.kind {
            OperandKind::Copy(local) => {
                let local_type = self.local_type(owner, local, operand.span);
                if local_type.is_some_and(|ty| ty != operand.ty) {
                    self.error(operand.span, "copy operand records the wrong local type");
                }
            }
            OperandKind::Constant(constant) => match constant {
                Constant::Integer {
                    magnitude,
                    negative,
                } => {
                    if !operand.ty.is_integer() || !integer_fits(operand.ty, magnitude, negative) {
                        self.error(
                            operand.span,
                            "integer constant does not fit its operand type",
                        );
                    }
                }
                Constant::Float { bits } => {
                    if !operand.ty.is_float()
                        || (operand.ty == Type::F32 && bits > u64::from(u32::MAX))
                    {
                        self.error(operand.span, "float constant has the wrong operand type");
                    }
                }
                Constant::Bool(_) => {
                    if operand.ty != Type::Bool {
                        self.error(operand.span, "boolean constant is not typed bool");
                    }
                }
            },
        }
        Some(operand.ty)
    }

    fn validate_terminator(&mut self, owner: &Function, terminator: &Terminator) {
        match &terminator.kind {
            TerminatorKind::Goto(target) => {
                self.block_exists(owner, *target, terminator.span);
            }
            TerminatorKind::SwitchBool {
                condition,
                if_true,
                if_false,
            } => {
                self.validate_operand(owner, condition);
                if condition.ty != Type::Bool {
                    self.error(terminator.span, "switch condition is not boolean");
                }
                self.block_exists(owner, *if_true, terminator.span);
                self.block_exists(owner, *if_false, terminator.span);
            }
            TerminatorKind::Return(value) => match (owner.return_type, value) {
                (Type::Unit, None) => {}
                (Type::Unit, Some(value)) => {
                    self.validate_operand(owner, value);
                    self.error(terminator.span, "unit function returns a value");
                }
                (expected, Some(value)) => {
                    self.validate_operand(owner, value);
                    if value.ty != expected {
                        self.error(
                            terminator.span,
                            "return operand type does not match function",
                        );
                    }
                }
                (_, None) => self.error(terminator.span, "value function has a bare return"),
            },
            TerminatorKind::Unreachable => {}
        }
    }

    fn validate_immutable_assignments(&mut self, function: &Function) {
        let mut assignments = vec![0_u32; function.locals.len()];
        for block in &function.blocks {
            for statement in &block.statements {
                match statement.kind {
                    StatementKind::Assign { target, .. } => {
                        let Some(local) = function.local(target) else {
                            continue;
                        };
                        assignments[target.index()] = assignments[target.index()].saturating_add(1);
                        if local.kind == LocalKind::Parameter {
                            self.error(statement.span, "MIR assigns to an immutable parameter");
                        } else if local.kind == LocalKind::User
                            && !local.mutable
                            && assignments[target.index()] > 1
                        {
                            self.error(
                                statement.span,
                                "MIR assigns an immutable source binding more than once",
                            );
                        }
                    }
                    StatementKind::Call {
                        destination: Some(destination),
                        ..
                    } => {
                        if let Some(local) = function.local(destination)
                            && local.kind != LocalKind::Temporary
                        {
                            self.error(
                                statement.span,
                                "call writes directly into a source binding",
                            );
                        }
                    }
                    StatementKind::Call {
                        destination: None, ..
                    } => {}
                }
            }
        }
    }

    fn validate_control_flow_and_initialization(&mut self, function: &Function) {
        let block_count = function.blocks.len();
        let local_count = function.locals.len();
        if function.entry.index() >= block_count {
            return;
        }

        let mut reachable = vec![false; block_count];
        let mut queue = VecDeque::from([function.entry]);
        while let Some(block) = queue.pop_front() {
            if block.index() >= block_count || reachable[block.index()] {
                continue;
            }
            reachable[block.index()] = true;
            for successor in successors(&function.blocks[block.index()].terminator.kind) {
                if successor.index() < block_count {
                    queue.push_back(successor);
                }
            }
        }

        for (index, block) in function.blocks.iter().enumerate() {
            if !reachable[index] {
                continue;
            }
            if matches!(block.terminator.kind, TerminatorKind::Unreachable) {
                self.error(
                    block.terminator.span,
                    "reachable basic block ends in `unreachable`",
                );
            }
        }

        let mut predecessors = vec![Vec::new(); block_count];
        for (index, block) in function.blocks.iter().enumerate() {
            if !reachable[index] {
                continue;
            }
            for successor in successors(&block.terminator.kind) {
                if successor.index() < block_count && reachable[successor.index()] {
                    predecessors[successor.index()].push(index);
                }
            }
        }

        let mut parameter_state = vec![false; local_count];
        for parameter in &function.parameters {
            if parameter.index() < local_count {
                parameter_state[parameter.index()] = true;
            }
        }
        let universe = vec![true; local_count];
        let mut incoming = vec![universe.clone(); block_count];
        let mut outgoing = vec![universe; block_count];
        incoming[function.entry.index()] = parameter_state.clone();
        outgoing[function.entry.index()] = transfer_definitions(
            &incoming[function.entry.index()],
            &function.blocks[function.entry.index()].statements,
        );

        loop {
            let mut changed = false;
            for (index, block) in function.blocks.iter().enumerate() {
                if !reachable[index] {
                    continue;
                }
                let new_incoming = if index == function.entry.index() {
                    parameter_state.clone()
                } else {
                    intersect_predecessors(&predecessors[index], &outgoing, local_count)
                };
                let new_outgoing = transfer_definitions(&new_incoming, &block.statements);
                if incoming[index] != new_incoming || outgoing[index] != new_outgoing {
                    incoming[index] = new_incoming;
                    outgoing[index] = new_outgoing;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        for (index, block) in function.blocks.iter().enumerate() {
            if !reachable[index] {
                continue;
            }
            let mut initialized = incoming[index].clone();
            for statement in &block.statements {
                match &statement.kind {
                    StatementKind::Assign { target, value } => {
                        self.check_initialized_rvalue(function, value, &initialized);
                        if target.index() < local_count {
                            initialized[target.index()] = true;
                        }
                    }
                    StatementKind::Call {
                        destination,
                        arguments,
                        ..
                    } => {
                        for argument in arguments {
                            self.check_initialized_operand(function, argument, &initialized);
                        }
                        if let Some(destination) = destination
                            && destination.index() < local_count
                        {
                            initialized[destination.index()] = true;
                        }
                    }
                }
            }
            match &block.terminator.kind {
                TerminatorKind::SwitchBool { condition, .. } => {
                    self.check_initialized_operand(function, condition, &initialized);
                }
                TerminatorKind::Return(Some(value)) => {
                    self.check_initialized_operand(function, value, &initialized);
                }
                TerminatorKind::Goto(_)
                | TerminatorKind::Return(None)
                | TerminatorKind::Unreachable => {}
            }
        }
    }

    fn check_initialized_rvalue(
        &mut self,
        function: &Function,
        value: &Rvalue,
        initialized: &[bool],
    ) {
        match &value.kind {
            RvalueKind::Use(operand) | RvalueKind::Unary { operand, .. } => {
                self.check_initialized_operand(function, operand, initialized);
            }
            RvalueKind::Binary { left, right, .. } => {
                self.check_initialized_operand(function, left, initialized);
                self.check_initialized_operand(function, right, initialized);
            }
        }
    }

    fn check_initialized_operand(
        &mut self,
        function: &Function,
        operand: &Operand,
        initialized: &[bool],
    ) {
        let OperandKind::Copy(local) = operand.kind else {
            return;
        };
        if local.index() >= initialized.len() {
            return;
        }
        if !initialized[local.index()] {
            let name = function
                .local(local)
                .and_then(|local| local.name.as_deref())
                .map_or_else(|| local.to_string(), |name| format!("`{name}` ({local})"));
            self.error(
                operand.span,
                format!("read of definitely uninitialized MIR local {name}"),
            );
        }
    }

    fn local_type(&mut self, owner: &Function, local: MirLocalId, span: Span) -> Option<Type> {
        match owner.local(local) {
            Some(local) => Some(local.ty),
            None => {
                self.error(span, "MIR local identity does not exist in this function");
                None
            }
        }
    }

    fn block_exists(&mut self, owner: &Function, block: BlockId, span: Span) {
        if owner.block(block).is_none() {
            self.error(span, "terminator targets a missing basic block");
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.errors.push(ValidationError {
            span,
            message: message.into(),
        });
    }
}

fn successors(terminator: &TerminatorKind) -> Vec<BlockId> {
    match terminator {
        TerminatorKind::Goto(target) => vec![*target],
        TerminatorKind::SwitchBool {
            if_true, if_false, ..
        } => vec![*if_true, *if_false],
        TerminatorKind::Return(_) | TerminatorKind::Unreachable => Vec::new(),
    }
}

fn transfer_definitions(incoming: &[bool], statements: &[Statement]) -> Vec<bool> {
    let mut outgoing = incoming.to_vec();
    for statement in statements {
        let definition = match statement.kind {
            StatementKind::Assign { target, .. } => Some(target),
            StatementKind::Call { destination, .. } => destination,
        };
        if let Some(definition) = definition
            && definition.index() < outgoing.len()
        {
            outgoing[definition.index()] = true;
        }
    }
    outgoing
}

fn intersect_predecessors(
    predecessors: &[usize],
    outgoing: &[Vec<bool>],
    local_count: usize,
) -> Vec<bool> {
    let Some((first, rest)) = predecessors.split_first() else {
        return vec![false; local_count];
    };
    let mut intersection = outgoing[*first].clone();
    for predecessor in rest {
        for (slot, initialized) in intersection.iter_mut().zip(&outgoing[*predecessor]) {
            *slot &= *initialized;
        }
    }
    intersection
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
