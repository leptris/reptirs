#![allow(clippy::result_large_err)]
//! Deterministic fuzz smoke: mutates seed inputs across every syntax and
//! both validation engines and asserts that every call returns a bounded
//! structured result or error — never a panic, OOM or hang.
//!
//! The cargo-fuzz targets in `fuzz/` cover the same surfaces with
//! coverage-guided mutation; this test is the always-on CI smoke lane.

use std::panic::{catch_unwind, AssertUnwindSafe};

use reptirs::jsonld::{self, JsonLdOptions};
use reptirs::limits::Limits;
use reptirs::shacl::{shacl_introspect, shacl_validate, ShaclOptions};
use reptirs::shex::{shex_validate, ShexOptions};
use reptirs::{parse_with, serialize_str, ErrorCode, Format, ParseOptions, SerializeOptions};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9e37_79b9_7f4a_7c15)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn mutate(seed: &[u8], rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let mut out = seed.to_vec();
    if out.is_empty() {
        out.push(b' ');
    }
    let operations = 1 + rng.below(4);
    for _ in 0..operations {
        match rng.below(6) {
            0 if !out.is_empty() => {
                let cut = rng.below(out.len());
                out.truncate(cut);
            }
            1 if !out.is_empty() => {
                let index = rng.below(out.len());
                out[index] ^= 1 << (rng.below(8) as u8);
            }
            2 if !out.is_empty() => {
                let index = rng.below(out.len());
                out[index] = (rng.next() & 0xff) as u8;
            }
            3 => {
                let index = rng.below(out.len() + 1);
                let byte = (rng.next() & 0xff) as u8;
                out.insert(index, byte);
            }
            4 if !out.is_empty() => {
                let index = rng.below(out.len());
                out.remove(index);
            }
            _ if !out.is_empty() => {
                let start = rng.below(out.len());
                let end = start + rng.below(out.len() - start + 1);
                let chunk = out[start..end].to_vec();
                let at = rng.below(out.len() + 1);
                out.splice(at..at, chunk);
            }
            _ => {}
        }
        if out.len() > max_len {
            out.truncate(max_len);
        }
    }
    out
}

fn strict_limits() -> Limits {
    Limits {
        max_input_bytes: 8 * 1024,
        max_depth: 32,
        max_quads: 512,
        max_nodes: 5_000,
        max_time_ms: 5_000,
        max_recursion: 16,
        max_context_depth: 4,
        max_validation_results: 100,
    }
}

fn parse_options() -> ParseOptions {
    ParseOptions {
        limits: strict_limits(),
        ..ParseOptions::default()
    }
}

fn assert_structured_error(label: &str, error: &reptirs::Error) {
    assert_ne!(
        error.code,
        ErrorCode::Panic,
        "{label}: panic error: {error}"
    );
    assert!(!error.message.is_empty(), "{label}: empty message");
    let json = error.to_json();
    let value: serde_json::Value =
        serde_json::from_str(&json).unwrap_or_else(|_| panic!("{label}: bad error JSON {json}"));
    assert!(value["code"].is_string(), "{label}: code missing: {json}");
    assert!(
        value["message"].is_string(),
        "{label}: message missing: {json}"
    );
}

