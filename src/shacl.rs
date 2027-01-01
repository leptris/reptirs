//! SHACL 1.2 Core (+ in-memory SHACL-SPARQL) parsing, validation and
//! introspection.
//!
//! # Phases
//!
//! The pipeline is exposed in explicit phases:
//!
//! 1. [`parse_shacl_shapes`] — parse the shapes graph with reptirs' own RDF
//!    parsers (so the RDF/XML DTD policy, JSON-LD no-network defaults and
//!    hazard limits apply) and compile it into the validation IR
//!    ([`ShaclShapes`]).
//! 2. [`ShaclShapes::introspect`] / [`shacl_introspect`] — extract the shape
//!    list with targets, property paths, constraints, severity and nested
//!    shapes as deterministic JSON.
//! 3. [`ShaclShapes::validate`] / [`shacl_validate`] — validate a data graph
//!    in memory and return a structured [`ShaclReport`].
//!
//! # Safe defaults
//!
//! * No remote fetch: `sh:import` is refused (`shacl_import_unsupported`),
//!   only the in-memory native validation mode is exposed (no SPARQL
//!   endpoint mode), and SHACL-SPARQL `SERVICE` clauses are refused
//!   (`allow_service = false`).
//! * SHACL validation operates on a single RDF graph: datasets with named
//!   graphs are refused loudly (`named_graphs_not_supported_for_shacl`)
//!   rather than silently validating only one graph.
//! * Hazard limits: `max_input_bytes`, `max_quads`, `max_depth`,
//!   `max_recursion`, `max_validation_results`, `max_time_ms`.
//! * Unsupported constructs (for example `sh:import`, disabled SPARQL
//!   constraints, or named-graph datasets) are structured errors with
//!   `code = "unsupported"` and a stable `kind`.
//!
//! # Source spans
//!
//! Validation operates on RDF graphs, which carry no source positions, so
//! structured validation results carry `"source_span": null`. Syntax errors
//! in the shapes or data graph do carry spans from the RDF parsers.

use oxrdf::dataset::{CanonicalizationAlgorithm, CanonicalizationHashAlgorithm};
use rudof_rdf::rdf_core::term::Object as RudofObject;
use rudof_rdf::rdf_core::{RDFFormat, SHACLPath};
use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use shacl::ir::IRSchema;
use shacl::rdf::ShaclParser;
use shacl::validator::processor::{GraphValidation, ShaclProcessor};
use shacl::validator::report::ValidationReport;
use shacl::validator::store::Graph as ShaclGraph;
use shacl::validator::{RecursionSemantics, ShaclConfig, ShaclValidationMode};
use std::collections::{BTreeMap, BTreeSet};

use crate::error::{Error, Result};
use crate::format::Format;
use crate::limits::{Deadline, Limits};
use crate::model::{
    term_to_json, BlankNode, GraphNameRef, Literal, NamedNode, NamedOrBlankNode, RdfDataset, Term,
};
use crate::parse::{parse_with, ParseOptions};
use crate::serialize::{serialize_str, SerializeOptions};

/// SHACL namespace.
pub const SH: &str = "http://www.w3.org/ns/shacl#";
/// RDF namespace.
pub const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";

fn sh(local: &str) -> String {
    format!("{SH}{local}")
}

/// Recursion semantics for cyclic shape references (SHACL 1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ShaclRecursion {
    /// Reject cyclic shape references at compile time.
    None,
    /// Least fixpoint (the default): assume non-conformant on a cycle.
    #[default]
    Lfp,
    /// Greatest fixpoint: assume conformant on a cycle.
    Gfp,
}

impl ShaclRecursion {
    fn to_semantics(self) -> RecursionSemantics {
        match self {
            ShaclRecursion::None => RecursionSemantics::None,
            ShaclRecursion::Lfp => RecursionSemantics::Lfp,
            ShaclRecursion::Gfp => RecursionSemantics::Gfp,
        }
    }
}

/// Options for SHACL shape parsing, validation and introspection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShaclOptions {
    /// Base IRI for the shapes graph.
    pub base_iri: Option<String>,
    /// Base IRI for the data graph (defaults to `base_iri`).
    pub data_base_iri: Option<String>,
    /// Hazard limits.
    pub limits: Limits,
    /// Allow SHACL-SPARQL constraints (`sh:sparql`) evaluated in memory.
    /// Remote `SERVICE` clauses are always refused (`allow_service = false`).
    pub allow_sparql: bool,
    /// Include nested `sh:detail` results in validation results.
    pub include_details: bool,
    /// Recursion semantics for cyclic shape references.
    pub recursion: ShaclRecursion,
}

impl Default for ShaclOptions {
    fn default() -> Self {
        Self {
            base_iri: None,
            data_base_iri: None,
            limits: Limits::default(),
            allow_sparql: true,
            include_details: true,
            recursion: ShaclRecursion::Lfp,
        }
    }
}

/// A parsed and compiled SHACL shapes graph (phase 1 result).
pub struct ShaclShapes {
    dataset: RdfDataset,
    schema: IRSchema,
    shape_count: usize,
    limits: Limits,
}

impl std::fmt::Debug for ShaclShapes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShaclShapes")
            .field("shape_count", &self.shape_count)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// One structured SHACL validation result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaclResult {
    /// `violation`, `warning`, `info`, `trace`, `debug`, or a custom
    /// severity IRI.
    pub severity: String,
    /// The focus node.
    pub focus_node: Value,
    /// The value node that failed the constraint, when reported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// The property path, when reported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<Value>,
    /// The source shape.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_shape: Option<Value>,
    /// The source constraint component IRI.
    pub source_constraint_component: Value,
    /// The source constraint node, when reported.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_constraint: Option<Value>,
    /// Result messages as `{ "value": ..., "language"?: ... }`.
    pub message: Vec<Value>,
    /// Source span in the shapes graph. Always `null` in this release:
    /// validation runs over RDF graphs, which carry no source positions
    /// (syntax errors do carry spans).
    pub source_span: Value,
    /// Nested `sh:detail` results, when requested.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<ShaclResult>,
}

