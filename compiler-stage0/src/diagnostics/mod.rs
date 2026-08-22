//! Structured compiler diagnostics.
//!
//! Diagnostics carry source locations as data. Formatting is deliberately kept
//! separate so compiler passes can construct and test errors without depending
//! on a terminal or a particular presentation library.

mod emit;

use std::fmt;

use crate::source::Span;

pub use emit::{PlainRenderer, render};

/// A stable, human-searchable identifier for a diagnostic category.
///
/// Codes are borrowed static strings so subsystems can declare them as
/// constants without allocating on an error path.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DiagnosticCode(&'static str);

impl DiagnosticCode {
    /// Creates a diagnostic code.
    #[must_use]
    pub const fn new(code: &'static str) -> Self {
        Self(code)
    }

    /// Returns the textual form of this code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0)
    }
}

/// The importance and meaning of a diagnostic.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Severity {
    Error,
    Warning,
    Note,
    Help,
}

impl Severity {
    /// Returns the stable lowercase spelling used in plain-text output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Note => "note",
            Self::Help => "help",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The visual role of a source label.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LabelStyle {
    Primary,
    Secondary,
}

/// A message attached to a source range.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Label {
    pub style: LabelStyle,
    pub span: Span,
    pub message: String,
}

impl Label {
    /// Creates a label for the diagnostic's primary source range.
    #[must_use]
    pub fn primary(span: Span, message: impl Into<String>) -> Self {
        Self {
            style: LabelStyle::Primary,
            span,
            message: message.into(),
        }
    }

    /// Creates a label for related source.
    #[must_use]
    pub fn secondary(span: Span, message: impl Into<String>) -> Self {
        Self {
            style: LabelStyle::Secondary,
            span,
            message: message.into(),
        }
    }
}

/// A structured compiler message.
///
/// `primary_span` is mandatory, including for warnings and informational
/// diagnostics. This keeps every diagnostic locatable by construction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: Severity,
    pub message: String,
    pub primary_span: Span,
    pub labels: Vec<Label>,
    pub notes: Vec<String>,
}

impl Diagnostic {
    /// Creates a diagnostic at `primary_span`.
    #[must_use]
    pub fn new(
        code: DiagnosticCode,
        severity: Severity,
        message: impl Into<String>,
        primary_span: Span,
    ) -> Self {
        Self {
            code,
            severity,
            message: message.into(),
            primary_span,
            labels: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Creates an error diagnostic.
    #[must_use]
    pub fn error(code: DiagnosticCode, message: impl Into<String>, primary_span: Span) -> Self {
        Self::new(code, Severity::Error, message, primary_span)
    }

    /// Creates a warning diagnostic.
    #[must_use]
    pub fn warning(code: DiagnosticCode, message: impl Into<String>, primary_span: Span) -> Self {
        Self::new(code, Severity::Warning, message, primary_span)
    }

    /// Adds or replaces the message attached to the primary range.
    #[must_use]
    pub fn with_primary_label(mut self, message: impl Into<String>) -> Self {
        self.set_primary_label(message);
        self
    }

    /// Adds a message attached to a related source range.
    #[must_use]
    pub fn with_secondary_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.add_secondary_label(span, message);
        self
    }

    /// Adds a preconstructed source label.
    #[must_use]
    pub fn with_label(mut self, label: Label) -> Self {
        self.add_label(label);
        self
    }

    /// Adds explanatory text shown after all source labels.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.add_note(note);
        self
    }

    /// Adds or replaces the message attached to the primary range.
    pub fn set_primary_label(&mut self, message: impl Into<String>) {
        let message = message.into();
        if let Some(label) = self
            .labels
            .iter_mut()
            .find(|label| label.style == LabelStyle::Primary && label.span == self.primary_span)
        {
            label.message = message;
        } else {
            self.labels.push(Label::primary(self.primary_span, message));
        }
    }

    /// Adds a message attached to a related source range.
    pub fn add_secondary_label(&mut self, span: Span, message: impl Into<String>) {
        self.labels.push(Label::secondary(span, message));
    }

    /// Adds a preconstructed source label.
    pub fn add_label(&mut self, label: Label) {
        self.labels.push(label);
    }

    /// Adds explanatory text shown after all source labels.
    pub fn add_note(&mut self, note: impl Into<String>) {
        self.notes.push(note.into());
    }
}

#[cfg(test)]
mod tests;
