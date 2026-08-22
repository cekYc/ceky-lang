use crate::diagnostics::LabelStyle;
use crate::lexer::lex;
use crate::parser::parse;
use crate::source::SourceMap;
use crate::types::Type;

use super::{
    DUPLICATE_FUNCTION, DUPLICATE_PARAMETER, FunctionId, LocalId, LocalKind, ResolveOutput,
    ResolvedBlock, ResolvedExpr, ResolvedExprKind, ResolvedName, ResolvedStmtKind,
    ResolvedTypeName, UNKNOWN_TYPE, UNRESOLVED_NAME, resolve, validate,
};

fn resolve_text(text: &str) -> ResolveOutput {
    let mut sources = SourceMap::new();
    let id = sources.add("test.lang", text).expect("valid test source");
    let source = sources.get(id).expect("inserted source");
    let lexed = lex(source);
    assert!(lexed.diagnostics.is_empty(), "{:?}", lexed.diagnostics);
    let parsed = parse(source, &lexed.tokens);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let output = resolve(&parsed.ast);
    assert!(
        validate(&output).is_ok(),
        "resolver produced invalid recovery output: {:?}",
        validate(&output)
    );
    output
}

fn validation_messages(output: &ResolveOutput) -> Vec<String> {
    validate(output)
        .expect_err("mutated output must fail validation")
        .into_iter()
        .map(|error| error.message)
        .collect()
}

fn assert_validation_error(output: &ResolveOutput, expected: &str) {
    let messages = validation_messages(output);
    assert!(
        messages.iter().any(|message| message.contains(expected)),
        "expected validation error containing {expected:?}, got {messages:?}"
    );
}

fn tail(block: &ResolvedBlock) -> &ResolvedExpr {
    block.tail.as_deref().expect("expected a tail expression")
}

fn name(expression: &ResolvedExpr) -> &ResolvedName {
    let ResolvedExprKind::Name(name) = &expression.kind else {
        panic!("expected a resolved name, got {expression:?}");
    };
    name
}

fn call_callee(expression: &ResolvedExpr) -> &ResolvedName {
    let ResolvedExprKind::Call { callee, .. } = &expression.kind else {
        panic!("expected a call, got {expression:?}");
    };
    name(callee)
}

#[test]
fn predeclares_functions_for_forward_calls_and_recursion() {
    let output = resolve_text(concat!("fn first() { later() }", "fn later() { first() }",));
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.functions[0].id, FunctionId::from_raw(0));
    assert_eq!(output.program.functions[1].id, FunctionId::from_raw(1));
    assert_eq!(
        call_callee(tail(&output.program.functions[0].body)),
        &ResolvedName::Function(FunctionId::from_raw(1))
    );
    assert_eq!(
        call_callee(tail(&output.program.functions[1].body)),
        &ResolvedName::Function(FunctionId::from_raw(0))
    );
}

#[test]
fn duplicate_functions_have_fresh_ids_but_lookup_keeps_first_declaration() {
    let source = "fn same() { same() } fn same() { same() }";
    let output = resolve_text(source);
    assert_eq!(output.program.functions.len(), 2);
    assert_eq!(output.program.functions[0].id, FunctionId::from_raw(0));
    assert_eq!(output.program.functions[1].id, FunctionId::from_raw(1));
    for function in &output.program.functions {
        assert_eq!(
            call_callee(tail(&function.body)),
            &ResolvedName::Function(FunctionId::from_raw(0))
        );
    }

    let diagnostic = output
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == DUPLICATE_FUNCTION)
        .expect("duplicate diagnostic");
    assert_eq!(
        &source[diagnostic.primary_span.start()..diagnostic.primary_span.end()],
        "same"
    );
    assert!(diagnostic.labels.iter().any(|label| {
        label.style == LabelStyle::Secondary
            && &source[label.span.start()..label.span.end()] == "same"
            && label.span.start() < diagnostic.primary_span.start()
    }));
}

#[test]
fn duplicate_parameters_are_diagnosed_and_references_select_the_first() {
    let source = "fn f(value: i32, value: i64) -> i32 { value }";
    let output = resolve_text(source);
    assert_eq!(output.program.locals.len(), 2);
    assert_eq!(output.program.locals[0].id, LocalId::from_raw(0));
    assert_eq!(output.program.locals[1].id, LocalId::from_raw(1));
    assert_eq!(
        name(tail(&output.program.functions[0].body)),
        &ResolvedName::Local(LocalId::from_raw(0))
    );

    let diagnostic = output
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code == DUPLICATE_PARAMETER)
        .expect("duplicate diagnostic");
    assert_eq!(
        &source[diagnostic.primary_span.start()..diagnostic.primary_span.end()],
        "value"
    );
    assert_eq!(
        diagnostic
            .labels
            .iter()
            .filter(|label| label.style == LabelStyle::Secondary)
            .count(),
        1
    );
}