/// A structured SHACL validation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShaclReport {
    /// Whether the data graph conforms to the shapes graph.
    pub conforms: bool,
    /// The structured results, sorted deterministically.
    pub results: Vec<ShaclResult>,
    /// Result counts by severity.
    pub counts: BTreeMap<String, usize>,
}

impl ShaclReport {
    /// The report as a JSON value (the cross-surface shape).
    pub fn to_json_value(&self) -> Value {
        json!({
            "format": "shacl",
            "version": "1.2",
            "conforms": self.conforms,
            "counts": self.counts,
            "results": self.results,
        })
    }

    /// The report as a JSON string.
    pub fn to_json(&self) -> String {
        self.to_json_value().to_string()
    }
}

fn data_parse_options(options: &ShaclOptions) -> ParseOptions {
    let mut parse = ParseOptions::new().with_limits(options.limits.clone());
    parse.base_iri = options
        .data_base_iri
        .clone()
        .or_else(|| options.base_iri.clone());
    parse
}

fn shapes_parse_options(options: &ShaclOptions) -> ParseOptions {
    let mut parse = ParseOptions::new().with_limits(options.limits.clone());
    parse.base_iri = options.base_iri.clone();
    parse
}

fn require_single_graph(dataset: &RdfDataset, what: &str) -> Result<()> {
    if dataset
        .iter()
        .any(|quad| !matches!(quad.graph_name, GraphNameRef::DefaultGraph))
    {
        return Err(Error::unsupported(
            "named_graphs_not_supported_for_shacl",
            format!(
                "SHACL {what} must be a single RDF graph; drop the named graphs or serialize the graph as Turtle/N-Triples first"
            ),
        )
        .with_format("shacl"));
    }
    Ok(())
}

fn to_rudof_graph(dataset: &RdfDataset, what: &str) -> Result<OxigraphInMemory> {
    let nquads = serialize_str(dataset, Format::NQuads, &SerializeOptions::default())?;
    OxigraphInMemory::from_str(&nquads, &RDFFormat::NQuads, None, &ReaderMode::Strict).map_err(
        |error| {
            Error::validation(
                "shacl_parse_error",
                format!("converting the {what} graph for SHACL processing failed: {error}"),
            )
            .with_format("shacl")
        },
    )
}

fn has_predicate(dataset: &RdfDataset, predicate: &str) -> bool {
    dataset
        .iter()
        .any(|quad| quad.predicate.as_str() == predicate)
}

fn check_supported_shapes(dataset: &RdfDataset, options: &ShaclOptions) -> Result<()> {
    if has_predicate(dataset, &sh("import")) {
        return Err(Error::unsupported(
            "shacl_import_unsupported",
            "sh:import is refused: reptirs never fetches remote shapes graphs (safe default)",
        )
        .with_format("shacl"));
    }
    if !options.allow_sparql
        && (has_predicate(dataset, &sh("sparql"))
            || has_predicate(dataset, &sh("ask"))
            || has_predicate(dataset, &sh("select")))
    {
        return Err(Error::unsupported(
            "shacl_sparql_disabled",
            "the shapes graph uses SHACL-SPARQL constraints but allow_sparql is false",
        )
        .with_format("shacl"));
    }
    Ok(())
}

/// Phase 1: parse a shapes graph and compile it to the SHACL validation IR.
pub fn parse_shacl_shapes(
    input: &[u8],
    format: Format,
    options: &ShaclOptions,
) -> Result<ShaclShapes> {
    let dataset = parse_with(input, format, &shapes_parse_options(options))?;
    require_single_graph(&dataset, "shapes graph")?;
    check_supported_shapes(&dataset, options)?;
    check_shape_graph_depth(&dataset, &options.limits)?;
    let graph = to_rudof_graph(&dataset, "shapes")?;
    let mut parser = ShaclParser::new(graph);
    let ast = parser.parse().map_err(|error| {
        Error::validation(
            "shacl_parse_error",
            format!("SHACL shapes graph error: {error}"),
        )
        .with_format("shacl")
    })?;
    let schema: IRSchema = ast.try_into().map_err(|error| {
        Error::validation(
            "shacl_compile_error",
            format!("SHACL shapes graph compilation failed: {error}"),
        )
        .with_format("shacl")
    })?;
    let shape_count = collect_shape_keys(&dataset).len();
    Ok(ShaclShapes {
        dataset,
        schema,
        shape_count,
        limits: options.limits.clone(),
    })
}

impl ShaclShapes {
    /// The parsed shapes graph.
    pub fn dataset(&self) -> &RdfDataset {
        &self.dataset
    }

    /// The number of shapes declared in the shapes graph.
    pub fn shape_count(&self) -> usize {
        self.shape_count
    }

    /// Phase 2: introspect the shapes graph.
    pub fn introspect(&self) -> Result<Value> {
        introspect_dataset(&self.dataset, self.shape_count, &self.limits)
    }

    /// Phase 3: validate a data graph in memory.
    pub fn validate(
        &self,
        data: &[u8],
        data_format: Format,
        options: &ShaclOptions,
    ) -> Result<ShaclReport> {
        validate_with_schema(&self.dataset, &self.schema, data, data_format, options)
    }
}

/// Convenience: parse + validate in one call.
pub fn shacl_validate(
    shapes: &[u8],
    shapes_format: Format,
    data: &[u8],
    data_format: Format,
    options: &ShaclOptions,
) -> Result<Value> {
    let parsed = parse_shacl_shapes(shapes, shapes_format, options)?;
    let report = parsed.validate(data, data_format, options)?;
    Ok(report.to_json_value())
}

