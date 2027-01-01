//! ShExTest validation conformance (vendored subset under
//! `tests/fixtures/shex`, provenance in `tests/fixtures/PROVENANCE.md`).
//!
//! The runner consumes the ShExTest `validation/manifest.jsonld`
//! `sht:ValidationTest` / `sht:ValidationFailure` entries: each entry's
//! ShExC schema and Turtle data graph are validated at the focus node
//! against the named shape (`<focus>@<shape>`), and the report's
//! conformance must match the entry type.
//!
//! Skipped entries (documented, reported in the output):
//! * semantic-action tests (`extensionResults` non-empty or the
//!   SemanticAction trait — semantic actions are parsed but not executed);
//! * `IMPORT` and `EXTERNAL` tests (refused loudly by the engine's safe
//!   defaults: no remote fetch);
//! * tests without a single (shape, focus) pair (shape-map file / literal
//!   focus-object forms);
//! * non-approved (`mf:proposed`) entries;
//! * data graphs whose Turtle language tags are syntactically valid but not
//!   well-formed BCP47 (`@fr-be-fbcl`, `@en-fr-jura`), which upstream `oxttl`
//!   rejects (RDF 1.1 Concepts well-formedness validation).
//!
//! Set `REPTIRS_SHEX_TEST_DIR` to a `shexSpec/shexTest` checkout to run
//! the full upstream suite instead of the vendored subset.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reptirs::format::Format;
use reptirs::shex::{shex_validate, ShexOptions};
use serde_json::Value;

fn shex_root() -> PathBuf {
    match std::env::var("REPTIRS_SHEX_TEST_DIR") {
        Ok(path) => PathBuf::from(path),
        Err(_) => common::fixture("shex"),
    }
}

