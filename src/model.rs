//! The RDF 1.2 dataset model over `oxrdf`.
//!
//! The term, triple and quad types are re-exported from `oxrdf` 0.3 so that
//! callers can pass them directly to and from the parser/serializer and to
//! any other Oxigraph-based tool. [`RdfDataset`] wraps an `oxrdf::Dataset`
//! with the prefix map and deterministic JSON views shared across the Rust,
//! C ABI and wasm surfaces.
//!
//! With the default `rdf-12` feature the model is the RDF 1.2 line:
//! [`Term::Triple`] (triple terms), `rdf:reifies` reification and
//! directional language-tagged strings ([`BaseDirection`]).

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{json, Map, Value};

use crate::error::{Error, Result};

pub use oxrdf::vocab;
pub use oxrdf::{
    BaseDirection, BlankNode, BlankNodeRef, Dataset as OxDataset, Graph, GraphName, GraphNameRef,
    Literal, LiteralRef, NamedNode, NamedNodeRef, NamedOrBlankNode, NamedOrBlankNodeRef, Quad,
    QuadRef, Term, TermRef, Triple, TripleRef, TryFromTermError,
};

/// An ordered, de-duplicated prefix map (`prefix` -> IRI, the empty prefix
/// is the default namespace).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrefixMap {
    entries: BTreeMap<String, String>,
}

impl PrefixMap {
    /// An empty prefix map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a prefix binding.
    pub fn insert(&mut self, prefix: impl Into<String>, iri: impl Into<String>) {
        self.entries.insert(prefix.into(), iri.into());
    }

    /// Returns the IRI bound to `prefix`.
    pub fn get(&self, prefix: &str) -> Option<&str> {
        self.entries.get(prefix).map(String::as_str)
    }

    /// Iterates over `(prefix, iri)` in lexicographic order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.entries.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// The number of bindings.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the map is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bindings as a `BTreeMap`.
    pub fn as_map(&self) -> &BTreeMap<String, String> {
        &self.entries
    }

    /// The bindings as a JSON object.
    pub fn to_json_value(&self) -> Value {
        let mut map = Map::new();
        for (prefix, iri) in &self.entries {
            map.insert(prefix.clone(), Value::String(iri.clone()));
        }
        Value::Object(map)
    }
}

impl FromIterator<(String, String)> for PrefixMap {
    fn from_iter<T: IntoIterator<Item = (String, String)>>(iter: T) -> Self {
        Self {
            entries: iter.into_iter().collect(),
        }
    }
}

impl From<BTreeMap<String, String>> for PrefixMap {
    fn from(entries: BTreeMap<String, String>) -> Self {
        Self { entries }
    }
}

/// An RDF dataset (default graph plus zero or more named graphs) with its
/// prefix map.
#[derive(Debug, Clone, Default)]
pub struct RdfDataset {
    dataset: OxDataset,
    prefixes: PrefixMap,
}

impl RdfDataset {
    /// An empty dataset with no prefixes.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps an `oxrdf::Dataset`.
    pub fn from_oxdataset(dataset: OxDataset) -> Self {
        Self {
            dataset,
            prefixes: PrefixMap::default(),
        }
    }

    /// Wraps an `oxrdf::Dataset` with a prefix map.
    pub fn from_parts(dataset: OxDataset, prefixes: PrefixMap) -> Self {
        Self { dataset, prefixes }
    }

    /// Builds a dataset from quads and a prefix map, returning the dataset.
    pub fn from_quads(quads: impl IntoIterator<Item = Quad>, prefixes: PrefixMap) -> Self {
        let mut dataset = OxDataset::new();
        for quad in quads {
            dataset.insert(quad.as_ref());
        }
        Self { dataset, prefixes }
    }

    /// The underlying `oxrdf::Dataset`.
    pub fn inner(&self) -> &OxDataset {
        &self.dataset
    }

    /// Consumes the wrapper and returns the `oxrdf::Dataset`.
    pub fn into_inner(self) -> OxDataset {
        self.dataset
    }