/// Convenience: parse + introspect in one call.
pub fn shacl_introspect(
    shapes: &[u8],
    shapes_format: Format,
    options: &ShaclOptions,
) -> Result<Value> {
    let parsed = parse_shacl_shapes(shapes, shapes_format, options)?;
    parsed.introspect()
}

fn validate_with_schema(
    shapes_dataset: &RdfDataset,
    schema: &IRSchema,
    data: &[u8],
    data_format: Format,
    options: &ShaclOptions,
) -> Result<ShaclReport> {
    let deadline = Deadline::new(&options.limits);
    let data_dataset = parse_with(data, data_format, &data_parse_options(options))?;
    require_single_graph(&data_dataset, "data graph")?;

    let graph = to_rudof_graph(&data_dataset, "data")?;
    let shacl_graph = ShaclGraph::try_from(graph).map_err(|error| {
        Error::validation(
            "shacl_parse_error",
            format!("preparing the data graph for SHACL validation failed: {error}"),
        )
        .with_format("shacl")
    })?;
    let mut validation = GraphValidation::new(shacl_graph);
    let config = ShaclConfig::default()
        .with_store_errors(true)
        .with_allow_service(false)
        .with_recursion_semantics(options.recursion.to_semantics())
        .with_max_results(if options.limits.max_validation_results == 0 {
            None
        } else {
            Some(options.limits.max_validation_results)
        });
    let report = validation
        .validate(schema, &ShaclValidationMode::Native, &config)
        .map_err(|error| {
            let message = error.to_string();
            let lowered = message.to_ascii_lowercase();
            if lowered.contains("max_results") || lowered.contains("max results") {
                Error::limit(
                    "max_validation_results",
                    options.limits.max_validation_results,
                    message,
                )
                .with_format("shacl")
            } else if lowered.contains("service") {
                Error::unsupported(
                    "shacl_service_unsupported",
                    format!("remote SPARQL SERVICE clauses are refused: {message}"),
                )
                .with_format("shacl")
            } else {
                Error::validation("shacl_validation_error", message).with_format("shacl")
            }
        })?;
    check_deadline(options, &deadline)?;
    let conforms = report.conforms();
    let results = convert_report(&report, options)?;
    options.limits.check_validation_results(results.len())?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for result in &results {
        *counts.entry(result.severity.clone()).or_insert(0) += 1;
    }
    let _ = shapes_dataset;
    Ok(ShaclReport {
        conforms,
        results,
        counts,
    })
}

fn check_deadline(options: &ShaclOptions, deadline: &Deadline) -> Result<()> {
    if options.limits.max_time_ms == 0 {
        return Ok(());
    }
    deadline.check().map_err(|error| error.with_format("shacl"))
}

// ---------------------------------------------------------------------------
// Report conversion
// ---------------------------------------------------------------------------

fn severity_string(severity: &shacl::types::Severity) -> String {
    match severity {
        shacl::types::Severity::Trace => "trace".to_string(),
        shacl::types::Severity::Debug => "debug".to_string(),
        shacl::types::Severity::Info => "info".to_string(),
        shacl::types::Severity::Warning => "warning".to_string(),
        shacl::types::Severity::Violation => "violation".to_string(),
        shacl::types::Severity::Generic(iri) => iri.as_str().to_string(),
    }
}

pub(crate) fn object_to_term(object: &RudofObject) -> Result<Term> {
    match object {
        RudofObject::Iri(iri) => {
            NamedNode::new(iri.as_str())
                .map(Term::NamedNode)
                .map_err(|error| {
                    Error::validation("shacl_invalid_term", format!("invalid IRI {iri}: {error}"))
                })
        }
        RudofObject::BlankNode(label) => BlankNode::new(label.trim_start_matches("_:"))
            .map(Term::BlankNode)
            .map_err(|error| {
                Error::validation(
                    "shacl_invalid_term",
                    format!("invalid blank node {label}: {error}"),
                )
            }),
        RudofObject::Literal(literal) => {
            let lexical = literal.lexical_form();
            let value = match (literal.lang(), literal.direction()) {
                (Some(lang), Some(direction)) => crate::model::directional_literal(
                    lexical,
                    lang.as_str(),
                    &direction.to_string(),
                )?,
                (Some(lang), None) => Literal::new_language_tagged_literal(lexical, lang.as_str())
                    .map_err(|error| {
                        Error::validation(
                            "shacl_invalid_term",
                            format!("invalid language: {error}"),
                        )
                    })?,
                (None, _) => {
                    let datatype = literal
                        .datatype()
                        .get_iri()
                        .map(|iri| iri.as_str().to_string())
                        .unwrap_or_else(|_| literal.datatype().to_string());
                    match NamedNode::new(&datatype) {
                        Ok(datatype) => Literal::new_typed_literal(lexical, datatype),
                        Err(_) => Literal::new_simple_literal(lexical),
                    }
                }
            };
            Ok(Term::Literal(value))
        }
        RudofObject::Triple {
            subject,
            predicate,
            object,
        } => {
            let subject = match subject.as_ref() {
                rudof_rdf::rdf_core::term::IriOrBlankNode::Iri(iri) => {
                    NamedOrBlankNode::NamedNode(NamedNode::new(iri.as_str()).map_err(|error| {
                        Error::validation("shacl_invalid_term", format!("invalid IRI: {error}"))
                    })?)
                }
                rudof_rdf::rdf_core::term::IriOrBlankNode::BlankNode(label) => {
                    NamedOrBlankNode::BlankNode(BlankNode::new(label).map_err(|error| {
                        Error::validation(
                            "shacl_invalid_term",
                            format!("invalid blank node: {error}"),
                        )
                    })?)
                }
            };
            let predicate = NamedNode::new(predicate.as_str()).map_err(|error| {
                Error::validation(
                    "shacl_invalid_term",
                    format!("invalid predicate IRI: {error}"),
                )
            })?;
            let object = object_to_term(object)?;
            crate::model::triple_term(subject, predicate, object)
        }
    }
}

