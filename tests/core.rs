//! Core model, parser, serializer, JSON-LD, limits and manifest tests for
//! issues #1 and #2.

mod common;

use std::collections::BTreeMap;
use std::io::Read;
use std::time::Duration;

use common::{datasets_isomorphic, read_fixture, read_fixture_str};
use reptirs::jsonld::{DocumentLoader, JsonLdMode, JsonLdOptions, LoadedDocument, LoaderHook};
use reptirs::limits::Limits;
use reptirs::model::{
    directional_literal, reify, triple_term, vocab, BaseDirection, BlankNode, GraphName, Literal,
    NamedNode, NamedOrBlankNode, Quad, RdfDataset, Term, Triple,
};
use reptirs::parse::{parse, parse_located, parse_str, parse_stream, parse_with, ParseOptions};
use reptirs::serialize::{serialize, serialize_str, SerializeOptions};
use reptirs::{ErrorCode, Format, SourceSpan};

fn nn(iri: &str) -> NamedNode {
    NamedNode::new(iri).expect("valid IRI")
}

fn statement_count(text: &str) -> usize {
    text.lines().filter(|line| !line.trim().is_empty()).count()
}

#[test]
fn bootstrap_model_rdf12_terms_and_json_roundtrip() {
    let mut dataset = RdfDataset::new();
    dataset.set_prefix("ex", "http://example.org/");

    // RDF 1.2 directional language-tagged literal.
    let literal = directional_literal("שלום", "he", "rtl").expect("directional literal");
    assert_eq!(literal.direction(), Some(BaseDirection::Rtl));
    assert_eq!(literal.language(), Some("he"));
    dataset.insert(Quad::new(
        nn("http://example.org/s"),
        nn("http://example.org/p"),
        Term::Literal(literal),
        GraphName::DefaultGraph,
    ));

    // RDF 1.2 triple term.
    let embedded = Triple::new(
        nn("http://example.org/a"),
        nn("http://example.org/b"),
        nn("http://example.org/c"),
    );
    let term = triple_term(
        embedded.subject.clone(),
        embedded.predicate.clone(),
        embedded.object.clone(),
    )
    .expect("triple term");
    assert!(matches!(term, Term::Triple(_)));
    dataset.insert(Quad::new(
        nn("http://example.org/claim"),
        nn("http://example.org/says"),
        term,
        GraphName::DefaultGraph,
    ));

    // Nested triple terms are refused.
    let nested = triple_term(
        nn("http://example.org/x"),
        nn("http://example.org/y"),
        Term::Triple(Box::new(embedded.clone())),
    );
    assert!(nested.is_err());

    // RDF 1.2 reification.
    let inserted = reify(&mut dataset, nn("http://example.org/r"), &embedded).expect("reify");
    assert!(inserted);
    assert!(dataset.has_triple_terms());
    assert_eq!(dataset.len(), 3);

    // Deterministic JSON view round-trips through the model.
    let json = dataset.to_json_value();
    assert_eq!(json["len"], 3);
    assert_eq!(json["prefixes"]["ex"], "http://example.org/");
    let restored = reptirs::model::dataset_from_json(&json).expect("dataset from json");
    assert_eq!(restored.len(), 3);
    assert_eq!(
        common::canonical_nquads(restored.inner()),
        common::canonical_nquads(dataset.inner())
    );

    // Named graphs are listed.
    dataset.insert(Quad::new(
        nn("http://example.org/g-s"),
        nn("http://example.org/g-p"),
        nn("http://example.org/g-o"),
        GraphName::NamedNode(nn("http://example.org/graph")),
    ));
    assert!(dataset.named_graphs().contains("http://example.org/graph"));
    assert_eq!(dataset.default_graph_len(), 3);
}