    /// The prefix map.
    pub fn prefixes(&self) -> &PrefixMap {
        &self.prefixes
    }

    /// The prefix map, mutably.
    pub fn prefixes_mut(&mut self) -> &mut PrefixMap {
        &mut self.prefixes
    }

    /// Replaces the prefix map.
    pub fn set_prefixes(&mut self, prefixes: PrefixMap) {
        self.prefixes = prefixes;
    }

    /// Sets one prefix binding.
    pub fn set_prefix(&mut self, prefix: impl Into<String>, iri: impl Into<String>) {
        self.prefixes.insert(prefix, iri);
    }

    /// The number of quads.
    pub fn len(&self) -> usize {
        self.dataset.len()
    }

    /// Whether the dataset has no quads.
    pub fn is_empty(&self) -> bool {
        self.dataset.is_empty()
    }

    /// Inserts a quad; returns `true` if it was new.
    pub fn insert(&mut self, quad: Quad) -> bool {
        self.dataset.insert(quad.as_ref())
    }

    /// Removes a quad; returns `true` if it was present.
    pub fn remove(&mut self, quad: Quad) -> bool {
        self.dataset.remove(quad.as_ref())
    }

    /// Whether the quad is present.
    pub fn contains(&self, quad: &Quad) -> bool {
        self.dataset.contains(quad.as_ref())
    }

    /// Iterates over borrowed quads.
    pub fn iter(&self) -> impl Iterator<Item = QuadRef<'_>> {
        self.dataset.iter()
    }

    /// Iterates over owned quads (in the dataset's internal order).
    pub fn quads(&self) -> impl Iterator<Item = Quad> + '_ {
        self.dataset.iter().map(QuadRef::into_owned)
    }

    /// The distinct named graph IRIs (blank-node graph names are also
    /// included in their N-Quads lexical form `_:id`).
    pub fn named_graphs(&self) -> BTreeSet<String> {
        let mut graphs = BTreeSet::new();
        for quad in self.dataset.iter() {
            match quad.graph_name {
                GraphNameRef::DefaultGraph => {}
                GraphNameRef::NamedNode(node) => {
                    graphs.insert(node.as_str().to_string());
                }
                GraphNameRef::BlankNode(node) => {
                    graphs.insert(format!("_:{}", node.as_str()));
                }
            }
        }
        graphs
    }

    /// The number of quads in the default graph.
    pub fn default_graph_len(&self) -> usize {
        self.dataset.graph(GraphNameRef::DefaultGraph).len()
    }

    /// Whether any quad has a triple term in object position (or nested in
    /// one).
    pub fn has_triple_terms(&self) -> bool {
        self.dataset
            .iter()
            .any(|quad| term_has_triple_terms(quad.object))
    }

    /// Clears all quads (prefixes are kept).
    pub fn clear(&mut self) {
        self.dataset.clear();
    }

    /// The dataset as a deterministic JSON value.
    ///
    /// Shape:
    /// ```json
    /// {
    ///   "prefixes": { "ex": "http://example.org/" },
    ///   "len": 1,
    ///   "quads": [
    ///     {
    ///       "subject": {"term_type": "named_node", "value": "http://example.org/s"},
    ///       "predicate": "http://example.org/p",
    ///       "object": {"term_type": "literal", "value": "v",
    ///                  "datatype": "http://www.w3.org/2001/XMLSchema#string"},
    ///       "graph_name": {"term_type": "default_graph"}
    ///     }
    ///   ]
    /// }
    /// ```
    /// Quads are sorted by their N-Quads lexical form so the output is
    /// stable across runs and surfaces.
    pub fn to_json_value(&self) -> Value {
        let mut quads: Vec<Quad> = self.dataset.iter().map(QuadRef::into_owned).collect();
        quads.sort_by_cached_key(|quad| quad.as_ref().to_string());
        let quads_json: Vec<Value> = quads.iter().map(quad_to_json).collect();
        json!({
            "prefixes": self.prefixes.to_json_value(),
            "len": quads.len(),
            "quads": quads_json,
        })
    }

    /// The deterministic JSON string of [`Self::to_json_value`].
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.to_json_value()).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Whether a term is a triple term.
pub fn term_has_triple_terms(term: TermRef<'_>) -> bool {
    matches!(term, TermRef::Triple(_))
}

