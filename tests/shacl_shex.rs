//! SHACL and ShEx parsing, validation, introspection and safe-default
//! tests (issue #3).

mod common;

use reptirs::limits::Limits;
use reptirs::shacl::{
    introspect_shacl_shapes, parse_shacl_shapes, shacl_introspect, shacl_validate, ShaclOptions,
    ShaclRecursion,
};
use reptirs::shex::{
    introspect_shex_schema, parse_shex_schema, shex_introspect, shex_validate, ShexOptions,
    ShexSyntax,
};
use reptirs::{ErrorCode, Format};

const SHACL_SHAPES: &str = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix ex: <http://example.org/> .

ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:severity sh:Warning ;
  sh:message "Person shape violated"@en ;
  sh:closed true ;
  sh:ignoredProperties ( rdf:type ) ;
  sh:property [
    sh:path ex:name ;
    sh:minCount 1 ;
    sh:maxCount 1 ;
    sh:datatype xsd:string ;
    sh:pattern "^[A-Z]" ;
    sh:flags "i" ;
  ] ;
  sh:property [
    sh:path ex:age ;
    sh:nodeKind sh:Literal ;
    sh:in ( 1 2 3 ) ;
  ] ;
  sh:property [
    sh:path [ sh:inversePath ex:knows ] ;
  ] .

ex:EmployeeShape a sh:NodeShape ;
  sh:targetNode ex:alice ;
  sh:property [ sh:path ex:worksFor ; sh:minCount 1 ; sh:class ex:Organization ] ;
  sh:node [ sh:property [ sh:path ex:id ; sh:maxCount 1 ] ] .

ex:PathShape a sh:NodeShape ;
  sh:targetClass ex:Thing ;
  sh:property [ sh:path ( ex:p1 ex:p2 ) ; sh:minCount 1 ] ;
  sh:property [ sh:path [ sh:alternativePath ( ex:a ex:b ) ] ; sh:minCount 1 ] ;
  sh:property [ sh:path [ sh:zeroOrMorePath ex:z ] ; sh:minCount 1 ] ;
  sh:property [ sh:path [ sh:oneOrMorePath ex:o ] ; sh:minCount 1 ] ;
  sh:property [ sh:path [ sh:zeroOrOnePath ex:q ] ; sh:minCount 1 ] .
"#;

const SHACL_DATA: &str = r#"
@prefix ex: <http://example.org/> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:alice a ex:Person ;
  ex:name "alice" ;
  ex:age 30 ;
  ex:worksFor ex:acme .
ex:bob a ex:Person ;
  ex:name "Bob" .
ex:acme a ex:Organization .
"#;

