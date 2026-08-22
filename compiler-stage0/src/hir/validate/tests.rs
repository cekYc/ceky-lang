use crate::ast::{BinaryOp, UnaryOp};
use crate::check::check;
use crate::hir::{Expr, ExprKind, Stmt, StmtKind};
use crate::lexer::lex;
use crate::parser::parse;
use crate::resolve::{FunctionId, LocalId, LocalKind, resolve};
use crate::source::SourceMap;
use crate::types::Type;

use super::validate;

fn clean_program(source: &str) -> crate::hir::Program {
    let mut sources = SourceMap::new();
    let file = sources.add("test.lang", source).unwrap();
    let source = sources.get(file).unwrap();
    let lexed = lex(source);
    assert!(lexed.diagnostics.is_empty(), "{:?}", lexed.diagnostics);
    let parsed = parse(source, &lexed.tokens);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let resolved = resolve(&parsed.ast);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    let checked = check(&resolved.program);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(validate(&checked.program).is_ok());
    checked.program
}

fn messages(program: &crate::hir::Program) -> Vec<String> {
    validate(program)
        .expect_err("mutated HIR must be rejected")
        .into_iter()
        .map(|error| error.message)
        .collect()
}

fn has(messages: &[String], needle: &str) -> bool {
    messages.iter().any(|message| message.contains(needle))
}

#[test]
fn rejects_missing_or_invalid_entry_and_sparse_function_ids() {
    let mut missing = clean_program("fn main() -> i32 { 0 }");
    missing.entry = None;
    assert!(has(&messages(&missing), "no entry identity"));

    let mut invalid = clean_program("fn main() -> i32 { 0 }");
    invalid.entry = Some(FunctionId::from_raw(9));
    assert!(has(&messages(&invalid), "entry identity does not exist"));

    let mut sparse = clean_program("fn main() -> i32 { 0 }");
    sparse.functions[0].id = FunctionId::from_raw(1);
    assert!(has(&messages(&sparse), "function table is not dense"));
}

#[test]
fn rejects_corrupt_local_metadata_and_declaration_kinds() {
    let source = "fn id(value: i32) -> i32 { value } fn main() -> i32 { let x = 1; x }";

    let mut sparse = clean_program(source);
    sparse.locals[0].id = LocalId::from_raw(9);
    assert!(has(&messages(&sparse), "local metadata table is not dense"));

    let mut owner = clean_program(source);
    owner.locals[1].owner = FunctionId::from_raw(0);
    assert!(has(
        &messages(&owner),
        "binding belongs to another function"
    ));

    let mut internal = clean_program(source);
    internal.locals[1].ty = Type::Unit;
    assert!(has(&messages(&internal), "compiler-internal type"));

    let mut parameter_kind = clean_program(source);
    parameter_kind.locals[0].kind = LocalKind::Let;
    assert!(has(
        &messages(&parameter_kind),
        "parameter metadata has the wrong kind"
    ));

    let mut let_kind = clean_program(source);
    let_kind.locals[1].kind = LocalKind::Parameter;
    assert!(has(&messages(&let_kind), "let metadata has the wrong kind"));
}

#[test]
fn requires_every_local_metadata_entry_to_have_exactly_one_declaration() {
    let source = "fn main() -> i32 { let x = 1; x }";
    let mut orphan = clean_program(source);
    orphan.functions[0].body.statements.clear();
    let orphan_messages = messages(&orphan);
    assert!(has(&orphan_messages, "exactly one declaration, found 0"));

    let mut duplicate = clean_program(source);
    let declaration = duplicate.functions[0].body.statements[0].clone();
    duplicate.functions[0]
        .body
        .statements
        .insert(1, declaration);
    assert!(has(
        &messages(&duplicate),
        "exactly one declaration, found 2"
    ));
}

#[test]
fn reconstructs_lexical_visibility_before_and_after_blocks() {
    let mut before = clean_program("fn main() -> i32 { let x = 1; x }");
    let local = before.locals[0].id;
    let span = before.locals[0].span;
    before.functions[0].body.statements.insert(
        0,
        Stmt {
            span,
            kind: StmtKind::Expr(Expr {
                span,
                ty: Type::I32,
                kind: ExprKind::Local(local),
            }),
        },
    );
    assert!(has(&messages(&before), "current lexical scope"));

    let mut outside = clean_program("fn main() -> i32 { { let x = 1; } 0 }");
    let local = outside.locals[0].id;
    let span = outside.locals[0].span;
    let tail = outside.functions[0].body.tail.as_mut().unwrap();
    **tail = Expr {
        span,
        ty: Type::I32,
        kind: ExprKind::Local(local),
    };
    assert!(has(&messages(&outside), "current lexical scope"));
}

