use crate::check::check;
use crate::lexer::lex;
use crate::parser::parse;
use crate::resolve::resolve;
use crate::source::SourceMap;
use crate::types::Type;

use super::{
    BinaryOp, BlockId, Constant, LocalKind, MirLocalId, OperandKind, RvalueKind, StatementKind,
    TerminatorKind, dump, lower, validate,
};

fn lower_text(text: &str) -> super::Program {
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
    let checked = check(&resolved.program);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let program = lower(&checked.program);
    assert!(validate(&program).is_ok());
    program
}

#[test]
fn lowers_iterative_control_flow_to_dense_valid_cfg() {
    let program = lower_text(
        "fn sum(limit: i32) -> i32 {\n\
             let mut index = 0; let mut total = 0;\n\
             while index <= limit { total += index; index += 1; }\n\
             total\n\
         }\n\
         fn main() -> i32 { sum(10) }",
    );

    assert_eq!(program.entry.as_u32(), 1);
    for function in &program.functions {
        for (index, local) in function.locals.iter().enumerate() {
            assert_eq!(local.id.index(), index);
            assert!(local.ty.is_user_primitive());
        }
        for (index, block) in function.blocks.iter().enumerate() {
            assert_eq!(block.id.index(), index);
        }
    }
    let sum = &program.functions[0];
    assert!(
        sum.blocks
            .iter()
            .any(|block| matches!(block.terminator.kind, TerminatorKind::SwitchBool { .. }))
    );
    assert!(sum.blocks.iter().any(|block| {
        matches!(
            block.terminator.kind,
            TerminatorKind::Goto(target) if target == BlockId::from_raw(1)
        )
    }));
}

#[test]
fn computed_constant_true_while_has_no_reachable_exit() {
    let program = lower_text("fn main() -> i32 { while !false {} }");
    let main = &program.functions[0];
    assert!(
        main.blocks
            .iter()
            .all(|block| !matches!(block.terminator.kind, TerminatorKind::Return(None)))
    );
    assert!(validate(&program).is_ok());
}

#[test]
fn freezes_left_operand_before_rhs_side_effects() {
    let program = lower_text(
        "fn main() -> i32 {\n\
             let mut x = 1;\n\
             let result = x + { x = 2; x };\n\
             result\n\
         }",
    );
    let entry = &program.functions[0].blocks[0];

    let mut freeze_index = None;
    let mut mutation_index = None;
    let mut add_index = None;
    for (index, statement) in entry.statements.iter().enumerate() {
        let StatementKind::Assign { target, value } = &statement.kind else {
            continue;
        };
        match &value.kind {
            RvalueKind::Use(operand)
                if matches!(
                    operand.kind,
                    OperandKind::Copy(source) if source == MirLocalId::from_raw(0)
                ) && *target != MirLocalId::from_raw(1) =>
            {
                freeze_index.get_or_insert(index);
            }
            RvalueKind::Use(operand)
                if *target == MirLocalId::from_raw(0)
                    && matches!(
                        operand.kind,
                        OperandKind::Constant(Constant::Integer { magnitude: 2, .. })
                    ) =>
            {
                mutation_index = Some(index);
            }
            RvalueKind::Binary {
                op: BinaryOp::CheckedAdd,
                ..
            } => add_index = Some(index),
            _ => {}
        }
    }
    assert!(freeze_index < mutation_index && mutation_index < add_index);
}