/// Serializes a term to the stable JSON object shape.
pub fn term_to_json(term: TermRef<'_>) -> Value {
    match term {
        TermRef::NamedNode(node) => json!({
            "term_type": "named_node",
            "value": node.as_str(),
        }),
        TermRef::BlankNode(node) => json!({
            "term_type": "blank_node",
            "value": node.as_str(),
        }),
        TermRef::Literal(literal) => {
            let mut object = Map::new();
            object.insert("term_type".into(), Value::String("literal".into()));
            object.insert("value".into(), Value::String(literal.value().into()));
            object.insert(
                "datatype".into(),
                Value::String(literal.datatype().as_str().into()),
            );
            if let Some(language) = literal.language() {
                object.insert("language".into(), Value::String(language.into()));
            }
            if let Some(direction) = literal.direction() {
                object.insert("direction".into(), Value::String(direction.to_string()));
            }
            Value::Object(object)
        }
        TermRef::Triple(triple) => json!({
            "term_type": "triple",
            "subject": named_or_blank_node_to_json(triple.subject.as_ref()),
            "predicate": triple.predicate.as_str(),
            "object": term_to_json(triple.object.as_ref()),
        }),
    }
}

/// Serializes a subject to the stable JSON object shape.
pub fn named_or_blank_node_to_json(node: NamedOrBlankNodeRef<'_>) -> Value {
    match node {
        NamedOrBlankNodeRef::NamedNode(node) => json!({
            "term_type": "named_node",
            "value": node.as_str(),
        }),
        NamedOrBlankNodeRef::BlankNode(node) => json!({
            "term_type": "blank_node",
            "value": node.as_str(),
        }),
    }
}

/// Serializes a graph name to the stable JSON object shape.
pub fn graph_name_to_json(graph_name: GraphNameRef<'_>) -> Value {
    match graph_name {
        GraphNameRef::DefaultGraph => json!({"term_type": "default_graph"}),
        GraphNameRef::NamedNode(node) => json!({
            "term_type": "named_node",
            "value": node.as_str(),
        }),
        GraphNameRef::BlankNode(node) => json!({
            "term_type": "blank_node",
            "value": node.as_str(),
        }),
    }
}

/// Serializes a quad to the stable JSON object shape.
pub fn quad_to_json(quad: &Quad) -> Value {
    let view = quad.as_ref();
    json!({
        "subject": named_or_blank_node_to_json(view.subject),
        "predicate": view.predicate.as_str(),
        "object": term_to_json(view.object),
        "graph_name": graph_name_to_json(view.graph_name),
    })
}

/// Builds a triple term (`<< s p o >>`) from its parts.
///
/// Returns an error when the object would nest a triple term inside a
/// triple term (RDF 1.2 forbids nested triple terms: the subject and
/// object of a triple term cannot themselves be triple terms; here only
/// the object could be).
pub fn triple_term(
    subject: impl Into<NamedOrBlankNode>,
    predicate: impl Into<NamedNode>,
    object: impl Into<Term>,
) -> Result<Term> {
    let subject = subject.into();
    let predicate = predicate.into();
    let object = object.into();
    if object.is_triple() {
        return Err(Error::invalid_argument(
            "RDF 1.2 forbids triple terms nested in object position of a triple term",
        ));
    }
    Ok(Term::Triple(Box::new(Triple::new(
        subject, predicate, object,
    ))))
}

/// Builds a directional language-tagged literal (`"value"@en--ltr`).
///
/// `direction` is `"ltr"` or `"rtl"`.
pub fn directional_literal(
    value: impl Into<String>,
    language: impl Into<String>,
    direction: &str,
) -> Result<Literal> {
    let direction = match direction.trim().to_ascii_lowercase().as_str() {
        "ltr" => BaseDirection::Ltr,
        "rtl" => BaseDirection::Rtl,
        other => {
            return Err(Error::invalid_argument(format!(
                "invalid base direction {other:?} (expected \"ltr\" or \"rtl\")"
            )))
        }
    };
    Literal::new_directional_language_tagged_literal(value, language, direction)
        .map_err(|error| Error::invalid_argument(format!("invalid language tag: {error}")))
}

