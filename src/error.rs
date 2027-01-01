//! Structured errors and source spans.
//!
//! Every fallible operation in reptirs returns [`Result<T>`], whose error
//! is a structured [`Error`] carrying a stable machine-readable code
//! ([`ErrorCode`]), a sub-code (`kind`), a human-readable message, the
//! format in play when known, the source [`SourceSpan`] in the input when
//! the parser can report one, and the hazard-limit name and value when the
//! failure was a limit refusal.
//!
//! `Error::to_json` is the wire shape shared by the C ABI (`reptirs_last_error`),
//! the wasm face and the Rust API.

use serde::{Deserialize, Serialize};

/// Broad error category (stable across releases).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// A required argument was missing, malformed or out of range.
    InvalidArgument,
    /// The requested format is unknown or not supported by this surface.
    UnsupportedFormat,
    /// Malformed input: a syntax error in the document.
    Parse,
    /// An I/O error while reading a stream.
    Io,
    /// A hazard limit (size, depth, quad count, time, recursion, results)
    /// was exceeded.
    LimitExceeded,
    /// A well-formed request that this engine does not implement (for
    /// example a named graph serialized to N-Triples, or an unsupported
    /// SHACL/ShEx construct).
    Unsupported,
    /// A remote JSON-LD context was requested while the document loader
    /// policy refuses network access.
    #[serde(rename = "jsonld_remote_context")]
    JsonLdRemoteContext,
    /// A JSON-LD processing error (expansion or toRdf).
    #[serde(rename = "jsonld")]
    JsonLd,
    /// SHACL or ShEx validation could not be performed (malformed shape,
    /// unsupported construct, validation budget exceeded).
    Validation,
    /// An internal panic was caught at a boundary (C ABI / wasm).
    Panic,
    /// An internal invariant failed.
    Internal,
}

impl ErrorCode {
    /// The lowercase snake_case name of the code.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::InvalidArgument => "invalid_argument",
            ErrorCode::UnsupportedFormat => "unsupported_format",
            ErrorCode::Parse => "parse",
            ErrorCode::Io => "io",
            ErrorCode::LimitExceeded => "limit_exceeded",
            ErrorCode::Unsupported => "unsupported",
            ErrorCode::JsonLdRemoteContext => "jsonld_remote_context",
            ErrorCode::JsonLd => "jsonld",
            ErrorCode::Validation => "validation",
            ErrorCode::Panic => "panic",
            ErrorCode::Internal => "internal",
        }
    }
}

/// A position in a source document.
///
/// `line` and `column` are 1-based (column is counted in Unicode scalar
/// values); `offset` is the 0-based byte offset from the start of the
/// input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourcePosition {
    /// 1-based line number.
    pub line: u64,
    /// 1-based column number (in code points).
    pub column: u64,
    /// 0-based byte offset.
    pub offset: u64,
}

/// A half-open (`start` inclusive, `end` exclusive) source range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SourceSpan {
    /// Start position.
    pub start: SourcePosition,
    /// End position.
    pub end: SourcePosition,
}

impl SourceSpan {
    /// A point span at `position`.
    pub fn point(position: SourcePosition) -> Self {
        Self {
            start: position,
            end: position,
        }
    }
}

/// A structured reptirs error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Error {
    /// Broad error category.
    pub code: ErrorCode,
    /// Stable machine-readable sub-code (`syntax`, `max_input_bytes`,
    /// `dtd_not_allowed`, `external_entity`, `remote_context`,
    /// `unsupported_construct`, ...).
    pub kind: String,
    /// Human-readable message.
    pub message: String,
    /// The input format in play, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// The source span of the failure, when the parser reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span: Option<SourceSpan>,
    /// The hazard-limit name when this is a limit refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
    /// The configured limit value when this is a limit refusal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_value: Option<u64>,
}

