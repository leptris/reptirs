//! Hazard-limit conformance vectors from moxml/conformance#5
//! (`tests/fixtures/hazard`, provenance in `tests/fixtures/PROVENANCE.md`).
//!
//! The vendored subset holds the RDF/XML, JSON-LD and RDFC-1.0 vectors of
//! the shared hazard manifest. Each vector expects a deterministic bounded
//! refusal (or bounded completion) — never a panic, OOM or hang. The
//! canon-limit → reptirs-limit name mapping is documented in
//! `docs/HAZARD_LIMITS.md`.

mod common;

use std::time::Instant;

use reptirs::jsonld::{self, JsonLdOptions};
use reptirs::{parse_with, ErrorCode, Format, Limits, ParseOptions};
use serde_json::Value;

fn manifest() -> Value {
    let text = common::read_fixture_str("hazard/manifest.json");
    serde_json::from_str(&text).expect("hazard manifest JSON")
}

fn vector_case<'a>(manifest: &'a Value, id: &str) -> &'a Value {
    manifest["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["id"] == id)
        .unwrap_or_else(|| panic!("missing hazard vector {id}"))
}

fn input_bytes(id: &str) -> Vec<u8> {
    let case_dir = id.strip_prefix("hazard/").expect("hazard id prefix");
    common::read_fixture(&format!("hazard/{case_dir}/input.{}", input_ext(case_dir)))
}

fn input_ext(case_dir: &str) -> &'static str {
    match case_dir {
        "jsonld-depth-bomb" => "jsonld",
        "rdfc-deep-blank-node-chain" => "nq",
        _ => "xml",
    }
}