fn seeds(format: Format) -> &'static [&'static str] {
    match format {
        Format::NTriples => &[
            "<http://example.org/s> <http://example.org/p> \"v\"@en--ltr .\n",
            "<http://example.org/s> <http://example.org/p> <<( <http://example.org/a> <http://example.org/b> \"o\" )>> .\n",
            "# comment\n<http://example.org/s> <http://example.org/p> \"42\"^^<http://www.w3.org/2001/XMLSchema#integer> .\n",
        ],
        Format::NQuads => &[
            "<http://example.org/s> <http://example.org/p> \"v\" <http://example.org/g> .\n",
            "_:b <http://example.org/p> \"x\" _:g .\n",
            "VERSION \"1.2\"\n<http://example.org/s> <http://example.org/p> \"v\" .\n",
        ],
        Format::Turtle => &[
            "@prefix ex: <http://example.org/> .\nex:s ex:p \"v\" ; ex:q ( 1 2 3 ) ; ex:r [ ex:a \"b\"@en ] .\n",
            "BASE <http://example.org/base/>\n<item> <p> <<( <a> <b> \"c\" )>> .\n",
            "@prefix ex: <http://example.org/> .\nex:s ex:p ex:o .\n",
        ],
        Format::TriG => &[
            "@prefix ex: <http://example.org/> .\nex:g { ex:s ex:p ex:o . }\nex:s ex:p \"d\" .\n",
            "@prefix ex: <http://example.org/> .\nex:g1 { ex:s ex:p ex:o . } ex:g2 { ex:s ex:q \"v\" . }\n",
        ],
        Format::RdfXml => &[
            "<?xml version=\"1.0\"?><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:ex=\"http://example.org/\"><rdf:Description rdf:about=\"http://example.org/s\"><ex:p xml:lang=\"en\">v</ex:p></rdf:Description></rdf:RDF>",
            "<?xml version=\"1.0\"?><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:ex=\"http://example.org/\"><rdf:Description rdf:ID=\"x\"><ex:p rdf:resource=\"#y\"/></rdf:Description></rdf:RDF>",
            "<?xml version=\"1.0\"?><!DOCTYPE rdf:RDF [ <!ENTITY e \"http://example.org/\"> ]><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:ex=\"http://example.org/\"><rdf:Description rdf:about=\"http://example.org/s\"><ex:p rdf:resource=\"&e;\"/></rdf:Description></rdf:RDF>",
        ],
        Format::JsonLd => &[
            "{\"@context\":{\"@vocab\":\"http://example.org/\"},\"@id\":\"http://example.org/s\",\"name\":\"Alice\",\"knows\":{\"@id\":\"http://example.org/b\"}}",
            "{\"@context\":{\"@vocab\":\"http://example.org/\",\"@language\":\"en\"},\"@graph\":[{\"@id\":\"http://example.org/s\",\"name\":\"A\"}]}",
            "{\"@context\":{\"ex\":\"http://example.org/\",\"items\":{\"@id\":\"ex:items\",\"@container\":\"@list\"}},\"@id\":\"http://example.org/s\",\"ex:items\":[1,2,3]}",
        ],
    }
}

#[test]
fn fuzz_smoke_parsers_and_serializers() {
    let formats = [
        Format::NTriples,
        Format::NQuads,
        Format::Turtle,
        Format::TriG,
        Format::RdfXml,
        Format::JsonLd,
    ];
    for (format_index, format) in formats.into_iter().enumerate() {
        let mut rng = Rng::new(0x1234_5678 + format_index as u64);
        for (seed_index, seed) in seeds(format).iter().enumerate() {
            // Every prefix truncation of a valid seed must be bounded.
            for cut in 0..=seed.len().min(120) {
                let prefix = &seed.as_bytes()[..cut];
                let options = parse_options();
                let result =
                    catch_unwind(AssertUnwindSafe(|| parse_with(prefix, format, &options)))
                        .unwrap_or_else(|_| {
                            panic!("{format}: truncated seed {seed_index} panicked")
                        });
                if let Err(error) = result {
                    assert_structured_error(&format!("{format} truncation"), &error);
                }
            }
            // Random mutations, parsed and (when valid) serialized.
            for round in 0..40 {
                let mutated = mutate(seed.as_bytes(), &mut rng, 8192);
                let options = parse_options();
                let result = catch_unwind(AssertUnwindSafe(|| {
                    let parsed = parse_with(&mutated, format, &options)?;
                    for target in formats {
                        let _ = serialize_str(&parsed, target, &SerializeOptions::default());
                    }
                    Ok::<(), reptirs::Error>(())
                }))
                .unwrap_or_else(|_| {
                    panic!("{format}: mutation round {round} of seed {seed_index} panicked")
                });
                if let Err(error) = result {
                    assert_structured_error(&format!("{format} mutation"), &error);
                }
            }
            // Invalid UTF-8 must never panic.
            let mut invalid = seed.as_bytes().to_vec();
            invalid.extend_from_slice(&[0xff, 0xfe, 0x80, 0x00]);
            let options = parse_options();
            let result = catch_unwind(AssertUnwindSafe(|| parse_with(&invalid, format, &options)))
                .unwrap_or_else(|_| panic!("{format}: invalid UTF-8 panicked"));
            if let Err(error) = result {
                assert_structured_error("invalid utf-8", &error);
            }
        }
    }
}

#[test]
fn fuzz_smoke_jsonld_expansion() {
    let mut rng = Rng::new(0xabcd_ef01);
    let seed = "{\"@context\":{\"@vocab\":\"http://example.org/\",\"@language\":\"en\"},\"@id\":\"http://example.org/s\",\"name\":\"Alice\",\"items\":{\"@list\":[1,{\"x\":2}]}}";
    let limits = strict_limits();
    for round in 0..120 {
        let input = mutate(seed.as_bytes(), &mut rng, 4096);
        let result = catch_unwind(AssertUnwindSafe(|| {
            jsonld::expand(&input, &JsonLdOptions::default(), None, &limits)
        }))
        .unwrap_or_else(|_| panic!("jsonld expand round {round} panicked"));
        if let Err(error) = result {
            assert_structured_error("jsonld expand", &error);
        }
    }
}

