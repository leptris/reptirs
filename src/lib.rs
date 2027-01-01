//! reptirs — Rust-native RDF 1.2 engine for the leptris family.
//!
//! reptirs is the RDF engine of the engine SPI (leptris/leptris#2687): an
//! RDF 1.2 dataset model, parsers and serializers for N-Quads, N-Triples,
//! Turtle, TriG, RDF/XML and JSON-LD, SHACL/ShEx shape validation and
//! introspection, hazard limits and structured errors, exposed through the
//! Rust API, a stable C ABI (`include/reptirs.h`) and wasm-bindgen exports.
//!
//! # Model
//!
//! The RDF model is [`model`], re-exporting `oxrdf` 0.3 (RDF 1.2 line:
//! triple terms, `rdf:reifies` reification, directional language-tagged
//! strings) and wrapping it in [`RdfDataset`] with prefixes and
//! deterministic JSON views.
//!
//! # Parsing and serialization
//!
//! [`parse`] / [`parse_with`] / [`parse_stream`] / [`parse_located`] parse
//! every supported syntax into an [`RdfDataset`] or a streaming iterator;
//! [`serialize`] writes them back. See [`parse`] and [`jsonld`] for the
//! safe defaults (no network for JSON-LD remote contexts, no DTD by
//! default for RDF/XML, external entities always refused).
//!
//! # Hazard limits and errors
//!
//! Every call runs under [`Limits`] (size, depth, quad/node count,
//! recursion, validation results, wall-clock time). Failures are structured
//! [`Error`] values with a stable code, sub-code, source span and limit
//! name; `Error::to_json` is the wire shape shared by all surfaces.
//!
//! # Capability manifest
//!
//! [`manifest`] embeds and validates the `moxml.engine-manifest/1`
//! capability manifest (`data/engine-manifest.json`).

#![deny(missing_docs)]
#![deny(rust_2018_idioms)]
// The structured Error is deliberately rich (code, kind, message, format,
// span, limit name/value); it only travels on cold failure paths, so the
// by-value Result shape is kept for ergonomic matching.
#![allow(clippy::result_large_err)]

pub mod error;
pub mod format;
pub mod jsonld;
pub mod limits;
pub mod manifest;
pub mod model;
pub mod parse;
pub mod serialize;
pub mod shacl;
pub mod shex;

#[cfg(not(target_arch = "wasm32"))]
pub mod c_abi;

#[cfg(all(target_arch = "wasm32", feature = "wasm"))]
pub mod wasmface;

pub use error::{
    position_at, span_for_range, Error, ErrorCode, Result, SourcePosition, SourceSpan,
};
pub use format::Format;
pub use jsonld::{DocumentLoader, JsonLdMode, JsonLdOptions, LoadedDocument, LoaderHook};
pub use limits::{Deadline, Limits};
pub use manifest::{ABI_VERSION, ENGINE_NAME, MANIFEST_SCHEMA, SPI_VERSION};
pub use model::{
    directional_literal, quad_from_json, quad_to_json, quad_to_nquads, reify, term_from_json,
    term_to_json, triple_term, BaseDirection, BlankNode, BlankNodeRef, GraphName, GraphNameRef,
    Literal, LiteralRef, LocatedQuad, NamedNode, NamedNodeRef, NamedOrBlankNode,
    NamedOrBlankNodeRef, PrefixMap, Quad, QuadRef, RdfDataset, Term, TermRef, Triple, TripleRef,
};
pub use parse::{
    expand_jsonld, parse, parse_located, parse_str, parse_stream, parse_with, stream_bytes,
    ParseOptions, QuadStream,
};
pub use serialize::{serialize, serialize_str, SerializeOptions};

/// The crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The capability manifest as JSON (embedded `data/engine-manifest.json`).
pub fn manifest_json() -> &'static str {
    manifest::manifest_json()
}

/// The parsed and validated capability manifest.
pub fn engine_manifest() -> &'static manifest::EngineManifest {
    manifest::manifest()
}

/// The default hazard limits as a JSON string.
pub fn default_limits_json() -> String {
    limits::default_limits_json()
}

/// Parses a document given a format name (`n-quads`, `n-triples`, `turtle`,
/// `trig`, `rdf-xml`, `json-ld`).
pub fn parse_format(format_name: &str, input: &[u8]) -> Result<RdfDataset> {
    let format: Format = format_name.parse()?;
    parse(input, format)
}

/// Serializes a dataset to a format name.
pub fn serialize_format(dataset: &RdfDataset, format_name: &str) -> Result<String> {
    let format: Format = format_name.parse()?;
    serialize_str(dataset, format, &SerializeOptions::default())
}
