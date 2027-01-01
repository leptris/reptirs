//! Differential tests: reptirs outputs against the upstream crates it
//! wraps (oxttl, oxrdfxml, oxjsonld, oxrdf) and the rudof SHACL engine
//! (shacl/rudof_rdf).
//!
//! The parser differential compares RDFC-1.0 canonical N-Quads of the
//! dataset produced by `reptirs::parse_with` with the dataset produced by
//! the upstream parser invoked directly, on inline samples (including RDF
//! 1.2 triple terms and directional language tags) and on vendored W3C
//! fixture files. The SHACL differential runs `reptirs::shacl::shacl_validate`
//! and the rudof `ShaclParser` + `GraphValidation` pipeline directly and
//! compares conformance and result counts.

mod common;

use oxjsonld::JsonLdParser;
use oxrdf::dataset::{CanonicalizationAlgorithm, CanonicalizationHashAlgorithm};
use oxrdf::{Dataset, GraphName, Quad, Triple};
use oxrdfxml::RdfXmlParser;
use oxttl::nquads::NQuadsParser;
use oxttl::ntriples::NTriplesParser;
use oxttl::trig::TriGParser;
use oxttl::turtle::TurtleParser;

use reptirs::shacl::{shacl_validate, ShaclOptions};
use reptirs::{parse_with, Format, ParseOptions};

fn canonical(dataset: &Dataset) -> String {
    let mut copy = dataset.clone();
    copy.canonicalize(CanonicalizationAlgorithm::Rdfc10 {
        hash_algorithm: CanonicalizationHashAlgorithm::Sha256,
    });
    let mut lines: Vec<String> = copy.iter().map(|quad| quad.to_string()).collect();
    lines.sort();
    lines.join("\n")
}

fn upstream_parse(format: Format, input: &[u8], base: Option<&str>) -> Result<Dataset, String> {
    let mut dataset = Dataset::new();
    let text = std::str::from_utf8(input).map_err(|error| error.to_string())?;
    match format {
        Format::NTriples => {
            for item in NTriplesParser::new().for_slice(input) {
                let triple: Triple = item.map_err(|error| error.to_string())?;
                dataset.insert(&Quad::new(
                    triple.subject,
                    triple.predicate,
                    triple.object,
                    GraphName::DefaultGraph,
                ));
            }
        }
        Format::NQuads => {
            for item in NQuadsParser::new().for_slice(input) {
                let quad: Quad = item.map_err(|error| error.to_string())?;
                dataset.insert(&quad);
            }
        }
        Format::Turtle => {
            let mut parser = TurtleParser::new();
            if let Some(base) = base {
                parser = parser
                    .with_base_iri(base)
                    .map_err(|error| error.to_string())?;
            }
            for item in parser.for_slice(input) {
                let triple: Triple = item.map_err(|error| error.to_string())?;
                dataset.insert(&Quad::new(
                    triple.subject,
                    triple.predicate,
                    triple.object,
                    GraphName::DefaultGraph,
                ));
            }
        }
        Format::TriG => {
            let mut parser = TriGParser::new();
            if let Some(base) = base {
                parser = parser
                    .with_base_iri(base)
                    .map_err(|error| error.to_string())?;
            }
            for item in parser.for_slice(input) {
                let quad: Quad = item.map_err(|error| error.to_string())?;
                dataset.insert(&quad);
            }
        }
        Format::RdfXml => {
            let mut parser = RdfXmlParser::new();
            if let Some(base) = base {
                parser = parser
                    .with_base_iri(base)
                    .map_err(|error| error.to_string())?;
            }
            for item in parser.for_slice(input) {
                let triple: Triple = item.map_err(|error| error.to_string())?;
                dataset.insert(&Quad::new(
                    triple.subject,
                    triple.predicate,
                    triple.object,
                    GraphName::DefaultGraph,
                ));
            }
        }
        Format::JsonLd => {
            let mut parser = JsonLdParser::new();
            if let Some(base) = base {
                parser = parser
                    .with_base_iri(base)
                    .map_err(|error| error.to_string())?;
            }
            for item in parser.for_slice(text.as_bytes()) {
                let quad: Quad = item.map_err(|error| error.to_string())?;
                dataset.insert(&quad);
            }
        }
    }
    Ok(dataset)
}