#[test]
fn freezes_each_call_argument_before_evaluating_the_next() {
    let program = lower_text(
        "fn combine(left: i32, right: i32) -> i32 { left * 10 + right }\n\
         fn main() -> i32 {\n\
             let mut x = 1;\n\
             combine(x, { x = 2; x })\n\
         }",
    );
    let main = &program.functions[1];
    let statements = &main.blocks[0].statements;
    let call_index = statements
        .iter()
        .position(|statement| matches!(statement.kind, StatementKind::Call { .. }))
        .expect("direct call statement");
    let call = &statements[call_index];
    let StatementKind::Call { arguments, .. } = &call.kind else {
        unreachable!()
    };
    assert_eq!(arguments.len(), 2);
    let OperandKind::Copy(first_snapshot) = arguments[0].kind else {
        panic!("first argument was not materialized");
    };
    assert_ne!(first_snapshot, MirLocalId::from_raw(0));

    let mutation_index = statements
        .iter()
        .position(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign {
                    target,
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Constant(Constant::Integer { magnitude: 2, .. }),
                            ..
                        }),
                        ..
                    }
                } if *target == MirLocalId::from_raw(0)
            )
        })
        .expect("argument side effect");
    let snapshot_index = statements
        .iter()
        .position(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign {
                    target,
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Copy(source),
                            ..
                        }),
                        ..
                    }
                } if *target == first_snapshot && *source == MirLocalId::from_raw(0)
            )
        })
        .expect("first argument snapshot");
    assert!(snapshot_index < mutation_index && mutation_index < call_index);
}

#[test]
fn compound_assignment_captures_old_target_before_rhs() {
    let program = lower_text(
        "fn main() -> i32 {\n\
             let mut x = 1;\n\
             x += { x = 10; 2 };\n\
             x\n\
         }",
    );
    let statements = &program.functions[0].blocks[0].statements;
    let snapshot = statements
        .iter()
        .position(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign {
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Copy(source),
                            ..
                        }),
                        ..
                    },
                    ..
                } if *source == MirLocalId::from_raw(0)
            )
        })
        .expect("target snapshot");
    let rhs_mutation = statements
        .iter()
        .position(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign {
                    target,
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Constant(Constant::Integer { magnitude: 10, .. }),
                            ..
                        }),
                        ..
                    }
                } if *target == MirLocalId::from_raw(0)
            )
        })
        .expect("RHS mutation");
    let checked_add = statements
        .iter()
        .position(|statement| {
            matches!(
                &statement.kind,
                StatementKind::Assign {
                    value: super::Rvalue {
                        kind: RvalueKind::Binary {
                            op: BinaryOp::CheckedAdd,
                            ..
                        },
                        ..
                    },
                    ..
                }
            )
        })
        .expect("checked compound operation");
    let final_store = statements
        .iter()
        .enumerate()
        .skip(checked_add + 1)
        .find_map(|(index, statement)| match statement.kind {
            StatementKind::Assign { target, .. } if target == MirLocalId::from_raw(0) => {
                Some(index)
            }
            _ => None,
        })
        .expect("compound result store");
    assert!(snapshot < rhs_mutation && rhs_mutation < checked_add && checked_add < final_store);
}

#[test]
fn logical_operators_lower_to_short_circuit_cfg() {
    let program = lower_text(
        "fn choose(flag: bool) -> i32 {\n\
             let mut value = 0;\n\
             flag && { value = 7; true };\n\
             value\n\
         }\n\
         fn main() -> i32 { choose(false) }",
    );
    let choose = &program.functions[0];
    let switch = choose
        .blocks
        .iter()
        .find_map(|block| match &block.terminator.kind {
            TerminatorKind::SwitchBool {
                if_true, if_false, ..
            } => Some((*if_true, *if_false)),
            _ => None,
        })
        .expect("logical switch");
    assert_ne!(switch.0, switch.1);
    assert!(
        choose.blocks[switch.0.index()]
            .statements
            .iter()
            .any(|statement| matches!(
                &statement.kind,
                StatementKind::Assign {
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Constant(Constant::Integer { magnitude: 7, .. }),
                            ..
                        }),
                        ..
                    },
                    ..
                }
            ))
    );
    assert!(
        !choose.blocks[switch.1.index()]
            .statements
            .iter()
            .any(|statement| matches!(
                &statement.kind,
                StatementKind::Assign {
                    value: super::Rvalue {
                        kind: RvalueKind::Use(super::Operand {
                            kind: OperandKind::Constant(Constant::Integer { magnitude: 7, .. }),
                            ..
                        }),
                        ..
                    },
                    ..
                }
            ))
    );
}

