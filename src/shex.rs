//! ShEx 2.1 schema parsing, validation and introspection.
//!
//! # Phases
//!
//! 1. [`parse_shex_schema`] — parse a ShExC (compact) or ShExJ (JSON)
//!    schema into a [`ShexSchema`], refusing remote `IMPORT`s and
//!    `EXTERNAL` shape references loudly (safe defaults: no remote fetch).
//! 2. [`ShexSchema::introspect`] / [`shex_introspect`] — shape list with
//!    the ShExJ form and a normalized constraint summary (predicate /
//!    inverse, cardinality min/max, value expression node kind, datatype,
//!    value set, pattern/flags, closed/extra, nested expressions).
//! 3. [`ShexSchema::validate`] / [`shex_validate`] — validate a data graph
//!    against a shape map and return a structured [`ShexReport`].
//!
//! # Safe defaults
//!
//! * No remote fetch: `IMPORT` is refused
//!   (`shex_import_unsupported`), `EXTERNAL` shape references are refused
//!   (`shex_external_shape_unsupported`), and no external shape resolver
//!   is installed.
//! * Data graphs with named graphs are refused
//!   (`named_graphs_not_supported_for_shex`) rather than silently
//!   validating one graph.
//! * Hazard limits: `max_input_bytes`, `max_quads`, `max_depth`,
//!   `max_recursion`, `max_validation_results`, `max_time_ms`; an optional
//!   `max_steps` bounds the validation engine's step count.
//!
//! # Source spans
//!
//! ShEx validation operates on an RDF graph, so structured validation
//! results carry `"source_span": null`. ShExC syntax errors carry the
//! parser's 1-based line and column.

use std::collections::BTreeMap;

use prefixmap::IriRef;
use rudof_iri::IriS;
use rudof_rdf::rdf_core::{RDFFormat, SHACLPath};
use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use shex_ast::compact::shapemap_parser::ShapeMapParser;
use shex_ast::ir::ast2ir::AST2IR;
use shex_ast::ir::map_state::MapState;
use shex_ast::ir::schema_ir::SchemaIR;
use shex_ast::ir::semantic_actions_registry::SemanticActionsRegistry;
use shex_ast::shapemap::ValidationStatus;
use shex_ast::{
    NodeConstraint, ObjectValue, ResolveMethod, ShExParser, Shape, ShapeExpr, ShapeExprLabel,
    StringFacet, TripleExpr, TripleExprLabel, ValueSetValue, XsFacet,
};
use shex_validation::{Validator, ValidatorConfig};

use crate::error::{position_at, Error, Result, SourcePosition, SourceSpan};
use crate::format::Format;
use crate::limits::{Deadline, Limits};
use crate::model::{term_to_json, GraphNameRef, RdfDataset};
use crate::parse::{parse_with, ParseOptions};
use crate::serialize::{serialize_str, SerializeOptions};
use crate::shacl::object_to_term;

/// ShEx syntax accepted by [`parse_shex_schema`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ShexSyntax {
    /// ShExC compact syntax (the default).
    #[default]
    Shexc,
    /// ShExJ JSON syntax.
    Shexj,
}

/// Options for ShEx schema parsing, validation and introspection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShexOptions {
    /// Base IRI for the schema (defaults to `http://example.org/`).
    pub base_iri: Option<String>,
    /// Base IRI for the data graph (defaults to `base_iri`).
    pub data_base_iri: Option<String>,
    /// Schema syntax.
    pub syntax: ShexSyntax,
    /// Hazard limits.
    pub limits: Limits,
    /// Optional step budget passed to the ShEx validation engine.
    pub max_steps: Option<usize>,
    /// Include conformant `(node, shape)` entries in the report results.
    pub include_conformant: bool,
}

impl Default for ShexOptions {
    fn default() -> Self {
        Self {
            base_iri: None,
            data_base_iri: None,
            syntax: ShexSyntax::Shexc,
            limits: Limits::default(),
            max_steps: None,
            include_conformant: true,
        }
    }
}

/// A parsed (and compiled) ShEx schema.
pub struct ShexSchema {
    ast: shex_ast::Schema,
    compiled: SchemaIR,
    base: IriS,
    shape_count: usize,
}

impl std::fmt::Debug for ShexSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShexSchema")
            .field("base", &self.base)
            .field("shape_count", &self.shape_count)
            .finish_non_exhaustive()
    }
}