fn object_to_json(object: &RudofObject) -> Result<Value> {
    let term = object_to_term(object)?;
    Ok(term_to_json(term.as_ref()))
}

fn path_to_json(path: &SHACLPath) -> Value {
    match path {
        SHACLPath::Predicate { pred } => json!({"type": "predicate", "iri": pred.as_str()}),
        SHACLPath::Inverse { path } => json!({"type": "inverse", "path": path_to_json(path)}),
        SHACLPath::Sequence { paths } => json!({
            "type": "sequence",
            "items": paths.iter().map(path_to_json).collect::<Vec<_>>(),
        }),
        SHACLPath::Alternative { paths } => json!({
            "type": "alternative",
            "items": paths.iter().map(path_to_json).collect::<Vec<_>>(),
        }),
        SHACLPath::ZeroOrMore { path } => {
            json!({"type": "zero_or_more", "path": path_to_json(path)})
        }
        SHACLPath::OneOrMore { path } => {
            json!({"type": "one_or_more", "path": path_to_json(path)})
        }
        SHACLPath::ZeroOrOne { path } => {
            json!({"type": "zero_or_one", "path": path_to_json(path)})
        }
    }
}

fn convert_report(report: &ValidationReport, options: &ShaclOptions) -> Result<Vec<ShaclResult>> {
    let mut results: Vec<ShaclResult> = report
        .results()
        .iter()
        .map(|result| convert_result(result, options))
        .collect::<Result<Vec<_>>>()?;
    results.sort_by_cached_key(result_sort_key);
    Ok(results)
}

fn convert_result(
    result: &shacl::validator::report::ValidationResult,
    options: &ShaclOptions,
) -> Result<ShaclResult> {
    let focus_node = object_to_json(result.focus_node())?;
    let value = result.value().map(object_to_json).transpose()?;
    let path = result.path().map(path_to_json);
    let source_shape = result.source().map(object_to_json).transpose()?;
    let source_constraint = result.source_constraint().map(object_to_json).transpose()?;
    let component = match result.constraint_component() {
        RudofObject::Iri(iri) => Value::String(iri.as_str().to_string()),
        other => object_to_json(other)?,
    };
    let mut messages: Vec<(Option<String>, String)> = result
        .message()
        .iter()
        .map(|(lang, text)| (lang.as_ref().map(|l| l.as_str().to_string()), text.clone()))
        .collect();
    messages.sort();
    let message: Vec<Value> = messages
        .into_iter()
        .map(|(language, value)| match language {
            Some(language) => json!({"value": value, "language": language}),
            None => json!({"value": value}),
        })
        .collect();
    let details = if options.include_details {
        result
            .details()
            .iter()
            .map(|detail| convert_result(detail, options))
            .collect::<Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    Ok(ShaclResult {
        severity: severity_string(result.severity()),
        focus_node,
        value,
        path,
        source_shape,
        source_constraint_component: component,
        source_constraint,
        message,
        source_span: Value::Null,
        details,
    })
}

fn result_sort_key(result: &ShaclResult) -> String {
    format!(
        "{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}\u{0}{}",
        result.focus_node,
        result.severity,
        result
            .source_shape
            .as_ref()
            .map(Value::to_string)
            .unwrap_or_default(),
        result.source_constraint_component,
        result
            .path
            .as_ref()
            .map(Value::to_string)
            .unwrap_or_default(),
        result
            .value
            .as_ref()
            .map(Value::to_string)
            .unwrap_or_default(),
    )
}

// ---------------------------------------------------------------------------
// Introspection (RDF-level extraction over the shapes graph)
// ---------------------------------------------------------------------------

fn shacl_constraint_parameter_predicates() -> BTreeSet<String> {
    [
        "minCount",
        "maxCount",
        "datatype",
        "class",
        "nodeKind",
        "in",
        "pattern",
        "flags",
        "closed",
        "ignoredProperties",
        "and",
        "or",
        "xone",
        "not",
        "node",
        "property",
        "minInclusive",
        "maxInclusive",
        "minExclusive",
        "maxExclusive",
        "minLength",
        "maxLength",
        "languageIn",
        "uniqueLang",
        "hasValue",
        "equals",
        "disjoint",
        "lessThan",
        "lessThanOrEquals",
        "qualifiedValueShape",
        "qualifiedMinCount",
        "qualifiedMaxCount",
        "qualifiedValueShapesDisjoint",
        "sparql",
    ]
    .into_iter()
    .map(sh)
    .collect()
}

fn shacl_target_predicates() -> BTreeSet<String> {
    [
        "targetNode",
        "targetClass",
        "targetSubjectsOf",
        "targetObjectsOf",
    ]
    .into_iter()
    .map(sh)
    .collect()
}

#[derive(Default)]
struct RdfIndex {
    by_subject: BTreeMap<String, Vec<(String, Term)>>,
    terms: BTreeMap<String, Term>,
}

impl RdfIndex {
    fn build(dataset: &RdfDataset) -> Self {
        let mut index = RdfIndex::default();
        for quad in dataset.quads() {
            let subject_term = match &quad.subject {
                NamedOrBlankNode::NamedNode(node) => Term::NamedNode(node.clone()),
                NamedOrBlankNode::BlankNode(node) => Term::BlankNode(node.clone()),
            };
            let subject_key = subject_term.to_string();
            index
                .terms
                .entry(subject_key.clone())
                .or_insert(subject_term);
            index
                .terms
                .entry(quad.object.to_string())
                .or_insert_with(|| quad.object.clone());
            let predicate = quad.predicate.as_str().to_string();
            index
                .by_subject
                .entry(subject_key)
                .or_default()
                .push((predicate, quad.object));
        }
        index
    }

    fn objects<'a>(&'a self, subject: &str, predicate: &str) -> Vec<&'a Term> {
        self.by_subject
            .get(subject)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|(pred, _)| pred == predicate)
                    .map(|(_, object)| object)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn predicates(&self, subject: &str) -> Vec<&str> {
        self.by_subject
            .get(subject)
            .map(|entries| entries.iter().map(|(pred, _)| pred.as_str()).collect())
            .unwrap_or_default()
    }
}

