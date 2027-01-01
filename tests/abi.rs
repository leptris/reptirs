//! Rust-side coverage of the C ABI entry points: status codes, memory
//! ownership, last-error lifecycle, thread isolation and JSON shapes.
//! The consumer-facing gate is the C smoke program in `tests/c/smoke.c`.

use std::ffi::{c_int, CStr, CString};
use std::ptr;

use reptirs::c_abi::*;
use reptirs::format::Format;
use reptirs::serialize::{serialize_str, SerializeOptions};

fn cstr(text: &str) -> CString {
    CString::new(text).expect("test string contains no NUL")
}

fn result_bytes(result: *mut ReptirsResult) -> Vec<u8> {
    assert!(!result.is_null(), "result handle is NULL");
    assert_eq!(reptirs_result_status(result), REPTIRS_OK);
    let mut len = 0usize;
    let data = reptirs_result_data(result, &mut len);
    assert!(!data.is_null());
    assert_eq!(reptirs_result_len(result), len);
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }.to_vec();
    assert_eq!(
        unsafe { *data.add(len) },
        0,
        "payload is NUL-terminated at len"
    );
    reptirs_result_free(result);
    bytes
}

fn result_text(result: *mut ReptirsResult) -> String {
    String::from_utf8(result_bytes(result)).expect("payload is UTF-8")
}

fn result_error(result: *mut ReptirsResult) -> (c_int, String) {
    assert!(!result.is_null(), "result handle is NULL");
    let status = reptirs_result_status(result);
    assert_ne!(status, REPTIRS_OK);
    let mut len = 0usize;
    let data = reptirs_result_data(result, &mut len);
    assert!(!data.is_null());
    assert_eq!(reptirs_result_len(result), len);
    assert!(len > 0, "error payload carries the structured error JSON");
    let text = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), len) }.to_vec();
    assert_eq!(unsafe { *data.add(len) }, 0);
    reptirs_result_free(result);
    (
        status,
        String::from_utf8(text).expect("error payload is UTF-8"),
    )
}

fn take_last_error_json() -> Option<String> {
    let pointer = reptirs_last_error_json();
    if pointer.is_null() {
        return None;
    }
    let text = unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .expect("last error JSON is UTF-8")
        .to_string();
    reptirs_string_free(pointer);
    Some(text)
}

fn parse_dataset(format: &str, input: &str, options_json: Option<&str>) -> *mut ReptirsDataset {
    let format = cstr(format);
    let options = options_json.map(cstr);
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let status = reptirs_parse(
        format.as_ptr(),
        input.as_ptr(),
        input.len(),
        options
            .as_ref()
            .map_or(ptr::null(), |options| options.as_ptr()),
        &mut dataset,
    );
    assert_eq!(
        status,
        REPTIRS_OK,
        "parse failed: {:?}",
        take_last_error_json()
    );
    assert!(!dataset.is_null());
    dataset
}