fn assert_parity(label: &str, format: Format, input: &[u8], base: Option<&str>) {
    let options = ParseOptions {
        base_iri: base.map(str::to_string),
        ..ParseOptions::default()
    };
    let ours = parse_with(input, format, &options)
        .unwrap_or_else(|error| panic!("{label}: reptirs parse failed: {error}"));
    let upstream = match upstream_parse(format, input, base) {
        Ok(dataset) => dataset,
        Err(error) => {
            // Some documents legitimately need reptirs' policy (e.g. RDF 1.2
            // N-Triples VERSION directives); record the divergence.
            panic!("{label}: upstream {format} parse failed: {error}");
        }
    };
    assert_eq!(
        canonical(ours.inner()),
        canonical(&upstream),
        "{label}: dataset differs from upstream {format} parser"
    );
}

#[test]
fn parser_differential_against_upstream_crates() {
    let base = Some("http://example.org/base/");

    // N-Triples: RDF 1.2 triple term + directional language tag.
    assert_parity(
        "ntriples rdf-1.2",
        Format::NTriples,
        b"<http://example.org/s> <http://example.org/p> \"v\"@en--ltr .\n\
          <http://example.org/s> <http://example.org/q> <<( <http://example.org/a> <http://example.org/b> \"o\" )>> .\n",
        None,
    );
    // N-Quads: named graph, default graph, blank nodes.
    assert_parity(
        "nquads graphed",
        Format::NQuads,
        b"<http://example.org/s> <http://example.org/p> \"a\" <http://example.org/g> .\n\
          _:b <http://example.org/p> \"b\" .\n",
        None,
    );
    // Turtle: prefixes, collection, blank node property list, base IRIs,
    // RDF 1.2 features.
    assert_parity(
        "turtle rich",
        Format::Turtle,
        br#"@prefix ex: <http://example.org/> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
ex:s a ex:Thing ;
  ex:list ( 1 2 3 ) ;
  ex:child [ ex:name "kid"@en--rtl ] ;
  ex:rel <item> ;
  ex:triple <<( ex:s ex:p "o" )>> .
"#,
        base,
    );
    // TriG: named graphs and default graph.
    assert_parity(
        "trig graphs",
        Format::TriG,
        br#"@prefix ex: <http://example.org/> .
ex:g1 { ex:s ex:p ex:o . }
ex:g2 { ex:s ex:q "v"@fr . }
ex:default ex:p 1 .
"#,
        base,
    );
    // RDF/XML: xml:base and xml:lang.
    assert_parity(
        "rdfxml xml:base/lang",
        Format::RdfXml,
        br#"<?xml version="1.0"?>
<rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"
         xmlns:ex="http://example.org/" xml:base="http://example.org/base/"
         xml:lang="en">
  <rdf:Description rdf:about="s"><ex:p>v</ex:p><ex:q xml:lang="fr">bonjour</ex:q></rdf:Description>
</rdf:RDF>"#,
        base,
    );
    // JSON-LD: @graph, @id, language map, list.
    assert_parity(
        "jsonld graph",
        Format::JsonLd,
        br#"{
  "@context": {"@vocab": "http://example.org/", "ex": "http://example.org/"},
  "@graph": [
    {"@id": "http://example.org/s", "name": {"@value": "Alice", "@language": "en"},
     "ex:list": {"@list": [1, 2]}}
  ]
}"#,
        None,
    );

    // Vendored W3C fixtures: compare full datasets for a sample of files.
    let samples: &[(Format, &str)] = &[
        (
            Format::NQuads,
            "w3c-rdf/rdf/rdf11/rdf-n-quads/comment_following_triple.nq",
        ),
        (
            Format::Turtle,
            "w3c-rdf/rdf/rdf11/rdf-turtle/turtle-eval-struct-01.ttl",
        ),
        (
            Format::Turtle,
            "w3c-rdf/rdf/rdf11/rdf-turtle/langtagged_LONG_with_subtag.ttl",
        ),
        (
            Format::TriG,
            "w3c-rdf/rdf/rdf12/rdf-trig/eval/trig12-eval-rt-06.trig",
        ),
        (
            Format::RdfXml,
            "w3c-rdf/rdf/rdf11/rdf-xml/rdfms-reification-required/test001.rdf",
        ),
        (
            Format::RdfXml,
            "w3c-rdf/rdf/rdf11/rdf-xml/rdf-element-not-mandatory/test001.rdf",
        ),
    ];
    for (format, rel) in samples {
        let path = common::fixture(rel);
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{rel}: {error}"));
        let base_iri = format!("file://{}", path.to_string_lossy());
        assert_parity(rel, *format, &bytes, Some(&base_iri));
    }
}

