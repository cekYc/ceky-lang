use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::Utf8Error;

use super::{FileId, Span};

/// A human-facing location within a source file.
///
/// Both fields are one-based. Columns count Unicode scalar values, so they are
/// independent of UTF-8 byte width. Tabs count as one scalar; display-width
/// expansion belongs to diagnostic rendering rather than the source model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineColumn {
    pub line: usize,
    pub column: usize,
}

/// One immutable, validated UTF-8 source file.
#[derive(Clone, Debug)]
pub struct SourceFile {
    id: FileId,
    path: PathBuf,
    text: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    /// Returns the stable ID assigned by the containing source map.
    #[must_use]
    pub const fn id(&self) -> FileId {
        self.id
    }

    /// Returns the path or synthetic name supplied when this file was added.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the final path component, or the full path lossily if no final
    /// component exists.
    #[must_use]
    pub fn name(&self) -> Cow<'_, str> {
        self.path.file_name().map_or_else(
            || self.path.to_string_lossy(),
            |name| name.to_string_lossy(),
        )
    }

    /// Returns the complete validated UTF-8 source text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the source length in UTF-8 bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// Returns whether the source contains no bytes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Returns the text covered by `span` after validating its file, bounds,
    /// and UTF-8 boundaries.
    pub fn slice(&self, span: Span) -> Result<&str, SourceError> {
        if span.file() != self.id {
            return Err(SourceError::SpanFileMismatch {
                expected: self.id,
                actual: span.file(),
            });
        }

        self.validate_offset(span.start())?;
        self.validate_offset(span.end())?;
        Ok(&self.text[span.start()..span.end()])
    }

    /// Maps a UTF-8 byte offset to a one-based line and Unicode-scalar column.
    ///
    /// The offset may equal the file length, allowing locations at EOF. It
    /// must not exceed EOF or split a UTF-8 code point. Newline bytes map to
    /// the end position of their preceding line; both bytes of CRLF therefore
    /// share that logical end position.
    pub fn line_column(&self, offset: usize) -> Result<LineColumn, SourceError> {
        self.validate_offset(offset)?;

        let line_index = self
            .line_starts
            .partition_point(|&start| start as usize <= offset)
            .saturating_sub(1);
        let line_start = self.line_starts[line_index] as usize;
        let content_end = self.line_content_end(line_index);
        let logical_offset = offset.min(content_end);
        let column = self.text[line_start..logical_offset].chars().count() + 1;

        Ok(LineColumn {
            line: line_index + 1,
            column,
        })
    }

    /// Returns the number of logical lines.
    ///
    /// Every source has at least one line; a trailing newline creates a final
    /// empty line.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Returns the half-open byte range of a one-based line, excluding its LF
    /// or CRLF terminator.
    pub fn line_range(&self, line: usize) -> Result<Range<usize>, SourceError> {
        let line_index = self.validate_line(line)?;
        let start = self.line_starts[line_index] as usize;
        Ok(start..self.line_content_end(line_index))
    }

    /// Returns the text of a one-based line without its LF or CRLF terminator.
    pub fn line_text(&self, line: usize) -> Result<&str, SourceError> {
        let range = self.line_range(line)?;
        Ok(&self.text[range])
    }

    fn validate_offset(&self, offset: usize) -> Result<(), SourceError> {
        if offset > self.text.len() {
            return Err(SourceError::OffsetOutOfBounds {
                file: self.id,
                offset,
                len: self.text.len(),
            });
        }
        if !self.text.is_char_boundary(offset) {
            return Err(SourceError::OffsetNotCharBoundary {
                file: self.id,
                offset,
            });
        }
        Ok(())
    }

    fn validate_line(&self, line: usize) -> Result<usize, SourceError> {
        if line == 0 || line > self.line_starts.len() {
            Err(SourceError::LineOutOfBounds {
                file: self.id,
                line,
                line_count: self.line_starts.len(),
            })
        } else {
            Ok(line - 1)
        }
    }

    fn line_content_end(&self, line_index: usize) -> usize {
        let Some(&next_start) = self.line_starts.get(line_index + 1) else {
            return self.text.len();
        };

        let mut end = next_start as usize - 1; // exclude LF
        if end > 0 && self.text.as_bytes()[end - 1] == b'\r' {
            end -= 1;
        }
        end
    }
}