#[test]
fn nquads_roundtrip_with_rdf12_features() {
    let input = concat!(
        "<http://example.org/s> <http://example.org/p> \"hello\"@en--ltr .\n",
        "<http://example.org/claim> <http://example.org/says> <<( <http://example.org/a> <http://example.org/b> <http://example.org/c> )>> .\n",
        "<http://example.org/g-s> <http://example.org/g-p> _:g <http://example.org/graph> .\n",
    );
    let dataset = parse_str(input, Format::NQuads).expect("parse n-quads");
    assert_eq!(dataset.len(), 3);
    assert!(dataset.has_triple_terms());

    let serialized = serialize_str(&dataset, Format::NQuads, &SerializeOptions::default())
        .expect("serialize n-quads");
    let reparsed = parse_str(&serialized, Format::NQuads).expect("reparse n-quads");
    assert!(datasets_isomorphic(dataset.inner(), reparsed.inner()));
    assert!(serialized.contains("<<("));
    assert!(serialized.contains("@en--ltr"));

    // Directional literal survives the round trip.
    let literal = dataset
        .quads()
        .find_map(|quad| match quad.object {
            Term::Literal(literal) if literal.language() == Some("en") => Some(literal),
            _ => None,
        })
        .expect("directional literal");
    assert_eq!(literal.direction(), Some(BaseDirection::Ltr));
}

#[test]
fn syntax_variants_parse_to_identical_datasets() {
    let ntriples = "<http://example.org/s> <http://example.org/p> \"42\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n<http://example.org/s> <http://example.org/name> \"Alice\"@en .\n";
    let turtle = "@prefix ex: <http://example.org/> .\n@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\nex:s ex:p 42 ; ex:name \"Alice\"@en .\n";
    let trig = "@prefix ex: <http://example.org/> .\nex:s ex:p 42 ; ex:name \"Alice\"@en .\n";
    let rdfxml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/">
  <rdf:Description rdf:about="http://example.org/s">
    <ex:p rdf:datatype="http://www.w3.org/2001/XMLSchema#integer">42</ex:p>
    <ex:name xml:lang="en">Alice</ex:name>
  </rdf:Description>
</rdf:RDF>
"#;
    let jsonld = r#"{
  "@context": {
    "ex": "http://example.org/",
    "xsd": "http://www.w3.org/2001/XMLSchema#"
  },
  "@id": "http://example.org/s",
  "ex:p": {"@value": "42", "@type": "xsd:integer"},
  "ex:name": {"@value": "Alice", "@language": "en"}
}"#;

    let expected = parse_str(ntriples, Format::NTriples).expect("n-triples");
    for (format, text) in [
        (Format::Turtle, turtle),
        (Format::TriG, trig),
        (Format::RdfXml, rdfxml),
        (Format::JsonLd, jsonld),
    ] {
        let parsed = parse_str(text, format).unwrap_or_else(|error| {
            panic!("parsing {format}: {error}");
        });
        assert!(
            datasets_isomorphic(expected.inner(), parsed.inner()),
            "{format} did not parse to the same dataset"
        );
    }
}

#[test]
fn turtle_prefixes_and_base_resolution() {
    let input = "@base <http://example.org/dir/> .\n@prefix ex: <http://example.org/ns#> .\n<item> ex:label \"x\" .\n";
    let dataset = parse_str(input, Format::Turtle).expect("parse turtle");
    assert_eq!(dataset.prefixes().get("ex"), Some("http://example.org/ns#"));
    let quads: Vec<_> = dataset.quads().collect();
    assert_eq!(quads.len(), 1);
    assert_eq!(
        quads[0].subject.to_string(),
        "<http://example.org/dir/item>"
    );
    assert_eq!(
        quads[0].predicate.to_string(),
        "<http://example.org/ns#label>"
    );

    // Base IRI from options resolves relative IRIs.
    let options = ParseOptions::new().with_base_iri("http://example.org/doc");
    let dataset = parse_with(b"<s> <p> <o> .", Format::Turtle, &options).expect("parse with base");
    let quad = dataset.quads().next().expect("one quad");
    assert_eq!(quad.subject.to_string(), "<http://example.org/s>");
    assert_eq!(quad.object.to_string(), "<http://example.org/o>");
}