#[test]
fn shacl_validation_structured_results() {
    let report = shacl_validate(
        SHACL_SHAPES.as_bytes(),
        Format::Turtle,
        SHACL_DATA.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("shacl validate");
    assert_eq!(report["format"], "shacl");
    assert_eq!(report["conforms"], false);
    let results = report["results"].as_array().expect("results array");
    assert!(!results.is_empty());
    // The pattern violation of alice:name "alice" (i flag makes "alice"
    // match ^[A-Z]i; use the closed/worksFor failure instead if matched).
    let alice_violations: Vec<&serde_json::Value> = results
        .iter()
        .filter(|result| result["focus_node"]["value"] == "http://example.org/alice")
        .collect();
    assert!(!alice_violations.is_empty(), "results: {results:?}");
    let first = alice_violations[0];
    assert!(first["severity"].is_string());
    assert!(first["source_constraint_component"].is_string());
    assert!(first["source_span"].is_null());
    assert!(first["message"].is_array());
    assert!(first["focus_node"]["term_type"] == "named_node");

    // A conforming data graph yields conforms = true and no results.
    let conforming = "@prefix ex: <http://example.org/> .\nex:alice ex:worksFor ex:acme .\nex:acme a ex:Organization .\n";
    let report = shacl_validate(
        SHACL_SHAPES.as_bytes(),
        Format::Turtle,
        conforming.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("conforming validate");
    assert_eq!(report["conforms"], true);
    assert_eq!(report["results"].as_array().expect("results").len(), 0);
}

#[test]
fn shacl_parse_and_validate_phases() {
    let options = ShaclOptions::default();
    let shapes = parse_shacl_shapes(SHACL_SHAPES.as_bytes(), Format::Turtle, &options)
        .expect("parse shapes");
    assert!(shapes.shape_count() >= 5);
    let report = shapes
        .validate(SHACL_DATA.as_bytes(), Format::Turtle, &options)
        .expect("validate with parsed shapes");
    assert!(!report.conforms);
    assert!(!report.results.is_empty());
    assert!(report.counts.values().sum::<usize>() >= report.results.len());

    // Validate a second data graph against the same parsed shapes.
    let report2 = shapes
        .validate(
            b"@prefix ex: <http://example.org/> .\nex:alice ex:worksFor ex:acme .\nex:acme a ex:Organization .\n",
            Format::Turtle,
            &options,
        )
        .expect("second validation");
    assert!(report2.conforms);
}

#[test]
fn shacl_introspection_covers_shapes_targets_paths_and_constraints() {
    let value = shacl_introspect(
        SHACL_SHAPES.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("shacl introspect");
    assert_eq!(value["format"], "shacl");
    assert_eq!(value["version"], "1.2");
    let shapes = value["shapes"].as_array().expect("shapes");
    assert!(shapes.len() >= 5);

    let person = shapes
        .iter()
        .find(|shape| shape["id"]["value"] == "http://example.org/PersonShape")
        .expect("PersonShape");
    assert_eq!(person["shape_kind"], "node_shape");
    assert_eq!(person["severity"], "warning");
    assert_eq!(person["closed"], true);
    assert!(person["ignored_properties"]
        .as_array()
        .expect("ignored")
        .iter()
        .any(|term| term["value"] == "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"));
    assert_eq!(person["messages"][0]["value"], "Person shape violated");
    assert_eq!(person["messages"][0]["language"], "en");
    let targets = person["targets"].as_array().expect("targets");
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0]["type"], "target_class");
    assert_eq!(targets[0]["value"]["value"], "http://example.org/Person");

    let props = person["property_shapes"].as_array().expect("properties");
    assert_eq!(props.len(), 3);
    let name_prop = props
        .iter()
        .find(|prop| prop["path"]["iri"] == "http://example.org/name")
        .expect("name property shape");
    assert_eq!(name_prop["shape_kind"], "property_shape");
    assert_eq!(name_prop["min_count"], 1);
    assert_eq!(name_prop["max_count"], 1);
    assert_eq!(
        name_prop["datatype"],
        "http://www.w3.org/2001/XMLSchema#string"
    );
    assert_eq!(name_prop["pattern"], "^[A-Z]");
    assert_eq!(name_prop["pattern_flags"], "i");
    let age_prop = props
        .iter()
        .find(|prop| prop["path"]["iri"] == "http://example.org/age")
        .expect("age property shape");
    assert_eq!(age_prop["node_kind"], "literal");
    assert_eq!(age_prop["in"].as_array().expect("in").len(), 3);
    let inverse_prop = props
        .iter()
        .find(|prop| prop["path"]["type"] == "inverse")
        .expect("inverse property shape");
    assert_eq!(
        inverse_prop["path"]["path"]["iri"],
        "http://example.org/knows"
    );

    // Nested node shape on EmployeeShape.
    let employee = shapes
        .iter()
        .find(|shape| shape["id"]["value"] == "http://example.org/EmployeeShape")
        .expect("EmployeeShape");
    assert_eq!(employee["node_shape"]["shape_kind"], "node_shape");
    assert_eq!(
        employee["node_shape"]["property_shapes"][0]["path"]["iri"],
        "http://example.org/id"
    );
    let works_for = employee["property_shapes"]
        .as_array()
        .expect("props")
        .iter()
        .find(|prop| prop["path"]["iri"] == "http://example.org/worksFor")
        .expect("worksFor");
    assert_eq!(
        works_for["class"][0]["value"],
        "http://example.org/Organization"
    );

    // All property path operators are represented.
    let path_shape = shapes
        .iter()
        .find(|shape| shape["id"]["value"] == "http://example.org/PathShape")
        .expect("PathShape");
    let path_types: Vec<&str> = path_shape["property_shapes"]
        .as_array()
        .expect("props")
        .iter()
        .map(|prop| prop["path"]["type"].as_str().expect("path type"))
        .collect();
    for expected in [
        "sequence",
        "alternative",
        "zero_or_more",
        "one_or_more",
        "zero_or_one",
    ] {
        assert!(
            path_types.contains(&expected),
            "missing {expected} in {path_types:?}"
        );
    }
    let sequence = path_shape["property_shapes"]
        .as_array()
        .expect("props")
        .iter()
        .find(|prop| prop["path"]["type"] == "sequence")
        .expect("sequence");
    assert_eq!(
        sequence["path"]["items"].as_array().expect("items").len(),
        2
    );

    // The convenience function matches the phase API.
    let parsed = parse_shacl_shapes(
        SHACL_SHAPES.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("parse");
    assert_eq!(value, parsed.introspect().expect("introspect"));
    assert_eq!(
        value,
        introspect_shacl_shapes(
            SHACL_SHAPES.as_bytes(),
            Format::Turtle,
            &ShaclOptions::default()
        )
        .expect("introspect fn")
    );
}

#[test]
fn shacl_safe_defaults_limits_and_unsupported_constructs() {
    // sh:import refused loudly.
    let import = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n<http://example.org/S> a sh:NodeShape ; sh:import <http://example.org/other.ttl> .\n";
    let error = parse_shacl_shapes(import.as_bytes(), Format::Turtle, &ShaclOptions::default())
        .expect_err("sh:import refused");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "shacl_import_unsupported");

    // Named-graph datasets refused loudly.
    let trig = "@prefix ex: <http://example.org/> .\nex:g { ex:s ex:p ex:o . }\n";
    let error = parse_shacl_shapes(trig.as_bytes(), Format::TriG, &ShaclOptions::default())
        .expect_err("named graphs refused");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "named_graphs_not_supported_for_shacl");

    // Disabling SPARQL refuses sh:sparql shapes loudly.
    let sparql = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:S a sh:NodeShape ;
  sh:targetNode ex:a ;
  sh:sparql [ sh:select "SELECT $this WHERE { $this ?p ?o }" ; sh:message "no" ] .
"#;
    let options = ShaclOptions {
        allow_sparql: false,
        ..ShaclOptions::default()
    };
    let error = parse_shacl_shapes(sparql.as_bytes(), Format::Turtle, &options)
        .expect_err("sparql disabled");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "shacl_sparql_disabled");

    // Input size limit.
    let options = ShaclOptions {
        limits: Limits {
            max_input_bytes: 16,
            ..Limits::default()
        },
        ..ShaclOptions::default()
    };
    let error = parse_shacl_shapes(SHACL_SHAPES.as_bytes(), Format::Turtle, &options)
        .expect_err("input limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_input_bytes"));

    // Result cap: validate a data graph with several violations under a
    // max_validation_results of 1.
    let data = "@prefix ex: <http://example.org/> .\nex:a a ex:Person .\nex:b a ex:Person .\nex:c a ex:Person .\n";
    let options = ShaclOptions {
        limits: Limits {
            max_validation_results: 1,
            ..Limits::default()
        },
        ..ShaclOptions::default()
    };
    let result = shacl_validate(
        SHACL_SHAPES.as_bytes(),
        Format::Turtle,
        data.as_bytes(),
        Format::Turtle,
        &options,
    );
    match result {
        Err(error) => {
            assert_eq!(error.code, ErrorCode::LimitExceeded);
            assert_eq!(error.limit.as_deref(), Some("max_validation_results"));
        }
        Ok(report) => {
            // If the engine did not trip its internal cap, our result-count
            // limit must have reported it (never silently truncate).
            panic!("expected max_validation_results limit, got {report}");
        }
    }

    // Shape nesting depth limit.
    let deep = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:S1 a sh:NodeShape ; sh:targetNode ex:a ; sh:node ex:S2 .