/// Adds an RDF 1.2 reification quad for `triple` with `reifier` as the
/// reifier node: `reifier rdf:reifies <<( s p o )>>`.
///
/// Returns `true` when the quad was new.
pub fn reify(
    dataset: &mut RdfDataset,
    reifier: impl Into<NamedOrBlankNode>,
    triple: &Triple,
) -> Result<bool> {
    if triple.object.is_triple() {
        return Err(Error::invalid_argument(
            "RDF 1.2 forbids triple terms nested in object position of a triple term",
        ));
    }
    let quad = Quad::new(
        reifier.into(),
        vocab::rdf::REIFIES,
        Term::Triple(Box::new(triple.clone())),
        GraphName::DefaultGraph,
    );
    Ok(dataset.insert(quad))
}

/// The lexical N-Quads form of a quad (single statement without the
/// trailing newline).
pub fn quad_to_nquads(quad: &Quad) -> String {
    quad.as_ref().to_string()
}

/// A dataset quad with its source position in the parsed input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedQuad {
    /// The quad itself.
    pub quad: Quad,
    /// The source span, when the syntax parser exposes positions for
    /// individual statements (exact for N-Triples, N-Quads and RDF/XML;
    /// `None` for Turtle, TriG and JSON-LD, whose upstream parsers do not
    /// expose per-statement token positions).
    pub span: Option<crate::error::SourceSpan>,
}

/// Deserializes a term from the shape produced by [`term_to_json`].
///
/// Used by bindings that round-trip dataset JSON back into the model.
pub fn term_from_json(value: &Value) -> Result<Term> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::invalid_argument("term must be a JSON object"))?;
    let term_type = object
        .get("term_type")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid_argument("term is missing \"term_type\""))?;
    match term_type {
        "named_node" => {
            let iri = string_field(object, "value")?;
            Ok(Term::NamedNode(NamedNode::new(iri).map_err(|error| {
                Error::invalid_argument(format!("invalid IRI {iri:?}: {error}"))
            })?))
        }
        "blank_node" => {
            let id = string_field(object, "value")?;
            Ok(Term::BlankNode(BlankNode::new(id).map_err(|error| {
                Error::invalid_argument(format!("invalid blank node id {id:?}: {error}"))
            })?))
        }
        "literal" => {
            let lexical = string_field(object, "value")?;
            let language = object.get("language").and_then(Value::as_str);
            let direction = object.get("direction").and_then(Value::as_str);
            let literal = match (language, direction) {
                (Some(language), Some(direction)) => {
                    directional_literal(lexical, language, direction)?
                }
                (Some(language), None) => Literal::new_language_tagged_literal(lexical, language)
                    .map_err(|error| {
                    Error::invalid_argument(format!("invalid language tag: {error}"))
                })?,
                (None, _) => {
                    let datatype = object.get("datatype").and_then(Value::as_str);
                    match datatype {
                        Some(datatype) => {
                            let node = NamedNode::new(datatype).map_err(|error| {
                                Error::invalid_argument(format!(
                                    "invalid datatype IRI {datatype:?}: {error}"
                                ))
                            })?;
                            Literal::new_typed_literal(lexical, node)
                        }
                        None => Literal::new_simple_literal(lexical),
                    }
                }
            };
            Ok(Term::Literal(literal))
        }
        "triple" => {
            let subject =
                named_or_blank_node_from_json(object.get("subject").ok_or_else(|| {
                    Error::invalid_argument("triple term is missing \"subject\"")
                })?)?;
            let predicate = string_field(object, "predicate")?;
            let predicate = NamedNode::new(predicate).map_err(|error| {
                Error::invalid_argument(format!("invalid predicate IRI: {error}"))
            })?;
            let object_value = object
                .get("object")
                .ok_or_else(|| Error::invalid_argument("triple term is missing \"object\""))?;
            let object = term_from_json(object_value)?;
            triple_term(subject, predicate, object)
        }
        other => Err(Error::invalid_argument(format!(
            "unknown term_type {other:?}"
        ))),
    }
}