#[test]
fn trig_named_graphs_and_blank_node_scope() {
    let input = r#"
@prefix ex: <http://example.org/> .
_:shared ex:p "default" .
ex:g { _:shared ex:p "named" . ex:s ex:q ex:o . }
"#;
    let dataset = parse_str(input, Format::TriG).expect("parse trig");
    assert_eq!(dataset.len(), 3);
    assert_eq!(dataset.named_graphs().len(), 1);
    assert!(dataset.named_graphs().contains("http://example.org/g"));
    // The same blank node label is one node across graphs in a document.
    let blank_subjects: Vec<String> = dataset
        .quads()
        .filter(|quad| quad.subject.is_blank_node())
        .map(|quad| quad.subject.to_string())
        .collect();
    assert_eq!(
        blank_subjects,
        vec!["_:shared".to_string(), "_:shared".to_string()]
    );

    // Separate parses produce separate datasets.
    let other = parse_str("_:shared <http://example.org/p> \"other\" .", Format::TriG)
        .expect("second parse");
    assert_eq!(other.len(), 1);
}

#[test]
fn rdfxml_base_lang_and_dtd_policy() {
    let xml = r#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/" xml:base="http://example.org/base/" xml:lang="fr">
  <rdf:Description rdf:about="thing">
    <ex:label>Bonjour</ex:label>
  </rdf:Description>
</rdf:RDF>"#;
    let dataset = parse_str(xml, Format::RdfXml).expect("parse rdf/xml");
    let quad = dataset.quads().next().expect("one quad");
    assert_eq!(quad.subject.to_string(), "<http://example.org/base/thing>");
    match quad.object {
        Term::Literal(literal) => {
            assert_eq!(literal.language(), Some("fr"));
            assert_eq!(literal.value(), "Bonjour");
        }
        other => panic!("unexpected object {other:?}"),
    }

    // No DTD by default.
    let dtd = r#"<?xml version="1.0"?>
<!DOCTYPE rdf:RDF [ <!ENTITY ex "http://example.org/"> ]>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/">
  <rdf:Description rdf:about="http://example.org/s"><ex:p>v</ex:p></rdf:Description>
</rdf:RDF>"#;
    let error = parse_str(dtd, Format::RdfXml).expect_err("DTD refused by default");
    assert_eq!(error.code, ErrorCode::Parse);
    assert_eq!(error.kind, "dtd_not_allowed");
    assert!(error.span.is_some());

    // Internal DTD subset accepted when explicitly allowed.
    let allowed = ParseOptions {
        allow_dtd: true,
        ..ParseOptions::default()
    };
    let parsed = parse_with(dtd.as_bytes(), Format::RdfXml, &allowed);
    assert!(
        parsed.is_ok(),
        "internal DTD subset should be accepted: {parsed:?}"
    );

    // External entities are refused even when DTDs are allowed.
    let external = r#"<?xml version="1.0"?>
<!DOCTYPE rdf:RDF [ <!ENTITY xxe SYSTEM "file:///etc/passwd"> ]>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/">
  <rdf:Description rdf:about="http://example.org/s"><ex:p>&xxe;</ex:p></rdf:Description>
</rdf:RDF>"#;
    let error = parse_with(external.as_bytes(), Format::RdfXml, &allowed)
        .expect_err("external entity refused");
    assert_eq!(error.kind, "external_entity");
    // Also refused by default (as any DOCTYPE).
    let error = parse_str(external, Format::RdfXml).expect_err("DOCTYPE refused");
    assert_eq!(error.kind, "dtd_not_allowed");

    // External DTD declared with PUBLIC is refused too.
    let public = r#"<?xml version="1.0"?>
<!DOCTYPE rdf:RDF PUBLIC "-//W3C//DTD RDF//EN" "http://example.org/rdf.dtd">
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/>"#;
    let error =
        parse_with(public.as_bytes(), Format::RdfXml, &allowed).expect_err("public DTD refused");
    assert_eq!(error.kind, "external_entity");
}

