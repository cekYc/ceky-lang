use crate::hir;
use crate::lexer::lex;
use crate::parser::parse;
use crate::resolve::{FunctionId, LocalId, resolve};
use crate::source::SourceMap;
use crate::types::Type;

use super::{
    ARGUMENT_COUNT, CONSTANT_ARITHMETIC_TRAP, CheckOutput, FLOAT_LITERAL_RANGE,
    IMMUTABLE_ASSIGNMENT, INCOMPATIBLE_BRANCHES, INTEGER_LITERAL_RANGE, INVALID_ASSIGNMENT_TARGET,
    INVALID_ENTRY_POINT, INVALID_RETURN, NOT_CALLABLE, TYPE_MISMATCH, check,
};

fn check_text(text: &str) -> CheckOutput {
    let mut sources = SourceMap::new();
    let file = sources.add("test.lang", text).expect("valid source");
    let source = sources.get(file).expect("inserted source");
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
    check(&resolved.program)
}

fn codes(output: &CheckOutput) -> Vec<&'static str> {
    output
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code.as_str())
        .collect()
}

#[test]
fn types_algorithmic_function_and_explicit_entry() {
    let output = check_text(
        "fn factorial(n: i32) -> i32 {\n\
             if n <= 1 { 1 } else { n * factorial(n - 1) }\n\
         }\n\
         fn main() -> i32 { factorial(5) }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.entry, Some(FunctionId::from_raw(1)));
    assert_eq!(output.program.functions[0].return_type, Type::I32);
    assert!(hir::validate(&output.program).is_ok());
    let dump = hir::dump(&output.program);
    assert!(dump.contains("call @0"));
    assert!(dump.contains("fn @1 main() -> i32"));
}

#[test]
fn all_scalar_primitives_are_accepted_in_signatures_and_bindings() {
    let output = check_text(
        "fn scalars(a: i8, b: i16, c: i32, d: i64, e: u8, f: u16, g: u32, h: u64, i: isize, j: usize, k: f32, l: f64, m: bool) {\n\
             let aa: i8 = 1; let bb: i16 = 2; let cc: i32 = 3; let dd: i64 = 4;\n\
             let ee: u8 = 5; let ff: u16 = 6; let gg: u32 = 7; let hh: u64 = 8;\n\
             let ii: isize = 9; let jj: usize = 10; let kk: f32 = 1.25; let ll: f64 = 2.5; let mm: bool = true;\n\
         }\n\
         fn main() -> i32 { scalars(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 1.0, 2.0, false); 0 }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert!(hir::validate(&output.program).is_ok());
}

#[test]
fn contextual_literals_flow_through_binary_if_call_and_return() {
    let output = check_text(
        "fn choose(flag: bool, value: i64) -> i64 {\n\
             if flag { value + 1 } else { 2 + value }\n\
         }\n\
         fn main() -> i32 { let value: i64 = choose(true, 40); if value == 42 { 0 } else { 1 } }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert!(hir::validate(&output.program).is_ok());
}

#[test]
fn a_checked_compound_if_branch_contextualizes_its_literal_peer() {
    for source in [
        "fn wide() -> i64 { 7 } fn choose(flag: bool) -> i64 { let x = if flag { 1 } else { wide() }; x } fn main() -> i32 { let y: i64 = choose(true); 0 }",
        "fn wide() -> i64 { 7 } fn choose(flag: bool) -> i64 { let x = if flag { wide() } else { 1 }; x } fn main() -> i32 { let y: i64 = choose(true); 0 }",
        "fn choose(flag: bool) -> i64 { let wide: i64 = 7; let x = if flag { 1 } else { wide + 1 }; x } fn main() -> i32 { choose(true); 0 }",
        "fn wide() -> i64 { 7 } fn choose(flag: bool) -> i64 { let x = if flag { 1 + 2 } else { wide() }; x } fn main() -> i32 { choose(true); 0 }",
    ] {
        let output = check_text(source);
        assert!(!output.has_errors(), "{source}: {:?}", output.diagnostics);
        assert!(hir::validate(&output.program).is_ok());
    }
}

#[test]
fn numeric_context_flows_through_pure_compound_operands_in_either_order() {
    for expression in [
        "1 + 2 + wide()",
        "wide() + 1 + 2",
        "{ 1 } + wide()",
        "wide() + { 1 }",
        "(if flag { 1 } else { 2 }) + wide()",
        "wide() + (if flag { 1 } else { 2 })",
    ] {
        let source = format!(
            "fn wide() -> i64 {{ 7 }} fn choose(flag: bool) -> i64 {{ {expression} }} fn main() -> i32 {{ let result: i64 = choose(true); 0 }}"
        );
        let output = check_text(&source);
        assert!(!output.has_errors(), "{source}: {:?}", output.diagnostics);
        assert!(hir::validate(&output.program).is_ok());
    }
}

#[test]
fn contextual_probe_does_not_diagnose_a_statically_unreachable_anchor() {
    let output = check_text(
        "fn wide() -> i64 { 7 } fn main() -> i32 { (if { return 0; true } { 1 } else { 2 }) + (1 / 0 + wide()); }",
    );
    assert!(
        !codes(&output).contains(&CONSTANT_ARITHMETIC_TRAP.as_str()),
        "{:?}",
        output.diagnostics
    );
}

#[test]
fn each_expected_type_mismatch_is_reported_once_per_source_site() {
    for source in [
        "fn main() -> i32 { (false) }",
        "fn main() -> i32 { { false } }",
        "fn main() -> i32 { let x: i32 = false; 0 }",
    ] {
        let output = check_text(source);
        assert_eq!(
            codes(&output)
                .iter()
                .filter(|code| **code == TYPE_MISMATCH.as_str())
                .count(),
            1,
            "{source}: {:?}",
            output.diagnostics
        );
    }

    let branches = check_text("fn main() -> i32 { if true { false } else { false } }");
    assert_eq!(
        codes(&branches)
            .iter()
            .filter(|code| **code == TYPE_MISMATCH.as_str())
            .count(),
        2,
        "{:?}",
        branches.diagnostics
    );
}

#[test]
fn signed_minimum_literal_is_represented_without_overflowing_positive_half() {
    let output =
        check_text("fn minimum() -> i8 { -128 } fn main() -> i32 { let x: i8 = minimum(); 0 }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let tail = output.program.functions[0].body.tail.as_deref().unwrap();
    assert_eq!(tail.integer_parts(), Some((128, true)));
    assert_eq!(tail.ty, Type::I8);
}

#[test]
fn literal_range_errors_are_distinct_for_integer_and_float() {
    let integer = check_text("fn main() -> i32 { let x: i8 = 128; 0 }");
    assert!(codes(&integer).contains(&INTEGER_LITERAL_RANGE.as_str()));

    let float = check_text("fn main() -> i32 { let x: f32 = 1e100; 0 }");
    assert!(codes(&float).contains(&FLOAT_LITERAL_RANGE.as_str()));
}

#[test]
fn floating_literals_are_rounded_to_exact_contextual_bits() {
    let output = check_text("fn main() -> i32 { let a: f32 = 1.25; let b: f64 = 1.25; 0 }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let statements = &output.program.functions[0].body.statements;
    let bits = |index: usize| match &statements[index].kind {
        hir::StmtKind::Let { initializer, .. } => match initializer.kind {
            hir::ExprKind::Float { bits } => bits,
            _ => panic!("not a float"),
        },
        _ => panic!("not a let"),
    };
    assert_eq!(bits(0), u64::from(1.25_f32.to_bits()));
    assert_eq!(bits(1), 1.25_f64.to_bits());
}

#[test]
fn diagnoses_entry_point_shapes() {
    let missing = check_text("fn helper() -> i32 { 0 }");
    assert_eq!(missing.program.entry, None);
    assert!(codes(&missing).contains(&INVALID_ENTRY_POINT.as_str()));

    let signature = check_text("fn main(value: i32) -> i32 { value }");
    assert_eq!(signature.program.entry, None);
    assert!(codes(&signature).contains(&INVALID_ENTRY_POINT.as_str()));
}

#[test]
fn assignment_requires_a_mutable_direct_local() {
    let immutable = check_text("fn main() -> i32 { let x = 1; x = 2; x }");
    assert!(codes(&immutable).contains(&IMMUTABLE_ASSIGNMENT.as_str()));

    let invalid = check_text("fn main() -> i32 { (1 + 2) = 3; 0 }");
    assert!(codes(&invalid).contains(&INVALID_ASSIGNMENT_TARGET.as_str()));

    let mutable = check_text("fn main() -> i32 { let mut x = 1; x += 2; x }");
    assert!(!mutable.has_errors(), "{:?}", mutable.diagnostics);
    assert_eq!(mutable.program.locals[0].id, LocalId::from_raw(0));
}

#[test]
fn calls_are_direct_and_signatures_are_enforced() {
    let arity = check_text("fn add(a: i32, b: i32) -> i32 { a + b } fn main() -> i32 { add(1) }");
    assert!(codes(&arity).contains(&ARGUMENT_COUNT.as_str()));

    let not_callable = check_text("fn main() -> i32 { let x = 1; x() }");
    assert!(codes(&not_callable).contains(&NOT_CALLABLE.as_str()));

    let wrong_type = check_text(
        "fn take(value: bool) -> i32 { if value { 0 } else { 1 } } fn main() -> i32 { take(1) }",
    );
    assert!(codes(&wrong_type).contains(&TYPE_MISMATCH.as_str()));
}

#[test]
fn returns_and_branch_types_are_checked() {
    let bare = check_text("fn main() -> i32 { return; }");
    assert!(codes(&bare).contains(&INVALID_RETURN.as_str()));

    let value_in_unit = check_text("fn helper() { return 1; } fn main() -> i32 { helper(); 0 }");
    assert!(codes(&value_in_unit).contains(&INVALID_RETURN.as_str()));

    let branches = check_text("fn main() -> i32 { if true { 0 } else { false } }");
    assert!(codes(&branches).contains(&INCOMPATIBLE_BRANCHES.as_str()));
}

#[test]
fn constant_integer_traps_are_compile_time_diagnostics() {
    for source in [
        "fn main() -> i32 { let x: i8 = 127 + 1; 0 }",
        "fn main() -> i32 { let x: i8 = -128 / -1; 0 }",
        "fn main() -> i32 { let x: i8 = -128 % -1; 0 }",
        "fn main() -> i32 { let x = 1 / 0; 0 }",
        "fn main() -> i32 { let x: u8 = 0 - 1; 0 }",
    ] {
        let output = check_text(source);
        assert!(
            codes(&output).contains(&CONSTANT_ARITHMETIC_TRAP.as_str()),
            "expected trap for {source}: {:?}",
            output.diagnostics
        );
    }
}

#[test]
fn guaranteed_traps_are_suppressed_only_in_statically_unreachable_evaluation() {
    for source in [
        "fn main() -> i32 { false && (1 / 0 == 0); 0 }",
        "fn main() -> i32 { true || (1 / 0 == 0); 0 }",
        "fn main() -> i32 { if false { let x = 1 / 0; } 0 }",
        "fn main() -> i32 { while false { let x = 1 / 0; } 0 }",
        "fn main() -> i32 { return 0; let x = 1 / 0; }",
    ] {
        let output = check_text(source);
        assert!(
            !codes(&output).contains(&CONSTANT_ARITHMETIC_TRAP.as_str()),
            "unexpected trap for unreachable code in {source}: {:?}",
            output.diagnostics
        );
    }

    let reachable = check_text(
        "fn maybe(flag: bool) -> i32 { if flag { let x = 1 / 0; } 0 } fn main() -> i32 { maybe(true) }",
    );
    assert!(codes(&reachable).contains(&CONSTANT_ARITHMETIC_TRAP.as_str()));
}

#[test]
fn logical_divergence_respects_short_circuit_reachability() {
    let reachable = check_text(
        "fn left() -> i32 { true && { return 7; true }; 0 }\
         fn right() -> i32 { false || { return 8; false }; 0 }\
         fn main() -> i32 { left() }",
    );
    assert!(!reachable.has_errors(), "{:?}", reachable.diagnostics);
    assert_eq!(reachable.program.functions[0].body.ty, Type::Never);
    assert_eq!(reachable.program.functions[1].body.ty, Type::Never);

    let skipped = check_text(
        "fn left() -> i32 { false && { return 7; true }; 0 }\
         fn right() -> i32 { true || { return 8; false }; 0 }\
         fn main() -> i32 { left() + right() }",
    );
    assert!(!skipped.has_errors(), "{:?}", skipped.diagnostics);
    assert_eq!(skipped.program.functions[0].body.ty, Type::I32);
    assert_eq!(skipped.program.functions[1].body.ty, Type::I32);

    let conditional = check_text(
        "fn left(flag: bool) -> i32 { flag && { return 7; true }; 0 }\
         fn right(flag: bool) -> i32 { flag || { return 8; false }; 0 }\
         fn main() -> i32 { left(false) + right(true) }",
    );
    assert!(!conditional.has_errors(), "{:?}", conditional.diagnostics);
    assert_eq!(conditional.program.functions[0].body.ty, Type::I32);
    assert_eq!(conditional.program.functions[1].body.ty, Type::I32);
    assert!(hir::validate(&conditional.program).is_ok());
}

#[test]
fn constant_if_flow_uses_only_the_selected_branch() {
    for source in [
        "fn main() -> i32 { if !false { return 0; } else { 1 }; }",
        "fn main() -> i32 { if !true { 1 } else { return 0; }; }",
    ] {
        let output = check_text(source);
        assert!(!output.has_errors(), "{source}: {:?}", output.diagnostics);
        assert_eq!(output.program.functions[0].body.ty, Type::Never);
        assert!(hir::validate(&output.program).is_ok());
    }
}

#[test]
fn never_lhs_does_not_constrain_unreachable_binary_rhs() {
    let output = check_text("fn main() -> i32 { { return 0; 1 } + true }");
    let mismatch_count = codes(&output)
        .iter()
        .filter(|code| **code == TYPE_MISMATCH.as_str())
        .count();
    assert_eq!(mismatch_count, 0, "{:?}", output.diagnostics);
}

#[test]
fn never_rhs_does_not_constrain_a_leading_literal() {
    let output = check_text("fn main() -> i32 { 1 + { return 0; } }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.functions[0].body.ty, Type::Never);
}

#[test]
fn diverging_if_branch_unifies_with_value_branch() {
    let output = check_text(
        "fn choose(flag: bool) -> i32 { if flag { return 1; } else { 2 } }\
         fn main() -> i32 { choose(false) }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.functions[0].body.ty, Type::I32);

    let compound = check_text(
        "fn choose(flag: bool) -> i32 { let x = if flag { true && { return 1; } } else { 2 }; x }\
         fn main() -> i32 { choose(false) }",
    );
    assert!(!compound.has_errors(), "{:?}", compound.diagnostics);
    assert_eq!(compound.program.functions[0].body.ty, Type::I32);
}

#[test]
fn a_typed_if_branch_contextualizes_only_its_literal_peer() {
    for branches in ["wide } else { 1", "1 } else { wide"] {
        let source = format!(
            "fn choose(flag: bool) -> i64 {{ let wide: i64 = 7; if flag {{ {branches} }} }}\
             fn main() -> i32 {{ let result: i64 = choose(true); 0 }}"
        );
        let output = check_text(&source);
        assert!(!output.has_errors(), "{source}: {:?}", output.diagnostics);
    }
}

#[test]
fn a_nominally_typed_diverging_rhs_does_not_constrain_a_literal_peer() {
    let output = check_text(
        "fn helper() { 1 + (true && { return; true }); }\
         fn compare() { 1 + (1 == { return; 1 }); }\
         fn main() -> i32 { helper(); compare(); 0 }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
}

#[test]
fn nested_constant_trap_is_reported_once_at_its_origin() {
    let output = check_text("fn main() -> i32 { let x = (1 / 0) + 2; 0 }");
    let count = codes(&output)
        .iter()
        .filter(|code| **code == CONSTANT_ARITHMETIC_TRAP.as_str())
        .count();
    assert_eq!(count, 1, "{:?}", output.diagnostics);
}

#[test]
fn no_truthiness_and_no_implicit_numeric_conversion() {
    let truthiness = check_text("fn main() -> i32 { if 1 { 0 } else { 1 } }");
    assert!(codes(&truthiness).contains(&TYPE_MISMATCH.as_str()));

    let coercion = check_text("fn main() -> i32 { let a: i64 = 1; let b: i32 = 2; a + b; 0 }");
    assert!(
        codes(&coercion).contains(&TYPE_MISMATCH.as_str())
            || codes(&coercion).contains(&super::INVALID_BINARY_OPERANDS.as_str())
    );
}

#[test]
fn block_and_assignment_unit_types_are_preserved() {
    let output = check_text(
        "fn sink() { let mut x = 1; x = 2; { x += 1; }; } fn main() -> i32 { sink(); 0 }",
    );
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.functions[0].body.ty, Type::Unit);
    assert!(hir::validate(&output.program).is_ok());
}

#[test]
fn while_body_must_not_produce_a_value() {
    let output = check_text("fn main() -> i32 { let mut flag = true; while flag { 1 } 0 }");
    assert!(codes(&output).contains(&TYPE_MISMATCH.as_str()));
}

#[test]
fn grammar_delimited_if_or_block_statement_must_be_unit() {
    let if_statement = check_text("fn main() -> i32 { if true { 1 } else { 2 } 0 }");
    assert!(codes(&if_statement).contains(&TYPE_MISMATCH.as_str()));

    let block_statement = check_text("fn main() -> i32 { { 1 } 0 }");
    assert!(codes(&block_statement).contains(&TYPE_MISMATCH.as_str()));

    let discarded = check_text("fn main() -> i32 { if true { 1 } else { 2 }; { 3 }; 0 }");
    assert!(!discarded.has_errors(), "{:?}", discarded.diagnostics);

    let unit_statement = check_text("fn main() -> i32 { if true { let x = 1; } 0 }");
    assert!(
        !unit_statement.has_errors(),
        "{:?}",
        unit_statement.diagnostics
    );
}