#[test]
fn each_let_shadows_only_after_its_initializer() {
    let output = resolve_text("fn f(x: i32) -> i32 { let x = x; let x = x; x }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.locals.len(), 3);

    let body = &output.program.functions[0].body;
    let ResolvedStmtKind::Let {
        id: first,
        initializer: first_initializer,
        ..
    } = &body.statements[0].kind
    else {
        panic!("first let expected");
    };
    let ResolvedStmtKind::Let {
        id: second,
        initializer: second_initializer,
        ..
    } = &body.statements[1].kind
    else {
        panic!("second let expected");
    };

    assert_eq!(*first, LocalId::from_raw(1));
    assert_eq!(*second, LocalId::from_raw(2));
    assert_eq!(
        name(first_initializer),
        &ResolvedName::Local(LocalId::from_raw(0))
    );
    assert_eq!(
        name(second_initializer),
        &ResolvedName::Local(LocalId::from_raw(1))
    );
    assert_eq!(name(tail(body)), &ResolvedName::Local(LocalId::from_raw(2)));
}

#[test]
fn nested_scope_shadowing_restores_the_outer_binding() {
    let output = resolve_text("fn f(x: i32) -> i32 { { let x = x; x }; x }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let body = &output.program.functions[0].body;
    let ResolvedStmtKind::Expr(block_expression) = &body.statements[0].kind else {
        panic!("block expression statement expected");
    };
    let ResolvedExprKind::Block(inner) = &block_expression.kind else {
        panic!("inner block expected");
    };
    let ResolvedStmtKind::Let { initializer, .. } = &inner.statements[0].kind else {
        panic!("inner let expected");
    };
    assert_eq!(
        name(initializer),
        &ResolvedName::Local(LocalId::from_raw(0))
    );
    assert_eq!(
        name(tail(inner)),
        &ResolvedName::Local(LocalId::from_raw(1))
    );
    assert_eq!(name(tail(body)), &ResolvedName::Local(LocalId::from_raw(0)));
}

#[test]
fn a_binding_is_not_visible_after_its_lexical_block() {
    let source = "fn f() { { let hidden = 1; hidden }; hidden }";
    let output = resolve_text(source);
    let diagnostics: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == UNRESOLVED_NAME)
        .collect();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        &source[diagnostics[0].primary_span.start()..diagnostics[0].primary_span.end()],
        "hidden"
    );
    assert_eq!(
        name(tail(&output.program.functions[0].body)),
        &ResolvedName::Unresolved("hidden".to_owned())
    );
}

#[test]
fn parameters_do_not_leak_between_functions() {
    let source = "fn first(x: i32) { x } fn second() { x }";
    let output = resolve_text(source);
    assert_eq!(
        name(tail(&output.program.functions[0].body)),
        &ResolvedName::Local(LocalId::from_raw(0))
    );
    assert_eq!(
        name(tail(&output.program.functions[1].body)),
        &ResolvedName::Unresolved("x".to_owned())
    );
    assert_eq!(
        output
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.code == UNRESOLVED_NAME)
            .count(),
        1
    );
    assert_eq!(
        &source
            [output.diagnostics[0].primary_span.start()..output.diagnostics[0].primary_span.end()],
        "x"
    );
}

#[test]
fn unresolved_names_are_located_in_values_callees_and_assignment_targets() {
    let source = concat!(
        "fn f() {",
        "missing;",
        "missing_call();",
        "missing_target = missing_value;",
        "}",
    );
    let output = resolve_text(source);
    let actual: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == UNRESOLVED_NAME)
        .map(|diagnostic| &source[diagnostic.primary_span.start()..diagnostic.primary_span.end()])
        .collect();
    assert_eq!(
        actual,
        ["missing", "missing_call", "missing_target", "missing_value"]
    );
}