#[test]
fn jsonld_expand_basic() {
    let input = r#"{
      "@context": {"@vocab": "http://example.org/"},
      "@id": "http://example.org/s",
      "name": "Alice",
      "knows": {"@id": "http://example.org/bob"}
    }"#;
    let expanded = reptirs::jsonld::expand(
        input.as_bytes(),
        &JsonLdOptions::default(),
        None,
        &Limits::default(),
    )
    .expect("expand");
    let array = expanded.as_array().expect("expanded is an array");
    assert_eq!(array.len(), 1);
    let node = &array[0];
    assert_eq!(node["@id"], "http://example.org/s");
    assert_eq!(node["http://example.org/name"][0]["@value"], "Alice");
    assert_eq!(
        node["http://example.org/knows"][0]["@id"],
        "http://example.org/bob"
    );
}

const SIMPLE_CONTEXT: &str = r#"{"@context": {"@vocab": "http://example.org/"}}"#;

fn simple_jsonld() -> &'static str {
    r#"{
      "@context": {"@vocab": "http://example.org/"},
      "@id": "http://example.org/s",
      "name": "Alice"
    }"#
}

#[test]
fn jsonld_to_rdf_safe_defaults_and_loader_policy() {
    let dataset = parse_str(simple_jsonld(), Format::JsonLd).expect("json-ld to rdf");
    assert_eq!(dataset.len(), 1);
    let quad = dataset.quads().next().expect("quad");
    assert_eq!(quad.subject.to_string(), "<http://example.org/s>");
    assert_eq!(quad.predicate.to_string(), "<http://example.org/name>");

    // Remote context refused by default (no network).
    let remote = r#"{"@context": "http://example.org/ctx.jsonld", "@id": "http://example.org/s", "name": "x"}"#;
    let error = parse_str(remote, Format::JsonLd).expect_err("remote context refused");
    assert_eq!(error.code, ErrorCode::JsonLdRemoteContext);
    let error = reptirs::jsonld::expand(
        remote.as_bytes(),
        &JsonLdOptions::default(),
        None,
        &Limits::default(),
    )
    .expect_err("remote context refused in expansion");
    assert_eq!(error.code, ErrorCode::JsonLdRemoteContext);

    // Static context map resolves it offline.
    let options = ParseOptions::new().with_jsonld(
        JsonLdOptions::default().with_context("http://example.org/ctx.jsonld", SIMPLE_CONTEXT),
    );
    let dataset = parse_with(remote.as_bytes(), Format::JsonLd, &options).expect("static context");
    assert_eq!(dataset.len(), 1);
    let expanded =
        reptirs::jsonld::expand(remote.as_bytes(), &options.jsonld, None, &Limits::default())
            .expect("static context expansion");
    assert_eq!(expanded[0]["http://example.org/name"][0]["@value"], "x");

    // Custom loader hook is consulted (and only the hook).
    struct StaticLoader;
    impl DocumentLoader for StaticLoader {
        fn load(&self, url: &str) -> Result<LoadedDocument, String> {
            if url == "http://example.org/ctx.jsonld" {
                Ok(LoadedDocument {
                    document: SIMPLE_CONTEXT.as_bytes().to_vec(),
                    document_url: url.to_string(),
                })
            } else {
                Err(format!("not found: {url}"))
            }
        }
    }
    let options = ParseOptions::new()
        .with_jsonld(JsonLdOptions::default().with_loader(LoaderHook::new(StaticLoader)));
    let dataset = parse_with(remote.as_bytes(), Format::JsonLd, &options).expect("loader hook");
    assert_eq!(dataset.len(), 1);

    // A loader failure is a structured remote-context refusal.
    let missing =
        r#"{"@context": "http://example.org/missing.jsonld", "@id": "http://example.org/s"}"#;
    let error = parse_with(missing.as_bytes(), Format::JsonLd, &options).expect_err("loader error");
    assert_eq!(error.code, ErrorCode::JsonLdRemoteContext);
    assert!(error.message.contains("not found"));

    // JSON-LD 1.0 processing mode is forwarded to toRdf.
    let options = ParseOptions::new().with_jsonld(JsonLdOptions {
        processing_mode: JsonLdMode::JsonLd1_0,
        ..JsonLdOptions::default()
    });
    let dataset = parse_with(simple_jsonld().as_bytes(), Format::JsonLd, &options)
        .expect("json-ld 1.0 to rdf");
    assert_eq!(dataset.len(), 1);
}