fn collect_shape_keys(dataset: &RdfDataset) -> BTreeSet<String> {
    let index = RdfIndex::build(dataset);
    let mut keys = BTreeSet::new();
    let parameters = shacl_constraint_parameter_predicates();
    let targets = shacl_target_predicates();
    for (subject, entries) in &index.by_subject {
        for (predicate, object) in entries {
            if predicate == RDF_TYPE {
                if let Term::NamedNode(node) = object {
                    if matches!(
                        node.as_str(),
                        "http://www.w3.org/ns/shacl#NodeShape"
                            | "http://www.w3.org/ns/shacl#PropertyShape"
                    ) {
                        keys.insert(subject.clone());
                    }
                }
            }
            if targets.contains(predicate)
                || parameters.contains(predicate)
                || predicate == &sh("path")
            {
                keys.insert(subject.clone());
            }
            if matches!(
                predicate.as_str(),
                p if p == sh("node")
                    || p == sh("property")
                    || p == sh("not")
                    || p == sh("qualifiedValueShape")
            ) && matches!(object, Term::BlankNode(_) | Term::NamedNode(_))
            {
                keys.insert(object.to_string());
            }
            if predicate == &sh("and") || predicate == &sh("or") || predicate == &sh("xone") {
                if let Ok(members) =
                    read_rdf_list(&index, object, &Limits::default(), &mut Vec::new())
                {
                    for member in members {
                        if matches!(member, Term::BlankNode(_) | Term::NamedNode(_)) {
                            keys.insert(member.to_string());
                        }
                    }
                }
            }
        }
    }
    keys
}

fn read_rdf_list(
    index: &RdfIndex,
    head: &Term,
    limits: &Limits,
    stack: &mut Vec<String>,
) -> Result<Vec<Term>> {
    let mut items = Vec::new();
    let mut current = head.clone();
    loop {
        match &current {
            Term::NamedNode(node) if node.as_str() == RDF_NIL => return Ok(items),
            Term::NamedNode(_) => {
                return Err(Error::validation(
                    "shacl_invalid_list",
                    "RDF list must be terminated by rdf:nil",
                )
                .with_format("shacl"))
            }
            Term::Literal(_) | Term::Triple(_) => {
                return Err(Error::validation(
                    "shacl_invalid_list",
                    "RDF list node must be an IRI or a blank node",
                )
                .with_format("shacl"))
            }
            Term::BlankNode(_) => {}
        }
        let key = current.to_string();
        if stack.contains(&key) {
            return Err(
                Error::validation("shacl_invalid_list", "cyclic RDF list in shapes graph")
                    .with_format("shacl"),
            );
        }
        limits.check_recursion(stack.len() + 1)?;
        limits.check_depth(stack.len() + 1, Some("shacl"))?;
        stack.push(key.clone());
        let first = index.objects(&key, RDF_FIRST);
        if first.len() != 1 {
            return Err(Error::validation(
                "shacl_invalid_list",
                format!("RDF list node {key} must have exactly one rdf:first"),
            )
            .with_format("shacl"));
        }
        items.push(first[0].clone());
        let rest = index.objects(&key, RDF_REST);
        if rest.len() != 1 {
            return Err(Error::validation(
                "shacl_invalid_list",
                format!("RDF list node {key} must have exactly one rdf:rest"),
            )
            .with_format("shacl"));
        }
        current = rest[0].clone();
        stack.pop();
    }
}

fn node_id_json(term: &Term) -> Value {
    term_to_json(term.as_ref())
}

fn literal_lexical(term: &Term) -> Option<&str> {
    match term {
        Term::Literal(literal) => Some(literal.value()),
        _ => None,
    }
}

