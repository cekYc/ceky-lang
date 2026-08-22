use crate::ast::{ExprKind, Item, StmtKind, dump};
use crate::lexer::lex;
use crate::source::SourceMap;

fn parse_text(text: &str) -> (super::ParseOutput, Vec<crate::diagnostics::Diagnostic>) {
    let mut sources = SourceMap::new();
    let id = sources.add("test.lang", text).expect("valid test source");
    let source = sources.get(id).expect("inserted source");
    let lexed = lex(source);
    (super::parse(source, &lexed.tokens), lexed.diagnostics)
}

#[test]
fn parses_empty_source() {
    let (parsed, lexical) = parse_text("");
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty());
    assert!(parsed.ast.items.is_empty());
}

#[test]
fn parses_function_skeleton_and_owned_names() {
    let (parsed, lexical) = parse_text("fn add(left: i32, right: i32) -> i32 { left + right }");
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    assert_eq!(function.name.text, "add");
    assert_eq!(function.parameters.len(), 2);
    assert_eq!(function.parameters[0].ty.name, "i32");
    assert_eq!(
        function.return_type.as_ref().map(|ty| ty.name.as_str()),
        Some("i32")
    );
    assert!(function.body.tail.is_some());
}

#[test]
fn pratt_parser_respects_precedence_and_associativity() {
    let (parsed, lexical) = parse_text("fn f() { result = 1 + 2 * 3 == 7 || false }");
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    let expression = function.body.tail.as_ref().expect("tail expression");
    let ExprKind::Assign { value, .. } = &expression.kind else {
        panic!("expected assignment: {expression:?}");
    };
    assert!(matches!(
        value.kind,
        ExprKind::Binary {
            op: crate::ast::BinaryOp::LogicalOr,
            ..
        }
    ));

    let (parsed, _) = parse_text("fn f() { a = b = 1 }");
    let Item::Function(function) = &parsed.ast.items[0];
    let ExprKind::Assign { value, .. } = &function.body.tail.as_ref().expect("tail").kind else {
        panic!("outer assignment expected");
    };
    assert!(matches!(value.kind, ExprKind::Assign { .. }));
}

#[test]
fn parses_statements_calls_and_if_expression() {
    let source = concat!(
        "fn choose(flag: bool) -> i32 {",
        "let mut value: i32 = call(1, 2);",
        "while flag { value += 1; }",
        "if flag { return value } else { 0 }",
        "}"
    );
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    assert!(matches!(
        function.body.statements[0].kind,
        StmtKind::Let { mutable: true, .. }
    ));
    assert!(matches!(
        function.body.statements[1].kind,
        StmtKind::While { .. }
    ));
    assert!(matches!(
        function.body.tail.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::If { .. })
    ));
}

#[test]
fn declarations_and_returns_do_not_require_semicolons() {
    let source = "fn f() -> i32 { let first = 1 let second = 2 return first + second }";
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    assert_eq!(function.body.statements.len(), 3);
    assert!(matches!(
        function.body.statements[0].kind,
        StmtKind::Let { .. }
    ));
    assert!(matches!(
        function.body.statements[1].kind,
        StmtKind::Let { .. }
    ));
    assert!(matches!(
        function.body.statements[2].kind,
        StmtKind::Return(Some(_))
    ));
}

#[test]
fn parenthesized_expression_preserves_the_inner_leaf_span() {
    let source = "fn f() { (name) }";
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    let group = function.body.tail.as_ref().expect("group is the tail");
    let ExprKind::Group(inner) = &group.kind else {
        panic!("expected a group: {group:?}");
    };
    assert_eq!(&source[group.span.start()..group.span.end()], "(name)");
    assert_eq!(&source[inner.span.start()..inner.span.end()], "name");
}

#[test]
fn reserved_future_control_flow_is_rejected_in_v0_0() {
    for keyword in ["for", "break", "continue"] {
        let source = format!("fn f() {{ {keyword}; 42 }}");
        let (parsed, lexical) = parse_text(&source);
        assert!(lexical.is_empty());
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code.as_str() == "P0005"),
            "{keyword} must remain outside the v0.0 AST"
        );
        let Item::Function(function) = &parsed.ast.items[0];
        assert!(matches!(
            function
                .body
                .tail
                .as_ref()
                .map(|expression| &expression.kind),
            Some(ExprKind::Number { .. })
        ));
    }
}

#[test]
fn braced_control_flow_is_grammar_delimited_without_a_semicolon() {
    let source = "fn f(flag: bool) { if flag { call(); } let value = 1 value }";
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    assert!(matches!(
        function.body.statements[0].kind,
        StmtKind::Expr(crate::ast::Expr {
            kind: ExprKind::If { .. },
            ..
        })
    ));
    assert!(matches!(
        function.body.statements[1].kind,
        StmtKind::Let { .. }
    ));
}

