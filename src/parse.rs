//! Parsing RDF documents into [`RdfDataset`] values, with streaming
//! iterators, source spans and hazard limits.

use std::collections::BTreeMap;
use std::io::{self, Read};
use std::sync::{Arc, Mutex};

use oxjsonld::{
    JsonLdLoadDocumentOptions, JsonLdParser, JsonLdProcessingMode, JsonLdRemoteDocument,
    ReaderJsonLdParser,
};
use oxrdf::{GraphName, Quad, Triple};
use oxrdfxml::{RdfXmlParseError, RdfXmlParser, ReaderRdfXmlParser};
use oxttl::nquads::{NQuadsParser, ReaderNQuadsParser};
use oxttl::ntriples::{NTriplesParser, ReaderNTriplesParser};
use oxttl::trig::{ReaderTriGParser, TriGParser};
use oxttl::turtle::{ReaderTurtleParser, TurtleParser};
use oxttl::{TextPosition, TurtleParseError, TurtleSyntaxError};
use serde::{Deserialize, Serialize};

use crate::error::{
    position_at, span_for_range, Error, ErrorCode, Result, SourcePosition, SourceSpan,
};
use crate::format::Format;
use crate::jsonld::{self, JsonLdOptions};
use crate::limits::{Deadline, Limits};
use crate::model::{LocatedQuad, PrefixMap, RdfDataset};

/// Options controlling parsing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParseOptions {
    /// Base IRI for resolving relative IRIs (Turtle, TriG, RDF/XML,
    /// JSON-LD). N-Triples and N-Quads require absolute IRIs.
    pub base_iri: Option<String>,
    /// Predeclared prefixes (Turtle/TriG; merged with the declared ones).
    pub prefixes: BTreeMap<String, String>,
    /// Hazard limits.
    pub limits: Limits,
    /// RDF/XML: accept an internal DTD subset (`<!DOCTYPE ... [...]>`)
    /// with internal general entities. External entities (`SYSTEM` /
    /// `PUBLIC`) are always refused. Default `false`: any DOCTYPE is
    /// refused.
    pub allow_dtd: bool,
    /// JSON-LD options (processing mode, static context map, loader
    /// hook, expand context).
    pub jsonld: JsonLdOptions,
}

impl ParseOptions {
    /// Default options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the base IRI.
    pub fn with_base_iri(mut self, base_iri: impl Into<String>) -> Self {
        self.base_iri = Some(base_iri.into());
        self
    }

    /// Sets the hazard limits.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets the JSON-LD options.
    pub fn with_jsonld(mut self, jsonld: JsonLdOptions) -> Self {
        self.jsonld = jsonld;
        self
    }
}

/// Parses `input` as `format` under the default options.
pub fn parse(input: &[u8], format: Format) -> Result<RdfDataset> {
    parse_with(input, format, &ParseOptions::default())
}

/// Parses UTF-8 `input` as `format` under the default options.
pub fn parse_str(input: &str, format: Format) -> Result<RdfDataset> {
    parse_with(input.as_bytes(), format, &ParseOptions::default())
}

fn base_iri_error(format: Format, base: &str, error: impl std::fmt::Display) -> Error {
    Error::invalid_argument(format!("invalid base IRI {base:?}: {error}"))
        .with_format(format.as_str())
}