#[test]
fn version_abi_manifest_and_error_names() {
    assert_eq!(REPTIRS_ABI_VERSION, 1);
    assert_eq!(reptirs_abi_version(), REPTIRS_ABI_VERSION);
    assert_eq!(reptirs_abi_version(), reptirs::ABI_VERSION);
    let version = unsafe { CStr::from_ptr(reptirs_version()) }
        .to_str()
        .expect("version UTF-8");
    assert_eq!(version, reptirs::VERSION);
    let name = unsafe { CStr::from_ptr(reptirs_engine_name()) }
        .to_str()
        .expect("name UTF-8");
    assert_eq!(name, "reptirs");
    let manifest = unsafe { CStr::from_ptr(reptirs_manifest_json()) }
        .to_str()
        .expect("manifest UTF-8");
    let manifest: serde_json::Value = serde_json::from_str(manifest).expect("manifest JSON");
    assert_eq!(manifest["schema"], "moxml.engine-manifest/1");
    assert_eq!(manifest["name"], "reptirs");
    assert_eq!(manifest["abi_version"], 1);
    let limits = unsafe { CStr::from_ptr(reptirs_default_limits_json()) }
        .to_str()
        .expect("limits UTF-8");
    let limits: serde_json::Value = serde_json::from_str(limits).expect("limits JSON");
    assert_eq!(limits["max_input_bytes"], 67_108_864);
    for (status, expected) in [
        (REPTIRS_OK, "ok"),
        (REPTIRS_ERROR_INVALID_ARGUMENT, "invalid_argument"),
        (REPTIRS_ERROR_UNSUPPORTED, "unsupported"),
        (REPTIRS_ERROR_PARSE, "parse"),
        (REPTIRS_ERROR_LIMIT, "limit_exceeded"),
        (REPTIRS_ERROR_IO, "io"),
        (REPTIRS_ERROR_JSONLD, "jsonld"),
        (REPTIRS_ERROR_VALIDATION, "validation"),
        (REPTIRS_ERROR_PANIC, "panic"),
        (REPTIRS_ERROR_INTERNAL, "internal"),
        (999, "unknown"),
    ] {
        let name = unsafe { CStr::from_ptr(reptirs_error_code_name(status)) }
            .to_str()
            .expect("status name UTF-8");
        assert_eq!(name, expected);
    }
}

