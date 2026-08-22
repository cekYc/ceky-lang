use std::error::Error as _;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::{FileId, LineColumn, SourceError, SourceMap, Span, SpanError};

fn source(text: &str) -> (SourceMap, FileId) {
    let mut map = SourceMap::new();
    let id = map.add("test.lang", text).expect("test source should fit");
    (map, id)
}

#[test]
fn empty_source_has_one_empty_line_and_an_eof_position() {
    let (map, id) = source("");
    let file = map.require(id).unwrap();

    assert!(file.is_empty());
    assert_eq!(file.line_count(), 1);
    assert_eq!(file.line_range(1).unwrap(), 0..0);
    assert_eq!(file.line_text(1).unwrap(), "");
    assert_eq!(
        file.line_column(0).unwrap(),
        LineColumn { line: 1, column: 1 }
    );
}

#[test]
fn lf_lines_exclude_terminators_and_preserve_trailing_empty_line() {
    let (map, id) = source("alpha\nbeta\n");
    let file = map.get(id).unwrap();

    assert_eq!(file.line_count(), 3);
    assert_eq!(file.line_range(1).unwrap(), 0..5);
    assert_eq!(file.line_range(2).unwrap(), 6..10);
    assert_eq!(file.line_range(3).unwrap(), 11..11);
    assert_eq!(file.line_text(1).unwrap(), "alpha");
    assert_eq!(file.line_text(2).unwrap(), "beta");
    assert_eq!(file.line_text(3).unwrap(), "");
    assert_eq!(
        file.line_column(5).unwrap(),
        LineColumn { line: 1, column: 6 }
    );
    assert_eq!(
        file.line_column(6).unwrap(),
        LineColumn { line: 2, column: 1 }
    );
}

#[test]
fn crlf_is_one_terminator_and_both_bytes_map_to_line_end() {
    let (map, id) = source("a\r\nß\r\n");
    let file = map.get(id).unwrap();

    assert_eq!(file.line_count(), 3);
    assert_eq!(file.line_range(1).unwrap(), 0..1);
    assert_eq!(file.line_range(2).unwrap(), 3..5);
    assert_eq!(file.line_text(1).unwrap(), "a");
    assert_eq!(file.line_text(2).unwrap(), "ß");
    assert_eq!(
        file.line_column(1).unwrap(),
        LineColumn { line: 1, column: 2 }
    );
    assert_eq!(
        file.line_column(2).unwrap(),
        LineColumn { line: 1, column: 2 }
    );
    assert_eq!(
        file.line_column(3).unwrap(),
        LineColumn { line: 2, column: 1 }
    );
    assert_eq!(
        file.line_column(6).unwrap(),
        LineColumn { line: 2, column: 2 }
    );
    assert_eq!(
        file.line_column(7).unwrap(),
        LineColumn { line: 3, column: 1 }
    );
}

#[test]
fn columns_count_unicode_scalars_and_tabs_as_one() {
    let (map, id) = source("é🙂\tx");
    let file = map.get(id).unwrap();

    assert_eq!(
        file.line_column(0).unwrap(),
        LineColumn { line: 1, column: 1 }
    );
    assert_eq!(
        file.line_column(2).unwrap(),
        LineColumn { line: 1, column: 2 }
    );
    assert_eq!(
        file.line_column(6).unwrap(),
        LineColumn { line: 1, column: 3 }
    );
    assert_eq!(
        file.line_column(7).unwrap(),
        LineColumn { line: 1, column: 4 }
    );
    assert_eq!(
        file.line_column(file.len()).unwrap(),
        LineColumn { line: 1, column: 5 }
    );
}

#[test]
fn eof_after_newline_is_start_of_final_empty_line() {
    let (map, id) = source("x\n");
    let file = map.get(id).unwrap();

    assert_eq!(
        file.line_column(file.len()).unwrap(),
        LineColumn { line: 2, column: 1 }
    );
}

#[test]
fn position_lookup_rejects_out_of_range_and_mid_codepoint_offsets() {
    let (map, id) = source("é");
    let file = map.get(id).unwrap();

    assert!(matches!(
        file.line_column(3),
        Err(SourceError::OffsetOutOfBounds {
            file: error_file,
            offset: 3,
            len: 2
        }) if error_file == id
    ));
    assert!(matches!(
        file.line_column(1),
        Err(SourceError::OffsetNotCharBoundary {
            file: error_file,
            offset: 1
        }) if error_file == id
    ));
    assert!(matches!(
        file.line_range(0),
        Err(SourceError::LineOutOfBounds { line: 0, .. })
    ));
    assert!(matches!(
        file.line_text(2),
        Err(SourceError::LineOutOfBounds {
            line: 2,
            line_count: 1,
            ..
        })
    ));
}