#[test]
fn hazard_vectors_manifest_is_pinned() {
    let manifest = manifest();
    assert_eq!(manifest["corpus_version"], "0.1.0");
    let cases = manifest["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 7, "vendored RDF-relevant subset");
    // The manifest's byte lengths match the vendored inputs.
    for case in cases {
        let id = case["id"].as_str().expect("id");
        let input = input_bytes(id);
        let declared = case["inputs"]["input"]["bytes"].as_u64().expect("bytes") as usize;
        assert_eq!(input.len(), declared, "{id} byte length");
    }
}

#[test]
fn hazard_jsonld_depth_bomb_is_bounded() {
    let input = input_bytes("hazard/jsonld-depth-bomb");
    let started = Instant::now();
    let error = jsonld::expand(&input, &JsonLdOptions::default(), None, &Limits::default())
        .expect_err("depth bomb refused");
    assert_eq!(error.code, ErrorCode::LimitExceeded, "{error}");
    assert!(
        matches!(
            error.limit.as_deref(),
            Some("max_depth") | Some("max_nodes")
        ),
        "unexpected limit: {error}"
    );
    let error = parse_with(&input, Format::JsonLd, &ParseOptions::default())
        .expect_err("depth bomb refused by toRdf");
    assert_eq!(error.code, ErrorCode::LimitExceeded, "{error}");
    assert!(started.elapsed().as_secs() < 5, "bounded time");
}

#[test]
fn hazard_rdfc_deep_blank_node_chain_parses_bounded() {
    // RDFC-1.0 canonicalization is not an engine operation exposed by
    // reptirs; the vector is consumed here as an N-Quads parse hazard (a
    // deep blank-node chain must parse without recursion or hang).
    let input = input_bytes("hazard/rdfc-deep-blank-node-chain");
    let started = Instant::now();
    let dataset = parse_with(&input, Format::NQuads, &ParseOptions::default())
        .expect("deep blank-node chain parses");
    assert!(dataset.len() > 100);
    assert!(started.elapsed().as_secs() < 5, "bounded time");
}

#[test]
fn hazard_rdfxml_entity_vectors_are_refused() {
    // xml-billion-laughs: refused by the DTD policy before any expansion.
    let bomb = input_bytes("hazard/xml-billion-laughs");
    let started = Instant::now();
    let error = parse_with(&bomb, Format::RdfXml, &ParseOptions::default())
        .expect_err("DTD refused by default");
    assert_eq!(error.code, ErrorCode::Parse);
    assert_eq!(error.kind, "dtd_not_allowed");
    // Even with allow_dtd, internal entity expansion must stay bounded and
    // must not expand the billion laughs payload.
    let options = ParseOptions {
        allow_dtd: true,
        ..ParseOptions::default()
    };
    let error = parse_with(&bomb, Format::RdfXml, &options)
        .expect_err("entity bomb refused with allow_dtd");
    assert_eq!(error.code, ErrorCode::Parse, "{error}");
    assert!(started.elapsed().as_secs() < 5, "bounded time");

    // External DTD and external entity: refused as external entities before
    // any fetch (no network/file access).
    for id in ["hazard/xml-external-dtd", "hazard/xml-external-entity"] {
        let input = input_bytes(id);
        // No DTD by default: any DOCTYPE is refused before parsing.
        let error = parse_with(&input, Format::RdfXml, &ParseOptions::default())
            .expect_err("DOCTYPE refused by default");
        assert_eq!(error.code, ErrorCode::Parse, "{id}: {error}");
        assert_eq!(error.kind, "dtd_not_allowed", "{id}: {error}");
        // With DTDs allowed, SYSTEM/PUBLIC external identifiers are refused
        // as external entities before any fetch.
        let allow_dtd = ParseOptions {
            allow_dtd: true,
            ..ParseOptions::default()
        };
        let error =
            parse_with(&input, Format::RdfXml, &allow_dtd).expect_err("external entity refused");
        assert_eq!(error.code, ErrorCode::Parse, "{id}: {error}");
        assert_eq!(error.kind, "external_entity", "{id}: {error}");
    }

    // Invalid UTF-8 is a structured parse error.
    let invalid = input_bytes("hazard/xml-invalid-utf8");
    let error = parse_with(&invalid, Format::RdfXml, &ParseOptions::default())
        .expect_err("invalid UTF-8 refused");
    assert_eq!(error.code, ErrorCode::Parse);
}

#[test]
fn hazard_xml_depth_bomb_is_bounded() {
    let input = input_bytes("hazard/xml-depth-bomb");
    let started = Instant::now();
    let error = parse_with(&input, Format::RdfXml, &ParseOptions::default())
        .expect_err("non-RDF deep XML refused");
    assert_eq!(error.code, ErrorCode::Parse);
    assert!(started.elapsed().as_secs() < 5, "bounded time");
}

#[test]
fn hazard_size_limit_maps_to_max_input_bytes() {
    // moxml/conformance#5 `hazard/xml-size-limit` (CANON_MAX_FILE_SIZE,
    // 5,242,888 bytes): the 5 MiB vector input is omitted from the vendored
    // subset to keep the repository small; the equivalent 5,242,888-byte
    // input is generated and must be refused before parsing.
    let payload = vec![b' '; 5_242_888];
    let options = ParseOptions::new().with_limits(Limits {
        max_input_bytes: 1_048_576,
        ..Limits::default()
    });
    let started = Instant::now();
    let error = parse_with(&payload, Format::RdfXml, &options)
        .expect_err("oversized input refused before parse");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_input_bytes"));
    assert_eq!(error.limit_value, Some(1_048_576));
    assert!(
        started.elapsed().as_millis() < 1000,
        "rejected before allocation"
    );

    // Streaming enforces the same bound while reading.
    let stream = reptirs::parse_stream(std::io::Cursor::new(payload), Format::NQuads, &options);
    let error = match stream {
        Err(error) => error,
        Ok(mut stream) => stream
            .next()
            .expect("at least one item")
            .expect_err("stream refuses oversized input"),
    };
    assert_eq!(error.code, ErrorCode::LimitExceeded);
}

#[test]
fn hazard_vector_case_ids_are_documented() {
    let manifest = manifest();
    let documented = [
        "hazard/jsonld-depth-bomb",
        "hazard/rdfc-deep-blank-node-chain",
        "hazard/xml-billion-laughs",
        "hazard/xml-depth-bomb",
        "hazard/xml-external-dtd",
        "hazard/xml-external-entity",
        "hazard/xml-invalid-utf8",
    ];
    for id in documented {
        let _ = vector_case(&manifest, id);
    }
    // The omitted size vector is mapped explicitly in the test above.
    assert!(manifest["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .all(|case| case["id"] != "hazard/xml-size-limit"));
}