/// RDF 1.2 N-Triples/N-Quads `VERSION "1.2"` directive support.
///
/// The upstream `oxttl` 0.2 line parsers do not yet consume the RDF 1.2
/// version announcement; we recognize the directive line and blank it out
/// in place (same byte length, so line/column/byte offsets are preserved).
fn is_version_directive_line(line: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(line) else {
        return false;
    };
    let trimmed = text.trim_start_matches([' ', '\t']);
    let Some(rest) = trimmed.strip_prefix("VERSION") else {
        return false;
    };
    if !rest.starts_with([' ', '\t']) {
        return false;
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    let Some(rest) = rest.strip_prefix('"') else {
        return false;
    };
    let Some((version, rest)) = rest.split_once('"') else {
        return false;
    };
    if !is_version_specifier(version) {
        return false;
    }
    let rest = rest.trim_start_matches([' ', '\t']);
    rest.is_empty() || rest.starts_with('#')
}

fn is_version_specifier(version: &str) -> bool {
    let core = version.split('-').next().unwrap_or("");
    let mut parts = core.split('.');
    let (Some(major), Some(minor), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !major.is_empty()
        && major.chars().all(|c| c.is_ascii_digit())
        && !minor.is_empty()
        && minor.chars().all(|c| c.is_ascii_digit())
}

fn blank_version_directive_line(line: &[u8], out: &mut Vec<u8>) {
    if is_version_directive_line(line) {
        for byte in line {
            out.push(if *byte == b'\r' { b'\r' } else { b' ' });
        }
    } else {
        out.extend_from_slice(line);
    }
}

fn strip_nt_version_directives(input: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    if !input.windows(7).any(|window| window == b"VERSION") {
        return std::borrow::Cow::Borrowed(input);
    }
    let mut out = Vec::with_capacity(input.len());
    let mut start = 0usize;
    for (index, byte) in input.iter().enumerate() {
        if *byte == b'\n' {
            let line = &input[start..index];
            let line_without_cr = line.strip_suffix(b"\r").unwrap_or(line);
            if is_version_directive_line(line_without_cr) {
                for byte in line {
                    out.push(if *byte == b'\r' { b'\r' } else { b' ' });
                }
            } else {
                out.extend_from_slice(line);
            }
            out.push(b'\n');
            start = index + 1;
        }
    }
    if start < input.len() {
        let line = &input[start..];
        let line_without_cr = line.strip_suffix(b"\r").unwrap_or(line);
        if is_version_directive_line(line_without_cr) {
            for byte in line {
                out.push(if *byte == b'\r' { b'\r' } else { b' ' });
            }
        } else {
            out.extend_from_slice(line);
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Streaming filter that blanks RDF 1.2 N-Triples/N-Quads VERSION
/// directive lines without changing byte positions.
struct VersionDirectiveFilter<R> {
    inner: R,
    pending: Vec<u8>,
    output: Vec<u8>,
    output_pos: usize,
    eof: bool,
}

impl<R: Read> VersionDirectiveFilter<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            output: Vec::new(),
            output_pos: 0,
            eof: false,
        }
    }

    fn process_complete_lines(&mut self) {
        let mut start = 0usize;
        let pending = std::mem::take(&mut self.pending);
        let mut rest = Vec::new();
        for (index, byte) in pending.iter().enumerate() {
            if *byte == b'\n' {
                blank_version_directive_line(&pending[start..index], &mut self.output);
                self.output.push(b'\n');
                start = index + 1;
            }
        }
        if start < pending.len() {
            rest.extend_from_slice(&pending[start..]);
        }
        self.pending = rest;
        if self.pending.len() > 4096 {
            // Not a directive line (or an extremely long line): pass through.
            self.output.extend_from_slice(&self.pending);
            self.pending.clear();
        }
    }

    fn drain_output(&mut self, buf: &mut [u8]) -> usize {
        if self.output_pos >= self.output.len() {
            self.output.clear();
            self.output_pos = 0;
            return 0;
        }
        let available = &self.output[self.output_pos..];
        let count = available.len().min(buf.len());
        buf[..count].copy_from_slice(&available[..count]);
        self.output_pos += count;
        count
    }
}

impl<R: Read> Read for VersionDirectiveFilter<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let copied = self.drain_output(buf);
            if copied > 0 {
                return Ok(copied);
            }
            if self.eof {
                if !self.pending.is_empty() {
                    let line = std::mem::take(&mut self.pending);
                    let line_without_cr = line.strip_suffix(b"\r").unwrap_or(&line);
                    if is_version_directive_line(line_without_cr) {
                        for byte in &line {
                            self.output.push(if *byte == b'\r' { b'\r' } else { b' ' });
                        }
                    } else {
                        self.output.extend_from_slice(&line);
                    }
                    self.output_pos = 0;
                    continue;
                }
                return Ok(0);
            }
            let mut chunk = [0u8; 4096];
            let read = self.inner.read(&mut chunk)?;
            if read == 0 {
                self.eof = true;
            } else {
                self.pending.extend_from_slice(&chunk[..read]);
                self.process_complete_lines();
            }
        }
    }
}

/// Parses `input` as `format` under `options`.
pub fn parse_with(input: &[u8], format: Format, options: &ParseOptions) -> Result<RdfDataset> {
    options
        .limits
        .check_input_len(input.len(), Some(format.as_str()))?;
    let deadline = Deadline::new(&options.limits);
    match format {
        Format::NQuads => {
            let stripped = strip_nt_version_directives(input);
            let mut parser = NQuadsParser::new().for_slice(&stripped);
            let mut dataset = RdfDataset::new();
            let mut count = 0usize;
            for item in &mut parser {
                deadline
                    .check()
                    .map_err(|e| e.with_format(format.as_str()))?;
                let quad = item.map_err(|error| ttl_slice_error(&error, format, input))?;
                count += 1;
                options
                    .limits
                    .check_quad_count(count, Some(format.as_str()))?;
                dataset.insert(quad);
            }
            Ok(dataset)
        }
        Format::NTriples => {
            let stripped = strip_nt_version_directives(input);
            let mut parser = NTriplesParser::new().for_slice(&stripped);
            let mut dataset = RdfDataset::new();
            let mut count = 0usize;
            for item in &mut parser {
                deadline
                    .check()
                    .map_err(|e| e.with_format(format.as_str()))?;
                let triple = item.map_err(|error| ttl_slice_error(&error, format, input))?;
                count += 1;
                options
                    .limits
                    .check_quad_count(count, Some(format.as_str()))?;
                dataset.insert(quad_from_default_graph(triple));
            }
            Ok(dataset)
        }
        Format::Turtle => {
            let parser = build_turtle_parser(format, options)?;
            let mut data_parser = parser.for_slice(input);
            let mut dataset = RdfDataset::new();
            let mut count = 0usize;
            for item in &mut data_parser {
                deadline
                    .check()
                    .map_err(|e| e.with_format(format.as_str()))?;
                let triple = item.map_err(|error| ttl_slice_error(&error, format, input))?;
                count += 1;
                options
                    .limits
                    .check_quad_count(count, Some(format.as_str()))?;
                dataset.insert(quad_from_default_graph(triple));
            }
            let prefixes = collect_prefixes(data_parser.prefixes(), &options.prefixes);
            dataset.set_prefixes(prefixes);
            Ok(dataset)
        }
        Format::TriG => {
            let parser = build_trig_parser(format, options)?;
            let mut data_parser = parser.for_slice(input);
            let mut dataset = RdfDataset::new();
            let mut count = 0usize;
            for item in &mut data_parser {
                deadline
                    .check()
                    .map_err(|e| e.with_format(format.as_str()))?;
                let quad = item.map_err(|error| ttl_slice_error(&error, format, input))?;
                count += 1;
                options
                    .limits
                    .check_quad_count(count, Some(format.as_str()))?;
                dataset.insert(quad);
            }
            let prefixes = collect_prefixes(data_parser.prefixes(), &options.prefixes);
            dataset.set_prefixes(prefixes);
            Ok(dataset)
        }
        Format::RdfXml => parse_rdfxml(input, options, &deadline),
        Format::JsonLd => jsonld::to_rdf_with_prefixes(
            input,
            &options.jsonld,
            options.base_iri.as_deref(),
            &options.limits,
        ),
    }
}