#[test]
fn invalid_utf8_is_rejected_without_mutating_the_map() {
    let mut map = SourceMap::new();
    let error = map.add_bytes("bad.lang", [b'a', 0xff, b'b']).unwrap_err();

    assert_eq!(error.utf8_details(), Some((1, Some(1))));
    assert!(matches!(
        error,
        SourceError::InvalidUtf8 {
            ref path,
            valid_up_to: 1,
            error_len: Some(1)
        } if path == &PathBuf::from("bad.lang")
    ));
    assert!(map.is_empty());
}

#[test]
fn ids_are_stable_monotonic_and_duplicate_paths_remain_distinct() {
    let mut map = SourceMap::new();
    let first = map.add("same.lang", "first").unwrap();
    let second = map.add("same.lang", "second").unwrap();
    let third = map.add("third.lang", "third").unwrap();

    assert_eq!(first, FileId::from_raw(0));
    assert_eq!(second, FileId::from_raw(1));
    assert_eq!(third, FileId::from_raw(2));
    assert_eq!(format!("{second:?}"), "FileId(1)");
    assert_eq!(map.len(), 3);
    assert_eq!(map.get(first).unwrap().text(), "first");
    assert_eq!(map.get(first).unwrap().id(), first);
    assert_eq!(
        map.get(first).unwrap().path().to_string_lossy(),
        "same.lang"
    );
    assert_eq!(map.get(first).unwrap().name(), "same.lang");
    assert_eq!(map.get(second).unwrap().text(), "second");
}

#[test]
fn invalid_ids_have_optional_and_typed_lookup_forms() {
    let map = SourceMap::new();
    let invalid = FileId::from_raw(42);

    assert!(map.get(invalid).is_none());
    assert!(matches!(
        map.require(invalid),
        Err(SourceError::InvalidFileId { id }) if id == invalid
    ));
}

#[test]
fn spans_reject_reversed_and_unrepresentable_ranges() {
    let id = FileId::from_raw(0);

    assert_eq!(
        Span::new(id, 8, 3),
        Err(SpanError::Reversed { start: 8, end: 3 })
    );

    if usize::BITS > 32 {
        let too_large = u32::MAX as usize + 1;
        assert_eq!(
            Span::new(id, too_large, too_large),
            Err(SpanError::OffsetTooLarge { offset: too_large })
        );
    }
}

#[test]
fn span_merge_covers_ranges_in_either_order_and_rejects_other_files() {
    let first_file = FileId::from_raw(1);
    let second_file = FileId::from_raw(2);
    let left = Span::new(first_file, 2, 5).unwrap();
    let right = Span::new(first_file, 8, 13).unwrap();
    let expected = Span::new(first_file, 2, 13).unwrap();

    assert_eq!(left.merge(right).unwrap(), expected);
    assert_eq!(right.merge(left).unwrap(), expected);
    assert_eq!(left.len(), 3);
    assert!(!left.is_empty());
    assert!(Span::at(first_file, 5).unwrap().is_empty());
    assert_eq!(left.file(), first_file);
    assert_eq!(left.start(), 2);
    assert_eq!(left.end(), 5);
    assert_eq!(format!("{left}"), "1:2..5");
    assert_eq!(
        left.merge(Span::new(second_file, 2, 5).unwrap()),
        Err(SpanError::DifferentFiles {
            first: first_file,
            second: second_file
        })
    );
}

#[test]
fn slicing_validates_file_bounds_and_utf8_boundaries() {
    let (map, id) = source("aéz");
    let file = map.get(id).unwrap();

    assert_eq!(file.slice(Span::new(id, 1, 3).unwrap()).unwrap(), "é");
    assert!(matches!(
        file.slice(Span::new(id, 2, 3).unwrap()),
        Err(SourceError::OffsetNotCharBoundary { offset: 2, .. })
    ));
    assert!(matches!(
        file.slice(Span::new(id, 0, 9).unwrap()),
        Err(SourceError::OffsetOutOfBounds { offset: 9, .. })
    ));
    assert!(matches!(
        file.slice(Span::new(FileId::from_raw(99), 0, 0).unwrap()),
        Err(SourceError::SpanFileMismatch { expected, actual })
            if expected == id && actual == FileId::from_raw(99)
    ));
}

#[test]
fn load_reports_io_and_loads_valid_utf8_deterministically() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "langc-stage0-source-{}-{unique}.lang",
        std::process::id()
    ));
    fs::write(&path, "loaded\n").unwrap();

    let mut map = SourceMap::new();
    let first = map.load(&path).unwrap();
    let second = map.load(&path).unwrap();
    fs::remove_file(&path).unwrap();

    assert_eq!(first.as_u32(), 0);
    assert_eq!(second.as_u32(), 1);
    assert_eq!(map.get(first).unwrap().text(), "loaded\n");

    let missing = path.with_extension("missing");
    let error = map.load(&missing).unwrap_err();
    assert!(matches!(error, SourceError::Io { ref path, .. } if path == &missing));
    assert!(error.source().is_some());
    assert_eq!(map.len(), 2);
}