#[test]
fn rejects_assignment_to_a_future_or_shadowed_local_identity() {
    let mut future = clean_program("fn main() -> i32 { let mut x = 0; x = 1; let mut y = 2; y }");
    let future_id = future.locals[1].id;
    if let StmtKind::Expr(Expr {
        kind: ExprKind::Assign { target, .. },
        ..
    }) = &mut future.functions[0].body.statements[1].kind
    {
        *target = future_id;
    }
    assert!(has(&messages(&future), "current lexical scope"));

    let mut stale = clean_program("fn main() -> i32 { let mut x = 0; let mut x = 1; x = 2; x }");
    let stale_id = stale.locals[0].id;
    if let StmtKind::Expr(Expr {
        kind: ExprKind::Assign { target, .. },
        ..
    }) = &mut stale.functions[0].body.statements[2].kind
    {
        *target = stale_id;
    }
    assert!(has(&messages(&stale), "current lexical scope"));
}

#[test]
fn rejects_invalid_operations_and_literal_encodings() {
    let mut unary = clean_program("fn main() -> i32 { -1 }");
    let tail = unary.functions[0].body.tail.as_mut().unwrap();
    tail.kind = ExprKind::Unary {
        op: UnaryOp::Not,
        operand: Box::new(Expr {
            span: tail.span,
            ty: Type::I32,
            kind: ExprKind::Integer {
                magnitude: 1,
                negative: false,
            },
        }),
    };
    assert!(has(&messages(&unary), "invalid typed unary operation"));

    let mut binary = clean_program("fn main() -> i32 { 1 + 2 }");
    let tail = binary.functions[0].body.tail.as_mut().unwrap();
    if let ExprKind::Binary { op, .. } = &mut tail.kind {
        *op = BinaryOp::LogicalAnd;
    }
    assert!(has(&messages(&binary), "invalid typed binary operation"));

    let mut float = clean_program("fn main() -> i32 { let x: f64 = 1.0; 0 }");
    if let StmtKind::Let { initializer, .. } = &mut float.functions[0].body.statements[0].kind {
        initializer.kind = ExprKind::Float {
            bits: f64::INFINITY.to_bits(),
        };
    }
    assert!(has(&messages(&float), "floating literal is not finite"));
}

#[test]
fn rejects_bad_calls_returns_and_branch_type_records() {
    let mut call = clean_program("fn id(value: i32) -> i32 { value } fn main() -> i32 { id(1) }");
    let tail = call.functions[1].body.tail.as_mut().unwrap();
    if let ExprKind::Call { arguments, .. } = &mut tail.kind {
        arguments.clear();
    }
    assert!(has(&messages(&call), "argument count"));

    let mut returned = clean_program("fn main() -> i32 { return 1; }");
    if let StmtKind::Return(Some(value)) = &mut returned.functions[0].body.statements[0].kind {
        value.ty = Type::Bool;
        value.kind = ExprKind::Bool(true);
    }
    assert!(has(&messages(&returned), "return value has the wrong type"));

    let mut branch = clean_program("fn main() -> i32 { if true { 0 } else { 1 } }");
    let tail = branch.functions[0].body.tail.as_mut().unwrap();
    if let ExprKind::If {
        then_branch,
        else_branch,
        ..
    } = &mut tail.kind
    {
        then_branch.ty = Type::Bool;
        else_branch.as_mut().unwrap().ty = Type::Bool;
    }
    assert!(has(&messages(&branch), "block records type"));
}

#[test]
fn rejects_duplicate_names_unit_return_values_and_negative_zero() {
    let mut duplicate_function = clean_program("fn helper() {} fn main() -> i32 { helper(); 0 }");
    duplicate_function.functions[0].name = "main".to_owned();
    assert!(has(&messages(&duplicate_function), "duplicate function"));
    assert!(has(&messages(&duplicate_function), "exactly one `main`"));

    let mut duplicate_parameter =
        clean_program("fn pair(first: i32, second: i32) {} fn main() -> i32 { pair(1, 2); 0 }");
    duplicate_parameter.functions[0].parameters[1].name = "first".to_owned();
    duplicate_parameter.locals[1].name = "first".to_owned();
    assert!(has(&messages(&duplicate_parameter), "duplicate parameter"));

    let mut unit_value = clean_program("fn helper() { return; } fn main() -> i32 { helper(); 0 }");
    let span = unit_value.functions[0].body.statements[0].span;
    unit_value.functions[0].body.statements[0].kind = StmtKind::Return(Some(Expr {
        span,
        ty: Type::Unit,
        kind: ExprKind::Block(crate::hir::Block {
            span,
            statements: Vec::new(),
            tail: None,
            ty: Type::Unit,
        }),
    }));
    assert!(has(&messages(&unit_value), "must not carry a value"));

    let mut negative_zero = clean_program("fn main() -> i32 { 0 }");
    if let ExprKind::Integer { negative, .. } =
        &mut negative_zero.functions[0].body.tail.as_mut().unwrap().kind
    {
        *negative = true;
    }
    assert!(has(&messages(&negative_zero), "canonical non-negative"));
}