#[test]
fn rdf12_version_directive_is_reptirs_specific() {
    // oxttl 0.2.6 does not consume the RDF 1.2 `VERSION "1.2"` N-Triples
    // directive; reptirs strips it while preserving offsets and accepts the
    // document. The differential pins both sides of that documented
    // divergence.
    let input = b"VERSION \"1.2\"\n<http://example.org/s> <http://example.org/p> \"v\" .\n";
    let ours = parse_with(input, Format::NTriples, &ParseOptions::default())
        .expect("reptirs accepts VERSION directive");
    assert_eq!(ours.len(), 1);
    assert!(
        upstream_parse(Format::NTriples, input, None).is_err(),
        "upstream oxttl is expected to reject the VERSION directive"
    );
}

#[test]
fn parser_differential_rejects_malformed_inputs_alike() {
    let cases: &[(Format, &str)] = &[
        (Format::NTriples, "<http://example.org/s> <http://example.org/p> ."),
        (Format::NQuads, "<http://example.org/s> <http://example.org/p> <http://example.org/o> <http://example.org/g>"),
        (Format::Turtle, "@prefix ex: <http://example.org/> .\nex:s ex:p"),
        (Format::TriG, "ex:g { ex:s ex:p }"),
        (Format::RdfXml, "<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"x\">"),
        (Format::JsonLd, "{\"@context\": {\"@vocab\": \"http://example.org/\"}, \"a\": }"),
    ];
    for (format, text) in cases {
        let ours = parse_with(text.as_bytes(), *format, &ParseOptions::default());
        let upstream = upstream_parse(*format, text.as_bytes(), None);
        assert!(ours.is_err(), "{format}: reptirs accepted malformed input");
        assert!(
            upstream.is_err(),
            "{format}: upstream accepted malformed input"
        );
    }
}

#[test]
fn shacl_differential_against_rudof_pipeline() {
    use rudof_rdf::rdf_core::RDFFormat;
    use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
    use shacl::ir::IRSchema;
    use shacl::rdf::ShaclParser;
    use shacl::validator::processor::{GraphValidation, ShaclProcessor};
    use shacl::validator::store::Graph as ShaclGraph;
    use shacl::validator::{ShaclConfig, ShaclValidationMode};

    let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:datatype xsd:string ] ;
  sh:property [ sh:path ex:age ; sh:maxCount 1 ; sh:datatype xsd:integer ] ;
  sh:closed true ;
  sh:ignoredProperties ( <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> ) .
"#;
    let data = r#"