fn collect_prefixes<'a>(
    declared: impl Iterator<Item = (&'a str, &'a str)>,
    predeclared: &BTreeMap<String, String>,
) -> PrefixMap {
    let mut map = PrefixMap::new();
    for (prefix, iri) in predeclared {
        map.insert(prefix.clone(), iri.clone());
    }
    for (prefix, iri) in declared {
        map.insert(prefix, iri);
    }
    map
}

fn quad_from_default_graph(triple: Triple) -> Quad {
    Quad::new(
        triple.subject,
        triple.predicate,
        triple.object,
        GraphName::DefaultGraph,
    )
}

fn build_turtle_parser(format: Format, options: &ParseOptions) -> Result<TurtleParser> {
    let mut parser = TurtleParser::new();
    if let Some(base) = &options.base_iri {
        parser = parser
            .with_base_iri(base.clone())
            .map_err(|error| base_iri_error(format, base, error))?;
    }
    for (prefix, iri) in &options.prefixes {
        parser = parser
            .with_prefix(prefix.clone(), iri.clone())
            .map_err(|error| base_iri_error(format, iri, error))?;
    }
    Ok(parser)
}

fn build_trig_parser(format: Format, options: &ParseOptions) -> Result<TriGParser> {
    let mut parser = TriGParser::new();
    if let Some(base) = &options.base_iri {
        parser = parser
            .with_base_iri(base.clone())
            .map_err(|error| base_iri_error(format, base, error))?;
    }
    for (prefix, iri) in &options.prefixes {
        parser = parser
            .with_prefix(prefix.clone(), iri.clone())
            .map_err(|error| base_iri_error(format, iri, error))?;
    }
    Ok(parser)
}

fn build_rdfxml_parser(format: Format, options: &ParseOptions) -> Result<RdfXmlParser> {
    let mut parser = RdfXmlParser::new();
    if let Some(base) = &options.base_iri {
        parser = parser
            .with_base_iri(base.clone())
            .map_err(|error| base_iri_error(format, base, error))?;
    }
    Ok(parser)
}

fn parse_rdfxml(input: &[u8], options: &ParseOptions, deadline: &Deadline) -> Result<RdfDataset> {
    scan_xml_dtd(input, options.allow_dtd)?;
    let parser = build_rdfxml_parser(Format::RdfXml, options)?;
    let mut data_parser = parser.for_slice(input);
    let mut dataset = RdfDataset::new();
    let mut count = 0usize;
    loop {
        let item = data_parser.next();
        let position = data_parser.buffer_position() as usize;
        deadline.check().map_err(|e| e.with_format("rdf-xml"))?;
        match item {
            None => break,
            Some(Ok(triple)) => {
                count += 1;
                options.limits.check_quad_count(count, Some("rdf-xml"))?;
                dataset.insert(quad_from_default_graph(triple));
            }
            Some(Err(error)) => {
                let span = span_for_range(
                    input,
                    position.min(input.len()),
                    (position + 1).min(input.len()),
                );
                return Err(rdfxml_slice_error(&error, span));
            }
        }
    }
    let prefixes = collect_prefixes(data_parser.prefixes(), &options.prefixes);
    dataset.set_prefixes(prefixes);
    Ok(dataset)
}

fn ttl_slice_error(error: &TurtleSyntaxError, format: Format, input: &[u8]) -> Error {
    let location = error.location();
    let span = SourceSpan {
        start: text_position_to_source(&location.start),
        end: text_position_to_source(&location.end),
    };
    let _ = input;
    Error::parse(format.as_str(), error.message()).with_span(span)
}

fn ttl_reader_error(error: TurtleParseError, format: Format) -> Error {
    match error {
        TurtleParseError::Io(io_error) => map_io_error(io_error, format),
        TurtleParseError::Syntax(syntax) => {
            let location = syntax.location();
            let span = SourceSpan {
                start: text_position_to_source(&location.start),
                end: text_position_to_source(&location.end),
            };
            Error::parse(format.as_str(), syntax.message()).with_span(span)
        }
    }
}