/// One structured ShEx validation result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShexResult {
    /// The focus node.
    pub focus_node: Value,
    /// The shape label validated against.
    pub shape: String,
    /// `conformant`, `nonconformant`, `pending` or `inconsistent`.
    pub status: String,
    /// `violation` for a nonconformant entry, `info` otherwise.
    pub severity: String,
    /// Reason / explanation message.
    pub message: Vec<Value>,
    /// The source shape (same as `shape`).
    pub source_shape: Value,
    /// No value node is tracked separately by the ShEx engine.
    pub value: Value,
    /// No property path is tracked separately by the ShEx engine.
    pub path: Value,
    /// No constraint component is tracked separately by the ShEx engine.
    pub source_constraint_component: Value,
    /// Engine app-info (failure paths/reasons) attached to the result.
    pub app_info: Value,
    /// Always `null`: validation runs over an RDF graph without source
    /// positions.
    pub source_span: Value,
}

/// A structured ShEx validation report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShexReport {
    /// Whether every validated `(node, shape)` pair conforms.
    pub conforms: bool,
    /// Structured results sorted deterministically.
    pub results: Vec<ShexResult>,
    /// Counts by status.
    pub counts: BTreeMap<String, usize>,
}

impl ShexReport {
    /// The report as a JSON value.
    pub fn to_json_value(&self) -> Value {
        json!({
            "format": "shex",
            "version": "2.1",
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

fn shex_base(options: &ShexOptions) -> Result<IriS> {
    let base = options
        .base_iri
        .clone()
        .unwrap_or_else(|| "http://example.org/".to_string());
    IriS::new(&base)
        .map_err(|error| Error::invalid_argument(format!("invalid base IRI {base:?}: {error}")))
}

fn data_parse_options(options: &ShexOptions) -> ParseOptions {
    let mut parse = ParseOptions::new().with_limits(options.limits.clone());
    parse.base_iri = options
        .data_base_iri
        .clone()
        .or_else(|| options.base_iri.clone());
    parse
}

fn require_single_graph(dataset: &RdfDataset) -> Result<()> {
    if dataset
        .iter()
        .any(|quad| !matches!(quad.graph_name, GraphNameRef::DefaultGraph))
    {
        return Err(Error::unsupported(
            "named_graphs_not_supported_for_shex",
            "ShEx validation must operate on a single RDF graph; drop the named graphs or serialize the graph as Turtle/N-Triples first",
        )
        .with_format("shex"));
    }
    Ok(())
}

fn to_rudof_graph(dataset: &RdfDataset) -> Result<OxigraphInMemory> {
    let nquads = serialize_str(dataset, Format::NQuads, &SerializeOptions::default())?;
    OxigraphInMemory::from_str(&nquads, &RDFFormat::NQuads, None, &ReaderMode::Strict).map_err(
        |error| {
            Error::validation(
                "shex_parse_error",
                format!("converting the data graph for ShEx validation failed: {error}"),
            )
            .with_format("shex")
        },
    )
}

fn shape_label_string(label: &ShapeExprLabel) -> String {
    match label {
        ShapeExprLabel::IriRef { value } => value.to_string(),
        ShapeExprLabel::BNode { value } => value.to_string(),
        ShapeExprLabel::Start => "START".to_string(),
    }
}

fn triple_label_string(label: &TripleExprLabel) -> String {
    label.to_string()
}

fn shex_parse_error(input: &[u8], error: &shex_ast::compact::ParseError) -> Error {
    let message = error.to_string();
    let mut out = Error::parse_kind("shex", "syntax", message);
    if let shex_ast::compact::ParseError::NomError { err } = error {
        let line = err.line.max(1) as u64;
        let column = err.column.max(1) as u64;
        out.span = Some(SourceSpan::point(SourcePosition {
            line,
            column,
            offset: byte_offset_for_line_column(input, line, column),
        }));
    }
    out
}

fn byte_offset_for_line_column(input: &[u8], line: u64, column: u64) -> u64 {
    let mut current_line = 1u64;
    let mut index = 0usize;
    while index < input.len() && current_line < line {
        if input[index] == b'\n' {
            current_line += 1;
        }
        index += 1;
    }
    let start = index;
    let mut chars = 0u64;
    while index < input.len() && chars + 1 < column && input[index] != b'\n' {
        if (input[index] & 0xC0) != 0x80 {
            chars += 1;
        }
        index += 1;
    }
    if current_line == line {
        index as u64
    } else {
        start as u64
    }
}

fn schema_has_external(ast: &shex_ast::Schema) -> bool {
    fn expr_has_external(expr: &ShapeExpr) -> bool {
        match expr {
            ShapeExpr::External => true,
            ShapeExpr::ShapeOr { shape_exprs } | ShapeExpr::ShapeAnd { shape_exprs } => shape_exprs
                .iter()
                .any(|wrapper| expr_has_external(&wrapper.se)),
            ShapeExpr::ShapeNot { shape_expr } => expr_has_external(&shape_expr.se),
            ShapeExpr::Shape(shape) => shape
                .expression
                .as_ref()
                .is_some_and(|wrapper| triple_has_external(&wrapper.te)),
            ShapeExpr::NodeConstraint(_)
            | ShapeExpr::TripleTermConstraint(_)
            | ShapeExpr::Ref(_) => false,
        }
    }

    fn triple_has_external(expr: &TripleExpr) -> bool {
        match expr {
            TripleExpr::EachOf { expressions, .. } | TripleExpr::OneOf { expressions, .. } => {
                expressions
                    .iter()
                    .any(|wrapper| triple_has_external(&wrapper.te))
            }
            TripleExpr::TripleConstraint { value_expr, .. } => {
                value_expr.as_deref().is_some_and(expr_has_external)
            }
            TripleExpr::Ref(_) => false,
        }
    }

    let shapes_have_external = ast
        .shapes()
        .map(|shapes| {
            shapes
                .iter()
                .any(|decl| expr_has_external(&decl.shape_expr))
        })
        .unwrap_or(false);
    let start_has_external = ast.start().as_ref().is_some_and(expr_has_external);
    shapes_have_external || start_has_external
}

fn reject_shex_unsupported(ast: &shex_ast::Schema) -> Result<()> {
    if ast.imports().is_some_and(|imports| !imports.is_empty()) {
        return Err(Error::unsupported(
            "shex_import_unsupported",
            "IMPORT is refused: reptirs never fetches remote ShEx schemas (safe default)",
        )
        .with_format("shex"));
    }
    if schema_has_external(ast) {
        return Err(Error::unsupported(
            "shex_external_shape_unsupported",
            "EXTERNAL shape references are refused: no external shape resolver is configured (safe default)",
        )
        .with_format("shex"));
    }
    Ok(())
}

fn check_ast_depth(ast: &shex_ast::Schema, limits: &Limits) -> Result<()> {
    if limits.max_depth == 0 && limits.max_recursion == 0 {
        return Ok(());
    }
    fn expr_depth(expr: &ShapeExpr, depth: usize, limits: &Limits) -> Result<usize> {
        limits.check_depth(depth, Some("shex"))?;
        limits.check_recursion(depth)?;
        match expr {
            ShapeExpr::ShapeOr { shape_exprs } | ShapeExpr::ShapeAnd { shape_exprs } => {
                let mut max = depth;
                for wrapper in shape_exprs {
                    max = max.max(expr_depth(&wrapper.se, depth + 1, limits)?);
                }
                Ok(max)
            }
            ShapeExpr::ShapeNot { shape_expr } => expr_depth(&shape_expr.se, depth + 1, limits),
            ShapeExpr::Shape(shape) => match &shape.expression {
                Some(wrapper) => triple_depth(&wrapper.te, depth + 1, limits),
                None => Ok(depth),
            },
            _ => Ok(depth),
        }
    }
    fn triple_depth(expr: &TripleExpr, depth: usize, limits: &Limits) -> Result<usize> {
        limits.check_depth(depth, Some("shex"))?;
        limits.check_recursion(depth)?;
        match expr {
            TripleExpr::EachOf { expressions, .. } | TripleExpr::OneOf { expressions, .. } => {
                let mut max = depth;
                for wrapper in expressions {
                    max = max.max(triple_depth(&wrapper.te, depth + 1, limits)?);
                }
                Ok(max)
            }
            TripleExpr::TripleConstraint { value_expr, .. } => match value_expr.as_deref() {
                Some(inner) => expr_depth(inner, depth + 1, limits),
                None => Ok(depth),
            },
            TripleExpr::Ref(_) => Ok(depth),
        }
    }
    if let Some(shapes) = ast.shapes() {
        for decl in &shapes {
            expr_depth(&decl.shape_expr, 1, limits)?;
        }
    }
    if let Some(start) = ast.start() {
        expr_depth(&start, 1, limits)?;
    }
    Ok(())
}

/// Bounds the delimiter nesting of ShExC input before the upstream parser
/// (which recurses per nesting level and can overflow the stack on hostile
/// input). String literals, comments and IRIs are skipped; `<<( ... )>>`
/// triple terms count as one level.
fn check_shex_nesting(text: &str, limits: &Limits) -> Result<()> {
    if limits.max_depth == 0 {
        return Ok(());
    }
    let bytes = text.as_bytes();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    let mut in_iri = false;
    let mut comment = false;
    let mut escaped = false;
    let mut index = 0usize;
    while index < bytes.len() {
        let byte = bytes[index];
        if comment {
            if byte == b'\n' {
                comment = false;
            }
            index += 1;
            continue;
        }
        if let Some(active) = quote {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == active {
                quote = None;
            }
            index += 1;
            continue;
        }
        if in_iri {
            if byte == b'>' {
                in_iri = false;
            }
            index += 1;
            continue;
        }
        match byte {
            b'#' => comment = true,
            b'"' | b'\'' => quote = Some(byte),
            b'<' => {
                if bytes.get(index + 1) == Some(&b'<') && bytes.get(index + 2) == Some(&b'(') {
                    depth += 1;
                    if depth > limits.max_depth {
                        let error = Error::limit(
                            "max_depth",
                            limits.max_depth,
                            format!(
                                "ShEx nesting depth {depth} exceeds max_depth ({})",
                                limits.max_depth
                            ),
                        )
                        .with_format("shex")
                        .with_span(SourceSpan::point(position_at(bytes, index)));
                        return Err(error);
                    }
                    index += 3;
                    continue;
                }
                in_iri = true;
            }
            b'{' | b'[' | b'(' => {
                depth += 1;
                if depth > limits.max_depth {
                    let error = Error::limit(
                        "max_depth",
                        limits.max_depth,
                        format!(
                            "ShEx nesting depth {depth} exceeds max_depth ({})",
                            limits.max_depth
                        ),
                    )
                    .with_format("shex")
                    .with_span(SourceSpan::point(position_at(bytes, index)));
                    return Err(error);
                }
            }
            b'}' | b']' | b')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        index += 1;
    }
    Ok(())
}

/// Phase 1: parse and compile a ShEx schema (ShExC or ShExJ).
pub fn parse_shex_schema(input: &[u8], options: &ShexOptions) -> Result<ShexSchema> {
    options.limits.check_input_len(input.len(), Some("shex"))?;
    let text = std::str::from_utf8(input)
        .map_err(|error| Error::parse("shex", format!("ShEx input is not valid UTF-8: {error}")))?;
    if matches!(options.syntax, ShexSyntax::Shexc)
        && text
            .lines()
            .any(|line| line.trim_start().starts_with("IMPORT"))
    {
        return Err(Error::unsupported(
            "shex_import_unsupported",
            "IMPORT is refused: reptirs never fetches remote ShEx schemas (safe default)",
        )
        .with_format("shex"));
    }
    let base = shex_base(options)?;
    let ast = match options.syntax {
        ShexSyntax::Shexc => {
            check_shex_nesting(text, &options.limits)?;
            ShExParser::parse(text, Some(base.clone()), &base)
                .map_err(|error| shex_parse_error(input, &error))?
        }
        ShexSyntax::Shexj => {
            if let Err(mut error) =
                crate::jsonld::check_json_depth(text.as_bytes(), &options.limits)
            {
                error.format = Some("shex".to_string());
                return Err(error);
            }
            shex_ast::Schema::from_json_str(text).map_err(|error| {
                let mut out = Error::parse("shex", format!("invalid ShExJ schema: {error}"));
                let _ = position_at(input, 0);
                out.format = Some("shex".to_string());
                out
            })?
        }
    };
    reject_shex_unsupported(&ast)?;
    check_ast_depth(&ast, &options.limits)?;

    let mut map_state = MapState::default();
    let registry = SemanticActionsRegistry::default();
    registry.set_map_state(&mut map_state);
    let mut compiler = AST2IR::new(&ResolveMethod::default(), map_state);
    let mut compiled = SchemaIR::new(registry);
    let config = ValidatorConfig::default();
    compiler
        .compile(
            &ast,
            &base,
            &Some(base.clone()),
            &mut compiled,
            config.external_resolvers(),
        )
        .map_err(|error| {
            Error::validation(
                "shex_compile_error",
                format!("ShEx schema compilation failed: {error}"),
            )
            .with_format("shex")
        })?;
    let shape_count =
        ast.shapes().map(|shapes| shapes.len()).unwrap_or(0) + usize::from(ast.start().is_some());
    Ok(ShexSchema {
        ast,
        compiled,
        base,
        shape_count,
    })
}

impl ShexSchema {
    /// The number of declared shape declarations (plus `START` when present).
    pub fn shape_count(&self) -> usize {
        self.shape_count
    }

    /// Phase 2: introspect the schema.
    pub fn introspect(&self) -> Result<Value> {
        introspect_schema(&self.ast)
    }

    /// Phase 3: validate a data graph against a shape map.
    pub fn validate(
        &self,
        data: &[u8],
        data_format: Format,
        shapemap: &str,
        options: &ShexOptions,
    ) -> Result<ShexReport> {
        validate_with_compiled(
            &self.ast,
            &self.compiled,
            &self.base,
            data,
            data_format,
            shapemap,
            options,
        )
    }
}

/// Convenience: parse schema + validate in one call.
pub fn shex_validate(
    schema: &[u8],
    data: &[u8],
    data_format: Format,
    shapemap: &str,
    options: &ShexOptions,
) -> Result<Value> {
    let parsed = parse_shex_schema(schema, options)?;
    let report = parsed.validate(data, data_format, shapemap, options)?;
    Ok(report.to_json_value())
}

/// Convenience: parse schema + introspect in one call.
pub fn shex_introspect(schema: &[u8], options: &ShexOptions) -> Result<Value> {
    let parsed = parse_shex_schema(schema, options)?;
    parsed.introspect()
}

fn check_deadline(options: &ShexOptions, deadline: &Deadline) -> Result<()> {
    if options.limits.max_time_ms == 0 {
        return Ok(());
    }
    deadline.check().map_err(|error| error.with_format("shex"))
}

#[allow(clippy::too_many_arguments)]
fn validate_with_compiled(
    ast: &shex_ast::Schema,
    compiled: &SchemaIR,
    base: &IriS,
    data: &[u8],
    data_format: Format,
    shapemap: &str,
    options: &ShexOptions,
) -> Result<ShexReport> {
    let _ = ast;
    if shapemap.trim().is_empty() {
        return Err(Error::invalid_argument(
            "a ShEx validation requires a non-empty shape map (for example `:node@:Shape`)",
        )
        .with_format("shex"));
    }
    options
        .limits
        .check_input_len(shapemap.len(), Some("shex"))?;
    let deadline = Deadline::new(&options.limits);
    let data_dataset = parse_with(data, data_format, &data_parse_options(options))?;
    require_single_graph(&data_dataset)?;
    let graph = to_rudof_graph(&data_dataset)?;

    let prefixmap = ast.prefixmap();
    let base_nodes = Some(base.clone());
    let base_shapes = Some(base.clone());
    let query_shape_map =
        ShapeMapParser::parse(shapemap, &prefixmap, &base_nodes, &prefixmap, &base_shapes)
            .map_err(|error| {
                Error::validation(
                    "shex_shapemap_error",
                    format!("ShEx shape map error: {error}"),
                )
                .with_format("shex")
            })?;

    let config = ValidatorConfig::default().with_max_steps(options.max_steps);
    let validator = Validator::new(compiled, &config).map_err(|error| {
        Error::validation(
            "shex_validation_error",
            format!("ShEx validator setup failed: {error}"),
        )
        .with_format("shex")
    })?;
    let result_map = validator
        .validate_shapemap(
            &query_shape_map,
            &graph,
            compiled,
            &Some(graph.prefixmap().clone()),
        )
        .map_err(|error| {
            let message = error.to_string();
            let lowered = message.to_ascii_lowercase();
            if lowered.contains("max_steps")
                || lowered.contains("max steps")
                || lowered.contains("step limit")
                || lowered.contains("too many steps")
            {
                let steps = options.max_steps.unwrap_or(0);
                Error::limit("max_steps", steps, message).with_format("shex")
            } else {
                Error::validation("shex_validation_error", message).with_format("shex")
            }
        })?;
    check_deadline(options, &deadline)?;
    options
        .limits
        .check_validation_results(result_map.iter().count())?;

    let mut results: Vec<ShexResult> = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut conforms = true;
    for (node, label, status) in result_map.iter() {
        let status_name = status.code();
        let is_conformant = status.is_conformant();
        if !is_conformant {
            conforms = false;
        }
        *counts.entry(status_name.clone()).or_insert(0) += 1;
        if is_conformant && !options.include_conformant {
            continue;
        }
        let focus_term = object_to_term(node.as_object()).map_err(|error| {
            Error::validation(
                "shex_invalid_term",
                format!("cannot represent ShEx focus node: {error}"),
            )
            .with_format("shex")
        })?;
        let shape = label.to_string();
        let (message, app_info) = match status {
            ValidationStatus::Conformant(info) => (info.to_string(), info.app_info().clone()),
            ValidationStatus::NonConformant(info) => (info.to_string(), info.app_info().clone()),
            ValidationStatus::Pending => ("pending".to_string(), Value::Null),
            ValidationStatus::Inconsistent(conformant, non_conformant) => (
                format!("inconsistent: conformant: {conformant}; non-conformant: {non_conformant}"),
                non_conformant.app_info().clone(),
            ),
        };
        results.push(ShexResult {
            focus_node: term_to_json(focus_term.as_ref()),
            shape: shape.clone(),
            status: status_name,
            severity: if is_conformant { "info" } else { "violation" }.to_string(),
            message: vec![json!({"value": message})],
            source_shape: Value::String(shape),
            value: Value::Null,
            path: Value::Null,
            source_constraint_component: Value::Null,
            app_info,
            source_span: Value::Null,
        });
    }
    results.sort_by_cached_key(|result| {
        format!(
            "{}\u{0}{}\u{0}{}",
            result.focus_node, result.shape, result.status
        )
    });
    Ok(ShexReport {
        conforms,
        results,
        counts,
    })
}

// ---------------------------------------------------------------------------
// Introspection
// ---------------------------------------------------------------------------

fn resolve_iri(schema: &shex_ast::Schema, iri_ref: &IriRef) -> String {
    match iri_ref {
        IriRef::Iri(iri) => iri.as_str().to_string(),
        _ => schema.resolve_iriref(iri_ref).as_str().to_string(),
    }
}

fn node_kind_string(kind: Option<shex_ast::NodeKind>) -> Option<String> {
    kind.map(|kind| match kind {
        shex_ast::NodeKind::Iri => "iri".to_string(),
        shex_ast::NodeKind::BNode => "blank_node".to_string(),
        shex_ast::NodeKind::Literal => "literal".to_string(),
        shex_ast::NodeKind::NonLiteral => "non_literal".to_string(),
    })
}

fn shape_expr_summary(
    schema: &shex_ast::Schema,
    expr: &ShapeExpr,
    limits: &Limits,
    depth: usize,
) -> Result<Value> {
    limits.check_depth(depth, Some("shex"))?;
    limits.check_recursion(depth)?;
    match expr {
        ShapeExpr::Shape(shape) => Ok(shape_summary(schema, shape, limits, depth)),
        ShapeExpr::NodeConstraint(constraint) => Ok(node_constraint_summary(schema, constraint)),
        ShapeExpr::ShapeOr { shape_exprs } => Ok(json!({
            "kind": "shape_or",
            "expressions": shape_exprs.iter().map(|wrapper| shape_expr_summary(schema, &wrapper.se, limits, depth + 1)).collect::<Result<Vec<_>>>()?,
        })),
        ShapeExpr::ShapeAnd { shape_exprs } => Ok(json!({
            "kind": "shape_and",
            "expressions": shape_exprs.iter().map(|wrapper| shape_expr_summary(schema, &wrapper.se, limits, depth + 1)).collect::<Result<Vec<_>>>()?,
        })),
        ShapeExpr::ShapeNot { shape_expr } => Ok(json!({
            "kind": "shape_not",
            "expression": shape_expr_summary(schema, &shape_expr.se, limits, depth + 1)?,
        })),
        ShapeExpr::Ref(label) => Ok(json!({
            "kind": "ref",
            "label": shape_label_string(label),
        })),
        ShapeExpr::External => Ok(json!({"kind": "external"})),
        ShapeExpr::TripleTermConstraint(_) => Ok(json!({"kind": "triple_term_constraint"})),
    }
}

fn value_set_json(schema: &shex_ast::Schema, value: &ValueSetValue) -> Value {
    match value {
        ValueSetValue::ObjectValue(ObjectValue::IriRef(iri)) => {
            json!({"kind": "iri", "iri": resolve_iri(schema, iri)})
        }
        ValueSetValue::ObjectValue(ObjectValue::Literal(_)) => {
            let mut json = serde_json::to_value(value).unwrap_or(Value::Null);
            if let Value::Object(map) = &mut json {
                map.insert("kind".into(), Value::String("literal".into()));
            }
            json
        }
        ValueSetValue::ObjectValue(ObjectValue::TripleTerm(_)) => {
            let mut json = serde_json::to_value(value).unwrap_or(Value::Null);
            if let Value::Object(map) = &mut json {
                map.insert("kind".into(), Value::String("triple_term".into()));
            }
            json
        }
        other => {
            let mut json = serde_json::to_value(other).unwrap_or(Value::Null);
            if let Value::Object(map) = &mut json {
                map.entry("kind".to_string())
                    .or_insert(Value::String("value_set".into()));
            }
            json
        }
    }
}

fn node_constraint_summary(schema: &shex_ast::Schema, constraint: &NodeConstraint) -> Value {
    let datatype = constraint
        .datatype()
        .map(|datatype| resolve_iri(schema, &datatype));
    let values = constraint.values().map(|values| {
        Value::Array(
            values
                .iter()
                .map(|value| value_set_json(schema, value))
                .collect(),
        )
    });
    let facets_json = constraint
        .facets()
        .map(|facets| serde_json::to_value(&facets).unwrap_or(Value::Null));
    let mut pattern = None;
    let mut flags = None;
    if let Some(facets) = constraint.facets() {
        for facet in facets {
            if let XsFacet::StringFacet(StringFacet::Pattern(p)) = facet {
                pattern = Some(p.str.clone());
                flags = p.flags.clone();
            }
        }
    }
    let mut object = Map::new();
    object.insert("kind".into(), Value::String("node_constraint".into()));
    // A datatype (or values) constraint without an explicit nodeKind
    // constrains the node to be a literal in ShEx semantics.
    let inferred_kind = constraint.node_kind().or_else(|| {
        if datatype.is_some() || constraint.values().is_some() {
            Some(shex_ast::NodeKind::Literal)
        } else {
            None
        }
    });
    object.insert(
        "node_kind".into(),
        node_kind_string(inferred_kind)
            .map(Value::String)
            .unwrap_or(Value::Null),
    );
    object.insert(
        "datatype".into(),
        datatype.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        "pattern".into(),
        pattern.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert(
        "flags".into(),
        flags.map(Value::String).unwrap_or(Value::Null),
    );
    object.insert("in".into(), values.clone().unwrap_or(Value::Null));
    object.insert("values".into(), values.unwrap_or(Value::Null));
    object.insert("facets".into(), facets_json.unwrap_or(Value::Null));
    Value::Object(object)
}

fn unbounded_max(max: Option<i32>) -> Option<i32> {
    // The ShExC grammar encodes `*` and `+` as max = -1.
    max.filter(|value| *value >= 0)
}

fn cardinality(min: Option<i32>, max: Option<i32>, has_min: bool) -> Value {
    let effective_min = min.unwrap_or(1);
    let max = unbounded_max(max);
    let effective_max: Option<i32> = match (max, min) {
        (Some(max), _) => Some(max),
        (None, Some(_)) => None,
        (None, None) => Some(1),
    };
    let _ = has_min;
    json!({"min": effective_min, "max": effective_max})
}

fn triple_summary(
    schema: &shex_ast::Schema,
    expr: &TripleExpr,
    limits: &Limits,
    depth: usize,
) -> Result<Value> {
    limits.check_depth(depth, Some("shex"))?;
    limits.check_recursion(depth)?;
    match expr {
        TripleExpr::TripleConstraint {
            inverse,
            negated,
            predicate,
            value_expr,
            min,
            max,
            ..
        } => {
            let value_summary = match value_expr.as_deref() {
                Some(inner) => shape_expr_summary(schema, inner, limits, depth + 1)?,
                None => Value::Null,
            };
            Ok(json!({
                "kind": "triple_constraint",
                "predicate": predicate.as_ref().map(|p| resolve_iri(schema, p)),
                "inverse": inverse.unwrap_or(false),
                "negated": negated.unwrap_or(false),
                "min": min,
                "max": unbounded_max(*max),
                "cardinality": cardinality(*min, *max, min.is_some()),
                "value_expr": value_summary,
            }))
        }
        TripleExpr::EachOf {
            expressions,
            min,
            max,
            ..
        } => Ok(json!({
            "kind": "each_of",
            "min": min,
            "max": unbounded_max(*max),
            "cardinality": cardinality(*min, *max, min.is_some()),
            "expressions": expressions.iter().map(|wrapper| triple_summary(schema, &wrapper.te, limits, depth + 1)).collect::<Result<Vec<_>>>()?,
        })),
        TripleExpr::OneOf {
            expressions,
            min,
            max,
            ..
        } => Ok(json!({
            "kind": "one_of",
            "min": min,
            "max": unbounded_max(*max),
            "cardinality": cardinality(*min, *max, min.is_some()),
            "expressions": expressions.iter().map(|wrapper| triple_summary(schema, &wrapper.te, limits, depth + 1)).collect::<Result<Vec<_>>>()?,
        })),
        TripleExpr::Ref(label) => Ok(json!({
            "kind": "ref",
            "label": triple_label_string(label),
        })),
    }
}

fn shape_summary(schema: &shex_ast::Schema, shape: &Shape, limits: &Limits, depth: usize) -> Value {
    let extra: Vec<Value> = shape
        .extra
        .as_ref()
        .map(|extras| {
            extras
                .iter()
                .map(|iri| Value::String(resolve_iri(schema, iri)))
                .collect()
        })
        .unwrap_or_default();
    let extends: Vec<Value> = shape
        .extends
        .as_ref()
        .map(|extends| {
            extends
                .iter()
                .map(|label| Value::String(shape_label_string(label)))
                .collect()
        })
        .unwrap_or_default();
    let (constraints, summary_error) = match &shape.expression {
        Some(wrapper) => match triple_summary(schema, &wrapper.te, limits, depth + 1) {
            Ok(Value::Object(mut object)) => {
                let kind = object
                    .remove("kind")
                    .and_then(|value| value.as_str().map(str::to_string))
                    .unwrap_or_else(|| "triple_constraint".to_string());
                if kind == "triple_constraint"
                    || kind == "each_of"
                    || kind == "one_of"
                    || kind == "ref"
                {
                    if kind == "ref" {
                        let label = object.remove("label").unwrap_or(Value::Null);
                        (vec![json!({"kind": "ref", "label": label})], None)
                    } else if kind == "each_of" || kind == "one_of" {
                        let expressions = object
                            .remove("expressions")
                            .and_then(|value| value.as_array().cloned())
                            .unwrap_or_default();
                        (expressions, None)
                    } else {
                        let mut constraint = Map::new();
                        constraint.insert("kind".into(), Value::String("triple_constraint".into()));
                        for (key, value) in object {
                            constraint.insert(key, value);
                        }
                        (vec![Value::Object(constraint)], None)
                    }
                } else {
                    (
                        Vec::new(),
                        Some(serde_json::to_string(&Value::Object(object)).unwrap_or_default()),
                    )
                }
            }
            Ok(other) => (vec![other], None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        },
        None => (Vec::new(), None),
    };
    json!({
        "kind": "shape",
        "closed": shape.is_closed(),
        "extra": extra,
        "extends": extends,
        "constraints": constraints,
        "expression_error": summary_error,
    })
}

fn introspect_schema(ast: &shex_ast::Schema) -> Result<Value> {
    let limits = Limits::default();
    let mut prefixes = Map::new();
    if let Some(prefixmap) = ast.prefixmap() {
        for (prefix, iri) in prefixmap.iter() {
            prefixes.insert(prefix.clone(), Value::String(iri.as_str().to_string()));
        }
    }
    let mut shapes = Vec::new();
    if let Some(decls) = ast.shapes() {
        for decl in decls {
            let shape_expr_json = serde_json::to_value(&decl.shape_expr).map_err(|error| {
                Error::validation(
                    "shex_introspection_error",
                    format!("serializing shape expression failed: {error}"),
                )
                .with_format("shex")
            })?;
            let summary = shape_expr_summary(ast, &decl.shape_expr, &limits, 0)?;
            shapes.push(json!({
                "id": shape_label_string(decl.id()),
                "abstract": decl.is_abstract,
                "shape_expr": shape_expr_json,
                "summary": summary,
            }));
        }
    }
    let start = match ast.start() {
        Some(start) => {
            let shape_expr_json = serde_json::to_value(&start).map_err(|error| {
                Error::validation(
                    "shex_introspection_error",
                    format!("serializing START shape failed: {error}"),
                )
                .with_format("shex")
            })?;
            let summary = shape_expr_summary(ast, &start, &limits, 0)?;
            json!({"shape_expr": shape_expr_json, "summary": summary})
        }
        None => Value::Null,
    };
    Ok(json!({
        "format": "shex",
        "version": "2.1",
        "shape_count": shapes.len() + usize::from(!start.is_null()),
        "prefixes": Value::Object(prefixes),
        "shapes": shapes,
        "start": start,
    }))
}

/// Introspection with explicit limits (parses/validates the schema first).
pub fn introspect_shex_schema(schema: &[u8], options: &ShexOptions) -> Result<Value> {
    parse_shex_schema(schema, options)?.introspect()
}

/// Helper re-exported for path JSON consumers; ShEx has no path objects,
/// so this converts a SHACL path shape when a caller mixes the surfaces.
pub fn shex_path_json(path: &SHACLPath) -> Value {
    match path {
        SHACLPath::Predicate { pred } => json!({"type": "predicate", "iri": pred.as_str()}),
        SHACLPath::Inverse { path } => json!({"type": "inverse", "path": shex_path_json(path)}),
        SHACLPath::Sequence { paths } => json!({
            "type": "sequence",
            "items": paths.iter().map(shex_path_json).collect::<Vec<_>>(),
        }),
        SHACLPath::Alternative { paths } => json!({
            "type": "alternative",
            "items": paths.iter().map(shex_path_json).collect::<Vec<_>>(),
        }),
        SHACLPath::ZeroOrMore { path } => {
            json!({"type": "zero_or_more", "path": shex_path_json(path)})
        }
        SHACLPath::OneOrMore { path } => {
            json!({"type": "one_or_more", "path": shex_path_json(path)})
        }
        SHACLPath::ZeroOrOne { path } => {
            json!({"type": "zero_or_one", "path": shex_path_json(path)})
        }
    }
}
