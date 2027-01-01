//! Benchmark harness for the reptirs gate (`cargo bench --bench
//! reptirs_bench`, harness = false).
//!
//! Measures parse/serialize for large N-Quads and Turtle corpora and
//! SHACL/ShEx validation over generated graphs. Prints one JSON document on
//! stdout; `scripts/bench_gate.py` compares it against
//! `benchmarks/baseline.json`.

use std::time::Instant;

use reptirs::shacl::{shacl_validate, ShaclOptions};
use reptirs::shex::{shex_validate, ShexOptions};
use reptirs::{parse_str, serialize_str, Format, ParseOptions, SerializeOptions};
use serde_json::json;

const NQUADS: usize = 20_000;
const TRIPLES: usize = 10_000;
const SHACL_NODES: usize = 1_000;
const SHEX_NODES: usize = 500;

fn nquads_corpus() -> String {
    let mut out = String::with_capacity(NQUADS * 80);
    for index in 0..NQUADS {
        match index % 3 {
            0 => out.push_str(&format!(
                "<http://example.org/s{index}> <http://example.org/p> \"value {index}\" <http://example.org/g{}> .\n",
                index % 17
            )),
            1 => out.push_str(&format!(
                "<http://example.org/s{index}> <http://example.org/p> \"{index}\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n"
            )),
            _ => out.push_str(&format!(
                "_:b{index} <http://example.org/p> <http://example.org/o{index}> <http://example.org/g{}> .\n",
                index % 17
            )),
        }
    }
    out
}

fn turtle_corpus() -> String {
    let mut out = String::with_capacity(TRIPLES * 50);
    out.push_str("@prefix ex: <http://example.org/> .\n");
    out.push_str("@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n");
    for index in 0..TRIPLES {
        out.push_str(&format!(
            "ex:s{index} ex:p \"value {index}\"@en ; ex:n {index} ; ex:q ex:o{} .\n",
            index % 97
        ));
    }
    out
}

fn shacl_inputs() -> (String, String) {
    let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:string ] ;
  sh:property [ sh:path ex:age ; sh:maxCount 1 ; sh:datatype xsd:integer ] .
"#
    .to_string();
    let mut data = String::from("@prefix ex: <http://example.org/> .\n");
    for index in 0..SHACL_NODES {
        data.push_str(&format!(
            "ex:s{index} a ex:Person ; ex:name \"name {index}\" ; ex:age {index} .\n"
        ));
    }
    (shapes, data)
}

fn shex_inputs() -> (String, String, String) {
    let schema = "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string ; :age xsd:integer ? }\n".to_string();
    let mut data = String::from("@prefix : <http://example.org/> .\n");
    let mut shapemap = String::new();
    for index in 0..SHEX_NODES {
        data.push_str(&format!(
            ":s{index} :name \"name {index}\" ; :age {index} .\n"
        ));
        if index > 0 {
            shapemap.push_str(", ");
        }
        shapemap.push_str(&format!(":s{index}@:Person"));
    }
    (schema, data, shapemap)
}

fn main() {
    let mut measurements = serde_json::Map::new();
    let mut record = |name: &str, ms: f64| {
        measurements.insert(name.to_string(), json!(ms));
    };

    // N-Quads parse and serialize.
    let nquads = nquads_corpus();
    let started = Instant::now();
    let dataset = parse_str(&nquads, Format::NQuads).expect("N-Quads corpus parses");
    let parse_nquads = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(dataset.len(), NQUADS);
    let started = Instant::now();
    let nquads_out =
        serialize_str(&dataset, Format::NQuads, &SerializeOptions::default()).expect("serialize");
    let serialize_nquads = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(nquads_out.lines().count(), NQUADS);
    record("parse_nquads_ms", parse_nquads);
    record("serialize_nquads_ms", serialize_nquads);

    // Turtle parse and serialize.
    let turtle = turtle_corpus();
    let started = Instant::now();
    let turtle_dataset = parse_str(&turtle, Format::Turtle).expect("Turtle corpus parses");
    let parse_turtle = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(turtle_dataset.len(), TRIPLES * 3);
    let started = Instant::now();
    let turtle_out = serialize_str(
        &turtle_dataset,
        Format::Turtle,
        &SerializeOptions {
            prefixes: Some(std::collections::BTreeMap::from([(
                "ex".to_string(),
                "http://example.org/".to_string(),
            )])),
            ..SerializeOptions::default()
        },
    )
    .expect("serialize");
    let serialize_turtle = started.elapsed().as_secs_f64() * 1000.0;
    assert!(!turtle_out.is_empty());
    record("parse_turtle_ms", parse_turtle);
    record("serialize_turtle_ms", serialize_turtle);

    // SHACL validation.
    let (shapes, data) = shacl_inputs();
    let started = Instant::now();
    let report = shacl_validate(
        shapes.as_bytes(),
        Format::Turtle,
        data.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("SHACL validation");
    let shacl_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(report["conforms"], true);
    record("shacl_validate_ms", shacl_ms);

    // ShEx validation.
    let (schema, data, shapemap) = shex_inputs();
    let started = Instant::now();
    let report = shex_validate(
        schema.as_bytes(),
        data.as_bytes(),
        Format::Turtle,
        &shapemap,
        &ShexOptions::default(),
    )
    .expect("ShEx validation");
    let shex_ms = started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(report["conforms"], true);
    record("shex_validate_ms", shex_ms);

    // Parsing with default limits over the large N-Quads corpus.
    let _ = ParseOptions::default();

    let document = json!({
        "bench": "reptirs",
        "units": "ms",
        "corpus": {
            "nquads_quads": NQUADS,
            "turtle_triples": TRIPLES,
            "shacl_nodes": SHACL_NODES,
            "shex_nodes": SHEX_NODES,
        },
        "measurements": measurements,
    });
    println!("{}", serde_json::to_string_pretty(&document).expect("JSON"));
}
