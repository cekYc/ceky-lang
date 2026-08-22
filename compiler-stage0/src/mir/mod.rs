//! Typed, control-flow-explicit MIR for the scalar v0.1 language.
//!
//! MIR deliberately has no aggregate places, addresses, ownership operations,
//! or implicit control flow. Source values and compiler temporaries are local
//! slots, computations are three-address statements, and every basic block has
//! one explicit terminator.

mod dump;
mod lower;
mod validate;

use std::fmt;

use crate::resolve::{FunctionId, LocalId};
use crate::source::Span;
use crate::types::Type;

pub use dump::dump;
pub use lower::lower;
pub use validate::{ValidationError, validate};

/// Dense identity of a local slot within one MIR function.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MirLocalId(u32);

impl MirLocalId {
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for MirLocalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("MirLocalId").field(&self.0).finish()
    }
}

impl fmt::Display for MirLocalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "_{}", self.0)
    }
}

/// Dense identity of a basic block within one MIR function.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BlockId(u32);

impl BlockId {
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for BlockId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("BlockId").field(&self.0).finish()
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "bb{}", self.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Program {
    pub span: Span,
    pub functions: Vec<Function>,
    pub entry: FunctionId,
}

impl Program {
    #[must_use]
    pub fn function(&self, id: FunctionId) -> Option<&Function> {
        self.functions.get(id.index())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Function {
    pub id: FunctionId,
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub parameters: Vec<MirLocalId>,
    pub return_type: Type,
    pub locals: Vec<Local>,
    pub blocks: Vec<BasicBlock>,
    pub entry: BlockId,
}

impl Function {
    #[must_use]
    pub fn local(&self, id: MirLocalId) -> Option<&Local> {
        self.locals.get(id.index())
    }

    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&BasicBlock> {
        self.blocks.get(id.index())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalKind {
    Parameter,
    User,
    Temporary,
}

/// A scalar storage slot. `source` and `name` are debug metadata only.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Local {
    pub id: MirLocalId,
    pub source: Option<LocalId>,
    pub name: Option<String>,
    pub span: Span,
    pub ty: Type,
    pub kind: LocalKind,
    pub mutable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BasicBlock {
    pub id: BlockId,
    pub span: Span,
    pub statements: Vec<Statement>,
    pub terminator: Terminator,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Statement {
    pub span: Span,
    pub kind: StatementKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StatementKind {
    Assign {
        target: MirLocalId,
        value: Rvalue,
    },
    /// Calls are statements so argument evaluation is already complete before
    /// any backend emits a call.
    Call {
        destination: Option<MirLocalId>,
        function: FunctionId,
        arguments: Vec<Operand>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rvalue {
    pub span: Span,
    pub ty: Type,
    pub kind: RvalueKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RvalueKind {
    Use(Operand),
    Unary {
        op: UnaryOp,
        operand: Operand,
    },
    Binary {
        op: BinaryOp,
        left: Operand,
        right: Operand,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnaryOp {
    CheckedNegate,
    FloatNegate,
    BoolNot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BinaryOp {
    CheckedAdd,
    CheckedSubtract,
    CheckedMultiply,
    CheckedDivide,
    CheckedRemainder,
    FloatAdd,
    FloatSubtract,
    FloatMultiply,
    FloatDivide,
    Compare {
        predicate: Comparison,
        operand_type: Type,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Comparison {
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Operand {
    pub span: Span,
    pub ty: Type,
    pub kind: OperandKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OperandKind {
    Constant(Constant),
    Copy(MirLocalId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Constant {
    Integer { magnitude: u128, negative: bool },
    Float { bits: u64 },
    Bool(bool),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Terminator {
    pub span: Span,
    pub kind: TerminatorKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminatorKind {
    Goto(BlockId),
    SwitchBool {
        condition: Operand,
        if_true: BlockId,
        if_false: BlockId,
    },
    Return(Option<Operand>),
    /// Builder placeholder and a valid terminator only for unreachable blocks.
    Unreachable,
}

#[cfg(test)]
mod tests;