#[test]
fn constant_short_circuit_omits_unreachable_rhs() {
    let program =
        lower_text("fn main() -> i32 { let mut value = 0; false && { value = 7; true }; value }");
    let main = &program.functions[0];
    assert_eq!(main.blocks.len(), 1);
    let text = dump(&program);
    assert!(!text.contains("switch"));
    assert!(!text.contains(" 7:i32"));
}

#[test]
fn statically_selected_diverging_logical_rhs_has_no_fictitious_join() {
    let program = lower_text(
        "fn left() -> i32 { true && { return 7; true }; 0 }\n\
         fn right() -> i32 { false || { return 8; false }; 0 }\n\
         fn main() -> i32 { left() }",
    );

    for (index, expected) in [7_u128, 8].into_iter().enumerate() {
        let function = &program.functions[index];
        assert_eq!(function.blocks.len(), 1);
        assert!(!function.blocks.iter().any(|block| matches!(
            block.terminator.kind,
            TerminatorKind::Goto(_) | TerminatorKind::SwitchBool { .. }
        )));
        let TerminatorKind::Return(Some(value)) = &function.blocks[0].terminator.kind else {
            panic!("selected diverging RHS must terminate directly");
        };
        assert!(matches!(
            value.kind,
            OperandKind::Constant(Constant::Integer { magnitude, .. }) if magnitude == expected
        ));
    }
}

#[test]
fn computed_constant_logical_selects_diverging_rhs_without_a_join() {
    for source in [
        "fn main() -> i32 { !false && { return 0; true }; }",
        "fn main() -> i32 { !true || { return 0; false }; }",
    ] {
        let program = lower_text(source);
        assert!(validate(&program).is_ok(), "{source}");
        assert!(
            program.functions[0]
                .blocks
                .iter()
                .all(|block| !matches!(block.terminator.kind, TerminatorKind::Return(None))),
            "{source}"
        );
    }
}

#[test]
fn computed_constant_if_selects_diverging_branch_without_a_join() {
    for source in [
        "fn main() -> i32 { if !false { return 0; } else { 1 }; }",
        "fn main() -> i32 { if !true { 1 } else { return 0; }; }",
    ] {
        let program = lower_text(source);
        assert!(validate(&program).is_ok(), "{source}");
        assert!(
            program.functions[0]
                .blocks
                .iter()
                .all(|block| !matches!(block.terminator.kind, TerminatorKind::Return(None))),
            "{source}"
        );
    }
}

#[test]
fn conditionally_diverging_logical_rhs_keeps_only_the_short_join_edge() {
    let program = lower_text(
        "fn choose(flag: bool) -> i32 { flag && { return 7; true }; 0 }\n\
         fn main() -> i32 { choose(false) }",
    );
    let choose = &program.functions[0];
    let (rhs, short) = choose
        .blocks
        .iter()
        .find_map(|block| match block.terminator.kind {
            TerminatorKind::SwitchBool {
                if_true, if_false, ..
            } => Some((if_true, if_false)),
            _ => None,
        })
        .expect("logical switch");
    assert!(matches!(
        choose.blocks[rhs.index()].terminator.kind,
        TerminatorKind::Return(_)
    ));
    assert!(matches!(
        choose.blocks[short.index()].terminator.kind,
        TerminatorKind::Goto(_)
    ));
    assert_eq!(
        choose
            .blocks
            .iter()
            .filter(|block| matches!(block.terminator.kind, TerminatorKind::Return(_)))
            .count(),
        2
    );
}

#[test]
fn if_and_return_lower_to_explicit_branch_and_exits() {
    let program = lower_text(
        "fn choose(flag: bool) -> i32 { if flag { return 3; } else { 4 } }\n\
         fn main() -> i32 { choose(true) }",
    );
    let choose = &program.functions[0];
    assert!(
        choose
            .blocks
            .iter()
            .any(|block| matches!(block.terminator.kind, TerminatorKind::SwitchBool { .. }))
    );
    assert_eq!(
        choose
            .blocks
            .iter()
            .filter(|block| matches!(block.terminator.kind, TerminatorKind::Return(_)))
            .count(),
        2
    );
    assert!(validate(&program).is_ok());
}