#[test]
fn assignment_target_and_value_use_resolved_local_ids() {
    let output = resolve_text("fn f(x: i32) { let mut y = x; y = x }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    let ResolvedExprKind::Assign { target, value, .. } =
        &tail(&output.program.functions[0].body).kind
    else {
        panic!("assignment expected");
    };
    assert_eq!(name(target), &ResolvedName::Local(LocalId::from_raw(1)));
    assert_eq!(name(value), &ResolvedName::Local(LocalId::from_raw(0)));
}

#[test]
fn a_local_shadows_a_function_even_in_callee_position() {
    let output = resolve_text("fn target() {} fn f() { let target = 1; target() }");
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(
        call_callee(tail(&output.program.functions[1].body)),
        &ResolvedName::Local(LocalId::from_raw(0))
    );
}

#[test]
fn all_v0_1_primitive_type_names_are_classified() {
    let names = [
        "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "isize", "usize", "f32", "f64",
        "bool",
    ];
    for (index, type_name) in names.iter().enumerate() {
        let output = resolve_text(&format!(
            "fn f(value: {type_name}) -> {type_name} {{ value }}"
        ));
        assert!(
            !output.has_errors(),
            "{type_name}: {:?}",
            output.diagnostics
        );
        let expected = Type::from_name(type_name).expect("known primitive");
        let parameter = &output.program.functions[0].parameters[0];
        assert_eq!(
            parameter.ty.name,
            ResolvedTypeName::Primitive(expected),
            "primitive at index {index}"
        );
        assert_eq!(expected.name(), *type_name);
    }
}

#[test]
fn unknown_types_are_preserved_for_recovery_and_have_exact_spans() {
    let source = "fn f(value: Widget) -> Result { let x: Missing = 1; x }";
    let output = resolve_text(source);
    let actual: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == UNKNOWN_TYPE)
        .map(|diagnostic| &source[diagnostic.primary_span.start()..diagnostic.primary_span.end()])
        .collect();
    assert_eq!(actual, ["Widget", "Result", "Missing"]);

    let function = &output.program.functions[0];
    assert_eq!(
        function.parameters[0].ty.name,
        ResolvedTypeName::Unresolved("Widget".to_owned())
    );
    assert_eq!(
        function.return_type.as_ref().map(|ty| &ty.name),
        Some(&ResolvedTypeName::Unresolved("Result".to_owned()))
    );
    let ResolvedStmtKind::Let { ty: Some(ty), .. } = &function.body.statements[0].kind else {
        panic!("typed let expected");
    };
    assert_eq!(ty.name, ResolvedTypeName::Unresolved("Missing".to_owned()));
}

#[test]
fn local_metadata_is_dense_stable_and_records_ownership_and_mutability() {
    let output = resolve_text(concat!(
        "fn first(parameter: i32) { let mut value = parameter; value }",
        "fn second() { let value = 0; value }",
    ));
    assert!(!output.has_errors(), "{:?}", output.diagnostics);
    assert_eq!(output.program.locals.len(), 3);

    let parameter = output
        .program
        .local(LocalId::from_raw(0))
        .expect("parameter metadata");
    assert_eq!(parameter.owner, FunctionId::from_raw(0));
    assert_eq!(parameter.kind, LocalKind::Parameter);
    assert_eq!(parameter.name, "parameter");
    assert!(!parameter.mutable);

    let first_let = &output.program.locals[1];
    assert_eq!(first_let.id.index(), 1);
    assert_eq!(first_let.owner, FunctionId::from_raw(0));
    assert_eq!(first_let.kind, LocalKind::Let);
    assert!(first_let.mutable);

    let second_let = &output.program.locals[2];
    assert_eq!(second_let.owner, FunctionId::from_raw(1));
    assert!(!second_let.mutable);
    assert_eq!(
        output
            .program
            .function(FunctionId::from_raw(1))
            .map(|function| function.name.as_str()),
        Some("second")
    );
    assert!(output.program.local(LocalId::from_raw(99)).is_none());
    assert!(output.program.function(FunctionId::from_raw(99)).is_none());
}

#[test]
fn while_and_if_bodies_have_independent_lexical_scopes() {
    let source = concat!(
        "fn f(flag: bool) {",
        "while flag { let loop_value = 1; loop_value }",
        "if flag { let branch_value = 2; branch_value } else { 0 };",
        "loop_value; branch_value;",
        "}",
    );
    let output = resolve_text(source);
    let unresolved: Vec<_> = output
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.code == UNRESOLVED_NAME)
        .map(|diagnostic| &source[diagnostic.primary_span.start()..diagnostic.primary_span.end()])
        .collect();
    assert_eq!(unresolved, ["loop_value", "branch_value"]);
}