#[test]
fn parse_serialize_roundtrip_and_json_view() {
    let input = "<http://example.org/s> <http://example.org/p> \"hello\"@en .\n<http://example.org/s> <http://example.org/p> \"42\"^^<http://www.w3.org/2001/XMLSchema#integer> <http://example.org/g> .\n";
    let dataset = parse_dataset("n-quads", input, None);
    assert_eq!(reptirs_dataset_len(dataset), 2);
    assert_eq!(reptirs_dataset_is_empty(dataset), 0);

    let format = cstr("n-quads");
    let nquads = result_text(reptirs_dataset_serialize(
        dataset,
        format.as_ptr(),
        ptr::null(),
    ));
    assert_eq!(nquads, input);

    let json = result_text(reptirs_dataset_to_json(dataset));
    let json: serde_json::Value = serde_json::from_str(&json).expect("dataset JSON");
    assert_eq!(json["len"], 2);
    assert_eq!(json["quads"].as_array().expect("quads array").len(), 2);

    // Serialize with options (prefix map).
    let options = cstr(r#"{"prefixes":{"ex":"http://example.org/"}}"#);
    let turtle_format = cstr("turtle");
    let dataset_default = parse_dataset(
        "n-triples",
        "<http://example.org/s> <http://example.org/p> <http://example.org/o> .",
        None,
    );
    let turtle = result_text(reptirs_dataset_serialize(
        dataset_default,
        turtle_format.as_ptr(),
        options.as_ptr(),
    ));
    assert!(turtle.contains("ex:s"), "turtle output: {turtle}");

    reptirs_dataset_free(dataset_default);
    reptirs_dataset_free(dataset);
    reptirs_dataset_free(ptr::null_mut());
    assert_eq!(reptirs_dataset_len(ptr::null()), 0);
    assert_eq!(reptirs_dataset_is_empty(ptr::null()), 1);
}

#[test]
fn parse_errors_are_structured_and_clear_on_success() {
    let format = cstr("n-triples");
    let bad = "<http://example.org/s> <http://example.org/p> .\n";
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let status = reptirs_parse(
        format.as_ptr(),
        bad.as_ptr(),
        bad.len(),
        ptr::null(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_ERROR_PARSE);
    assert!(dataset.is_null());
    let error_json = take_last_error_json().expect("last error JSON set");
    let error: serde_json::Value = serde_json::from_str(&error_json).expect("error JSON");
    assert_eq!(error["code"], "parse");
    assert_eq!(error["kind"], "syntax");
    assert_eq!(error["format"], "n-triples");
    assert!(error["span"]["start"]["line"].is_number());
    // The plain last-error accessor returns the message text.
    let message_pointer = reptirs_last_error();
    assert!(!message_pointer.is_null());
    let message = unsafe { CStr::from_ptr(message_pointer) }
        .to_str()
        .expect("message UTF-8")
        .to_string();
    reptirs_string_free(message_pointer);
    assert!(message.contains("subject") || message.contains("object"));

    // A successful call clears the slot.
    let ok = "<http://example.org/s> <http://example.org/p> <http://example.org/o> .";
    let status = reptirs_parse(
        format.as_ptr(),
        ok.as_ptr(),
        ok.len(),
        ptr::null(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_OK);
    assert!(take_last_error_json().is_none());
    assert!(reptirs_last_error().is_null());
    reptirs_dataset_free(dataset);

    // Invalid arguments.
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    assert_eq!(
        reptirs_parse(
            ptr::null(),
            ok.as_ptr(),
            ok.len(),
            ptr::null(),
            &mut dataset
        ),
        REPTIRS_ERROR_INVALID_ARGUMENT
    );
    assert!(take_last_error_json().is_some());
    assert_eq!(
        reptirs_parse(format.as_ptr(), ptr::null(), 5, ptr::null(), &mut dataset),
        REPTIRS_ERROR_INVALID_ARGUMENT
    );
    assert!(take_last_error_json().is_some());
    assert_eq!(
        reptirs_parse(
            format.as_ptr(),
            ok.as_ptr(),
            ok.len(),
            ptr::null(),
            ptr::null_mut()
        ),
        REPTIRS_ERROR_INVALID_ARGUMENT
    );
    assert!(take_last_error_json().is_some());

    // Unknown format.
    let n3 = cstr("n3");
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    assert_eq!(
        reptirs_parse(
            n3.as_ptr(),
            ok.as_ptr(),
            ok.len(),
            ptr::null(),
            &mut dataset
        ),
        REPTIRS_ERROR_UNSUPPORTED
    );
    let error: serde_json::Value =
        serde_json::from_str(&take_last_error_json().expect("error")).expect("json");
    assert_eq!(error["code"], "unsupported_format");
}

#[test]
fn limits_options_and_rdfxml_dtd_policy_cross_the_abi() {
    let input = "<http://example.org/s> <http://example.org/p> \"a\" .\n<http://example.org/s> <http://example.org/p> \"b\" .\n";
    let format = cstr("n-quads");
    let options = cstr(r#"{"limits":{"max_quads":1}}"#);
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let status = reptirs_parse(
        format.as_ptr(),
        input.as_ptr(),
        input.len(),
        options.as_ptr(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_ERROR_LIMIT);
    let error: serde_json::Value =
        serde_json::from_str(&take_last_error_json().expect("error")).expect("json");
    assert_eq!(error["code"], "limit_exceeded");
    assert_eq!(error["limit"], "max_quads");
    assert_eq!(error["limit_value"], 1);

    // max_input_bytes.
    let options = cstr(r#"{"limits":{"max_input_bytes":8}}"#);
    let status = reptirs_parse(
        format.as_ptr(),
        input.as_ptr(),
        input.len(),
        options.as_ptr(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_ERROR_LIMIT);
    let error: serde_json::Value =
        serde_json::from_str(&take_last_error_json().expect("error")).expect("json");
    assert_eq!(error["limit"], "max_input_bytes");

    // Base IRI option.
    let format = cstr("turtle");
    let options = cstr(r#"{"base_iri":"http://example.org/base/"}"#);
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let turtle_item = "<item> <p> <o> .";
    let status = reptirs_parse(
        format.as_ptr(),
        turtle_item.as_ptr(),
        turtle_item.len(),
        options.as_ptr(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_OK);
    let json = result_text(reptirs_dataset_to_json(dataset));
    assert!(json.contains("http://example.org/base/item"));
    reptirs_dataset_free(dataset);

    // RDF/XML: DOCTYPE refused by default, internal DTD with allow_dtd.
    let xml = r#"<?xml version="1.0"?><!DOCTYPE rdf:RDF [ <!ENTITY ex "http://example.org/"> ]><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:ex="http://example.org/"><rdf:Description rdf:about="http://example.org/s"><ex:p>v</ex:p></rdf:Description></rdf:RDF>"#;
    let rdfxml = cstr("rdf-xml");
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let status = reptirs_parse(
        rdfxml.as_ptr(),
        xml.as_ptr(),
        xml.len(),
        ptr::null(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_ERROR_PARSE);
    let error: serde_json::Value =
        serde_json::from_str(&take_last_error_json().expect("error")).expect("json");
    assert_eq!(error["kind"], "dtd_not_allowed");

    let options = cstr(r#"{"allow_dtd":true}"#);
    let status = reptirs_parse(
        rdfxml.as_ptr(),
        xml.as_ptr(),
        xml.len(),
        options.as_ptr(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_OK);
    assert_eq!(reptirs_dataset_len(dataset), 1);
    reptirs_dataset_free(dataset);

    // External entity refused even with allow_dtd.
    let external = r#"<?xml version="1.0"?><!DOCTYPE rdf:RDF [ <!ENTITY xxe SYSTEM "file:///etc/passwd"> ]><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"/>"#;
    let mut dataset: *mut ReptirsDataset = ptr::null_mut();
    let status = reptirs_parse(
        rdfxml.as_ptr(),
        external.as_ptr(),
        external.len(),
        options.as_ptr(),
        &mut dataset,
    );
    assert_eq!(status, REPTIRS_ERROR_PARSE);
    let error: serde_json::Value =
        serde_json::from_str(&take_last_error_json().expect("error")).expect("json");
    assert_eq!(error["kind"], "external_entity");
}

#[test]
fn jsonld_expand_and_remote_context_refusal_cross_the_abi() {
    let input = r#"{"@context":{"@vocab":"http://example.org/"},"@id":"http://example.org/s","name":"Alice"}"#;
    let expanded = result_text(reptirs_jsonld_expand(
        input.as_ptr(),
        input.len(),
        ptr::null(),
    ));
    let value: serde_json::Value = serde_json::from_str(&expanded).expect("expanded JSON");
    assert_eq!(value[0]["http://example.org/name"][0]["@value"], "Alice");

    let remote = r#"{"@context":"http://example.org/ctx.jsonld","name":"x"}"#;
    let (status, error_json) = result_error(reptirs_jsonld_expand(
        remote.as_ptr(),
        remote.len(),
        ptr::null(),
    ));
    assert_eq!(status, REPTIRS_ERROR_JSONLD);
    let error: serde_json::Value = serde_json::from_str(&error_json).expect("error JSON");
    assert_eq!(error["code"], "jsonld_remote_context");

    // Static context map option resolves it offline.
    let options = cstr(
        r#"{"jsonld":{"contexts":{"http://example.org/ctx.jsonld":"{\"@context\":{\"@vocab\":\"http://example.org/\"}}"}}}"#,
    );
    let expanded = result_text(reptirs_jsonld_expand(
        remote.as_ptr(),
        remote.len(),
        options.as_ptr(),
    ));
    let value: serde_json::Value = serde_json::from_str(&expanded).expect("expanded JSON");
    assert_eq!(value[0]["http://example.org/name"][0]["@value"], "x");
}

#[test]
fn result_and_datasets_are_independent_and_errors_are_thread_local() {
    // Results are independent of the calls that produced them.
    let dataset = parse_dataset(
        "n-triples",
        "<http://example.org/s> <http://example.org/p> <http://example.org/o> .",
        None,
    );
    let format = cstr("n-quads");
    let first = reptirs_dataset_serialize(dataset, format.as_ptr(), ptr::null());
    let second = reptirs_dataset_serialize(dataset, format.as_ptr(), ptr::null());
    assert_eq!(result_text(first), result_text(second));
    reptirs_dataset_free(dataset);

    // The last-error slot is per thread.
    let handle = std::thread::spawn(|| {
        let format = cstr("n-triples");
        let bad = "not valid";
        let mut dataset: *mut ReptirsDataset = ptr::null_mut();
        let status = reptirs_parse(
            format.as_ptr(),
            bad.as_ptr(),
            bad.len(),
            ptr::null(),
            &mut dataset,
        );
        assert_eq!(status, REPTIRS_ERROR_PARSE);
        take_last_error_json().is_some()
    });
    assert!(handle.join().expect("thread panicked"));
    // This thread's slot is still empty.
    assert!(take_last_error_json().is_none());

    // Result accessors tolerate NULL.
    assert_eq!(
        reptirs_result_status(ptr::null()),
        REPTIRS_ERROR_INVALID_ARGUMENT
    );
    assert_eq!(reptirs_result_len(ptr::null()), 0);
    let mut len = 99usize;
    assert!(reptirs_result_data(ptr::null(), &mut len).is_null());
    assert_eq!(len, 0);
    reptirs_result_free(ptr::null_mut());
    reptirs_string_free(ptr::null_mut());
}

#[test]
fn abi_agrees_with_the_rust_api() {
    let input = "<http://example.org/s> <http://example.org/p> \"v\" .\n";
    let dataset = parse_dataset("n-triples", input, None);
    let format = cstr("n-quads");
    let abi_text = result_text(reptirs_dataset_serialize(
        dataset,
        format.as_ptr(),
        ptr::null(),
    ));
    reptirs_dataset_free(dataset);
    let rust_dataset = reptirs::parse_str(input, Format::NTriples).expect("rust parse");
    let rust_text = serialize_str(&rust_dataset, Format::NQuads, &SerializeOptions::default())
        .expect("rust serialize");
    assert_eq!(abi_text, rust_text);
    let from_c_str = cstr("n-quads");
    assert_eq!(
        Format::parse(
            unsafe { CStr::from_ptr(from_c_str.as_ptr()) }
                .to_str()
                .expect("utf8")
        ),
        Some(Format::NQuads)
    );
}

#[test]
fn shacl_and_shex_cross_the_abi() {
    let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:datatype <http://www.w3.org/2001/XMLSchema#string> ] .
"#;
    let good = "@prefix ex: <http://example.org/> .\nex:alice a ex:Person ; ex:name \"Alice\" .\n";
    let bad = "@prefix ex: <http://example.org/> .\nex:bob a ex:Person .\n";
    let turtle = cstr("turtle");

    let report = result_text(reptirs_shacl_validate(
        turtle.as_ptr(),
        shapes.as_ptr(),
        shapes.len(),
        turtle.as_ptr(),
        good.as_ptr(),
        good.len(),
        ptr::null(),
    ));
    let value: serde_json::Value = serde_json::from_str(&report).expect("SHACL report JSON");
    assert_eq!(value["format"], "shacl");
    assert_eq!(value["conforms"], true);

    let report = result_text(reptirs_shacl_validate(
        turtle.as_ptr(),
        shapes.as_ptr(),
        shapes.len(),
        turtle.as_ptr(),
        bad.as_ptr(),
        bad.len(),
        ptr::null(),
    ));
    let value: serde_json::Value = serde_json::from_str(&report).expect("SHACL report JSON");
    assert_eq!(value["conforms"], false);
    assert_eq!(
        value["results"][0]["source_constraint_component"],
        "http://www.w3.org/ns/shacl#MinCountConstraintComponent"
    );
    assert!(value["results"][0]["source_span"].is_null());

    let introspected = result_text(reptirs_shacl_introspect(
        turtle.as_ptr(),
        shapes.as_ptr(),
        shapes.len(),
        ptr::null(),
    ));
    let value: serde_json::Value =
        serde_json::from_str(&introspected).expect("SHACL introspection JSON");
    // The node shape plus its blank-node property shape.
    assert_eq!(value["shape_count"], 2);
    assert_eq!(value["shapes"].as_array().expect("shapes").len(), 2);
    let person = value["shapes"]
        .as_array()
        .expect("shapes")
        .iter()
        .find(|shape| shape["id"]["value"] == "http://example.org/PersonShape")
        .expect("PersonShape");
    assert_eq!(person["targets"][0]["type"], "target_class");
    assert_eq!(person["property_shapes"][0]["min_count"], 1);
    assert_eq!(value["shapes"][0]["property_shapes"][0]["min_count"], 1);

    // sh:import is refused loudly across the ABI.
    let import = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n<http://example.org/S> a sh:NodeShape ; sh:import <http://example.org/x.ttl> .\n";
    let (status, error_json) = result_error(reptirs_shacl_validate(
        turtle.as_ptr(),
        import.as_ptr(),
        import.len(),
        turtle.as_ptr(),
        good.as_ptr(),
        good.len(),
        ptr::null(),
    ));
    assert_eq!(status, REPTIRS_ERROR_UNSUPPORTED);
    let error: serde_json::Value = serde_json::from_str(&error_json).expect("error JSON");
    assert_eq!(error["kind"], "shacl_import_unsupported");

    // Invalid options JSON is an invalid_argument.
    let bogus = cstr("{not json");
    let (status, error_json) = result_error(reptirs_shacl_introspect(
        turtle.as_ptr(),
        shapes.as_ptr(),
        shapes.len(),
        bogus.as_ptr(),
    ));
    assert_eq!(status, REPTIRS_ERROR_INVALID_ARGUMENT);
    assert!(error_json.contains("invalid_argument"));

    // ShEx validation and introspection.
    let schema = "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string }\n";
    let shex_good = "@prefix : <http://example.org/> .\n:alice :name \"Alice\" .\n";
    let shex_bad = "@prefix : <http://example.org/> .\n:bob :name 42 .\n";
    let map_ok = ":alice@:Person";
    let report = result_text(reptirs_shex_validate(
        schema.as_ptr(),
        schema.len(),
        turtle.as_ptr(),
        shex_good.as_ptr(),
        shex_good.len(),
        map_ok.as_ptr(),
        map_ok.len(),
        ptr::null(),
    ));
    let value: serde_json::Value = serde_json::from_str(&report).expect("ShEx report JSON");
    assert_eq!(value["format"], "shex");
    assert_eq!(value["conforms"], true);

    let map_bad = ":bob@:Person";
    let report = result_text(reptirs_shex_validate(
        schema.as_ptr(),
        schema.len(),
        turtle.as_ptr(),
        shex_bad.as_ptr(),
        shex_bad.len(),
        map_bad.as_ptr(),
        map_bad.len(),
        ptr::null(),
    ));
    let value: serde_json::Value = serde_json::from_str(&report).expect("ShEx report JSON");
    assert_eq!(value["conforms"], false);
    assert_eq!(value["results"][0]["status"], "nonconformant");
    assert!(value["results"][0]["source_span"].is_null());

    let introspected = result_text(reptirs_shex_introspect(
        schema.as_ptr(),
        schema.len(),
        ptr::null(),
    ));
    let value: serde_json::Value =
        serde_json::from_str(&introspected).expect("ShEx introspection JSON");
    assert_eq!(value["shape_count"], 1);
    assert_eq!(
        value["shapes"][0]["summary"]["constraints"][0]["predicate"],
        "http://example.org/name"
    );

    // IMPORT refused loudly.
    let import = "IMPORT <http://example.org/other>\n:S { :p . }\n";
    let (status, error_json) = result_error(reptirs_shex_introspect(
        import.as_ptr(),
        import.len(),
        ptr::null(),
    ));
    assert_eq!(status, REPTIRS_ERROR_UNSUPPORTED);
    let error: serde_json::Value = serde_json::from_str(&error_json).expect("error JSON");
    assert_eq!(error["kind"], "shex_import_unsupported");
}
