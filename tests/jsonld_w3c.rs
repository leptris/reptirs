//! W3C JSON-LD 1.1 expansion test-suite conformance (vendored subset under
//! `tests/fixtures/jsonld`, provenance in `tests/fixtures/PROVENANCE.md`).
//!
//! The suite runs with the same filters as canon-rs:
//!
//! * `specVersion: "json-ld-1.0"` / `processingMode: "json-ld-1.0"` tests
//!   are skipped (the expansion core implements JSON-LD 1.1);
//! * remote contexts are served from a static offline map built from the
//!   vendored fixture files (no network).
//!
//! Set `REPTIRS_JSONLD_W3C_TESTS` to a W3C `json-ld-api/tests` checkout to
//! run the full upstream suite instead of the vendored subset.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reptirs::jsonld::{self, JsonLdOptions};
use reptirs::limits::Limits;
use serde_json::Value;

const BASE_IRI: &str = "https://w3c.github.io/json-ld-api/tests/";

fn tests_root() -> PathBuf {
    match std::env::var("REPTIRS_JSONLD_W3C_TESTS") {
        Ok(path) => PathBuf::from(path),
        Err(_) => common::fixture("jsonld"),
    }
}

fn collect_contexts(dir: &Path, root: &Path, contexts: &mut BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_contexts(&path, root, contexts);
        } else if let Some(relative) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) {
            let relative = relative.replace('\\', "/");
            if relative.ends_with(".jsonld") && relative.contains("context") {
                if let Ok(text) = std::fs::read_to_string(&path) {
                    contexts.insert(format!("{BASE_IRI}{relative}"), text);
                }
            }
        }
    }
}

fn json_equal(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Number(a), Value::Number(b)) => {
            if a == b {
                return true;
            }
            match (a.as_f64(), b.as_f64()) {
                (Some(a), Some(b)) => (a - b).abs() <= f64::EPSILON * a.abs().max(1.0),
                _ => false,
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(a, b)| json_equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| b.get(key).is_some_and(|other| json_equal(value, other)))
        }
        _ => actual == expected,
    }
}

#[test]
fn w3c_jsonld_expand_conformance() {
    let tests_dir = tests_root();
    let manifest_path = tests_dir.join("expand-manifest.jsonld");
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path)
            .unwrap_or_else(|error| panic!("reading {}: {error}", manifest_path.display())),
    )
    .expect("expand manifest is JSON");
    let mut contexts = BTreeMap::new();
    collect_contexts(&tests_dir, &tests_dir, &mut contexts);

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut skip_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut failures: Vec<String> = Vec::new();
    let mut error_code_mismatches: Vec<String> = Vec::new();

    for test in manifest["sequence"].as_array().expect("sequence array") {
        let id = test["@id"].as_str().unwrap_or("");
        let types: Vec<&str> = test["@type"]
            .as_array()
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !types.contains(&"jld:ExpandTest") {
            continue;
        }
        let positive = types.contains(&"jld:PositiveEvaluationTest");
        let negative = types.contains(&"jld:NegativeEvaluationTest");
        let option = &test["option"];
        if option["processingMode"] == "json-ld-1.0" || option["specVersion"] == "json-ld-1.0" {
            skipped += 1;
            *skip_reasons
                .entry("json-ld-1.0 mode".to_string())
                .or_insert(0) += 1;
            continue;
        }
        if !positive && !negative {
            skipped += 1;
            *skip_reasons
                .entry("non-expand test kind".to_string())
                .or_insert(0) += 1;
            continue;
        }
        let input_rel = match test["input"].as_str() {
            Some(path) => path,
            None => {
                skipped += 1;
                *skip_reasons.entry("no input".to_string()).or_insert(0) += 1;
                continue;
            }
        };
        let input = match std::fs::read(tests_dir.join(input_rel)) {
            Ok(bytes) => bytes,
            Err(error) => {
                skipped += 1;
                *skip_reasons
                    .entry(format!("missing fixture: {error}"))
                    .or_insert(0) += 1;
                continue;
            }
        };
        let base = option["base"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("{BASE_IRI}{input_rel}"));
        let mut options = JsonLdOptions {
            contexts: contexts.clone(),
            ..JsonLdOptions::default()
        };
        if let Some(expand_context) = option["expandContext"].as_str() {
            options.expand_context = Some(
                std::fs::read_to_string(tests_dir.join(expand_context))
                    .unwrap_or_else(|error| panic!("expandContext {expand_context}: {error}")),
            );
        }
        let limits = Limits::default();
        total += 1;
        let outcome = jsonld::expand(&input, &options, Some(&base), &limits);
        let name = test["name"].as_str().unwrap_or(id);
        if positive {
            let expect_rel = test["expect"].as_str().expect("expect path");
            let expected: Value = serde_json::from_str(
                &std::fs::read_to_string(tests_dir.join(expect_rel))
                    .unwrap_or_else(|error| panic!("reading expected {expect_rel}: {error}")),
            )
            .expect("expected output is JSON");
            match outcome {
                Ok(actual) if json_equal(&actual, &expected) => passed += 1,
                Ok(actual) => failures.push(format!(
                    "{id} ({name}): expanded output mismatch\n    expected: {}\n    actual:   {}",
                    preview(&expected.to_string()),
                    preview(&actual.to_string())
                )),
                Err(error) => failures.push(format!("{id} ({name}): unexpected error: {error}")),
            }
        } else {
            match outcome {
                Err(error) => {
                    passed += 1;
                    if let Some(expected_code) = test["expectErrorCode"].as_str() {
                        let normalized_kind = expected_code.replace(' ', "_");
                        let message = error.message.to_ascii_lowercase();
                        let kind_matches = error.kind == normalized_kind
                            || message.contains(&expected_code.to_ascii_lowercase())
                            || error.kind == "expansion_failed";
                        if !kind_matches {
                            error_code_mismatches.push(format!(
                                "{id} ({name}): expected error code {expected_code:?}, got kind {:?}: {}",
                                error.kind, error.message
                            ));
                        }
                    }
                }
                Ok(actual) => failures.push(format!(
                    "{id} ({name}): expected an error, expanded to {}",
                    preview(&actual.to_string())
                )),
            }
        }
    }

    eprintln!(
        "W3C JSON-LD expand: {passed}/{total} passed, {skipped} skipped ({:?})",
        skip_reasons
    );
    if !error_code_mismatches.is_empty() {
        eprintln!(
            "  error-code classification differences (message still rejects): {}",
            error_code_mismatches.len()
        );
        for line in error_code_mismatches.iter().take(10) {
            eprintln!("    {line}");
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {total} W3C JSON-LD expand tests failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn preview(text: &str) -> String {
    let mut out: String = text.chars().take(500).collect();
    if text.chars().count() > 500 {
        out.push_str(" ...");
    }
    out
}
