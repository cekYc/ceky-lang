use std::error::Error;
use std::fmt;

/// A stable identity assigned to a source file by [`super::SourceMap`].
///
/// IDs are zero-based, monotonically assigned in insertion order, and never
/// reused for the lifetime of their source map. A raw ID is not proof that the
/// corresponding file exists; use [`super::SourceMap::get`] to validate it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(u32);

impl FileId {
    /// Constructs an ID from its serialized representation.
    ///
    /// This does not validate the ID against any particular source map.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Self {
        Self(raw)
    }

    /// Returns the stable serialized representation of this ID.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }

    /// Returns the ID as an index suitable for source-map lookup.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for FileId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("FileId").field(&self.0).finish()
    }
}

impl fmt::Display for FileId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// A validated half-open byte range in one source file.
///
/// `start <= end` is guaranteed, and both offsets fit in `u32`. A span does
/// not by itself guarantee that its file exists, that its end is within that
/// file, or that its offsets lie on UTF-8 boundaries. Source-dependent checks
/// are performed by [`super::SourceFile::slice`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    file: FileId,
    start: u32,
    end: u32,
}

impl Span {
    /// Constructs the half-open range `[start, end)` for `file`.
    ///
    /// Construction fails if the range is reversed or either offset cannot be
    /// represented by the source model.
    pub fn new(file: FileId, start: usize, end: usize) -> Result<Self, SpanError> {
        if start > end {
            return Err(SpanError::Reversed { start, end });
        }

        let start =
            u32::try_from(start).map_err(|_| SpanError::OffsetTooLarge { offset: start })?;
        let end = u32::try_from(end).map_err(|_| SpanError::OffsetTooLarge { offset: end })?;
        Ok(Self { file, start, end })
    }

    /// Constructs an empty span at `offset`.
    pub fn at(file: FileId, offset: usize) -> Result<Self, SpanError> {
        Self::new(file, offset, offset)
    }

    /// Returns the source file containing this span.
    #[must_use]
    pub const fn file(self) -> FileId {
        self.file
    }

    /// Returns the inclusive byte offset at which this span begins.
    #[must_use]
    pub const fn start(self) -> usize {
        self.start as usize
    }

    /// Returns the exclusive byte offset at which this span ends.
    #[must_use]
    pub const fn end(self) -> usize {
        self.end as usize
    }

    /// Returns the span length in bytes.
    #[must_use]
    pub const fn len(self) -> usize {
        (self.end - self.start) as usize
    }

    /// Returns whether this span contains no bytes.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// Returns the smallest span covering `self` and `other`.
    ///
    /// Spans need not overlap, but they must refer to the same source file.
    pub fn merge(self, other: Self) -> Result<Self, SpanError> {
        if self.file != other.file {
            return Err(SpanError::DifferentFiles {
                first: self.file,
                second: other.file,
            });
        }

        Ok(Self {
            file: self.file,
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        })
    }
}

impl fmt::Debug for Span {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Span")
            .field("file", &self.file)
            .field("start", &self.start)
            .field("end", &self.end)
            .finish()
    }
}

impl fmt::Display for Span {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}..{}", self.file, self.start, self.end)
    }
}

/// A failure to construct or combine a source span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanError {
    /// The start of a range was greater than its end.
    Reversed { start: usize, end: usize },
    /// An offset exceeded the source model's `u32` representation.
    OffsetTooLarge { offset: usize },
    /// An operation attempted to combine spans from different files.
    DifferentFiles { first: FileId, second: FileId },
}

impl fmt::Display for SpanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reversed { start, end } => {
                write!(formatter, "span start {start} is after span end {end}")
            }
            Self::OffsetTooLarge { offset } => write!(
                formatter,
                "source offset {offset} exceeds the maximum representable offset {}",
                u32::MAX
            ),
            Self::DifferentFiles { first, second } => {
                write!(
                    formatter,
                    "cannot combine spans from files {first} and {second}"
                )
            }
        }
    }
}

impl Error for SpanError {}
