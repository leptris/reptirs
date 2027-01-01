//! JSON-LD 1.1 processing: expansion (expanded document form) and
//! deserialization to RDF (`toRdf`).
//!
//! # Safe defaults (no network)
//!
//! Remote contexts are never fetched over the network. A document's
//! `@context` URL (or `@import` URL) is resolved against the base IRI and
//! looked up in [`JsonLdOptions::contexts`] (a static `URL -> context
//! document JSON text` map). A miss is refused with
//! [`ErrorCode::JsonLdRemoteContext`]. A caller that wants another source
//! supplies an explicit [`DocumentLoader`] hook through
//! [`JsonLdOptions::loader`] — the only way a URL is ever dereferenced is
//! the caller's own loader code.
//!
//! # Crate line
//!
//! `toRdf` is served by `oxjsonld` 0.2 (JSON-LD 1.1, with RDF 1.2
//! directional language-tagged literals when the `rdf-12` feature is on).
//! Expansion is the canon-rs JSON-LD 1.1 expansion algorithm adapted to
//! return the expanded JSON document (see `vendor/`). JSON-LD 1.2
//! processing mode and JSON-LD 1.2 triple terms are not supported by the
//! upstream `oxjsonld` line and are refused when requested.

#[allow(rust_2018_idioms)]
mod vendor;

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::{position_at, Error, ErrorCode, Result, SourceSpan};
use crate::limits::{Deadline, Limits};
use crate::model::{PrefixMap, RdfDataset};

/// JSON-LD processing mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum JsonLdMode {
    /// JSON-LD 1.0 processing mode.
    #[serde(rename = "1.0")]
    JsonLd1_0,
    /// JSON-LD 1.1 processing mode (the default).
    #[default]
    #[serde(rename = "1.1")]
    JsonLd1_1,
}

impl JsonLdMode {
    /// The mode string (`1.0` / `1.1`).
    pub fn as_str(self) -> &'static str {
        match self {
            JsonLdMode::JsonLd1_0 => "1.0",
            JsonLdMode::JsonLd1_1 => "1.1",
        }
    }
}

/// A document returned by a [`DocumentLoader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedDocument {
    /// The raw document bytes (a JSON document for a remote context).
    pub document: Vec<u8>,
    /// The final URL of the loaded document (after redirects).
    pub document_url: String,
}

/// Explicit JSON-LD remote-document loader policy hook.
///
/// Returning `Err(message)` refuses the load; the message is carried in the
/// structured error.
pub trait DocumentLoader: Send + Sync {
    /// Loads the document at `url`.
    fn load(&self, url: &str) -> std::result::Result<LoadedDocument, String>;
}

/// A cloneable, unwind-safe wrapper around a [`DocumentLoader`] with a
/// `Debug` impl.
pub struct LoaderHook(std::panic::AssertUnwindSafe<Arc<dyn DocumentLoader>>);

impl Clone for LoaderHook {
    fn clone(&self) -> Self {
        Self(std::panic::AssertUnwindSafe(Arc::clone(&self.0 .0)))
    }
}

impl LoaderHook {
    /// Wraps a loader implementation.
    pub fn new(loader: impl DocumentLoader + 'static) -> Self {
        Self(std::panic::AssertUnwindSafe(Arc::new(loader)))
    }

    /// Calls the wrapped loader.
    pub fn load(&self, url: &str) -> std::result::Result<LoadedDocument, String> {
        self.0 .0.load(url)
    }
}

impl fmt::Debug for LoaderHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LoaderHook(<custom document loader>)")
    }
}

/// Options controlling JSON-LD processing.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JsonLdOptions {
    /// Processing mode (`1.1` default; `1.0` is honoured by `toRdf`).
    pub processing_mode: JsonLdMode,
    /// Static, offline context loader: absolute context URL -> context
    /// document JSON text (an object with a top-level `@context` entry).
    pub contexts: BTreeMap<String, String>,
    /// Optional `expandContext`: JSON text with a top-level `@context`
    /// entry applied before the document's own `@context`.
    pub expand_context: Option<String>,
    /// Optional explicit document loader policy hook. When absent, only
    /// [`Self::contexts`] is consulted and no network access happens.
    #[serde(skip)]
    pub loader: Option<LoaderHook>,
}

impl Default for JsonLdOptions {
    fn default() -> Self {
        Self {
            processing_mode: JsonLdMode::JsonLd1_1,
            contexts: BTreeMap::new(),
            expand_context: None,
            loader: None,
        }
    }
}