/// Result alias used throughout reptirs.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Builds an error with a code and kind.
    pub fn new(code: ErrorCode, kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code,
            kind: kind.into(),
            message: message.into(),
            format: None,
            span: None,
            limit: None,
            limit_value: None,
        }
    }

    /// An invalid argument error.
    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidArgument, "invalid_argument", message)
    }

    /// An unknown or unsupported format error.
    pub fn unsupported_format(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnsupportedFormat, "unsupported_format", message)
    }

    /// A malformed-input syntax error for `format`.
    pub fn parse(format: &str, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Parse, "syntax", message).with_format(format)
    }

    /// A parse error with a stable sub-code.
    pub fn parse_kind(format: &str, kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Parse, kind, message).with_format(format)
    }

    /// An I/O error.
    pub fn io(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Io, "io", message)
    }

    /// A hazard-limit refusal.
    pub fn limit(limit: &str, value: usize, message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::LimitExceeded,
            kind: limit.to_string(),
            message: message.into(),
            format: None,
            span: None,
            limit: Some(limit.to_string()),
            limit_value: Some(value as u64),
        }
    }

    /// An unsupported-construct refusal.
    pub fn unsupported(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unsupported, kind, message)
    }

    /// A JSON-LD remote-context refusal.
    pub fn remote_context(url: &str, reason: &str) -> Self {
        Self::new(
            ErrorCode::JsonLdRemoteContext,
            "remote_context_refused",
            format!("remote JSON-LD context {url:?} was refused: {reason}"),
        )
    }

    /// A JSON-LD processing error.
    pub fn jsonld(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::JsonLd, kind, message)
    }

    /// A validation error.
    pub fn validation(kind: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Validation, kind, message)
    }

    /// An internal error.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, "internal", message)
    }

    /// Attaches the input format name.
    pub fn with_format(mut self, format: &str) -> Self {
        self.format = Some(format.to_string());
        self
    }

    /// Attaches a source span.
    pub fn with_span(mut self, span: SourceSpan) -> Self {
        self.span = Some(span);
        self
    }

    /// Attaches an optional source span.
    pub fn with_optional_span(mut self, span: Option<SourceSpan>) -> Self {
        self.span = span;
        self
    }

    /// The serialized wire shape (stable JSON object).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!(
                "{{\"code\":\"{}\",\"kind\":\"{}\",\"message\":\"error serialization failed\"}}",
                self.code.as_str(),
                self.kind
            )
        })
    }

    /// The error as a `serde_json::Value`.
    pub fn to_json_value(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|_| {
            serde_json::json!({
                "code": self.code.as_str(),
                "kind": self.kind,
                "message": self.message,
            })
        })
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} error", self.code.as_str())?;
        if let Some(format) = &self.format {
            write!(f, " ({format})")?;
        }
        if let Some(span) = &self.span {
            write!(
                f,
                " at line {} column {} (byte {})",
                span.start.line, span.start.column, span.start.offset
            )?;
        }
        if let Some(limit) = &self.limit {
            write!(f, " [limit {limit}")?;
            if let Some(value) = self.limit_value {
                write!(f, "={value}")?;
            }
            write!(f, "]")?;
        }
        write!(f, ": {}", self.message)
    }
}

impl std::error::Error for Error {}

/// Computes the 1-based line, 1-based code-point column and 0-based byte
/// offset of `offset` inside `input`.
///
/// Offsets past the end of `input` are clamped to `input.len()`.
pub fn position_at(input: &[u8], offset: usize) -> SourcePosition {
    let offset = offset.min(input.len());
    let mut line = 1u64;
    let mut column = 1u64;
    // Walk the line containing `offset` only once; the input is scanned
    // up to `offset`, which is bounded by the document size.
    let prefix = &input[..offset];
    let mut last_line_start = 0usize;
    for (position, byte) in prefix.iter().enumerate() {
        if *byte == b'\n' {
            line += 1;
            column = 1;
            last_line_start = position + 1;
        }
    }
    // Count Unicode scalar values on the final line to the offset.
    let line_bytes = &prefix[last_line_start..];
    if let Ok(text) = std::str::from_utf8(line_bytes) {
        column += text.chars().count() as u64;
    } else {
        // Lossy count for invalid UTF-8 input.
        column += String::from_utf8_lossy(line_bytes).chars().count() as u64;
    }
    SourcePosition {
        line,
        column,
        offset: offset as u64,
    }
}

/// Builds a [`SourceSpan`] for the half-open byte range `start..end` inside
/// `input`.
pub fn span_for_range(input: &[u8], start: usize, end: usize) -> SourceSpan {
    let start = start.min(input.len());
    let end = end.min(input.len()).max(start);
    SourceSpan {
        start: position_at(input, start),
        end: position_at(input, end),
    }
}