@prefix ex: <http://example.org/> .
ex:alice a ex:Person ; ex:name "Alice" ; ex:age 30 .
ex:bob a ex:Person ; ex:age 7, 8 ; ex:extra "x" .
"#;

    // Direct rudof pipeline (no reptirs code involved).
    let shapes_graph =
        OxigraphInMemory::from_str(shapes, &RDFFormat::Turtle, None, &ReaderMode::Strict)
            .expect("upstream shapes graph");
    let ast = ShaclParser::new(shapes_graph)
        .parse()
        .expect("upstream shacl parse");
    let schema: IRSchema = ast.try_into().expect("upstream shacl compile");
    let data_graph =
        OxigraphInMemory::from_str(data, &RDFFormat::Turtle, None, &ReaderMode::Strict)
            .expect("upstream data graph");
    let mut validation = GraphValidation::new(ShaclGraph::try_from(data_graph).expect("graph"));
    let config = ShaclConfig::default()
        .with_store_errors(true)
        .with_allow_service(false)
        .with_max_results(Some(10_000));
    let report = validation
        .validate(&schema, &ShaclValidationMode::Native, &config)
        .expect("upstream shacl validate");
    let upstream_conforms = report.conforms();
    let upstream_count = report.results().len();

    // reptirs wrapper.
    let ours = shacl_validate(
        shapes.as_bytes(),
        Format::Turtle,
        data.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("reptirs shacl validate");
    assert_eq!(ours["conforms"].as_bool(), Some(upstream_conforms));
    assert_eq!(
        ours["results"].as_array().expect("results").len(),
        upstream_count
    );
    assert!(!upstream_conforms);
}

#[test]
fn shex_differential_against_upstream_validator() {
    // ShEx: compare our convenience API with the direct shex_ast +
    // shex_validation pipeline on a schema/data/shapemap triple.
    use shex_ast::ir::ast2ir::AST2IR;
    use shex_ast::ir::map_state::MapState;
    use shex_ast::ir::schema_ir::SchemaIR;
    use shex_ast::ir::semantic_actions_registry::SemanticActionsRegistry;
    use shex_ast::{ResolveMethod, ShExParser};
    use shex_validation::{Validator, ValidatorConfig};

    let schema_text = "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string ; :age xsd:integer ? }\n";
    let data_text =
        "@prefix : <http://example.org/> .\n:alice :name \"Alice\" .\n:carol :name 42 .\n";
    let base = rudof_iri::IriS::new("http://example.org/").expect("base IRI");

    let ast = ShExParser::parse(schema_text, Some(base.clone()), &base).expect("shex parse");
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
        .expect("shex compile");
    let graph = rudof_rdf::rdf_impl::OxigraphInMemory::from_str(
        data_text,
        &rudof_rdf::rdf_core::RDFFormat::Turtle,
        None,
        &rudof_rdf::rdf_impl::ReaderMode::Strict,
    )
    .expect("shex data graph");
    let prefixmap = ast.prefixmap();
    let base_nodes = Some(base.clone());
    let base_shapes = Some(base.clone());
    let shape_map = shex_ast::compact::shapemap_parser::ShapeMapParser::parse(
        ":alice@:Person, :carol@:Person",
        &prefixmap,
        &base_nodes,
        &prefixmap,
        &base_shapes,
    )
    .expect("shapemap");
    let validator = Validator::new(&compiled, &config).expect("validator");
    let result_map = validator
        .validate_shapemap(
            &shape_map,
            &graph,
            &compiled,
            &Some(graph.prefixmap().clone()),
        )
        .expect("upstream shex validate");
    let upstream_conformant: usize = result_map
        .iter()
        .filter(|(_, _, status)| status.is_conformant())
        .count();
    let upstream_total = result_map.iter().count();

    let ours = reptirs::shex::shex_validate(
        schema_text.as_bytes(),
        data_text.as_bytes(),
        Format::Turtle,
        ":alice@:Person, :carol@:Person",
        &reptirs::shex::ShexOptions::default(),
    )
    .expect("reptirs shex validate");
    assert_eq!(ours["conforms"], false);
    let ours_total = ours["results"].as_array().expect("results").len();
    let ours_conformant = ours["results"]
        .as_array()
        .expect("results")
        .iter()
        .filter(|result| result["status"] == "conformant")
        .count();
    assert_eq!(ours_total, upstream_total);
    assert_eq!(ours_conformant, upstream_conformant);
}