impl JsonLdOptions {
    /// Default options (JSON-LD 1.1, no remote contexts).
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static context document for `url`.
    pub fn with_context(mut self, url: impl Into<String>, document: impl Into<String>) -> Self {
        self.contexts.insert(url.into(), document.into());
        self
    }

    /// Sets an explicit loader hook.
    pub fn with_loader(mut self, loader: LoaderHook) -> Self {
        self.loader = Some(loader);
        self
    }
}

/// A loader error whose message is wrapped by oxjsonld into its
/// `LoadingRemoteContextFailed` diagnostic.
#[derive(Debug)]
struct LoaderFailure {
    message: String,
}

impl fmt::Display for LoaderFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for LoaderFailure {}

const REMOTE_CONTEXT_MARKER: &str = "reptirs remote-context refused:";

fn resolve_remote_document(
    url: &str,
    contexts: &BTreeMap<String, String>,
    loader: Option<&LoaderHook>,
) -> std::result::Result<LoadedDocument, String> {
    if let Some(document) = contexts.get(url) {
        return Ok(LoadedDocument {
            document: document.as_bytes().to_vec(),
            document_url: url.to_string(),
        });
    }
    if let Some(hook) = loader {
        return hook
            .load(url)
            .map_err(|message| format!("{REMOTE_CONTEXT_MARKER} {url}: loader error: {message}"));
    }
    Err(format!(
        "{REMOTE_CONTEXT_MARKER} {url} is not in the static context map and no document loader \
         hook is configured (no network access)"
    ))
}

/// Checks the JSON nesting depth of `input` against `limits.max_depth`
/// without allocating a value tree.
pub(crate) fn check_json_depth(input: &[u8], limits: &Limits) -> Result<()> {
    if limits.max_depth == 0 {
        return Ok(());
    }
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, byte) in input.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > limits.max_depth {
                    let position = position_at(input, offset);
                    return Err(Error::limit(
                        "max_depth",
                        limits.max_depth,
                        format!(
                            "JSON nesting depth {depth} exceeds max_depth ({})",
                            limits.max_depth
                        ),
                    )
                    .with_format("json-ld")
                    .with_span(SourceSpan::point(position)));
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    Ok(())
}

fn map_expansion_error(error: vendor::ExpansionError, input: &[u8]) -> Error {
    use vendor::ExpansionError as E;
    match error {
        E::JsonParse(message) => {
            let mut error = Error::new(ErrorCode::Parse, "syntax", message).with_format("json-ld");
            if let Some(offset) = json_error_offset(&error.message, input) {
                error.span = Some(SourceSpan::point(position_at(input, offset)));
            }
            error
        }
        E::JsonDuplicateKey(message) => {
            let mut error =
                Error::new(ErrorCode::Parse, "duplicate_key", message).with_format("json-ld");
            if let Some(offset) = json_error_offset(&error.message, input) {
                error.span = Some(SourceSpan::point(position_at(input, offset)));
            }
            error
        }
        E::JsonNumberOutOfRange(message) => {
            let mut error =
                Error::new(ErrorCode::Parse, "number_out_of_range", message).with_format("json-ld");
            if let Some(offset) = json_error_offset(&error.message, input) {
                error.span = Some(SourceSpan::point(position_at(input, offset)));
            }
            error
        }
        E::JsonLd(message) => {
            let kind = jsonld_error_kind(&message);
            Error::jsonld(kind, message).with_format("json-ld")
        }
        E::JsonLdRemoteContext(message) => {
            let kind = if message.contains(REMOTE_CONTEXT_MARKER) {
                "remote_context_refused"
            } else if message.contains("context overflow") {
                "context_overflow"
            } else {
                "remote_context_refused"
            };
            Error::new(ErrorCode::JsonLdRemoteContext, kind, message).with_format("json-ld")
        }
        E::SizeLimitExceeded {
            kind,
            actual,
            limit,
        } => {
            let limit_name = match kind.as_str() {
                "jsonld_depth" => "max_depth",
                "jsonld_nodes" => "max_nodes",
                "jsonld_context_depth" => "max_context_depth",
                _ => "max_nodes",
            };
            let message = format!("{kind}: {actual} exceeds limit {limit}");
            Error::limit(limit_name, limit, message).with_format("json-ld")
        }
    }
}

fn json_error_offset(message: &str, _input: &[u8]) -> Option<usize> {
    // The strict parser reports "at byte N" or "at line L column C".
    if let Some(index) = message.rfind("at byte ") {
        return message[index + 8..]
            .split(|c: char| !c.is_ascii_digit())
            .next()
            .and_then(|digits| digits.parse::<usize>().ok());
    }
    None
}

