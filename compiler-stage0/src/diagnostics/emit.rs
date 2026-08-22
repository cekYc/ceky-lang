//! Deterministic plain-text diagnostic rendering.

use std::fmt::Write as _;

use crate::source::{SourceFile, SourceMap, Span};

use super::{Diagnostic, Label, LabelStyle};

/// A reusable plain-text diagnostic renderer.
///
/// Output intentionally contains no ANSI escapes, locale-sensitive text, or
/// platform-specific line endings. This makes it suitable for command output,
/// snapshots, build logs, and tests.
#[derive(Clone, Copy, Debug)]
pub struct PlainRenderer<'sources> {
    sources: &'sources SourceMap,
}

impl<'sources> PlainRenderer<'sources> {
    /// Creates a renderer backed by `sources`.
    #[must_use]
    pub const fn new(sources: &'sources SourceMap) -> Self {
        Self { sources }
    }

    /// Renders one diagnostic without colors.
    ///
    /// Invalid source identifiers and malformed spans are rendered as explicit
    /// placeholders. They never cause this method to panic.
    #[must_use]
    pub fn render(&self, diagnostic: &Diagnostic) -> String {
        let mut output = String::new();

        let _ = writeln!(
            output,
            "{}[{}]: {}",
            diagnostic.severity,
            diagnostic.code,
            escape_inline(&diagnostic.message)
        );

        let primary_label = diagnostic
            .labels
            .iter()
            .position(|label| {
                label.style == LabelStyle::Primary && label.span == diagnostic.primary_span
            })
            .map(|index| (index, &diagnostic.labels[index]));

        match primary_label {
            Some((_, label)) => self.render_label(&mut output, label, true),
            None => self.render_label(
                &mut output,
                &Label::primary(diagnostic.primary_span, ""),
                true,
            ),
        }

        for (index, label) in diagnostic.labels.iter().enumerate() {
            if primary_label.is_some_and(|(primary_index, _)| primary_index == index) {
                continue;
            }
            self.render_label(&mut output, label, false);
        }

        for note in &diagnostic.notes {
            render_note(&mut output, note);
        }

        output
    }

    fn render_label(&self, output: &mut String, label: &Label, is_lead: bool) {
        let arrow = if is_lead { "-->" } else { ":::" };
        let Some(file) = self.sources.get(label.span.file()) else {
            let _ = writeln!(
                output,
                " {arrow} <unknown source {:?}>:{}..{}",
                label.span.file(),
                label.span.start(),
                label.span.end()
            );
            render_detached_label(output, label);
            return;
        };

        let path = escape_inline(&file.path().display().to_string());
        let Some(range) = ValidRange::new(file, label.span) else {
            let _ = writeln!(
                output,
                " {arrow} {path}:<invalid span {}..{}>",
                label.span.start(),
                label.span.end()
            );
            render_detached_label(output, label);
            return;
        };

        let _ = writeln!(
            output,
            " {arrow} {path}:{}:{}",
            range.start.line, range.start.column
        );
        render_source_range(output, file, range, label);
    }
}

/// Renders one diagnostic using deterministic, color-free plain text.
#[must_use]
pub fn render(sources: &SourceMap, diagnostic: &Diagnostic) -> String {
    PlainRenderer::new(sources).render(diagnostic)
}

#[derive(Clone, Copy, Debug)]
struct Position {
    line: usize,
    column: usize,
}

#[derive(Clone, Copy, Debug)]
struct ValidRange {
    start: Position,
    last: Position,
}

impl ValidRange {
    fn new(file: &SourceFile, span: Span) -> Option<Self> {
        let text = file.text();
        let start_offset = span.start();
        let end_offset = span.end();
        if file.slice(span).is_err() {
            return None;
        }

        let start = file.line_column(start_offset).ok()?;
        let start = Position {
            line: start.line,
            column: start.column,
        };
        if start_offset == end_offset {
            return Some(Self { start, last: start });
        }

        let last_offset = text[..end_offset].char_indices().next_back()?.0;
        let last = file.line_column(last_offset).ok()?;
        Some(Self {
            start,
            last: Position {
                line: last.line,
                column: last.column,
            },
        })
    }
}

fn render_source_range(output: &mut String, file: &SourceFile, range: ValidRange, label: &Label) {
    let line_number_width = range.last.line.to_string().len();
    let empty_gutter = " ".repeat(line_number_width);
    let _ = writeln!(output, " {empty_gutter} |");

    for line_number in range.start.line..=range.last.line {
        let Ok(line_text) = file.line_text(line_number) else {
            // The range was already validated, so this can only indicate an
            // internal source-index inconsistency. Keep rendering safely.
            let _ = writeln!(output, " {empty_gutter} | <source line unavailable>");
            break;
        };

        let _ = writeln!(output, " {line_number:>line_number_width$} | {line_text}");

        let first_column = if line_number == range.start.line {
            range.start.column
        } else {
            1
        };
        let final_column = if line_number == range.last.line {
            range.last.column.saturating_add(1)
        } else {
            line_text.chars().count().saturating_add(1)
        };
        let marker_count = final_column.saturating_sub(first_column).max(1);
        let padding = marker_padding(line_text, first_column);
        let marker = match label.style {
            LabelStyle::Primary => '^',
            LabelStyle::Secondary => '-',
        };

        let _ = write!(
            output,
            " {empty_gutter} | {padding}{}",
            marker.to_string().repeat(marker_count)
        );
        if line_number == range.last.line && !label.message.is_empty() {
            let _ = write!(output, " {}", escape_inline(&label.message));
        }
        output.push('\n');
    }

    let _ = writeln!(output, " {empty_gutter} |");
}

fn marker_padding(line: &str, first_column: usize) -> String {
    let wanted = first_column.saturating_sub(1);
    let mut padding = String::with_capacity(wanted);
    let mut copied = 0;
    for character in line.chars().take(wanted) {
        padding.push(if character == '\t' { '\t' } else { ' ' });
        copied += 1;
    }
    padding.extend(std::iter::repeat_n(' ', wanted.saturating_sub(copied)));
    padding
}

fn render_detached_label(output: &mut String, label: &Label) {
    let kind = match label.style {
        LabelStyle::Primary => "primary",
        LabelStyle::Secondary => "secondary",
    };
    if label.message.is_empty() {
        let _ = writeln!(output, "  = {kind} source location");
    } else {
        let _ = writeln!(output, "  = {kind}: {}", escape_inline(&label.message));
    }
}

fn render_note(output: &mut String, note: &str) {
    let mut lines = note.lines();
    let first = lines.next().unwrap_or_default();
    let _ = writeln!(output, "  = note: {first}");
    for line in lines {
        let _ = writeln!(output, "          {line}");
    }
}

fn escape_inline(text: &str) -> String {
    text.replace('\r', "\\r").replace('\n', "\\n")
}