fn literal_bool(term: &Term) -> Option<bool> {
    match literal_lexical(term)? {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}

fn literal_u64(term: &Term, what: &str) -> Result<u64> {
    let lexical = literal_lexical(term).ok_or_else(|| {
        Error::validation(
            "shacl_invalid_shape",
            format!("{what} must be an integer literal"),
        )
        .with_format("shacl")
    })?;
    lexical.trim().parse::<u64>().map_err(|_| {
        Error::validation(
            "shacl_invalid_shape",
            format!("{what} must be a non-negative integer, found {lexical:?}"),
        )
        .with_format("shacl")
    })
}

fn iri_string(term: &Term, what: &str) -> Result<String> {
    match term {
        Term::NamedNode(node) => Ok(node.as_str().to_string()),
        other => Err(Error::validation(
            "shacl_invalid_shape",
            format!("{what} must be an IRI, found {other}"),
        )
        .with_format("shacl")),
    }
}

fn severity_from_iri(iri: &str) -> String {
    match iri {
        "http://www.w3.org/ns/shacl#Violation" => "violation".to_string(),
        "http://www.w3.org/ns/shacl#Warning" => "warning".to_string(),
        "http://www.w3.org/ns/shacl#Info" => "info".to_string(),
        "http://www.w3.org/ns/shacl#Trace" => "trace".to_string(),
        "http://www.w3.org/ns/shacl#Debug" => "debug".to_string(),
        other => other.to_string(),
    }
}

fn node_kind_from_iri(iri: &str) -> Result<String> {
    match iri {
        "http://www.w3.org/ns/shacl#IRI" => Ok("iri".to_string()),
        "http://www.w3.org/ns/shacl#BlankNode" => Ok("blank_node".to_string()),
        "http://www.w3.org/ns/shacl#Literal" => Ok("literal".to_string()),
        "http://www.w3.org/ns/shacl#BlankNodeOrIRI" => Ok("blank_node_or_iri".to_string()),
        "http://www.w3.org/ns/shacl#BlankNodeOrLiteral" => Ok("blank_node_or_literal".to_string()),
        "http://www.w3.org/ns/shacl#IRIOrLiteral" => Ok("iri_or_literal".to_string()),
        other => Err(Error::validation(
            "shacl_invalid_shape",
            format!("unknown sh:nodeKind {other}"),
        )
        .with_format("shacl")),
    }
}

fn parse_path(index: &RdfIndex, term: &Term, limits: &Limits, depth: usize) -> Result<Value> {
    limits.check_depth(depth, Some("shacl"))?;
    limits.check_recursion(depth)?;
    match term {
        Term::NamedNode(node) => Ok(json!({"type": "predicate", "iri": node.as_str()})),
        Term::BlankNode(_) => {
            let key = term.to_string();
            // A sequence path is encoded as an RDF list.
            if !index.objects(&key, RDF_FIRST).is_empty() {
                let items = read_rdf_list(index, term, limits, &mut Vec::new())?;
                let mut paths = Vec::new();
                for item in &items {
                    paths.push(parse_path(index, item, limits, depth + 1)?);
                }
                return Ok(json!({"type": "sequence", "items": paths}));
            }
            let mut results: Vec<Value> = Vec::new();
            for predicate in index.predicates(&key) {
                let objects = index.objects(&key, predicate);
                let object = objects.first().ok_or_else(|| {
                    Error::validation("shacl_invalid_path", "empty SHACL path property")
                        .with_format("shacl")
                })?;
                match predicate {
                    p if p == sh("inversePath") => {
                        results.push(json!({
                            "type": "inverse",
                            "path": parse_path(index, object, limits, depth + 1)?,
                        }));
                    }
                    p if p == sh("alternativePath") => {
                        let items = read_rdf_list(index, object, limits, &mut Vec::new())?;
                        let mut paths = Vec::new();
                        for item in &items {
                            paths.push(parse_path(index, item, limits, depth + 1)?);
                        }
                        results.push(json!({"type": "alternative", "items": paths}));
                    }
                    p if p == sh("zeroOrMorePath") => {
                        results.push(json!({
                            "type": "zero_or_more",
                            "path": parse_path(index, object, limits, depth + 1)?,
                        }));
                    }
                    p if p == sh("oneOrMorePath") => {
                        results.push(json!({
                            "type": "one_or_more",
                            "path": parse_path(index, object, limits, depth + 1)?,
                        }));
                    }
                    p if p == sh("zeroOrOnePath") => {
                        results.push(json!({
                            "type": "zero_or_one",
                            "path": parse_path(index, object, limits, depth + 1)?,
                        }));
                    }
                    _ => {}
                }
            }
            if results.len() == 1 {
                Ok(results.pop().expect("one path"))
            } else if results.is_empty() {
                Err(Error::validation(
                    "shacl_invalid_path",
                    format!("blank node {key} used as sh:path has no SHACL path predicate"),
                )
                .with_format("shacl"))
            } else {
                Err(Error::validation(
                    "shacl_invalid_path",
                    format!("SHACL path node {key} has multiple path predicates"),
                )
                .with_format("shacl"))
            }
        }
        Term::Literal(_) | Term::Triple(_) => Err(Error::validation(
            "shacl_invalid_path",
            "sh:path must be an IRI or a blank node path expression",
        )
        .with_format("shacl")),
    }
}

struct IntrospectContext<'a> {
    index: &'a RdfIndex,
    limits: &'a Limits,
    stack: Vec<String>,
}

fn shape_json(ctx: &mut IntrospectContext<'_>, key: &str, depth: usize) -> Result<Value> {
    if ctx.stack.iter().any(|entry| entry == key) {
        let term = ctx.index.terms.get(key).cloned();
        return Ok(json!({
            "id": term.as_ref().map(node_id_json).unwrap_or(Value::Null),
            "ref": true,
        }));
    }
    ctx.limits.check_depth(depth, Some("shacl"))?;
    ctx.limits.check_recursion(depth)?;
    ctx.stack.push(key.to_string());
    let result = shape_json_inner(ctx, key, depth);
    ctx.stack.pop();
    result
}