fn jsonld_error_kind(message: &str) -> String {
    let lowered = message.to_ascii_lowercase();
    for (needle, kind) in [
        ("@version", "invalid_version_value"),
        ("@vocab", "invalid_vocab_mapping"),
        ("@import", "invalid_import_value"),
        ("@nest", "invalid_nest_value"),
        ("@prefix", "invalid_prefix_value"),
        ("@protected", "invalid_protected_value"),
        ("@propagate", "invalid_propagate_value"),
        ("@reverse", "invalid_reverse_property"),
        ("@index", "invalid_index_value"),
        ("@language", "invalid_language_mapping"),
        ("@direction", "invalid_base_direction"),
        ("@base", "invalid_base_iri"),
        ("@container", "invalid_container_mapping"),
        ("@id", "invalid_id_value"),
        ("keyword", "keyword_redefinition"),
        ("remote context", "invalid_remote_context"),
        ("recursive", "recursive_context_inclusion"),
        ("context", "invalid_local_context"),
    ] {
        if lowered.contains(needle) {
            return kind.to_string();
        }
    }
    "expansion_failed".to_string()
}

/// Expands a JSON-LD document to its expanded JSON-LD form (expanded
/// document form), under the safe defaults (no network access).
pub fn expand(
    input: &[u8],
    options: &JsonLdOptions,
    base_iri: Option<&str>,
    limits: &Limits,
) -> Result<serde_json::Value> {
    limits.check_input_len(input.len(), Some("json-ld"))?;
    if options.processing_mode == JsonLdMode::JsonLd1_0 {
        return Err(Error::unsupported(
            "jsonld_1_0_expansion",
            "JSON-LD 1.0 expansion mode is not supported; expansion implements JSON-LD 1.1 \
             (processing_mode \"1.1\")",
        )
        .with_format("json-ld"));
    }
    let text = std::str::from_utf8(input).map_err(|error| {
        Error::parse(
            "json-ld",
            format!("JSON-LD input is not valid UTF-8: {error}"),
        )
    })?;
    // Enforce the configured nesting limit before serde_json's own
    // recursion guard so depth bombs report the structured max_depth limit.
    check_json_depth(input, limits)?;
    // Validate syntax and compute a precise span first (serde_json gives
    // line/column); the strict parser then catches duplicate keys.
    if let Err(error) = serde_json::from_str::<serde_json::Value>(text) {
        let start = json_position_to_offset(text, error.line(), error.column());
        let span = SourceSpan::point(position_at(input, start));
        return Err(Error::parse("json-ld", error.to_string()).with_span(span));
    }
    let document = vendor::parse_json(text).map_err(|error| map_expansion_error(error, input))?;

    let vendor_options = vendor::JsonLdOptions {
        document_base: base_iri.map(str::to_string),
        expand_context: options.expand_context.clone(),
        max_depth: if limits.max_depth == 0 {
            usize::MAX
        } else {
            limits.max_depth
        },
        max_nodes: if limits.max_nodes == 0 {
            usize::MAX
        } else {
            limits.max_nodes
        },
        max_context_depth: if limits.max_context_depth == 0 {
            usize::MAX
        } else {
            limits.max_context_depth
        },
    };
    let contexts = &options.contexts;
    let hook = options.loader.as_ref();
    let loader = |url: &str| -> Option<String> {
        resolve_remote_document(url, contexts, hook)
            .ok()
            .and_then(|document| String::from_utf8(document.document).ok())
    };
    let expanded = vendor::expand_value(&document, &vendor_options, &loader)
        .map_err(|error| map_expansion_error(error, input))?;
    // The expanded document form is always a top-level array, and node
    // objects always carry @type as an array (value objects keep it as a
    // string).
    let mut normalized = match expanded {
        vendor::JsonValue::Null => vendor::JsonValue::Array(Vec::new()),
        array @ vendor::JsonValue::Array(_) => array,
        other => vendor::JsonValue::Array(vec![other]),
    };
    normalize_expanded_types(&mut normalized);
    Ok(normalized.to_serde_json())
}

fn normalize_expanded_types(value: &mut vendor::JsonValue) {
    use vendor::JsonValue;
    match value {
        JsonValue::Array(items) => {
            for item in items {
                normalize_expanded_types(item);
            }
        }
        JsonValue::Object(entries) => {
            for (_, child) in entries.iter_mut() {
                normalize_expanded_types(child);
            }
            let is_value_object = entries.iter().any(|(key, _)| key == "@value");
            if !is_value_object {
                if let Some((_, type_value)) = entries.iter_mut().find(|(key, _)| key == "@type") {
                    if let JsonValue::String(text) = type_value {
                        let text = std::mem::take(text);
                        *type_value = JsonValue::Array(vec![JsonValue::String(text)]);
                    }
                }
            }
        }
        _ => {}
    }
}