#[test]
fn id_serialization_and_formatting_are_explicit_and_stable() {
    let function = FunctionId::from_raw(7);
    let local = LocalId::from_raw(11);
    assert_eq!(function.as_u32(), 7);
    assert_eq!(function.index(), 7);
    assert_eq!(function.to_string(), "7");
    assert_eq!(format!("{function:?}"), "FunctionId(7)");
    assert_eq!(local.as_u32(), 11);
    assert_eq!(local.index(), 11);
    assert_eq!(local.to_string(), "11");
    assert_eq!(format!("{local:?}"), "LocalId(11)");
}

#[test]
fn validator_rejects_sparse_ids_and_invalid_local_owners() {
    let original = resolve_text("fn f(x: i32) -> i32 { x }");

    let mut sparse_function = original.clone();
    sparse_function.program.functions[0].id = FunctionId::from_raw(7);
    assert_validation_error(&sparse_function, "function table is not dense");

    let mut sparse_local = original.clone();
    sparse_local.program.locals[0].id = LocalId::from_raw(7);
    assert_validation_error(&sparse_local, "local metadata table is not dense");

    let mut invalid_owner = original;
    invalid_owner.program.locals[0].owner = FunctionId::from_raw(99);
    assert_validation_error(&invalid_owner, "local owner does not name a function");
}

#[test]
fn validator_requires_parameter_declarations_to_match_metadata_exactly() {
    let mut output = resolve_text("fn f(parameter: i32) -> i32 { parameter }");
    let different_span = output.program.functions[0].name_span;
    let metadata = &mut output.program.locals[0];
    metadata.kind = LocalKind::Let;
    metadata.name = "different".to_owned();
    metadata.span = different_span;
    metadata.mutable = true;

    let messages = validation_messages(&output);
    for expected in [
        "parameter metadata has the wrong kind",
        "parameter metadata has a different name",
        "parameter metadata has a different span",
        "parameter metadata is mutable",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(expected)),
            "missing {expected:?} in {messages:?}"
        );
    }
}

#[test]
fn validator_requires_let_declarations_to_match_metadata_exactly() {
    let mut output = resolve_text("fn f() -> i32 { let mut value = 1; value }");
    let different_span = output.program.functions[0].name_span;
    let metadata = &mut output.program.locals[0];
    metadata.kind = LocalKind::Parameter;
    metadata.name = "different".to_owned();
    metadata.span = different_span;
    metadata.mutable = false;

    let messages = validation_messages(&output);
    for expected in [
        "let metadata has the wrong kind",
        "let metadata has a different name",
        "let metadata has a different span",
        "let metadata has different mutability",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(expected)),
            "missing {expected:?} in {messages:?}"
        );
    }
}

#[test]
fn validator_requires_each_local_metadata_entry_to_have_one_declaration() {
    let original = resolve_text("fn f() -> i32 { let value = 1; value }");

    let mut missing = original.clone();
    missing.program.functions[0].body.statements.clear();
    assert_validation_error(&missing, "exactly one declaration, found 0");

    let mut duplicate = original;
    let statement = duplicate.program.functions[0].body.statements[0].clone();
    duplicate.program.functions[0]
        .body
        .statements
        .push(statement);
    assert_validation_error(&duplicate, "exactly one declaration, found 2");
}