fn text_position_to_source(position: &TextPosition) -> SourcePosition {
    SourcePosition {
        line: position.line + 1,
        column: position.column + 1,
        offset: position.offset,
    }
}

fn rdfxml_slice_error(error: &oxrdfxml::RdfXmlSyntaxError, span: SourceSpan) -> Error {
    let message = error.to_string();
    Error::parse("rdf-xml", message).with_span(span)
}

const IO_LIMIT_MARKER: &str = "reptirs:limit:max_input_bytes:";
const IO_DTD_MARKER: &str = "reptirs:error:dtd_not_allowed:";
const IO_EXTERNAL_ENTITY_MARKER: &str = "reptirs:error:external_entity:";

fn map_io_error(error: io::Error, format: Format) -> Error {
    let message = error.to_string();
    if message.contains(IO_LIMIT_MARKER) {
        let limit = message
            .split(IO_LIMIT_MARKER)
            .nth(1)
            .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|digits| digits.parse::<usize>().ok())
            .unwrap_or_else(|| Limits::default().max_input_bytes);
        return Error::limit(
            "max_input_bytes",
            limit,
            format!("input exceeds max_input_bytes ({limit})"),
        )
        .with_format(format.as_str());
    }
    if message.contains(IO_DTD_MARKER) {
        return Error::parse_kind(
            "rdf-xml",
            "dtd_not_allowed",
            "DOCTYPE declarations are refused by default; set allow_dtd to accept an internal DTD subset",
        );
    }
    if message.contains(IO_EXTERNAL_ENTITY_MARKER) {
        return Error::parse_kind(
            "rdf-xml",
            "external_entity",
            "external entity declarations (SYSTEM/PUBLIC) are refused",
        );
    }
    Error::io(message).with_format(format.as_str())
}

fn rdfxml_stream_error(
    error: RdfXmlParseError,
    format: Format,
    position: Option<SourcePosition>,
) -> Error {
    let message = error.to_string();
    if message.contains(IO_DTD_MARKER)
        || message.contains(IO_EXTERNAL_ENTITY_MARKER)
        || message.contains(IO_LIMIT_MARKER)
    {
        // Surface the guard's own refusal kind.
        let mapped = if message.contains(IO_DTD_MARKER) {
            Error::parse_kind(
                "rdf-xml",
                "dtd_not_allowed",
                "DOCTYPE declarations are refused by default; set allow_dtd to accept an internal DTD subset",
            )
        } else if message.contains(IO_EXTERNAL_ENTITY_MARKER) {
            Error::parse_kind(
                "rdf-xml",
                "external_entity",
                "external entity declarations (SYSTEM/PUBLIC) are refused",
            )
        } else {
            let limit = message
                .split(IO_LIMIT_MARKER)
                .nth(1)
                .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|digits| digits.parse::<usize>().ok())
                .unwrap_or_else(|| Limits::default().max_input_bytes);
            Error::limit(
                "max_input_bytes",
                limit,
                format!("input exceeds max_input_bytes ({limit})"),
            )
        };
        return mapped.with_format(format.as_str());
    }
    let mut out = Error::parse(format.as_str(), message);
    if let Some(position) = position {
        out = out.with_span(SourceSpan::point(position));
    }
    out
}

// ---------------------------------------------------------------------------
// RDF/XML DTD and external-entity guard
// ---------------------------------------------------------------------------

fn is_xml_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

fn keyword_at(input: &[u8], index: usize, keyword: &[u8]) -> bool {
    if index + keyword.len() > input.len() {
        return false;
    }
    if &input[index..index + keyword.len()] != keyword {
        return false;
    }
    let before_ok = index == 0 || is_xml_space(input[index - 1]);
    let after = index + keyword.len();
    let after_ok = after >= input.len() || is_xml_space(input[after]);
    before_ok && after_ok
}

/// Scans the prolog for a DOCTYPE declaration.
///
/// With `allow_dtd == false` any DOCTYPE is refused (`dtd_not_allowed`);
/// with `allow_dtd == true` an internal subset is accepted but any
/// `SYSTEM`/`PUBLIC` external identifier is refused (`external_entity`).
pub(crate) fn scan_xml_dtd(input: &[u8], allow_dtd: bool) -> Result<()> {
    let needle = b"<!DOCTYPE";
    let mut index = 0usize;
    while index + needle.len() <= input.len() {
        if &input[index..index + needle.len()] == needle {
            if !allow_dtd {
                return Err(
                    Error::parse_kind(
                        "rdf-xml",
                        "dtd_not_allowed",
                        "DOCTYPE declarations are refused by default; set allow_dtd to accept an internal DTD subset",
                    )
                    .with_span(SourceSpan::point(position_at(input, index))),
                );
            }
            let start = index;
            let mut cursor = index + needle.len();
            let mut quote: Option<u8> = None;
            let mut bracket = 0usize;
            while cursor < input.len() {
                let byte = input[cursor];
                if let Some(active_quote) = quote {
                    if byte == active_quote {
                        quote = None;
                    }
                    cursor += 1;
                    continue;
                }
                match byte {
                    b'"' | b'\'' => quote = Some(byte),
                    b'[' => bracket += 1,
                    b']' => bracket = bracket.saturating_sub(1),
                    b'>' if bracket == 0 => {
                        cursor += 1;
                        break;
                    }
                    _ => {}
                }
                if keyword_at(input, cursor, b"SYSTEM") || keyword_at(input, cursor, b"PUBLIC") {
                    return Err(Error::parse_kind(
                        "rdf-xml",
                        "external_entity",
                        "external entity declarations (SYSTEM/PUBLIC) are refused",
                    )
                    .with_span(span_for_range(input, start, cursor + 6)));
                }
                cursor += 1;
            }
            if quote.is_some() || bracket > 0 {
                return Err(Error::parse_kind(
                    "rdf-xml",
                    "dtd_not_allowed",
                    "unterminated DOCTYPE declaration",
                )
                .with_span(span_for_range(input, start, cursor)));
            }
            index = cursor;
        } else {
            index += 1;
        }
    }
    Ok(())
}