#[test]
fn structured_errors_carry_spans() {
    // N-Triples: syntax error span is exact.
    let bad = "<http://example.org/s> <http://example.org/p> .\n";
    let error = parse_str(bad, Format::NTriples).expect_err("malformed n-triples");
    assert_eq!(error.code, ErrorCode::Parse);
    assert_eq!(error.format.as_deref(), Some("n-triples"));
    let span = error.span.expect("span");
    assert_eq!(span.start.line, 1);
    assert!(span.start.offset <= bad.len() as u64);
    assert!(span.end.column >= span.start.column);
    // JSON shape exposes the span.
    let json: serde_json::Value = serde_json::from_str(&error.to_json()).expect("error json");
    assert_eq!(json["code"], "parse");
    assert!(json["span"]["start"]["line"].is_number());

    // Turtle: line 2 error.
    let bad_turtle = "@prefix ex: <http://example.org/> .\nex:s ex:p ?\n";
    let error = parse_str(bad_turtle, Format::Turtle).expect_err("malformed turtle");
    let span = error.span.expect("turtle span");
    assert_eq!(span.start.line, 2);

    // RDF/XML: malformed XML.
    let bad_xml = "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><unclosed>";
    let error = parse_str(bad_xml, Format::RdfXml).expect_err("malformed xml");
    assert_eq!(error.code, ErrorCode::Parse);
    assert!(error.span.is_some());

    // JSON-LD: malformed JSON with location.
    let bad_jsonld = "{\"@id\": }";
    let error = parse_str(bad_jsonld, Format::JsonLd).expect_err("malformed json-ld");
    assert_eq!(error.code, ErrorCode::Parse);
    assert!(error.span.is_some());
    let error = reptirs::jsonld::expand(
        bad_jsonld.as_bytes(),
        &JsonLdOptions::default(),
        None,
        &Limits::default(),
    )
    .expect_err("malformed json-ld expansion");
    assert!(error.span.is_some());
}

#[test]
fn hazard_limits_are_enforced() {
    let input = read_fixture("limits/nquads_huge.nq");
    let limits = Limits {
        max_input_bytes: 64,
        ..Limits::default()
    };
    let error = parse_with(
        &input,
        Format::NQuads,
        &ParseOptions::new().with_limits(limits),
    )
    .expect_err("input limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_input_bytes"));
    let json = error.to_json_value();
    assert_eq!(json["limit"], "max_input_bytes");
    assert_eq!(json["limit_value"], 64);

    let limits = Limits {
        max_quads: 2,
        ..Limits::default()
    };
    let error = parse_with(
        &input,
        Format::NQuads,
        &ParseOptions::new().with_limits(limits),
    )
    .expect_err("quad limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_quads"));
    assert_eq!(error.limit_value, Some(2));

    // JSON depth limit applies to JSON-LD.
    let deep = format!("{}{}", "[".repeat(40), "]".repeat(40));
    let limits = Limits {
        max_depth: 5,
        ..Limits::default()
    };
    let error = parse_with(
        deep.as_bytes(),
        Format::JsonLd,
        &ParseOptions::new().with_limits(limits),
    )
    .expect_err("depth limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_depth"));

    // JSON-LD context depth limit.
    let contexts = BTreeMap::from([(
        "http://example.org/ctx.jsonld".to_string(),
        r#"{"@context": {"name": "http://example.org/name"}}"#.to_string(),
    )]);
    let mut jsonld = JsonLdOptions {
        contexts,
        ..JsonLdOptions::default()
    };
    let limits = Limits {
        max_context_depth: 1,
        ..Limits::default()
    };
    // Depth 1 fits one context; a chain of two exceeds it.
    let chained = r#"{"@context": ["http://example.org/ctx.jsonld", "http://example.org/ctx2.jsonld"], "name": "x"}"#;
    let mut contexts = jsonld.contexts.clone();
    contexts.insert(
        "http://example.org/ctx2.jsonld".to_string(),
        r#"{"@context": {"name": "http://example.org/name"}}"#.to_string(),
    );
    jsonld.contexts = contexts;
    let error = reptirs::jsonld::expand(chained.as_bytes(), &jsonld, None, &limits)
        .expect_err("context depth limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_context_depth"));

    // Wall-clock deadline.
    let deadline = reptirs::Deadline::new(&Limits {
        max_time_ms: 1,
        ..Limits::default()
    });
    std::thread::sleep(Duration::from_millis(5));
    let error = deadline.check().expect_err("deadline exceeded");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_time_ms"));
}