#[test]
fn optional_control_flow_semicolons_are_consumed_as_delimiters() {
    let source = "fn f(flag: bool) { while flag {}; if flag {}; { 1; }; 0 }";
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.ast.items[0];
    assert_eq!(function.body.statements.len(), 3);
    assert!(matches!(
        function.body.statements[0].kind,
        StmtKind::While { .. }
    ));
    assert!(matches!(
        function.body.statements[1].kind,
        StmtKind::Expr(crate::ast::Expr {
            kind: ExprKind::If { .. },
            ..
        })
    ));
    assert!(matches!(
        function.body.statements[2].kind,
        StmtKind::Expr(crate::ast::Expr {
            kind: ExprKind::Block(_),
            ..
        })
    ));
}

#[test]
fn every_syntax_diagnostic_has_a_span_including_eof() {
    for source in [
        "wat",
        "fn",
        "fn f(",
        "fn f() { let = 1; }",
        "fn f() { (1 + }",
    ] {
        let (parsed, _) = parse_text(source);
        assert!(
            !parsed.diagnostics.is_empty(),
            "expected error for {source:?}"
        );
        assert!(parsed.diagnostics.iter().all(|diagnostic| {
            diagnostic.primary_span.start() <= diagnostic.primary_span.end()
                && diagnostic.primary_span.end() <= source.len()
        }));
    }
}

#[test]
fn recovers_at_the_next_depth_zero_function() {
    let source = "fn broken( { 1; } fn good() -> i32 { 42 }";
    let (parsed, lexical) = parse_text(source);
    assert!(lexical.is_empty());
    assert!(!parsed.diagnostics.is_empty());
    assert_eq!(parsed.ast.items.len(), 1);
    let Item::Function(function) = &parsed.ast.items[0];
    assert_eq!(function.name.text, "good");
}

#[test]
fn local_recovery_keeps_the_surrounding_declaration() {
    let source = "fn f() { let = 1; 42 }";
    let (parsed, _) = parse_text(source);
    assert!(!parsed.diagnostics.is_empty());
    assert_eq!(parsed.ast.items.len(), 1);
    let Item::Function(function) = &parsed.ast.items[0];
    assert!(matches!(
        function.body.tail.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Number { .. })
    ));
}

#[test]
fn ast_dump_is_deterministic_and_includes_spans() {
    let source = "fn answer() -> i32 { 42 }";
    let (parsed, _) = parse_text(source);
    let first = dump(&parsed.ast);
    assert_eq!(first, dump(&parsed.ast));
    assert!(first.contains(&format!("SourceFile @0:0..{}", source.len())));
    assert!(first.contains("Function \"answer\""));
    assert!(first.contains("ReturnType \"i32\""));
    assert!(first.contains("Integer \"42\""));
}

#[test]
fn malformed_corpus_terminates_and_returns_an_ast() {
    for source in [
        "}",
        "fn fn fn",
        "fn a((((((((",
        "fn f() { if if if }",
        "fn f() { for x { } } fn g() {}",
        "fn f() { let x = (((((((1; }",
    ] {
        let (parsed, _) = parse_text(source);
        assert!(parsed.ast.span.end() <= source.len(), "{source:?}");
    }
}

#[test]
fn excessive_nesting_is_a_located_error_not_a_stack_overflow() {
    let sources = [
        format!("fn f() {{ {}1{} }}", "(".repeat(512), ")".repeat(512)),
        format!("fn f() {{ {}true }}", "!".repeat(512)),
        format!(
            "fn f() {{ {}1 }}",
            (0..512).map(|_| "value = ").collect::<String>()
        ),
        format!("fn f() {{ {}0 }}", "if true { 0 } else ".repeat(512)),
    ];

    for source in sources {
        let (parsed, lexical) = parse_text(&source);
        assert!(lexical.is_empty());
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code.as_str() == "P0006"),
            "expected a nesting-limit diagnostic"
        );
        assert!(parsed.diagnostics.iter().all(|diagnostic| {
            diagnostic.primary_span.start() <= diagnostic.primary_span.end()
                && diagnostic.primary_span.end() <= source.len()
        }));
    }
}

#[test]
fn excessive_flat_expression_complexity_is_located_and_bounded() {
    let source = format!(
        "fn f() {{ {} }}",
        (0..20_000).map(|_| "value + ").collect::<String>() + "value"
    );
    let (parsed, lexical) = parse_text(&source);
    assert!(lexical.is_empty());
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_str() == "P0006")
    );
}
