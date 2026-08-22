//! Fully typed high-level IR for the v0.1 language.
//!
//! HIR is the semantic frontend boundary: names are stable IDs, grouping has
//! disappeared, calls are direct, and every expression has one exact type.

mod dump;
mod validate;

use crate::ast::{AssignOp, BinaryOp, UnaryOp};
use crate::resolve::{FunctionId, LocalId, LocalKind};
use crate::source::Span;
use crate::types::Type;

pub use dump::dump;
pub use validate::{ValidationError, validate};

#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub span: Span,
    pub functions: Vec<Function>,
    /// Dense metadata table indexed by [`LocalId`].
    pub locals: Vec<Local>,
    /// Validated executable entry identity. `None` is used only in recovery
    /// output accompanied by an entry-point diagnostic.
    pub entry: Option<FunctionId>,
}

impl Program {
    #[must_use]
    pub fn function(&self, id: FunctionId) -> Option<&Function> {
        self.functions.get(id.index())
    }

    #[must_use]
    pub fn local(&self, id: LocalId) -> Option<&Local> {
        self.locals.get(id.index())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Local {
    pub id: LocalId,
    pub owner: FunctionId,
    pub kind: LocalKind,
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub mutable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Function {
    pub id: FunctionId,
    pub span: Span,
    pub name: String,
    pub name_span: Span,
    pub parameters: Vec<Parameter>,
    pub return_type: Type,
    pub body: Block,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Parameter {
    pub span: Span,
    pub id: LocalId,
    pub name: String,
    pub name_span: Span,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub span: Span,
    pub statements: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub ty: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    pub span: Span,
    pub kind: StmtKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    Let { local: LocalId, initializer: Expr },
    Return(Option<Expr>),
    While { condition: Expr, body: Block },
    Expr(Expr),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub span: Span,
    pub ty: Type,
    pub kind: ExprKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    Local(LocalId),
    /// A checked, base-10 integer value. The sign is normalized out of the
    /// surface unary expression so signed minima remain representable.
    Integer {
        magnitude: u128,
        negative: bool,
    },
    /// Exact IEEE-754 bits after contextual rounding. For `f32`, only the low
    /// 32 bits are used; the expression type disambiguates the representation.
    Float {
        bits: u64,
    },
    Bool(bool),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// Assignment targets are direct mutable locals in v0.1.
    Assign {
        op: AssignOp,
        target: LocalId,
        value: Box<Expr>,
    },
    /// Calls are direct and therefore never carry an expression-valued callee.
    Call {
        function: FunctionId,
        arguments: Vec<Expr>,
    },
    Block(Block),
    If {
        condition: Box<Expr>,
        then_branch: Block,
        else_branch: Option<Box<Expr>>,
    },
}

impl Expr {
    #[must_use]
    pub const fn is_never(&self) -> bool {
        matches!(self.ty, Type::Never)
    }

    #[must_use]
    pub const fn integer_parts(&self) -> Option<(u128, bool)> {
        match &self.kind {
            ExprKind::Integer {
                magnitude,
                negative,
            } => Some((*magnitude, *negative)),
            _ => None,
        }
    }
}