/// A reader wrapper that counts bytes and refuses input past
/// `max_input_bytes` with a marker the parser error mapper recognizes.
struct BoundedReader<R> {
    inner: R,
    limit: usize,
    read: usize,
    position: Arc<Mutex<SourcePosition>>,
}

impl<R: Read> BoundedReader<R> {
    fn new(inner: R, limit: usize, position: Arc<Mutex<SourcePosition>>) -> Self {
        Self {
            inner,
            limit,
            read: 0,
            position,
        }
    }
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        for byte in &buf[..read] {
            if let Ok(mut position) = self.position.lock() {
                position.offset += 1;
                if *byte == b'\n' {
                    position.line += 1;
                    position.column = 1;
                } else if (*byte & 0xC0) != 0x80 {
                    position.column += 1;
                }
            }
        }
        self.read += read;
        if self.limit != 0 && self.read > self.limit {
            return Err(io::Error::other(format!(
                "{IO_LIMIT_MARKER}{} ",
                self.limit
            )));
        }
        Ok(read)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    Outside { matched: usize },
    InDoctype,
}

/// Streaming DOCTYPE / external-entity guard for the RDF/XML reader path.
struct DtdGuardReader<R> {
    inner: R,
    allow_dtd: bool,
    state: ScanState,
    quote: Option<u8>,
    bracket: usize,
    window: [u8; 8],
    window_len: usize,
    pending_keyword: bool,
}

impl<R: Read> DtdGuardReader<R> {
    fn new(inner: R, allow_dtd: bool) -> Self {
        Self {
            inner,
            allow_dtd,
            state: ScanState::Outside { matched: 0 },
            quote: None,
            bracket: 0,
            window: [0; 8],
            window_len: 0,
            pending_keyword: false,
        }
    }

    fn push_window(&mut self, byte: u8) {
        if self.window_len < self.window.len() {
            self.window[self.window_len] = byte;
            self.window_len += 1;
        } else {
            self.window.copy_within(1.., 0);
            self.window[self.window.len() - 1] = byte;
        }
    }

    fn ends_with(&self, keyword: &[u8]) -> bool {
        if self.window_len < keyword.len() {
            return false;
        }
        &self.window[self.window_len - keyword.len()..self.window_len] == keyword
    }