fn entry_traits(entry: &Value) -> Vec<String> {
    entry["trait"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn skip_reason(entry: &Value) -> Option<&'static str> {
    if entry["status"].as_str() != Some("mf:Approved") {
        return Some("non-approved entry (mf:proposed)");
    }
    let traits = entry_traits(entry);
    if !entry["extensionResults"]
        .as_array()
        .map(|items| items.is_empty())
        .unwrap_or(true)
        || traits.iter().any(|trait_name| {
            matches!(
                trait_name.as_str(),
                "SemanticAction" | "ExternalSemanticAction" | "OrderedSemanticActions"
            )
        })
    {
        return Some("semantic actions are not executed");
    }
    if traits.iter().any(|trait_name| trait_name == "Import") {
        return Some("IMPORT refused by the safe no-network default");
    }
    if traits
        .iter()
        .any(|trait_name| trait_name == "ExternalShape" || trait_name == "ShapeMap")
    {
        return Some("EXTERNAL shapes / shape-map files unsupported");
    }
    let action = &entry["action"];
    if action["map"].is_string() || action["semActs"].is_string() {
        return Some("shape-map file / external semantic actions unsupported");
    }
    let Some(shape) = action["shape"].as_str() else {
        return Some("entry has no single shape label");
    };
    if !action["focus"].is_string() {
        return Some("entry has a structured focus node (literal object)");
    }
    if !shape.contains(':') && shape != "START" {
        return Some("non-IRI shape label");
    }
    None
}

fn shapemap_for(focus: &str, shape: &str) -> String {
    let focus_selector =
        if focus.starts_with("_:") || focus.starts_with('<') || focus.starts_with('"') {
            focus.to_string()
        } else {
            format!("<{focus}>")
        };
    let shape_selector = if shape == "START" {
        "@START".to_string()
    } else if shape.starts_with('<') || shape.starts_with("_:") {
        shape.to_string()
    } else {
        format!("<{shape}>")
    };
    format!("{focus_selector}@{shape_selector}")
}

#[test]
fn shex_validation_conformance() {
    let root = shex_root();
    let manifest_path = root.join("validation").join("manifest.jsonld");
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", manifest_path.display())),
    )
    .expect("shex validation manifest is JSON");
    let entries = manifest["@graph"][0]["entries"]
        .as_array()
        .expect("manifest entries");
    assert!(
        entries.len() > 20,
        "expected ShExTest entries, found {}",
        entries.len()
    );

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut skip_reasons: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();

    for entry in entries {
        let entry_type = entry["@type"].as_str().unwrap_or("");
        if entry_type != "sht:ValidationTest" && entry_type != "sht:ValidationFailure" {
            continue;
        }
        total += 1;
        let name = entry["name"].as_str().unwrap_or("?");
        if let Ok(filter) = std::env::var("REPTIRS_SHEX_TEST_FILTER") {
            if !filter.is_empty() && !name.contains(&filter) {
                continue;
            }
        }
        if let Some(reason) = skip_reason(entry) {
            skipped += 1;
            *skip_reasons.entry(reason).or_insert(0) += 1;
            continue;
        }
        let action = &entry["action"];
        let schema_rel = action["schema"].as_str().expect("schema path");
        let data_rel = action["data"].as_str().expect("data path");
        let focus = action["focus"].as_str().expect("focus string");
        let shape = action["shape"].as_str().expect("shape string");
        let schema_path: PathBuf = root.join("validation").join(schema_rel);
        let data_path: PathBuf = root.join("validation").join(data_rel);
        let schema_bytes = match std::fs::read(&schema_path) {
            Ok(bytes) => bytes,
            Err(error) => {
                skipped += 1;
                *skip_reasons.entry("missing fixture file").or_insert(0) += 1;
                let _ = error;
                continue;
            }
        };
        let data_bytes = match std::fs::read(&data_path) {
            Ok(bytes) => bytes,
            Err(_) => {
                skipped += 1;
                *skip_reasons.entry("missing fixture file").or_insert(0) += 1;
                continue;
            }
        };
        let shapemap = shapemap_for(focus, shape);
        if std::env::var_os("REPTIRS_SHEX_TRACE").is_some() {
            eprintln!("TRACE {name} {shapemap}");
        }
        let options = ShexOptions {
            base_iri: Some("http://a.example/".to_string()),
            max_steps: std::env::var("REPTIRS_SHEX_MAX_STEPS")
                .ok()
                .and_then(|value| value.parse().ok()),
            ..ShexOptions::default()
        };
        let expected = entry_type == "sht:ValidationTest";
        match shex_validate(
            &schema_bytes,
            &data_bytes,
            Format::Turtle,
            &shapemap,
            &options,
        ) {
            Ok(report) => {
                let conforms = report["conforms"].as_bool().unwrap_or(false);
                if conforms == expected {
                    // Also verify the result entry for the focus/shape pair
                    // carries the matching status.
                    let expected_status = if expected {
                        "conformant"
                    } else {
                        "nonconformant"
                    };
                    let results = report["results"].as_array().cloned().unwrap_or_default();
                    let status_ok = results.iter().any(|result| {
                        result["shape"].as_str() == Some(shape)
                            && result["status"].as_str() == Some(expected_status)
                    });
                    if status_ok {
                        passed += 1;
                    } else {
                        failures.push(format!(
                            "{name}: conforms={conforms} but no {expected_status} result for {shape}: {}",
                            report["results"]
                        ));
                    }
                } else {
                    failures.push(format!(
                        "{name}: expected conforms={expected}, got {conforms} (map {shapemap})"
                    ));
                }
            }
            Err(error) => {
                if error.code == reptirs::ErrorCode::Unsupported {
                    skipped += 1;
                    *skip_reasons
                        .entry("unsupported construct refused by design")
                        .or_insert(0) += 1;
                } else if error.code == reptirs::ErrorCode::Parse
                    && error.message.contains("subtag fails to parse")
                {
                    // The ShExTest data graphs use syntactically valid Turtle
                    // language tags that are not well-formed BCP47 (for
                    // example `@fr-be-fbcl`, `@en-fr-jura`). Upstream oxttl
                    // validates BCP47 well-formedness and rejects them.
                    skipped += 1;
                    *skip_reasons
                        .entry("non-well-formed BCP47 language tag in data (upstream oxttl strictness)")
                        .or_insert(0) += 1;
                } else {
                    failures.push(format!("{name}: error: {error}"));
                }
            }
        }
    }

    eprintln!(
        "ShExTest validation conformance: {passed}/{total} passed, {skipped} skipped ({:?})",
        skip_reasons
    );
    assert!(
        failures.is_empty(),
        "{} of {total} ShExTest validation tests failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[allow(dead_code)]
fn _path_marker(_path: &Path) {}