fn json_position_to_offset(text: &str, line: usize, column: usize) -> usize {
    let mut current_line = 1usize;
    let mut offset = 0usize;
    for (index, byte) in text.bytes().enumerate() {
        if current_line == line {
            offset = index;
            break;
        }
        if byte == b'\n' {
            current_line += 1;
        }
        offset = index + 1;
    }
    // serde_json columns are 1-based in bytes (for ASCII prefixes).
    offset.saturating_add(column.saturating_sub(1))
}

/// Parses a JSON-LD document into an RDF dataset (`toRdf`), under the safe
/// defaults: no network access, static context map or explicit loader hook
/// only.
pub fn to_rdf(
    input: &[u8],
    options: &JsonLdOptions,
    base_iri: Option<&str>,
    limits: &Limits,
) -> Result<RdfDataset> {
    to_rdf_with_prefixes(input, options, base_iri, limits)
}

/// Parses a JSON-LD document into a dataset and its declared prefix map.
pub fn to_rdf_with_prefixes(
    input: &[u8],
    options: &JsonLdOptions,
    base_iri: Option<&str>,
    limits: &Limits,
) -> Result<RdfDataset> {
    limits.check_input_len(input.len(), Some("json-ld"))?;
    check_json_depth(input, limits)?;
    let deadline = Deadline::new(limits);
    let mut parser =
        oxjsonld::JsonLdParser::new().with_processing_mode(match options.processing_mode {
            JsonLdMode::JsonLd1_0 => oxjsonld::JsonLdProcessingMode::JsonLd1_0,
            JsonLdMode::JsonLd1_1 => oxjsonld::JsonLdProcessingMode::JsonLd1_1,
        });
    if let Some(base) = base_iri {
        parser = parser.with_base_iri(base).map_err(|error| {
            Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
                .with_format("json-ld")
        })?;
    }
    let contexts = options.contexts.clone();
    let hook = options.loader.clone();
    let callback = move |url: &str,
                         _options: &oxjsonld::JsonLdLoadDocumentOptions|
          -> std::result::Result<
        oxjsonld::JsonLdRemoteDocument,
        Box<dyn std::error::Error + Send + Sync>,
    > {
        match resolve_remote_document(url, &contexts, hook.as_ref()) {
            Ok(document) => Ok(oxjsonld::JsonLdRemoteDocument {
                document: document.document,
                document_url: document.document_url,
            }),
            Err(message) => Err(Box::new(LoaderFailure { message })),
        }
    };
    let mut parser = parser
        .for_slice(input)
        .with_load_document_callback(callback);
    let mut dataset = RdfDataset::new();
    let mut count = 0usize;
    loop {
        deadline
            .check()
            .map_err(|error| error.with_format("json-ld"))?;
        let item = parser.next();
        match item {
            None => break,
            Some(Ok(quad)) => {
                count += 1;
                limits.check_quad_count(count, Some("json-ld"))?;
                dataset.insert(quad);
            }
            Some(Err(error)) => return Err(map_jsonld_parse_error(error)),
        }
    }
    let mut prefixes = PrefixMap::new();
    for (prefix, iri) in parser.prefixes() {
        prefixes.insert(prefix, iri);
    }
    dataset.set_prefixes(prefixes);
    Ok(dataset)
}

fn map_jsonld_parse_error(error: oxjsonld::JsonLdSyntaxError) -> Error {
    let text = error.to_string();
    let lowered = text.to_ascii_lowercase();
    if lowered.contains("remote-context refused")
        || lowered.contains("failed to load remote context")
    {
        return Error::new(
            ErrorCode::JsonLdRemoteContext,
            "remote_context_refused",
            text,
        )
        .with_format("json-ld");
    }
    let is_json_syntax = error.code().is_none();
    let mut out = if is_json_syntax {
        Error::new(ErrorCode::Parse, "syntax", text).with_format("json-ld")
    } else {
        Error::jsonld(jsonld_error_kind(&text), text).with_format("json-ld")
    };
    if let Some(range) = error.location() {
        out.span = Some(SourceSpan {
            start: json_event_position(&range.start),
            end: json_event_position(&range.end),
        });
    }
    out
}

fn json_event_position(position: &oxjsonld::TextPosition) -> crate::error::SourcePosition {
    crate::error::SourcePosition {
        line: position.line + 1,
        column: position.column + 1,
        offset: position.offset,
    }
}