#[test]
fn deterministic_dump_exposes_semantic_operations_and_cfg() {
    let program = lower_text("fn main() -> i32 { let mut x = 1; while x < 3 { x *= 2; } x }");
    let first = dump(&program);
    let second = dump(&program);
    assert_eq!(first, second);
    assert!(first.starts_with("entry @0\nfn @0 main() -> i32 {"));
    assert!(first.contains("checked_mul"));
    assert!(first.contains("switch"));
    assert!(!first.contains("Span"));
}

#[test]
fn validator_rejects_dense_id_and_missing_target_mutations() {
    let base = lower_text("fn main() -> i32 { let x = 0; x }");

    let mut bad_local = base.clone();
    bad_local.functions[0].locals[0].id = MirLocalId::from_raw(99);
    assert!(
        messages(&bad_local)
            .iter()
            .any(|message| message.contains("not dense"))
    );

    let mut bad_block = base.clone();
    bad_block.functions[0].blocks[0].id = BlockId::from_raw(99);
    assert!(
        messages(&bad_block)
            .iter()
            .any(|message| message.contains("basic-block table is not dense"))
    );

    let mut bad_block = base.clone();
    bad_block.functions[0].blocks[0].terminator.kind = TerminatorKind::Goto(BlockId::from_raw(99));
    assert!(
        messages(&bad_block)
            .iter()
            .any(|message| message.contains("missing basic block"))
    );
}

#[test]
fn validator_rejects_type_and_operator_mutations() {
    let mut program = lower_text("fn main() -> i32 { let x = 1 + 2; x }");
    let statement = program.functions[0].blocks[0]
        .statements
        .iter_mut()
        .find(|statement| {
            matches!(
                statement.kind,
                StatementKind::Assign {
                    value: super::Rvalue {
                        kind: RvalueKind::Binary { .. },
                        ..
                    },
                    ..
                }
            )
        })
        .expect("binary statement");
    let StatementKind::Assign { value, .. } = &mut statement.kind else {
        unreachable!()
    };
    value.ty = Type::Bool;
    assert!(
        messages(&program)
            .iter()
            .any(|message| message.contains("illegal typed binary"))
    );
}

#[test]
fn validator_rejects_reachable_unreachable_and_uninitialized_reads() {
    let base = lower_text("fn main() -> i32 { let x = 1; x }");

    let mut unreachable = base.clone();
    unreachable.functions[0].blocks[0].terminator.kind = TerminatorKind::Unreachable;
    assert!(
        messages(&unreachable)
            .iter()
            .any(|message| message.contains("reachable basic block"))
    );

    let mut uninitialized = base;
    uninitialized.functions[0].blocks[0].statements.remove(0);
    assert!(
        messages(&uninitialized)
            .iter()
            .any(|message| message.contains("uninitialized"))
    );
}

#[test]
fn validator_uses_cfg_intersection_for_definite_initialization() {
    let mut program = lower_text(
        "fn choose(flag: bool) -> i32 { if flag { 1 } else { 2 } }\n\
         fn main() -> i32 { choose(true) }",
    );
    let choose = &mut program.functions[0];
    let result = choose
        .locals
        .iter()
        .find(|local| local.kind == LocalKind::Temporary && local.ty == Type::I32)
        .map(|local| local.id)
        .expect("if result temporary");
    let switch = choose
        .blocks
        .iter()
        .find_map(|block| match block.terminator.kind {
            TerminatorKind::SwitchBool { if_false, .. } => Some(if_false),
            _ => None,
        })
        .expect("if switch");
    let false_block = &mut choose.blocks[switch.index()];
    false_block.statements.retain(|statement| {
        !matches!(statement.kind, StatementKind::Assign { target, .. } if target == result)
    });
    assert!(
        messages(&program)
            .iter()
            .any(|message| message.contains("uninitialized"))
    );
}

fn messages(program: &super::Program) -> Vec<String> {
    validate(program)
        .expect_err("mutated MIR must be invalid")
        .into_iter()
        .map(|error| error.message)
        .collect()
}