#[test]
fn streaming_parser_is_bounded_and_enforces_limits() {
    let input = read_fixture("limits/nquads_huge.nq");
    let options = ParseOptions::new();
    let stream = parse_stream(
        std::io::Cursor::new(input.clone()),
        Format::NQuads,
        &options,
    )
    .expect("stream");
    let collected: Result<Vec<_>, _> = stream.collect();
    let quads = collected.expect("stream parse");
    let dataset = parse(&input, Format::NQuads).expect("slice parse");
    assert_eq!(quads.len(), dataset.len());

    // max_quads stops the stream with a structured limit error.
    let options = ParseOptions::new().with_limits(Limits {
        max_quads: 3,
        ..Limits::default()
    });
    let mut stream = parse_stream(
        std::io::Cursor::new(input.clone()),
        Format::NQuads,
        &options,
    )
    .expect("stream");
    let mut seen = 0usize;
    let mut limit_error = None;
    for item in &mut stream {
        match item {
            Ok(_) => seen += 1,
            Err(error) => {
                limit_error = Some(error);
                break;
            }
        }
    }
    assert_eq!(seen, 3);
    let error = limit_error.expect("limit error");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_quads"));

    // max_input_bytes is enforced while reading the stream.
    let options = ParseOptions::new().with_limits(Limits {
        max_input_bytes: 32,
        ..Limits::default()
    });
    let stream = parse_stream(
        std::io::Cursor::new(input.clone()),
        Format::NQuads,
        &options,
    )
    .expect("stream");
    let error = stream
        .collect::<Result<Vec<_>, _>>()
        .expect_err("input limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_input_bytes"));

    // Streaming Turtle exposes prefixes.
    struct PrefixedReader(&'static [u8]);
    impl Read for PrefixedReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.len().min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }
    let turtle = b"@prefix ex: <http://example.org/> .\nex:s ex:p ex:o .\n";
    let mut stream = parse_stream(PrefixedReader(turtle), Format::Turtle, &ParseOptions::new())
        .expect("turtle stream");
    assert_eq!(
        stream
            .next()
            .expect("one quad")
            .expect("ok")
            .predicate
            .to_string(),
        "<http://example.org/p>"
    );
    assert!(stream.next().is_none());
    assert_eq!(stream.prefixes().get("ex"), Some("http://example.org/"));
}