#[test]
fn fuzz_smoke_shacl() {
    let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:S a sh:NodeShape ; sh:targetClass ex:Person ;
  sh:closed true ; sh:ignoredProperties ( <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> ) ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:maxCount 1 ; sh:datatype xsd:string ] ;
  sh:property [ sh:path [ sh:inversePath ex:knows ] ; sh:maxCount 2 ] ;
  sh:node [ sh:property [ sh:path ex:id ; sh:pattern "^[a-z]+$" ] ] .
"#;
    let data = "@prefix ex: <http://example.org/> .\nex:a a ex:Person ; ex:name \"A\" ; ex:knows ex:b .\nex:b ex:name \"B\" .\n";
    let mut rng = Rng::new(0x0f0f_0f0f);
    let options = ShaclOptions {
        limits: strict_limits(),
        ..ShaclOptions::default()
    };
    for round in 0..60 {
        let mutated_shapes = mutate(shapes.as_bytes(), &mut rng, 4096);
        let mutated_data = mutate(data.as_bytes(), &mut rng, 2048);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _ = shacl_introspect(&mutated_shapes, Format::Turtle, &options);
            shacl_validate(
                &mutated_shapes,
                Format::Turtle,
                &mutated_data,
                Format::Turtle,
                &options,
            )
        }))
        .unwrap_or_else(|_| panic!("shacl round {round} panicked"));
        if let Err(error) = outcome {
            assert_structured_error("shacl", &error);
        }
    }
    // Deeply nested shapes stay bounded by max_depth/max_recursion.
    for depth in [10usize, 80, 500] {
        let mut nested = String::from("@prefix sh: <http://www.w3.org/ns/shacl#> .\n");
        for index in 0..depth {
            nested.push_str(&format!(
                "ex:S{index} a sh:NodeShape ; sh:targetNode ex:n ; sh:node ex:S{} .\n",
                index + 1
            ));
        }
        nested.push_str("ex:SLAST a sh:NodeShape .\n");
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            shacl_introspect(nested.as_bytes(), Format::Turtle, &options)
        }))
        .unwrap_or_else(|_| panic!("deep shacl shapes panicked at depth {depth}"));
        if let Err(error) = outcome {
            assert_structured_error("deep shacl", &error);
        }
    }
}

#[test]
fn fuzz_smoke_shex() {
    let schema = "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string ; :age xsd:integer ? ; :knows @:Person * }\n:Closed CLOSED { :name xsd:string }\n";
    let data = "@prefix : <http://example.org/> .\n:alice :name \"Alice\" ; :age 30 ; :knows :bob .\n:bob :name \"Bob\" .\n";
    let shapemap = ":alice@:Person, :bob@:Person";
    let mut rng = Rng::new(0x5151_5151);
    let options = ShexOptions {
        limits: strict_limits(),
        max_steps: Some(20_000),
        ..ShexOptions::default()
    };
    for round in 0..40 {
        let mutated_schema = mutate(schema.as_bytes(), &mut rng, 2048);
        let mutated_data = mutate(data.as_bytes(), &mut rng, 1024);
        let mutated_map = mutate(shapemap.as_bytes(), &mut rng, 128);
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let map = String::from_utf8_lossy(&mutated_map);
            shex_validate(
                &mutated_schema,
                &mutated_data,
                Format::Turtle,
                &map,
                &options,
            )
        }))
        .unwrap_or_else(|_| panic!("shex round {round} panicked"));
        if let Err(error) = outcome {
            assert_structured_error("shex", &error);
        }
    }
    // Deeply nested value expressions stay bounded by max_depth/max_recursion.
    for depth in [10usize, 40, 200] {
        let mut nested = String::from("prefix : <http://example.org/>\n:S { :a ");
        for _ in 0..depth {
            nested.push('{');
            nested.push_str(" :b ");
        }
        nested.push('.');
        for _ in 0..depth {
            nested.push_str(" }");
        }
        nested.push_str(" }\n");
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            shex_validate(
                nested.as_bytes(),
                data.as_bytes(),
                Format::Turtle,
                ":alice@:S",
                &options,
            )
        }))
        .unwrap_or_else(|_| panic!("deep shex schema panicked at depth {depth}"));
        if let Err(error) = outcome {
            assert_structured_error("deep shex", &error);
        }
    }
}