/// Deserializes a subject from the shape produced by
/// [`named_or_blank_node_to_json`].
pub fn named_or_blank_node_from_json(value: &Value) -> Result<NamedOrBlankNode> {
    match term_from_json(value)? {
        Term::NamedNode(node) => Ok(NamedOrBlankNode::NamedNode(node)),
        Term::BlankNode(node) => Ok(NamedOrBlankNode::BlankNode(node)),
        _ => Err(Error::invalid_argument(
            "subject must be a named node or blank node",
        )),
    }
}

/// Deserializes a graph name from the shape produced by
/// [`graph_name_to_json`].
pub fn graph_name_from_json(value: &Value) -> Result<GraphName> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::invalid_argument("graph_name must be a JSON object"))?;
    match object.get("term_type").and_then(Value::as_str) {
        Some("default_graph") => Ok(GraphName::DefaultGraph),
        Some("named_node") => {
            let iri = string_field(object, "value")?;
            Ok(GraphName::NamedNode(NamedNode::new(iri).map_err(
                |error| Error::invalid_argument(format!("invalid graph IRI {iri:?}: {error}")),
            )?))
        }
        Some("blank_node") => {
            let id = string_field(object, "value")?;
            Ok(GraphName::BlankNode(BlankNode::new(id).map_err(
                |error| {
                    Error::invalid_argument(format!("invalid graph blank node {id:?}: {error}"))
                },
            )?))
        }
        other => Err(Error::invalid_argument(format!(
            "unknown graph_name term_type {other:?}"
        ))),
    }
}

/// Deserializes a quad from the shape produced by [`quad_to_json`].
pub fn quad_from_json(value: &Value) -> Result<Quad> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::invalid_argument("quad must be a JSON object"))?;
    let subject = named_or_blank_node_from_json(
        object
            .get("subject")
            .ok_or_else(|| Error::invalid_argument("quad is missing \"subject\""))?,
    )?;
    let predicate = string_field(object, "predicate")?;
    let predicate = NamedNode::new(predicate)
        .map_err(|error| Error::invalid_argument(format!("invalid predicate IRI: {error}")))?;
    let object_term = term_from_json(
        object
            .get("object")
            .ok_or_else(|| Error::invalid_argument("quad is missing \"object\""))?,
    )?;
    let graph_name = match object.get("graph_name") {
        Some(graph) => graph_name_from_json(graph)?,
        None => GraphName::DefaultGraph,
    };
    Ok(Quad::new(subject, predicate, object_term, graph_name))
}

/// Deserializes a dataset from the shape produced by
/// [`RdfDataset::to_json_value`].
pub fn dataset_from_json(value: &Value) -> Result<RdfDataset> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::invalid_argument("dataset must be a JSON object"))?;
    let mut dataset = RdfDataset::new();
    if let Some(prefixes) = object.get("prefixes").and_then(Value::as_object) {
        for (prefix, iri) in prefixes {
            let iri = iri.as_str().ok_or_else(|| {
                Error::invalid_argument(format!("prefix {prefix:?} IRI must be a string"))
            })?;
            dataset.set_prefix(prefix.clone(), iri);
        }
    }
    if let Some(quads) = object.get("quads") {
        let quads = quads
            .as_array()
            .ok_or_else(|| Error::invalid_argument("\"quads\" must be an array"))?;
        for quad in quads {
            dataset.insert(quad_from_json(quad)?);
        }
    }
    Ok(dataset)
}

fn string_field<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid_argument(format!("missing or non-string \"{key}\"")))
}

/// `Serialize` adapter for `RdfDataset` emitting [`RdfDataset::to_json_value`].
impl Serialize for RdfDataset {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        self.to_json_value().serialize(serializer)
    }
}
