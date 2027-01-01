// Compatibility error type for the adapted JSON-LD expansion code.

use std::fmt;

/// Result alias for the expansion core.
pub type Result<T> = std::result::Result<T, Error>;

/// Error type matching the adapted canon-rs expansion code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Malformed JSON syntax.
    JsonParse(String),
    /// Duplicate object key in JSON input.
    JsonDuplicateKey(String),
    /// JSON number outside the representable range.
    JsonNumberOutOfRange(String),
    /// A JSON-LD processing error.
    JsonLd(String),
    /// A remote context could not be loaded under the loader policy.
    JsonLdRemoteContext(String),
    /// A hazard limit was exceeded.
    SizeLimitExceeded {
        /// Limit kind (`jsonld_depth`, `jsonld_nodes`, `jsonld_context_depth`).
        kind: String,
        /// Actual value.
        actual: usize,
        /// Configured limit.
        limit: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::JsonParse(message) => write!(f, "JSON parse error: {message}"),
            Error::JsonDuplicateKey(message) => write!(f, "duplicate JSON object key: {message}"),
            Error::JsonNumberOutOfRange(message) => {
                write!(f, "JSON number out of range: {message}")
            }
            Error::JsonLd(message) => write!(f, "JSON-LD error: {message}"),
            Error::JsonLdRemoteContext(message) => {
                write!(f, "remote JSON-LD context refused: {message}")
            }
            Error::SizeLimitExceeded {
                kind,
                actual,
                limit,
            } => write!(f, "{kind}: {actual} exceeds limit {limit}"),
        }
    }
}

impl std::error::Error for Error {}