ex:S2 a sh:NodeShape ; sh:node ex:S3 .
ex:S3 a sh:NodeShape ; sh:node ex:S4 .
ex:S4 a sh:NodeShape ; sh:property [ sh:path ex:p ; sh:minCount 1 ] .
"#;
    let options = ShaclOptions {
        limits: Limits {
            max_depth: 3,
            ..Limits::default()
        },
        ..ShaclOptions::default()
    };
    let error = parse_shacl_shapes(deep.as_bytes(), Format::Turtle, &options)
        .expect_err("shape depth limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_depth"));

    // Recursion semantics option is accepted.
    let options = ShaclOptions {
        recursion: ShaclRecursion::Gfp,
        ..ShaclOptions::default()
    };
    let _ = parse_shacl_shapes(SHACL_SHAPES.as_bytes(), Format::Turtle, &options).expect("gfp");
}

// ---------------------------------------------------------------------------
// ShEx
// ---------------------------------------------------------------------------

const SHEX_SCHEMA: &str = r#"
prefix : <http://example.org/>
prefix xsd: <http://www.w3.org/2001/XMLSchema#>

:Person {
  :name xsd:string ;
  :age xsd:integer ? ;
  :knows @:Person *
}

:Employee CLOSED EXTRA :worksFor {
  :name xsd:string ;
  :worksFor [ :Organization ] ;
  :code /^[A-Z]{2}[0-9]+$/ ;
  :tag . ;
}