fn shape_json_inner(ctx: &mut IntrospectContext<'_>, key: &str, depth: usize) -> Result<Value> {
    let index = ctx.index;
    let term = index.terms.get(key).cloned().unwrap_or_else(|| {
        // Fallback for nodes never seen as subject/object (should not happen).
        Term::NamedNode(NamedNode::new("http://example.org/unknown").expect("static IRI"))
    });
    let has_path = !index.objects(key, &sh("path")).is_empty();
    let shape_kind = if has_path {
        "property_shape"
    } else {
        "node_shape"
    };

    let mut object = Map::new();
    object.insert("id".into(), node_id_json(&term));
    object.insert("shape_kind".into(), Value::String(shape_kind.to_string()));

    // Targets.
    let mut targets: Vec<Value> = Vec::new();
    for (predicate, kind) in [
        ("targetNode", "target_node"),
        ("targetClass", "target_class"),
        ("targetSubjectsOf", "target_subjects_of"),
        ("targetObjectsOf", "target_objects_of"),
    ] {
        for object_term in index.objects(key, &sh(predicate)) {
            targets.push(json!({
                "type": kind,
                "value": node_id_json(object_term),
            }));
        }
    }
    targets.sort_by_cached_key(Value::to_string);
    object.insert("targets".into(), Value::Array(targets));

    // Severity (default sh:Violation).
    let severity = match index.objects(key, &sh("severity")).first() {
        Some(Term::NamedNode(node)) => severity_from_iri(node.as_str()),
        Some(other) => {
            return Err(Error::validation(
                "shacl_invalid_shape",
                format!("sh:severity must be an IRI, found {other}"),
            )
            .with_format("shacl"))
        }
        None => "violation".to_string(),
    };
    object.insert("severity".into(), Value::String(severity));

    // Messages.
    let mut messages: Vec<Value> = index
        .objects(key, &sh("message"))
        .into_iter()
        .filter_map(|message| match message {
            Term::Literal(literal) => {
                let mut entry = Map::new();
                entry.insert("value".into(), Value::String(literal.value().to_string()));
                if let Some(language) = literal.language() {
                    entry.insert("language".into(), Value::String(language.to_string()));
                }
                if let Some(direction) = literal.direction() {
                    entry.insert("direction".into(), Value::String(direction.to_string()));
                }
                Some(Value::Object(entry))
            }
            _ => None,
        })
        .collect();
    messages.sort_by_cached_key(Value::to_string);
    object.insert("messages".into(), Value::Array(messages));

    // Path.
    if let Some(path_term) = index.objects(key, &sh("path")).first() {
        object.insert(
            "path".into(),
            parse_path(index, path_term, ctx.limits, depth + 1)?,
        );
    } else {
        object.insert("path".into(), Value::Null);
    }

    // Cardinality.
    let min_count = match index.objects(key, &sh("minCount")).first() {
        Some(term) => Some(literal_u64(term, "sh:minCount")?),
        None => None,
    };
    let max_count = match index.objects(key, &sh("maxCount")).first() {
        Some(term) => Some(literal_u64(term, "sh:maxCount")?),
        None => None,
    };
    object.insert(
        "min_count".into(),
        min_count.map(|v| json!(v)).unwrap_or(Value::Null),
    );
    object.insert(
        "max_count".into(),
        max_count.map(|v| json!(v)).unwrap_or(Value::Null),
    );

    // datatype / class / nodeKind / in / pattern / flags.
    let datatype = match index.objects(key, &sh("datatype")).first() {
        Some(term) => Some(iri_string(term, "sh:datatype")?),
        None => None,
    };
    object.insert(
        "datatype".into(),
        datatype.map(Value::String).unwrap_or(Value::Null),
    );
    let classes: Vec<Value> = index
        .objects(key, &sh("class"))
        .into_iter()
        .map(node_id_json)
        .collect();
    object.insert("class".into(), Value::Array(classes));
    let node_kind = match index.objects(key, &sh("nodeKind")).first() {
        Some(term) => Some(node_kind_from_iri(&iri_string(term, "sh:nodeKind")?)?),
        None => None,
    };
    object.insert(
        "node_kind".into(),
        node_kind.map(Value::String).unwrap_or(Value::Null),
    );
    let in_values = match index.objects(key, &sh("in")).first() {
        Some(head) => {
            let items = read_rdf_list(index, head, ctx.limits, &mut Vec::new())?;
            Some(items.iter().map(node_id_json).collect::<Vec<_>>())
        }
        None => None,
    };
    object.insert(
        "in".into(),
        in_values.map(Value::Array).unwrap_or(Value::Null),
    );
    let pattern = index
        .objects(key, &sh("pattern"))
        .first()
        .and_then(|term| literal_lexical(term).map(str::to_string));
    let pattern_flags = index
        .objects(key, &sh("flags"))
        .first()
        .and_then(|term| literal_lexical(term).map(str::to_string));
    object.insert(
        "pattern".into(),
        pattern.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        "pattern_flags".into(),
        pattern_flags.map(Value::String).unwrap_or(Value::Null),
    );

    // closed / ignoredProperties.
    let closed = index
        .objects(key, &sh("closed"))
        .first()
        .map(|term| {
            literal_bool(term).ok_or_else(|| {
                Error::validation("shacl_invalid_shape", "sh:closed must be a boolean literal")
                    .with_format("shacl")
            })
        })
        .transpose()?
        .unwrap_or(false);
    object.insert("closed".into(), Value::Bool(closed));
    let ignored = match index.objects(key, &sh("ignoredProperties")).first() {
        Some(head) => read_rdf_list(index, head, ctx.limits, &mut Vec::new())?
            .iter()
            .map(node_id_json)
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    object.insert("ignored_properties".into(), Value::Array(ignored));

    // Additional core constraints (optional fields).
    for (local, field) in [
        ("minInclusive", "min_inclusive"),
        ("maxInclusive", "max_inclusive"),
        ("minExclusive", "min_exclusive"),
        ("maxExclusive", "max_exclusive"),
        ("hasValue", "has_value"),
    ] {
        if let Some(term) = index.objects(key, &sh(local)).first() {
            object.insert(field.into(), node_id_json(term));
        }
    }
    for (local, field) in [
        ("minLength", "min_length"),
        ("maxLength", "max_length"),
        ("qualifiedMinCount", "qualified_min_count"),
        ("qualifiedMaxCount", "qualified_max_count"),
    ] {
        if let Some(term) = index.objects(key, &sh(local)).first() {
            object.insert(field.into(), json!(literal_u64(term, &sh(local))?));
        }
    }
    for (local, field) in [
        ("equals", "equals"),
        ("disjoint", "disjoint"),
        ("lessThan", "less_than"),
        ("lessThanOrEquals", "less_than_or_equals"),
    ] {
        if let Some(term) = index.objects(key, &sh(local)).first() {
            object.insert(field.into(), node_id_json(term));
        }
    }
    if let Some(term) = index.objects(key, &sh("uniqueLang")).first() {
        object.insert(
            "unique_lang".into(),
            Value::Bool(literal_bool(term).ok_or_else(|| {
                Error::validation(
                    "shacl_invalid_shape",
                    "sh:uniqueLang must be a boolean literal",
                )
                .with_format("shacl")
            })?),
        );
    }
    if let Some(head) = index.objects(key, &sh("languageIn")).first() {
        let items = read_rdf_list(index, head, ctx.limits, &mut Vec::new())?;
        object.insert(
            "language_in".into(),
            Value::Array(
                items
                    .iter()
                    .filter_map(|term| {
                        literal_lexical(term).map(|text| Value::String(text.to_string()))
                    })
                    .collect(),
            ),
        );
    }

    // Nested shapes: node / property / not / and / or / xone / qualified.
    if let Some(node_term) = index.objects(key, &sh("node")).first() {
        object.insert(
            "node_shape".into(),
            shape_json(ctx, &node_term.to_string(), depth + 1)?,
        );
    } else {
        object.insert("node_shape".into(), Value::Null);
    }
    let mut properties = Vec::new();
    let mut property_terms: Vec<String> = index
        .objects(key, &sh("property"))
        .into_iter()
        .map(ToString::to_string)
        .collect();
    property_terms.sort();
    for property_key in property_terms {
        properties.push(shape_json(ctx, &property_key, depth + 1)?);
    }
    object.insert("property_shapes".into(), Value::Array(properties));
    if let Some(not_term) = index.objects(key, &sh("not")).first() {
        object.insert(
            "not_shape".into(),
            shape_json(ctx, &not_term.to_string(), depth + 1)?,
        );
    } else {
        object.insert("not_shape".into(), Value::Null);
    }
    for (local, field) in [
        ("and", "and_shapes"),
        ("or", "or_shapes"),
        ("xone", "xone_shapes"),
    ] {
        let mut shapes = Vec::new();
        if let Some(head) = index.objects(key, &sh(local)).first() {
            let members = read_rdf_list(index, head, ctx.limits, &mut Vec::new())?;
            for member in members {
                shapes.push(shape_json(ctx, &member.to_string(), depth + 1)?);
            }
        }
        object.insert(field.into(), Value::Array(shapes));
    }
    if let Some(qvs) = index.objects(key, &sh("qualifiedValueShape")).first() {
        object.insert(
            "qualified_value_shape".into(),
            shape_json(ctx, &qvs.to_string(), depth + 1)?,
        );
    }
    if let Some(term) = index
        .objects(key, &sh("qualifiedValueShapesDisjoint"))
        .first()
    {
        if let Some(flag) = literal_bool(term) {
            object.insert("qualified_value_shapes_disjoint".into(), Value::Bool(flag));
        }
    }

    Ok(Value::Object(object))
}

fn introspect_dataset(dataset: &RdfDataset, shape_count: usize, limits: &Limits) -> Result<Value> {
    // Canonicalize blank-node labels (RDFC-1.0) so introspection output is
    // deterministic across parses and identical across the Rust, C and wasm
    // surfaces for the same shapes graph.
    let mut canonical = dataset.inner().clone();
    canonical.canonicalize(CanonicalizationAlgorithm::Rdfc10 {
        hash_algorithm: CanonicalizationHashAlgorithm::Sha256,
    });
    let canonical_dataset = RdfDataset::from_parts(canonical, dataset.prefixes().clone());
    let dataset = &canonical_dataset;
    let index = RdfIndex::build(dataset);
    let keys = collect_shape_keys(dataset);
    let mut shapes = Vec::new();
    for key in &keys {
        let mut ctx = IntrospectContext {
            index: &index,
            limits,
            stack: Vec::new(),
        };
        shapes.push(shape_json(&mut ctx, key, 0)?);
    }
    let mut prefixes = Map::new();
    for (prefix, iri) in dataset.prefixes().iter() {
        prefixes.insert(prefix.to_string(), Value::String(iri.to_string()));
    }
    Ok(json!({
        "format": "shacl",
        "version": "1.2",
        "shape_count": shape_count.max(keys.len()),
        "prefixes": Value::Object(prefixes),
        "shapes": shapes,
    }))
}

/// Introspection with explicit limits (validates the shapes graph first).
pub fn introspect_shacl_shapes(
    shapes: &[u8],
    shapes_format: Format,
    options: &ShaclOptions,
) -> Result<Value> {
    let parsed = parse_shacl_shapes(shapes, shapes_format, options)?;
    parsed.introspect()
}

// ---------------------------------------------------------------------------
// Shape graph depth check
// ---------------------------------------------------------------------------

fn check_shape_graph_depth(dataset: &RdfDataset, limits: &Limits) -> Result<()> {
    if limits.max_depth == 0 && limits.max_recursion == 0 {
        return Ok(());
    }
    let index = RdfIndex::build(dataset);
    let keys = collect_shape_keys(dataset);
    let mut memo: BTreeMap<String, usize> = BTreeMap::new();
    for key in &keys {
        shape_depth(&index, key, &mut Vec::new(), &mut memo, limits)?;
    }
    Ok(())
}

fn shape_depth(
    index: &RdfIndex,
    key: &str,
    stack: &mut Vec<String>,
    memo: &mut BTreeMap<String, usize>,
    limits: &Limits,
) -> Result<usize> {
    if let Some(depth) = memo.get(key) {
        return Ok(*depth);
    }
    if stack.iter().any(|entry| entry == key) {
        // Cyclic reference: SHACL recursion semantics handle it; bound by
        // max_recursion only for acyclic nesting.
        return Ok(0);
    }
    let depth = stack.len() + 1;
    limits.check_depth(depth, Some("shacl"))?;
    limits.check_recursion(depth)?;
    stack.push(key.to_string());
    let mut children: Vec<String> = Vec::new();
    for local in ["node", "property", "not", "qualifiedValueShape"] {
        for term in index.objects(key, &sh(local)) {
            children.push(term.to_string());
        }
    }
    for local in ["and", "or", "xone"] {
        if let Some(head) = index.objects(key, &sh(local)).first() {
            if let Ok(members) = read_rdf_list(index, head, limits, &mut Vec::new()) {
                for member in members {
                    children.push(member.to_string());
                }
            }
        }
    }
    let mut max_child = 0usize;
    for child in children {
        let child_depth = shape_depth(index, &child, stack, memo, limits)?;
        max_child = max_child.max(child_depth);
    }
    stack.pop();
    let result = max_child + 1;
    memo.insert(key.to_string(), result);
    Ok(result)
}