#[test]
fn validator_rejects_missing_and_cross_function_local_references() {
    let original = resolve_text(concat!(
        "fn first(value: i32) -> i32 { value }",
        "fn second() -> i32 { 0 }",
    ));

    let mut missing = original.clone();
    missing.program.functions[0]
        .body
        .tail
        .as_mut()
        .expect("tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Local(LocalId::from_raw(99)));
    assert_validation_error(&missing, "missing local");

    let mut foreign = original;
    foreign.program.functions[1]
        .body
        .tail
        .as_mut()
        .expect("tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Local(LocalId::from_raw(0)));
    assert_validation_error(&foreign, "foreign local");
}

#[test]
fn validator_reconstructs_lexical_visibility_for_local_references() {
    let mut future = resolve_text(concat!(
        "fn f() -> i32 {",
        "let first = 1; first;",
        "let later = 2; later",
        "}",
    ));
    let ResolvedStmtKind::Expr(reference) =
        &mut future.program.functions[0].body.statements[1].kind
    else {
        panic!("reference statement expected");
    };
    reference.kind = ResolvedExprKind::Name(ResolvedName::Local(LocalId::from_raw(1)));
    assert_validation_error(&future, "current lexical scope");

    let mut expired = resolve_text(concat!(
        "fn f() -> i32 {",
        "let outer = 0;",
        "{ let inner = 1; inner };",
        "outer",
        "}",
    ));
    expired.program.functions[0]
        .body
        .tail
        .as_mut()
        .expect("outer tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Local(LocalId::from_raw(1)));
    assert_validation_error(&expired, "current lexical scope");

    let mut stale_shadow = resolve_text("fn f() -> i32 { let x = 1; let x = x; x }");
    stale_shadow.program.functions[0]
        .body
        .tail
        .as_mut()
        .expect("shadow tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Local(LocalId::from_raw(0)));
    assert_validation_error(&stale_shadow, "current lexical scope");
}

#[test]
fn validator_rejects_missing_function_references() {
    let mut output = resolve_text("fn callee() {} fn caller() { callee() }");
    let ResolvedExprKind::Call { callee, .. } = &mut output.program.functions[1]
        .body
        .tail
        .as_mut()
        .expect("call tail")
        .kind
    else {
        panic!("call expected");
    };
    callee.kind = ResolvedExprKind::Name(ResolvedName::Function(FunctionId::from_raw(99)));
    assert_validation_error(&output, "missing function");
}

#[test]
fn validator_rejects_function_references_shadowed_by_locals() {
    let mut output = resolve_text("fn target() {} fn caller() { let target = 1; target }");
    output.program.functions[1]
        .body
        .tail
        .as_mut()
        .expect("local tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Function(FunctionId::from_raw(0)));
    assert_validation_error(&output, "shadowed by a lexical local");
}

#[test]
fn validator_rejects_compiler_internal_types_in_source_positions() {
    let mut output =
        resolve_text("fn f(parameter: i32) -> i32 { let value: i32 = parameter; value }");
    output.program.functions[0].parameters[0].ty.name = ResolvedTypeName::Primitive(Type::Unit);
    output.program.functions[0]
        .return_type
        .as_mut()
        .expect("return type")
        .name = ResolvedTypeName::Primitive(Type::Never);
    let ResolvedStmtKind::Let { ty: Some(ty), .. } =
        &mut output.program.functions[0].body.statements[0].kind
    else {
        panic!("typed let expected");
    };
    ty.name = ResolvedTypeName::Primitive(Type::Unit);

    let messages = validation_messages(&output);
    assert_eq!(
        messages
            .iter()
            .filter(|message| message.contains("compiler-internal type"))
            .count(),
        3
    );
}

#[test]
fn validator_forbids_unresolved_sentinels_only_in_clean_output() {
    let mut clean = resolve_text("fn f(value: i32) -> i32 { value }");
    clean.program.functions[0].parameters[0].ty.name =
        ResolvedTypeName::Unresolved("Mystery".to_owned());
    clean.program.functions[0]
        .body
        .tail
        .as_mut()
        .expect("tail")
        .kind = ResolvedExprKind::Name(ResolvedName::Unresolved("missing".to_owned()));
    let messages = validation_messages(&clean);
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unresolved type name"))
    );
    assert!(
        messages
            .iter()
            .any(|message| message.contains("unresolved value name"))
    );

    let recovery = resolve_text("fn f(value: Mystery) { missing }");
    assert!(recovery.has_errors());
    assert!(validate(&recovery).is_ok());
}

#[test]
fn validator_forbids_duplicate_functions_and_parameters_only_when_clean() {
    let mut duplicate_function = resolve_text("fn first() {} fn second() {}");
    duplicate_function.program.functions[1].name = "first".to_owned();
    assert_validation_error(&duplicate_function, "duplicate function `first`");

    let mut duplicate_parameter = resolve_text("fn f(first: i32, second: i32) -> i32 { first }");
    duplicate_parameter.program.functions[0].parameters[1].name = "first".to_owned();
    duplicate_parameter.program.locals[1].name = "first".to_owned();
    assert_validation_error(&duplicate_parameter, "duplicate parameter `first`");

    let recovery = resolve_text("fn same(value: i32, value: i32) {} fn same() {}");
    assert!(recovery.has_errors());
    assert!(validate(&recovery).is_ok());
}

#[test]
fn validation_errors_are_displayable_compiler_bug_reports() {
    let mut output = resolve_text("fn f() {}");
    output.program.functions[0].id = FunctionId::from_raw(1);
    let error = validate(&output).expect_err("sparse identity").remove(0);
    assert!(error.to_string().contains("function table is not dense"));
    let _: &dyn std::error::Error = &error;
}