#[test]
fn located_parse_reports_node_spans() {
    let input = b"<http://example.org/s> <http://example.org/p> \"a\" .\n# comment\n<http://example.org/s> <http://example.org/p> \"b\" .\n";
    let located =
        parse_located(input, Format::NTriples, &ParseOptions::default()).expect("located parse");
    assert_eq!(located.len(), 2);
    let text = std::str::from_utf8(input).expect("utf8");
    let first_line_end = text.find('\n').expect("newline") as u64;
    let second_start = text
        .rfind("<http://example.org/s> <http://example.org/p> \"b\"")
        .expect("second statement") as u64;
    let first = located[0].span.expect("first span");
    assert_eq!(first.start.line, 1);
    assert_eq!(first.start.offset, 0);
    assert_eq!(first.end.offset, first_line_end);
    let second = located[1].span.expect("second span");
    assert_eq!(second.start.line, 3);
    assert_eq!(second.start.offset, second_start);
    assert_eq!(second.end.offset, input.len() as u64 - 1);

    // RDF/XML yields spans too.
    let xml = b"<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:ex=\"http://example.org/\"><rdf:Description rdf:about=\"http://example.org/s\"><ex:p>v</ex:p></rdf:Description></rdf:RDF>";
    let located =
        parse_located(xml, Format::RdfXml, &ParseOptions::default()).expect("xml located");
    assert_eq!(located.len(), 1);
    assert!(located[0].span.is_some());
}

#[test]
fn serializers_reject_lossy_named_graph_output() {
    let mut dataset = RdfDataset::new();
    dataset.insert(Quad::new(
        nn("http://example.org/s"),
        nn("http://example.org/p"),
        nn("http://example.org/o"),
        GraphName::NamedNode(nn("http://example.org/g")),
    ));
    for format in [Format::NTriples, Format::Turtle, Format::RdfXml] {
        let error = serialize(&dataset, format, &SerializeOptions::default())
            .expect_err("named graph must be refused");
        assert_eq!(error.code, ErrorCode::Unsupported);
        assert_eq!(error.kind, "named_graphs_not_supported");
    }
    let nquads =
        serialize_str(&dataset, Format::NQuads, &SerializeOptions::default()).expect("n-quads");
    assert!(nquads.contains("<http://example.org/g>"));
}

#[test]
fn whitespace_and_comments_are_tolerated_and_malformed_inputs_rejected() {
    let input = "# leading comment\n\n<http://example.org/s> <http://example.org/p> <http://example.org/o> . # trailing\n";
    let dataset = parse_str(input, Format::NTriples).expect("comments");
    assert_eq!(dataset.len(), 1);

    for (format, bad) in [
        (Format::NTriples, "<http://example.org/s> <http://example.org/p> <http://example.org/o>"),
        (Format::NQuads, "<http://example.org/s> <http://example.org/p> <http://example.org/o> <http://example.org/g>"),
        (Format::Turtle, "@prefix ex: <http://example.org/> .\nex:s ex:p"),
        (Format::TriG, "ex:g { ex:s ex:p }"),
    ] {
        let error = parse_str(bad, format).expect_err("malformed input must fail");
        assert_eq!(error.code, ErrorCode::Parse, "{format}: {error}");
    }
}

#[test]
fn manifest_validates_and_declares_the_contract() {
    let manifest = reptirs::engine_manifest();
    assert_eq!(manifest.schema, "moxml.engine-manifest/1");
    assert_eq!(manifest.name, "reptirs");
    assert_eq!(manifest.implementation, "rust");
    assert_eq!(manifest.spi_version, 1);
    assert_eq!(manifest.abi_version, reptirs::ABI_VERSION);
    assert_eq!(manifest.crate_name.as_deref(), Some("reptirs"));
    assert!(manifest.supports("rdf"));
    assert!(manifest.supports("jsonld"));
    assert_eq!(
        manifest.corpus_tag.as_deref(),
        Some(reptirs::manifest::CORPUS_TAG)
    );
    assert!(manifest.supports_feature("rdf", "triple-terms"));
    assert!(manifest.supports_feature("rdf", "directional-language-tags"));
    assert!(manifest.supports_feature("jsonld", "document-loader-policy"));
    assert!(manifest.limits.contains_key("max_input_bytes"));
    assert!(manifest.limits.contains_key("max_depth_default"));
    assert!(manifest.corpus_tag.is_some());
    assert_eq!(reptirs::VERSION, manifest.engine_version_min);

    // The embedded JSON re-parses.
    let parsed =
        reptirs::manifest::EngineManifest::parse(reptirs::manifest_json()).expect("parse manifest");
    assert_eq!(&parsed, manifest);

    // Validation rejects wrong schema, SPI and duplicate formats.
    let wrong_schema =
        reptirs::manifest_json().replace("moxml.engine-manifest/1", "moxml.engine-manifest/999");
    assert!(reptirs::manifest::EngineManifest::parse(&wrong_schema).is_err());
    let wrong_spi = reptirs::manifest_json().replace("\"spi_version\": 1", "\"spi_version\": 2");
    assert!(reptirs::manifest::EngineManifest::parse(&wrong_spi).is_err());
    let duplicate =
        reptirs::manifest_json().replace("\"format\": \"jsonld\"", "\"format\": \"rdf\"");
    assert!(reptirs::manifest::EngineManifest::parse(&duplicate).is_err());
}