    fn scan(&mut self, bytes: &[u8]) -> io::Result<()> {
        const NEEDLE: &[u8] = b"<!DOCTYPE";
        for &byte in bytes {
            match self.state {
                ScanState::Outside { mut matched } => {
                    if byte == NEEDLE[matched] {
                        matched += 1;
                        if matched == NEEDLE.len() {
                            if !self.allow_dtd {
                                return Err(io::Error::other(format!(
                                    "{IO_DTD_MARKER}DOCTYPE declarations are refused by default"
                                )));
                            }
                            self.state = ScanState::InDoctype;
                            self.quote = None;
                            self.bracket = 0;
                            self.window_len = 0;
                            self.pending_keyword = false;
                        } else {
                            self.state = ScanState::Outside { matched };
                        }
                    } else {
                        let matched = if byte == b'<' { 1 } else { 0 };
                        self.state = ScanState::Outside { matched };
                    }
                }
                ScanState::InDoctype => {
                    if let Some(active_quote) = self.quote {
                        if byte == active_quote {
                            self.quote = None;
                        }
                        continue;
                    }
                    if self.pending_keyword {
                        if is_xml_space(byte) {
                            return Err(io::Error::other(format!(
                                "{IO_EXTERNAL_ENTITY_MARKER}external entity declarations (SYSTEM/PUBLIC) are refused"
                            )));
                        }
                        self.pending_keyword = false;
                    }
                    match byte {
                        b'"' | b'\'' => {
                            self.quote = Some(byte);
                            self.window_len = 0;
                            continue;
                        }
                        b'[' => {
                            self.bracket += 1;
                            self.window_len = 0;
                            continue;
                        }
                        b']' => {
                            self.bracket = self.bracket.saturating_sub(1);
                            self.window_len = 0;
                            continue;
                        }
                        b'>' if self.bracket == 0 => {
                            self.state = ScanState::Outside { matched: 0 };
                            self.window_len = 0;
                            continue;
                        }
                        _ => {}
                    }
                    self.push_window(byte);
                    if self.ends_with(b"SYSTEM") || self.ends_with(b"PUBLIC") {
                        // Require a word boundary before the keyword.
                        let keyword_len = 6;
                        let before_ok = if self.window_len > keyword_len {
                            is_xml_space(self.window[self.window_len - keyword_len - 1])
                        } else {
                            // Window filled from the start of the doctype:
                            // the byte before is whitespace (`<!DOCTYPE X`).
                            true
                        };
                        if before_ok {
                            self.pending_keyword = true;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl<R: Read> Read for DtdGuardReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.scan(&buf[..read])?;
        Ok(read)
    }
}

// ---------------------------------------------------------------------------
// Streaming iterator
// ---------------------------------------------------------------------------

/// A bounded-memory streaming parser yielding quads one at a time.
///
/// Each call to `next` enforces `max_time_ms`, and each produced quad is
/// checked against `max_quads`. Input bytes are counted against
/// `max_input_bytes` as they are read. Errors carry source spans where the
/// underlying parser provides positions.
pub struct QuadStream {
    format: Format,
    inner: StreamKind,
    limits: Limits,
    deadline: Deadline,
    position: Arc<Mutex<SourcePosition>>,
    count: usize,
    finished: bool,
}

enum StreamKind {
    NQuads(ReaderNQuadsParser<Box<dyn Read>>),
    NTriples(ReaderNTriplesParser<Box<dyn Read>>),
    Turtle(ReaderTurtleParser<Box<dyn Read>>),
    TriG(ReaderTriGParser<Box<dyn Read>>),
    RdfXml(ReaderRdfXmlParser<Box<dyn Read>>),
    JsonLd(ReaderJsonLdParser<Box<dyn Read>>),
}

/// Starts a streaming parse of `reader` as `format`.
pub fn parse_stream<R: Read + 'static>(
    reader: R,
    format: Format,
    options: &ParseOptions,
) -> Result<QuadStream> {
    let position = Arc::new(Mutex::new(SourcePosition {
        line: 1,
        column: 1,
        offset: 0,
    }));
    let bounded: Box<dyn Read> = Box::new(BoundedReader::new(
        reader,
        options.limits.max_input_bytes,
        Arc::clone(&position),
    ));
    let inner = match format {
        Format::NQuads => {
            let filtered: Box<dyn Read> = Box::new(VersionDirectiveFilter::new(bounded));
            StreamKind::NQuads(NQuadsParser::new().for_reader(filtered))
        }
        Format::NTriples => {
            let filtered: Box<dyn Read> = Box::new(VersionDirectiveFilter::new(bounded));
            StreamKind::NTriples(NTriplesParser::new().for_reader(filtered))
        }
        Format::Turtle => {
            let parser = build_turtle_parser(format, options)?;
            StreamKind::Turtle(parser.for_reader(bounded))
        }
        Format::TriG => {
            let parser = build_trig_parser(format, options)?;
            StreamKind::TriG(parser.for_reader(bounded))
        }
        Format::RdfXml => {
            let parser = build_rdfxml_parser(format, options)?;
            let guarded: Box<dyn Read> = Box::new(DtdGuardReader::new(bounded, options.allow_dtd));
            StreamKind::RdfXml(parser.for_reader(guarded))
        }
        Format::JsonLd => {
            let mut parser =
                JsonLdParser::new().with_processing_mode(match options.jsonld.processing_mode {
                    jsonld::JsonLdMode::JsonLd1_0 => JsonLdProcessingMode::JsonLd1_0,
                    jsonld::JsonLdMode::JsonLd1_1 => JsonLdProcessingMode::JsonLd1_1,
                });
            if let Some(base) = &options.base_iri {
                parser = parser
                    .with_base_iri(base.clone())
                    .map_err(|error| base_iri_error(format, base, error))?;
            }
            let contexts = options.jsonld.contexts.clone();
            let hook = options.jsonld.loader.clone();
            let callback = move |url: &str,
                                 _options: &JsonLdLoadDocumentOptions|
                  -> std::result::Result<
                JsonLdRemoteDocument,
                Box<dyn std::error::Error + Send + Sync>,
            > {
                if let Some(text) = contexts.get(url) {
                    return Ok(JsonLdRemoteDocument {
                        document: text.as_bytes().to_vec(),
                        document_url: url.to_string(),
                    });
                }
                if let Some(hook) = &hook {
                    return match hook.load(url) {
                        Ok(document) => Ok(JsonLdRemoteDocument {
                            document: document.document,
                            document_url: document.document_url,
                        }),
                        Err(message) => Err(Box::new(StreamLoaderError {
                            message: format!("reptirs remote-context refused: {url}: {message}"),
                        })),
                    };
                }
                Err(Box::new(StreamLoaderError {
                    message: format!(
                        "reptirs remote-context refused: {url} is not in the static context map and no document loader hook is configured (no network access)"
                    ),
                }))
            };
            let data_parser = parser.for_reader(bounded);
            StreamKind::JsonLd(data_parser.with_load_document_callback(callback))
        }
    };
    Ok(QuadStream {
        format,
        inner,
        limits: options.limits.clone(),
        deadline: Deadline::new(&options.limits),
        position,
        count: 0,
        finished: false,
    })
}

/// Starts a streaming parse of an in-memory byte buffer.
pub fn stream_bytes(input: Vec<u8>, format: Format, options: &ParseOptions) -> Result<QuadStream> {
    options
        .limits
        .check_input_len(input.len(), Some(format.as_str()))?;
    parse_stream(io::Cursor::new(input), format, options)
}

#[derive(Debug)]
struct StreamLoaderError {
    message: String,
}

impl std::fmt::Display for StreamLoaderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StreamLoaderError {}

impl QuadStream {
    /// The format being parsed.
    pub fn format(&self) -> Format {
        self.format
    }

    /// The number of quads yielded so far.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Prefix declarations seen so far (Turtle, TriG, RDF/XML, JSON-LD).
    pub fn prefixes(&self) -> PrefixMap {
        let mut map = PrefixMap::new();
        match &self.inner {
            StreamKind::Turtle(parser) => {
                for (prefix, iri) in parser.prefixes() {
                    map.insert(prefix, iri);
                }
            }
            StreamKind::TriG(parser) => {
                for (prefix, iri) in parser.prefixes() {
                    map.insert(prefix, iri);
                }
            }
            StreamKind::RdfXml(parser) => {
                for (prefix, iri) in parser.prefixes() {
                    map.insert(prefix, iri);
                }
            }
            StreamKind::JsonLd(parser) => {
                for (prefix, iri) in parser.prefixes() {
                    map.insert(prefix, iri);
                }
            }
            StreamKind::NQuads(_) | StreamKind::NTriples(_) => {}
        }
        map
    }

    fn current_position(&self) -> SourcePosition {
        self.position
            .lock()
            .map(|position| *position)
            .unwrap_or(SourcePosition {
                line: 1,
                column: 1,
                offset: 0,
            })
    }

    fn next_inner(&mut self) -> Option<Result<Quad>> {
        match &mut self.inner {
            StreamKind::NQuads(parser) => parser
                .next()
                .map(|item| item.map_err(|error| ttl_reader_error(error, Format::NQuads))),
            StreamKind::NTriples(parser) => parser.next().map(|item| {
                item.map(quad_from_default_graph)
                    .map_err(|error| ttl_reader_error(error, Format::NTriples))
            }),
            StreamKind::Turtle(parser) => parser.next().map(|item| {
                item.map(quad_from_default_graph)
                    .map_err(|error| ttl_reader_error(error, Format::Turtle))
            }),
            StreamKind::TriG(parser) => parser
                .next()
                .map(|item| item.map_err(|error| ttl_reader_error(error, Format::TriG))),
            StreamKind::RdfXml(parser) => {
                let item = parser.next();
                let position = self.current_position();
                match item {
                    None => None,
                    Some(Ok(triple)) => Some(Ok(quad_from_default_graph(triple))),
                    Some(Err(error)) => Some(Err(rdfxml_stream_error(
                        error,
                        Format::RdfXml,
                        Some(position),
                    ))),
                }
            }
            StreamKind::JsonLd(parser) => {
                let item = parser.next();
                self.position
                    .lock()
                    .map(|mut position| {
                        position.offset += 0;
                    })
                    .ok();
                match item {
                    None => None,
                    Some(Ok(quad)) => Some(Ok(quad)),
                    Some(Err(error)) => Some(Err(map_jsonld_stream_error(error))),
                }
            }
        }
    }
}

impl Iterator for QuadStream {
    type Item = Result<Quad>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.finished {
            return None;
        }
        if let Err(error) = self.deadline.check() {
            self.finished = true;
            return Some(Err(error.with_format(self.format.as_str())));
        }
        match self.next_inner() {
            None => {
                self.finished = true;
                None
            }
            Some(Ok(quad)) => {
                self.count += 1;
                if let Err(error) = self
                    .limits
                    .check_quad_count(self.count, Some(self.format.as_str()))
                {
                    self.finished = true;
                    return Some(Err(error));
                }
                Some(Ok(quad))
            }
            Some(Err(error)) => {
                self.finished = true;
                Some(Err(error))
            }
        }
    }
}

fn map_jsonld_stream_error(error: oxjsonld::JsonLdParseError) -> Error {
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
    let (is_syntax, location) = match &error {
        oxjsonld::JsonLdParseError::Syntax(syntax) => (syntax.code().is_none(), syntax.location()),
        _ => (false, None),
    };
    let mut out = if is_syntax {
        Error::new(ErrorCode::Parse, "syntax", text.clone()).with_format("json-ld")
    } else {
        Error::jsonld("jsonld_to_rdf", text.clone()).with_format("json-ld")
    };
    if let Some(range) = location {
        out.span = Some(SourceSpan {
            start: SourcePosition {
                line: range.start.line + 1,
                column: range.start.column + 1,
                offset: range.start.offset,
            },
            end: SourcePosition {
                line: range.end.line + 1,
                column: range.end.column + 1,
                offset: range.end.offset,
            },
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Located parsing (per-quad source spans)
// ---------------------------------------------------------------------------

/// Parses `input` and returns each quad with its source span where the
/// syntax exposes per-statement positions.
///
/// * N-Triples / N-Quads: exact line spans (each statement is one line).
/// * RDF/XML: the byte range consumed from the previous statement to the
///   current parser buffer position.
/// * Turtle, TriG, JSON-LD: `span` is `None` (the upstream parsers do
///   not expose per-statement token positions); errors still carry spans.
pub fn parse_located(
    input: &[u8],
    format: Format,
    options: &ParseOptions,
) -> Result<Vec<LocatedQuad>> {
    options
        .limits
        .check_input_len(input.len(), Some(format.as_str()))?;
    let deadline = Deadline::new(&options.limits);
    match format {
        Format::NQuads => parse_located_lines(input, format, options, &deadline, |line, format| {
            let mut parser = NQuadsParser::new().for_slice(line);
            let mut quads = Vec::new();
            for item in &mut parser {
                quads.push(item.map_err(|error| ttl_slice_error(&error, format, line))?);
            }
            Ok(quads)
        }),
        Format::NTriples => {
            parse_located_lines(input, format, options, &deadline, |line, format| {
                let mut parser = NTriplesParser::new().for_slice(line);
                let mut quads = Vec::new();
                for item in &mut parser {
                    let triple = item.map_err(|error| ttl_slice_error(&error, format, line))?;
                    quads.push(quad_from_default_graph(triple));
                }
                Ok(quads)
            })
        }
        Format::RdfXml => {
            scan_xml_dtd(input, options.allow_dtd)?;
            let parser = build_rdfxml_parser(format, options)?;
            let mut data_parser = parser.for_slice(input);
            let mut result = Vec::new();
            let mut previous = 0usize;
            let mut count = 0usize;
            loop {
                let item = data_parser.next();
                let position = (data_parser.buffer_position() as usize).min(input.len());
                deadline.check().map_err(|e| e.with_format("rdf-xml"))?;
                match item {
                    None => break,
                    Some(Ok(triple)) => {
                        count += 1;
                        options.limits.check_quad_count(count, Some("rdf-xml"))?;
                        let span = span_for_range(input, previous, position.max(previous));
                        result.push(LocatedQuad {
                            quad: quad_from_default_graph(triple),
                            span: Some(span),
                        });
                        previous = position;
                    }
                    Some(Err(error)) => {
                        let span = span_for_range(input, previous, position.max(previous + 1));
                        return Err(rdfxml_slice_error(&error, span));
                    }
                }
            }
            Ok(result)
        }
        _ => {
            let dataset = parse_with(input, format, options)?;
            Ok(dataset
                .quads()
                .map(|quad| LocatedQuad { quad, span: None })
                .collect())
        }
    }
}

fn parse_located_lines<F>(
    input: &[u8],
    format: Format,
    options: &ParseOptions,
    deadline: &Deadline,
    parse_line: F,
) -> Result<Vec<LocatedQuad>>
where
    F: Fn(&[u8], Format) -> Result<Vec<Quad>>,
{
    let mut result = Vec::new();
    let mut count = 0usize;
    let mut line_start = 0usize;
    let mut index = 0usize;
    while index <= input.len() {
        let at_end = index == input.len();
        if at_end || input[index] == b'\n' {
            let mut line_end = index;
            if line_end > line_start && input[line_end - 1] == b'\r' {
                line_end -= 1;
            }
            let line = &input[line_start..line_end];
            let trimmed_start = line
                .iter()
                .position(|b| !is_xml_space(*b))
                .unwrap_or(line.len());
            let trimmed_end = line
                .iter()
                .rposition(|b| !is_xml_space(*b))
                .map(|position| position + 1)
                .unwrap_or(0);
            let content = if trimmed_start < trimmed_end {
                &line[trimmed_start..trimmed_end]
            } else {
                &[][..]
            };
            let is_comment_or_blank = content.is_empty() || content.first() == Some(&b'#');
            let is_version_directive = matches!(format, Format::NTriples | Format::NQuads)
                && is_version_directive_line(content);
            if !is_comment_or_blank && !is_version_directive {
                deadline
                    .check()
                    .map_err(|e| e.with_format(format.as_str()))?;
                let quads = parse_line(content, format).map_err(|error| {
                    let span =
                        span_for_range(input, line_start + trimmed_start, line_start + trimmed_end);
                    Error {
                        span: Some(span),
                        ..error
                    }
                })?;
                let span =
                    span_for_range(input, line_start + trimmed_start, line_start + trimmed_end);
                for quad in quads {
                    count += 1;
                    options
                        .limits
                        .check_quad_count(count, Some(format.as_str()))?;
                    result.push(LocatedQuad {
                        quad,
                        span: Some(span),
                    });
                }
            }
            line_start = index + 1;
        }
        if at_end {
            break;
        }
        index += 1;
    }
    Ok(result)
}

/// Parses a JSON-LD document and expands it (expanded document form).
pub fn expand_jsonld(
    input: &[u8],
    options: &JsonLdOptions,
    base_iri: Option<&str>,
    limits: &Limits,
) -> Result<serde_json::Value> {
    jsonld::expand(input, options, base_iri, limits)
}
