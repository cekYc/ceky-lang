//! Source ownership, stable file identities, and source locations.
//!
//! All offsets in this module are UTF-8 byte offsets. Human-facing positions
//! are one-based and count Unicode scalar values rather than bytes.

mod source_map;
mod span;

pub use source_map::{LineColumn, SourceError, SourceFile, SourceMap};
pub use span::{FileId, Span, SpanError};

#[cfg(test)]
mod tests;
