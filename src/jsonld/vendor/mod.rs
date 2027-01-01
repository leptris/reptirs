//! Adapted JSON-LD 1.1 expansion engine.
//!
//! This module tree is derived from `moxml/canon-rs` `src/jsonld`
//! (MIT License, Copyright (c) 2026 Ribose Inc.) with the RDF dataset
//! emission removed so it returns the expanded JSON-LD document. The
//! context processing, IRI expansion and expansion algorithms are the
//! canon-rs implementations, themselves following the W3C JSON-LD 1.1
//! Processing Algorithms and API Recommendation.

#[allow(dead_code)]
mod context;
#[allow(missing_docs)]
pub mod error;
#[allow(dead_code)]
mod expand;
#[allow(dead_code)]
mod iri;
#[allow(missing_docs)]
pub mod json;

pub use error::{Error as ExpansionError, Result as ExpansionResult};
pub use json::JsonValue;

pub(crate) use expand::expand_document;

/// Options for the expansion core (mirrors the canon-rs options surface).
#[derive(Debug, Clone)]
pub struct JsonLdOptions {
    /// Document base URL.
    pub document_base: Option<String>,
    /// `expandContext` JSON text.
    pub expand_context: Option<String>,
    /// Maximum JSON nesting depth.
    pub max_depth: usize,
    /// Maximum JSON values visited.
    pub max_nodes: usize,
    /// Maximum remote-context chaining depth.
    pub max_context_depth: usize,
}

impl Default for JsonLdOptions {
    fn default() -> Self {
        Self {
            document_base: None,
            expand_context: None,
            max_depth: crate::limits::MAX_DEPTH,
            max_nodes: crate::limits::MAX_NODES,
            max_context_depth: crate::limits::MAX_CONTEXT_DEPTH,
        }
    }
}

/// Extracts the top-level `@context` entry of a JSON context document.
pub(crate) fn context_document(value: &JsonValue, what: &str) -> ExpansionResult<JsonValue> {
    match value {
        JsonValue::Object(entries) => entries
            .iter()
            .find(|(key, _)| key == "@context")
            .map(|(_, context)| context.clone())
            .ok_or_else(|| {
                error::Error::JsonLd(format!(
                    "{what} has no top-level @context entry (invalid remote context)"
                ))
            }),
        _ => Err(error::Error::JsonLd(format!(
            "{what} is not a JSON object with a @context entry"
        ))),
    }
}

/// Runs the expansion algorithm and returns the expanded JSON value tree.
pub(crate) fn expand_value(
    document: &JsonValue,
    options: &JsonLdOptions,
    loader: &dyn Fn(&str) -> Option<String>,
) -> ExpansionResult<JsonValue> {
    expand_document(document, options, loader)
}

/// Parses a JSON document with the expansion core's strict parser.
pub(crate) fn parse_json(input: &str) -> ExpansionResult<JsonValue> {
    json::parse(input)
}