#[test]
fn literal_type_helpers_and_named_node_validation() {
    let xsd_integer = nn("http://www.w3.org/2001/XMLSchema#integer");
    let literal = Literal::new_typed_literal("42", xsd_integer);
    assert_eq!(literal.value(), "42");
    assert_eq!(
        literal.datatype().as_str(),
        "http://www.w3.org/2001/XMLSchema#integer"
    );
    let blank = BlankNode::new("b0").expect("blank node");
    let quad = Quad::new(
        NamedOrBlankNode::BlankNode(blank),
        vocab::rdf::TYPE,
        nn("http://example.org/Class"),
        GraphName::DefaultGraph,
    );
    assert_eq!(quad.subject.to_string(), "_:b0");
    // Invalid IRIs are refused at construction.
    assert!(NamedNode::new("not an iri with spaces").is_err());
    // Vocabulary constants are re-exported.
    assert_eq!(
        vocab::rdf::REIFIES.as_str(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#reifies"
    );
}

#[test]
fn format_names_aliases_and_metadata() {
    for (name, format) in [
        ("n-quads", Format::NQuads),
        ("nq", Format::NQuads),
        ("nt", Format::NTriples),
        ("turtle", Format::Turtle),
        ("ttl", Format::Turtle),
        ("trig", Format::TriG),
        ("rdf-xml", Format::RdfXml),
        ("rdf", Format::RdfXml),
        ("json-ld", Format::JsonLd),
        ("jsonld", Format::JsonLd),
        ("application/n-quads", Format::NQuads),
        ("text/turtle", Format::Turtle),
    ] {
        assert_eq!(Format::parse(name), Some(format), "alias {name}");
    }
    assert_eq!(Format::parse("n3"), None);
    assert_eq!(Format::parse("text/turtle; charset=utf-8"), None);
    assert_eq!(
        Format::from_media_type("text/turtle; charset=utf-8"),
        Some(Format::Turtle)
    );
    assert_eq!(Format::NQuads.spec_version(), "1.2");
    assert_eq!(Format::JsonLd.spec_version(), "1.1");
    let error = "n3".parse::<Format>().expect_err("n3 unsupported");
    assert_eq!(error.code, ErrorCode::UnsupportedFormat);
    assert_eq!(
        reptirs::parse_format(
            "turtle",
            b"<http://example.org/s> <http://example.org/p> <http://example.org/o> ."
        )
        .map(|d| d.len()),
        Ok(1)
    );
    assert_eq!(
        reptirs::serialize_format(&RdfDataset::new(), "n-quads").expect("empty"),
        ""
    );
}

#[test]
fn fixture_files_exist_for_limits() {
    let text = read_fixture_str("limits/nquads_huge.nq");
    assert!(statement_count(&text) >= 10);
    assert!(!read_fixture("limits/nquads_huge.nq").is_empty());
    let _ = SourceSpan::point(reptirs::position_at(b"abc", 1));
}
