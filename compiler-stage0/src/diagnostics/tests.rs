use super::*;

use crate::source::{FileId, SourceMap, Span};

const PAR_EXPECTED_ITEM: DiagnosticCode = DiagnosticCode::new("PAR001");

#[test]
fn diagnostic_builder_preserves_structured_data() {
    let span = Span::new(FileId::from_raw(7), 2, 5).expect("ordered span");
    let related = Span::at(FileId::from_raw(7), 9).expect("point span");
    let diagnostic = Diagnostic::warning(PAR_EXPECTED_ITEM, "unused binding", span)
        .with_primary_label("this binding")
        .with_secondary_label(related, "last use")
        .with_note("prefix it with an underscore");

    assert_eq!(diagnostic.code.as_str(), "PAR001");
    assert_eq!(diagnostic.severity, Severity::Warning);
    assert_eq!(diagnostic.message, "unused binding");
    assert_eq!(diagnostic.primary_span, span);
    assert_eq!(
        diagnostic.labels,
        vec![
            Label::primary(span, "this binding"),
            Label::secondary(related, "last use")
        ]
    );
    assert_eq!(diagnostic.notes, vec!["prefix it with an underscore"]);
}

#[test]
fn renders_single_line_diagnostic_exactly() {
    let mut sources = SourceMap::new();
    let file = sources
        .add("single.lang", "let answer = 42;\n")
        .expect("valid source");
    let span = Span::new(file, 4, 10).expect("ordered span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "expected type annotation", span)
        .with_primary_label("binding needs a type");

    let rendered = render(&sources, &diagnostic);

    assert_eq!(
        rendered,
        concat!(
            "error[PAR001]: expected type annotation\n",
            " --> single.lang:1:5\n",
            "   |\n",
            " 1 | let answer = 42;\n",
            "   |     ^^^^^^ binding needs a type\n",
            "   |\n",
        )
    );
}

#[test]
fn renders_multiline_primary_range_exactly() {
    let source = "if ready {\n    work()\n}\n";
    let mut sources = SourceMap::new();
    let file = sources.add("multiline.lang", source).expect("valid source");
    let end = source.rfind('}').expect("closing brace") + 1;
    let span = Span::new(file, 3, end).expect("ordered span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "invalid conditional", span)
        .with_primary_label("condition and body");

    assert_eq!(
        render(&sources, &diagnostic),
        concat!(
            "error[PAR001]: invalid conditional\n",
            " --> multiline.lang:1:4\n",
            "   |\n",
            " 1 | if ready {\n",
            "   |    ^^^^^^^\n",
            " 2 |     work()\n",
            "   | ^^^^^^^^^^\n",
            " 3 | }\n",
            "   | ^ condition and body\n",
            "   |\n",
        )
    );
}

#[test]
fn unicode_before_span_uses_scalar_column_not_byte_column() {
    let source = "let şehir = 1;\n";
    let mut sources = SourceMap::new();
    let file = sources
        .add("unicode.lang", source)
        .expect("valid UTF-8 source");
    let start = source.find('1').expect("numeric literal");
    let span = Span::new(file, start, start + 1).expect("ordered span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "unexpected literal", span)
        .with_primary_label("remove this");
    let rendered = render(&sources, &diagnostic);

    assert!(rendered.contains(" --> unicode.lang:1:13\n"));
    assert!(rendered.contains(" 1 | let şehir = 1;\n"));
    assert!(rendered.contains("   |             ^ remove this\n"));
    assert_eq!(rendered, PlainRenderer::new(&sources).render(&diagnostic));
}

#[test]
fn renders_cross_file_secondary_label_and_notes_in_order() {
    let mut sources = SourceMap::new();
    let main_file = sources
        .add("main.lang", "use missing;\n")
        .expect("valid source");
    let defs_file = sources
        .add("defs.lang", "let present = 1;\n")
        .expect("valid source");
    let primary = Span::new(main_file, 4, 11).expect("ordered span");
    let secondary = Span::new(defs_file, 4, 11).expect("ordered span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "unknown name", primary)
        .with_primary_label("not found")
        .with_secondary_label(secondary, "similarly named binding")
        .with_note("names are file scoped")
        .with_note("check the spelling");

    assert_eq!(
        render(&sources, &diagnostic),
        concat!(
            "error[PAR001]: unknown name\n",
            " --> main.lang:1:5\n",
            "   |\n",
            " 1 | use missing;\n",
            "   |     ^^^^^^^ not found\n",
            "   |\n",
            " ::: defs.lang:1:5\n",
            "   |\n",
            " 1 | let present = 1;\n",
            "   |     ------- similarly named binding\n",
            "   |\n",
            "  = note: names are file scoped\n",
            "  = note: check the spelling\n",
        )
    );
}

#[test]
fn renders_empty_span_at_eof_on_trailing_empty_line() {
    let source = "fn main() {}\n";
    let mut sources = SourceMap::new();
    let file = sources.add("eof.lang", source).expect("valid source");
    let eof = Span::at(file, source.len()).expect("point span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "expected declaration", eof)
        .with_primary_label("insert it here");

    assert_eq!(
        render(&sources, &diagnostic),
        concat!(
            "error[PAR001]: expected declaration\n",
            " --> eof.lang:2:1\n",
            "   |\n",
            " 2 | \n",
            "   | ^ insert it here\n",
            "   |\n",
        )
    );
}

#[test]
fn unknown_source_id_is_reported_without_panicking() {
    let sources = SourceMap::new();
    let orphan = Span::at(FileId::from_raw(u32::MAX), 7).expect("point span");
    let diagnostic = Diagnostic::error(DiagnosticCode::new("INT001"), "orphan diagnostic", orphan);

    assert_eq!(
        render(&sources, &diagnostic),
        concat!(
            "error[INT001]: orphan diagnostic\n",
            " --> <unknown source FileId(4294967295)>:7..7\n",
            "  = primary source location\n",
        )
    );
}

#[test]
fn invalid_bounds_and_non_boundary_offsets_are_safe() {
    let mut sources = SourceMap::new();
    let file = sources.add("bad-span.lang", "ş").expect("valid source");

    let out_of_bounds = Span::new(file, 7, 9).expect("ordered span");
    let out_of_bounds_diagnostic = Diagnostic::error(
        DiagnosticCode::new("INT002"),
        "out of bounds",
        out_of_bounds,
    )
    .with_primary_label("bad range");
    let out_of_bounds_rendered = render(&sources, &out_of_bounds_diagnostic);
    assert!(out_of_bounds_rendered.contains("bad-span.lang:<invalid span 7..9>"));
    assert!(out_of_bounds_rendered.contains("  = primary: bad range\n"));

    let inside_code_point = Span::at(file, 1).expect("point span");
    let boundary_diagnostic = Diagnostic::error(
        DiagnosticCode::new("INT003"),
        "invalid UTF-8 boundary",
        inside_code_point,
    );
    let boundary_rendered = render(&sources, &boundary_diagnostic);
    assert!(boundary_rendered.contains("bad-span.lang:<invalid span 1..1>"));
    assert!(boundary_rendered.contains("  = primary source location\n"));
}

#[test]
fn crlf_and_multiline_note_render_deterministically() {
    let source = "first\r\nsecond\r\n";
    let mut sources = SourceMap::new();
    let file = sources.add("windows.lang", source).expect("valid source");
    let start = source.find("second").expect("second line");
    let span = Span::new(file, start, start + "second".len()).expect("ordered span");
    let diagnostic = Diagnostic::error(PAR_EXPECTED_ITEM, "bad\nline", span)
        .with_primary_label("here")
        .with_note("first note line\ncontinuation");
    let rendered = render(&sources, &diagnostic);

    assert!(rendered.starts_with("error[PAR001]: bad\\nline\n --> windows.lang:2:1\n"));
    assert!(rendered.contains(" 2 | second\n"));
    assert!(rendered.ends_with("  = note: first note line\n          continuation\n"));
    assert_eq!(rendered, render(&sources, &diagnostic));
}