:Strict CLOSED {
  :name xsd:string
}
"#;

const SHEX_DATA: &str = r#"
@prefix : <http://example.org/> .
:alice :name "Alice" ; :age 30 ; :knows :bob .
:bob :name "Bob" .
:carol :name 42 .
"#;

#[test]
fn shex_validation_structured_results() {
    let report = shex_validate(
        SHEX_SCHEMA.as_bytes(),
        SHEX_DATA.as_bytes(),
        Format::Turtle,
        ":alice@:Person, :bob@:Person, :carol@:Person",
        &ShexOptions::default(),
    )
    .expect("shex validate");
    assert_eq!(report["format"], "shex");
    assert_eq!(report["version"], "2.1");
    assert_eq!(report["conforms"], false);
    let results = report["results"].as_array().expect("results");
    assert_eq!(results.len(), 3);
    let carol = results
        .iter()
        .find(|result| result["focus_node"]["value"] == "http://example.org/carol")
        .expect("carol result");
    assert_eq!(carol["status"], "nonconformant");
    assert_eq!(carol["severity"], "violation");
    assert_eq!(carol["shape"], "http://example.org/Person");
    assert!(carol["source_span"].is_null());
    assert!(carol["message"][0]["value"].is_string());
    assert!(carol.get("app_info").is_some());
    let alice = results
        .iter()
        .find(|result| result["focus_node"]["value"] == "http://example.org/alice")
        .expect("alice result");
    assert_eq!(alice["status"], "conformant");
    assert_eq!(alice["severity"], "info");
    assert_eq!(report["counts"]["nonconformant"], 1);

    // A conforming shape map reports conforms = true.
    let report = shex_validate(
        SHEX_SCHEMA.as_bytes(),
        SHEX_DATA.as_bytes(),
        Format::Turtle,
        ":alice@:Person, :bob@:Person",
        &ShexOptions::default(),
    )
    .expect("conforming shex");
    assert_eq!(report["conforms"], true);

    // Excluding conformant results keeps only the failures.
    let options = ShexOptions {
        include_conformant: false,
        ..ShexOptions::default()
    };
    let report = shex_validate(
        SHEX_SCHEMA.as_bytes(),
        SHEX_DATA.as_bytes(),
        Format::Turtle,
        ":alice@:Person, :carol@:Person",
        &options,
    )
    .expect("failures only");
    assert_eq!(report["results"].as_array().expect("results").len(), 1);
}

#[test]
fn shex_parse_and_validate_phases() {
    let options = ShexOptions::default();
    let schema = parse_shex_schema(SHEX_SCHEMA.as_bytes(), &options).expect("parse shex");
    assert_eq!(schema.shape_count(), 3);
    let report = schema
        .validate(
            SHEX_DATA.as_bytes(),
            Format::Turtle,
            ":alice@:Person",
            &options,
        )
        .expect("validate");
    assert!(report.conforms);
    assert_eq!(report.results.len(), 1);

    // CLOSED shape rejects an extra property.
    let report = schema
        .validate(
            b"@prefix : <http://example.org/> .\n:x :name \"X\" ; :extra 1 .\n",
            Format::Turtle,
            ":x@:Strict",
            &options,
        )
        .expect("closed validation");
    assert!(!report.conforms);
    let json = report.to_json_value();
    assert_eq!(json["results"][0]["status"], "nonconformant");
}