/// An insertion-ordered collection owning all source text for a compilation.
///
/// File IDs are assigned monotonically from zero. Existing files and IDs are
/// never changed when another file is added, even if paths are duplicated.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    /// Creates an empty source map.
    #[must_use]
    pub const fn new() -> Self {
        Self { files: Vec::new() }
    }

    /// Adds already validated UTF-8 text and returns its stable file ID.
    ///
    /// The path may be a real path or a synthetic diagnostic name. Duplicate
    /// paths deliberately create distinct files and distinct IDs.
    pub fn add(
        &mut self,
        path: impl Into<PathBuf>,
        text: impl Into<String>,
    ) -> Result<FileId, SourceError> {
        self.insert(path.into(), text.into())
    }

    /// Validates and adds raw UTF-8 bytes, preserving the precise validation
    /// position in the error on failure.
    pub fn add_bytes(
        &mut self,
        path: impl Into<PathBuf>,
        bytes: impl AsRef<[u8]>,
    ) -> Result<FileId, SourceError> {
        let path = path.into();
        let bytes = bytes.as_ref();
        let text = std::str::from_utf8(bytes).map_err(|error| SourceError::InvalidUtf8 {
            path: path.clone(),
            valid_up_to: error.valid_up_to(),
            error_len: error.error_len(),
        })?;
        self.insert(path, text.to_owned())
    }

    /// Loads, validates, and adds the file at `path`.
    ///
    /// Loading is deterministic with respect to call order; paths are not
    /// canonicalized and an existing matching path is not implicitly reused.
    pub fn load(&mut self, path: impl AsRef<Path>) -> Result<FileId, SourceError> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(|source| SourceError::Io {
            path: path.to_owned(),
            source,
        })?;
        self.add_bytes(path.to_owned(), bytes)
    }

    /// Returns a source file when `id` belongs to this map.
    #[must_use]
    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(id.index())
    }

    /// Returns a source file or a typed invalid-ID error.
    pub fn require(&self, id: FileId) -> Result<&SourceFile, SourceError> {
        self.get(id).ok_or(SourceError::InvalidFileId { id })
    }

    /// Returns the number of files in insertion order.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Returns whether the map contains no source files.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    fn insert(&mut self, path: PathBuf, text: String) -> Result<FileId, SourceError> {
        let len = text.len();
        if len > u32::MAX as usize {
            return Err(SourceError::FileTooLarge {
                path,
                len: len as u64,
                max: u32::MAX,
            });
        }

        let raw_id = u32::try_from(self.files.len()).map_err(|_| SourceError::TooManyFiles {
            count: self.files.len() as u64,
            max: u32::MAX,
        })?;
        let id = FileId::from_raw(raw_id);
        let line_starts = compute_line_starts(&text);
        self.files.push(SourceFile {
            id,
            path,
            text,
            line_starts,
        });
        Ok(id)
    }
}

fn compute_line_starts(text: &str) -> Vec<u32> {
    let mut starts = Vec::with_capacity(text.bytes().filter(|&byte| byte == b'\n').count() + 1);
    starts.push(0);
    for (index, byte) in text.bytes().enumerate() {
        if byte == b'\n' {
            // The source length was checked before this function is called.
            starts.push(u32::try_from(index + 1).expect("checked source length fits in u32"));
        }
    }
    starts
}

/// A source loading, validation, or lookup failure.
#[derive(Debug)]
pub enum SourceError {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    InvalidUtf8 {
        path: PathBuf,
        valid_up_to: usize,
        error_len: Option<usize>,
    },
    FileTooLarge {
        path: PathBuf,
        len: u64,
        max: u32,
    },
    TooManyFiles {
        count: u64,
        max: u32,
    },
    InvalidFileId {
        id: FileId,
    },
    OffsetOutOfBounds {
        file: FileId,
        offset: usize,
        len: usize,
    },
    OffsetNotCharBoundary {
        file: FileId,
        offset: usize,
    },
    LineOutOfBounds {
        file: FileId,
        line: usize,
        line_count: usize,
    },
    SpanFileMismatch {
        expected: FileId,
        actual: FileId,
    },
}

impl SourceError {
    /// Reconstructs the standard-library UTF-8 error shape when this is an
    /// invalid-UTF-8 failure. Primarily useful to preserve low-level details.
    #[must_use]
    pub fn utf8_details(&self) -> Option<(usize, Option<usize>)> {
        match self {
            Self::InvalidUtf8 {
                valid_up_to,
                error_len,
                ..
            } => Some((*valid_up_to, *error_len)),
            _ => None,
        }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => {
                write!(formatter, "failed to read {}: {source}", path.display())
            }
            Self::InvalidUtf8 {
                path,
                valid_up_to,
                error_len,
            } => {
                write!(
                    formatter,
                    "{} is not valid UTF-8 at byte {valid_up_to}",
                    path.display()
                )?;
                if let Some(error_len) = error_len {
                    write!(formatter, " (invalid sequence length {error_len})")?;
                }
                Ok(())
            }
            Self::FileTooLarge { path, len, max } => write!(
                formatter,
                "{} is {len} bytes, exceeding the maximum source size of {max} bytes",
                path.display()
            ),
            Self::TooManyFiles { count, max } => write!(
                formatter,
                "source map contains {count} files, exceeding the maximum of {max}"
            ),
            Self::InvalidFileId { id } => write!(formatter, "unknown source file ID {id}"),
            Self::OffsetOutOfBounds { file, offset, len } => write!(
                formatter,
                "byte offset {offset} is outside file {file}, whose length is {len}"
            ),
            Self::OffsetNotCharBoundary { file, offset } => write!(
                formatter,
                "byte offset {offset} splits a UTF-8 code point in file {file}"
            ),
            Self::LineOutOfBounds {
                file,
                line,
                line_count,
            } => write!(
                formatter,
                "line {line} is outside file {file}, which has {line_count} lines"
            ),
            Self::SpanFileMismatch { expected, actual } => write!(
                formatter,
                "span belongs to file {actual}, not source file {expected}"
            ),
        }
    }
}

impl Error for SourceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

// Keep this import checked by the compiler: SourceError intentionally stores
// Utf8Error's stable fields instead of borrowing an input buffer.
const _: fn(Utf8Error) -> (usize, Option<usize>) = |error| (error.valid_up_to(), error.error_len());