#[test]
fn shex_introspection_covers_shapes_constraints_and_facets() {
    let value =
        shex_introspect(SHEX_SCHEMA.as_bytes(), &ShexOptions::default()).expect("shex introspect");
    assert_eq!(value["format"], "shex");
    assert_eq!(value["version"], "2.1");
    assert_eq!(value["shape_count"], 3);
    let shapes = value["shapes"].as_array().expect("shapes");
    assert_eq!(shapes.len(), 3);

    let person = shapes
        .iter()
        .find(|shape| shape["id"] == "http://example.org/Person")
        .expect("Person");
    assert_eq!(person["abstract"], false);
    assert_eq!(person["summary"]["kind"], "shape");
    assert_eq!(person["summary"]["closed"], false);
    let constraints = person["summary"]["constraints"]
        .as_array()
        .expect("constraints");
    assert_eq!(constraints.len(), 3);
    let name = constraints
        .iter()
        .find(|constraint| constraint["predicate"] == "http://example.org/name")
        .expect("name constraint");
    assert_eq!(name["cardinality"]["min"], 1);
    assert_eq!(name["cardinality"]["max"], 1);
    assert_eq!(
        name["value_expr"]["datatype"],
        "http://www.w3.org/2001/XMLSchema#string"
    );
    assert_eq!(name["value_expr"]["node_kind"], "literal");
    let age = constraints
        .iter()
        .find(|constraint| constraint["predicate"] == "http://example.org/age")
        .expect("age constraint");
    assert_eq!(age["cardinality"]["min"], 0);
    assert_eq!(age["cardinality"]["max"], 1);
    let knows = constraints
        .iter()
        .find(|constraint| constraint["predicate"] == "http://example.org/knows")
        .expect("knows constraint");
    assert_eq!(knows["cardinality"]["min"], 0);
    assert!(knows["cardinality"]["max"].is_null());
    assert_eq!(knows["value_expr"]["kind"], "ref");
    assert_eq!(knows["value_expr"]["label"], "http://example.org/Person");
    // ShExJ form is carried alongside the summary.
    assert!(person["shape_expr"]["type"].is_string());

    let employee = shapes
        .iter()
        .find(|shape| shape["id"] == "http://example.org/Employee")
        .expect("Employee");
    assert_eq!(employee["summary"]["closed"], true);
    assert_eq!(
        employee["summary"]["extra"][0],
        "http://example.org/worksFor"
    );
    let constraints = employee["summary"]["constraints"]
        .as_array()
        .expect("constraints");
    let works_for = constraints
        .iter()
        .find(|constraint| constraint["predicate"] == "http://example.org/worksFor")
        .expect("worksFor");
    assert!(works_for["value_expr"]["in"].is_array());
    assert_eq!(
        works_for["value_expr"]["in"][0]["iri"],
        "http://example.org/Organization"
    );
    let code = constraints
        .iter()
        .find(|constraint| constraint["predicate"] == "http://example.org/code")
        .expect("code");
    assert_eq!(code["value_expr"]["pattern"], "^[A-Z]{2}[0-9]+$");
    assert_eq!(code["value_expr"]["flags"], Value::Null);

    // Convenience matches phase API.
    let parsed = parse_shex_schema(SHEX_SCHEMA.as_bytes(), &ShexOptions::default()).expect("parse");
    assert_eq!(value, parsed.introspect().expect("introspect"));
    assert_eq!(
        value,
        introspect_shex_schema(SHEX_SCHEMA.as_bytes(), &ShexOptions::default()).expect("fn")
    );
}

#[test]
fn shex_safe_defaults_limits_and_unsupported_constructs() {
    // IMPORT refused loudly.
    let imported = "IMPORT <http://example.org/other.shex>\n:S { :p . }\n";
    let error = parse_shex_schema(imported.as_bytes(), &ShexOptions::default())
        .expect_err("IMPORT refused");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "shex_import_unsupported");

    // EXTERNAL shape refused loudly.
    let external = "prefix : <http://example.org/>\n:S { :p @<http://example.org/Sext> }\n<http://example.org/Sext> EXTERNAL\n";
    let error = parse_shex_schema(external.as_bytes(), &ShexOptions::default())
        .expect_err("EXTERNAL refused");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "shex_external_shape_unsupported");

    // Syntax error carries a line/column span.
    let bad = "prefix : <http://example.org/>\n:S { :p }\n";
    let error =
        parse_shex_schema(bad.as_bytes(), &ShexOptions::default()).expect_err("syntax error");
    assert_eq!(error.code, ErrorCode::Parse);
    let span = error.span.expect("shex parse span");
    assert_eq!(span.start.line, 2);

    // Empty shape map is refused.
    let schema = parse_shex_schema(SHEX_SCHEMA.as_bytes(), &ShexOptions::default()).expect("parse");
    let error = schema
        .validate(
            SHEX_DATA.as_bytes(),
            Format::Turtle,
            "   ",
            &ShexOptions::default(),
        )
        .expect_err("empty shape map");
    assert_eq!(error.code, ErrorCode::InvalidArgument);

    // Named graph data refused loudly.
    let trig = "@prefix : <http://example.org/> .\n:g { :a :p 1 . }\n";
    let error = schema
        .validate(
            trig.as_bytes(),
            Format::TriG,
            ":a@:Person",
            &ShexOptions::default(),
        )
        .expect_err("named graphs refused");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(error.kind, "named_graphs_not_supported_for_shex");

    // Input size limit.
    let options = ShexOptions {
        limits: Limits {
            max_input_bytes: 8,
            ..Limits::default()
        },
        ..ShexOptions::default()
    };
    let error = parse_shex_schema(SHEX_SCHEMA.as_bytes(), &options).expect_err("input limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_input_bytes"));

    // AST depth limit.
    let nested = "prefix : <http://example.org/>\n:S { :a { :b { :c { :d . } } } }\n";
    let options = ShexOptions {
        limits: Limits {
            max_depth: 3,
            ..Limits::default()
        },
        ..ShexOptions::default()
    };
    let error = parse_shex_schema(nested.as_bytes(), &options).expect_err("depth limit");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_depth"));

    // Result cap.
    let data = "@prefix : <http://example.org/> .\n:a :name 1 .\n:b :name 2 .\n:c :name 3 .\n";
    let options = ShexOptions {
        limits: Limits {
            max_validation_results: 1,
            ..Limits::default()
        },
        ..ShexOptions::default()
    };
    let error = shex_validate(
        SHEX_SCHEMA.as_bytes(),
        data.as_bytes(),
        Format::Turtle,
        ":a@:Person, :b@:Person, :c@:Person",
        &options,
    )
    .expect_err("result cap");
    assert_eq!(error.code, ErrorCode::LimitExceeded);
    assert_eq!(error.limit.as_deref(), Some("max_validation_results"));

    // ShExJ input parses and validates.
    let shexj = r#"{
      "type": "Schema",
      "@context": "http://www.w3.org/ns/shex.jsonld",
      "shapes": [
        {
          "type": "ShapeDecl",
          "id": "http://example.org/P",
          "shapeExpr": {
            "type": "Shape",
            "expression": {
              "type": "TripleConstraint",
              "predicate": "http://example.org/name",
              "valueExpr": {
                "type": "NodeConstraint",
                "datatype": "http://www.w3.org/2001/XMLSchema#string"
              }
            }
          }
        }
      ]
    }"#;
    let options = ShexOptions {
        syntax: ShexSyntax::Shexj,
        ..ShexOptions::default()
    };
    let value = shex_validate(
        shexj.as_bytes(),
        b"@prefix : <http://example.org/> .\n:x :name \"X\" .\n",
        Format::Turtle,
        "<http://example.org/x>@<http://example.org/P>",
        &options,
    )
    .expect("shexj validate");
    assert_eq!(value["conforms"], true);
}

use serde_json::Value;

#[test]
fn shacl_sparql_runs_in_memory_and_service_is_refused() {
    let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:NoBob a sh:NodeShape ;
  sh:targetNode ex:bob ;
  sh:sparql [
    sh:select "SELECT $this WHERE { $this <http://example.org/name> ?name . FILTER(?name = \"Bob\") }" ;
    sh:message "Bob is forbidden"
  ] .
"#;
    let bob = "@prefix ex: <http://example.org/> .\nex:bob ex:name \"Bob\" .\n";
    let alice = "@prefix ex: <http://example.org/> .\nex:alice ex:name \"Alice\" .\n";
    let report = shacl_validate(
        shapes.as_bytes(),
        Format::Turtle,
        bob.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("shacl sparql validation");
    assert_eq!(report["conforms"], false);
    assert!(!report["results"].as_array().expect("results").is_empty());

    let report = shacl_validate(
        shapes.as_bytes(),
        Format::Turtle,
        alice.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect("shacl sparql validation");
    assert_eq!(report["conforms"], true);

    // A remote SERVICE clause is refused loudly (no network access).
    let service_shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:Remote a sh:NodeShape ;
  sh:targetNode ex:bob ;
  sh:sparql [
    sh:select "SELECT $this WHERE { SERVICE <http://example.org/sparql> { $this ?p ?o } }"
  ] .
"#;
    let error = shacl_validate(
        service_shapes.as_bytes(),
        Format::Turtle,
        bob.as_bytes(),
        Format::Turtle,
        &ShaclOptions::default(),
    )
    .expect_err("SERVICE must be refused");
    assert!(
        error.code == ErrorCode::Unsupported || error.code == ErrorCode::Validation,
        "unexpected error: {error}"
    );
}
