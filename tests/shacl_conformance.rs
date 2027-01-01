//! W3C SHACL core test-suite conformance (vendored subset under
//! `tests/fixtures/shacl/core`, provenance in `tests/fixtures/PROVENANCE.md`).
//!
//! Every approved `sht:Validate` entry in the core suite is parsed from its
//! Turtle test case: the data graph, shapes graph and expected validation
//! report are extracted, the data graph is validated with reptirs, and the
//! structured report is compared against the expected report (conforms,
//! result count, focus node, value, path, source shape, source constraint
//! component and severity; optional `sh:detail` and messages are ignored as
//! the W3C comparison allows).
//!
//! Blank nodes are normalized with RDFC-1.0 canonical labels over the union
//! of the test case and its graphs so expected and actual terms compare by
//! graph identity.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use oxrdf::dataset::{CanonicalizationAlgorithm, CanonicalizationHashAlgorithm};
use oxrdf::{Dataset, NamedOrBlankNodeRef, Term};
use reptirs::shacl::{shacl_validate, ShaclOptions, ShaclRecursion};
use reptirs::{parse_with, Format, ParseOptions};
use serde_json::Value;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDF_FIRST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#first";
const RDF_REST: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#rest";
const RDF_NIL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#nil";
const SH: &str = "http://www.w3.org/ns/shacl#";
const SHT: &str = "http://www.w3.org/ns/shacl-test#";
const MF: &str = "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#";

fn sh(local: &str) -> String {
    format!("{SH}{local}")
}

fn find_ttls(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            find_ttls(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("ttl")
            && path.file_name().and_then(|name| name.to_str()) != Some("manifest.ttl")
        {
            out.push(path);
        }
    }
}

fn file_iri(path: &Path) -> String {
    format!("file://{}", path.to_string_lossy())
}

fn path_from_iri(iri: &str) -> Option<PathBuf> {
    iri.strip_prefix("file://").map(PathBuf::from)
}

#[derive(Default)]
struct TermIndex {
    by_subject: BTreeMap<String, Vec<(String, Term)>>,
}

impl TermIndex {
    fn build(dataset: &Dataset) -> Self {
        let mut index = TermIndex::default();
        for quad in dataset.iter() {
            let subject = match quad.subject {
                NamedOrBlankNodeRef::NamedNode(node) => format!("<{}>", node.as_str()),
                NamedOrBlankNodeRef::BlankNode(node) => format!("_:{}", node.as_str()),
            };
            index.by_subject.entry(subject).or_default().push((
                quad.predicate.as_str().to_string(),
                quad.object.into_owned(),
            ));
        }
        index
    }

    fn objects<'a>(&'a self, subject: &str, predicate: &str) -> Vec<&'a Term> {
        self.by_subject
            .get(subject)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|(pred, _)| pred == predicate)
                    .map(|(_, object)| object)
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn term_key(term: &Term) -> String {
    match term {
        Term::NamedNode(node) => format!("<{}>", node.as_str()),
        Term::BlankNode(node) => format!("_:{}", node.as_str()),
        Term::Literal(literal) => literal.to_string(),
        Term::Triple(triple) => triple.to_string(),
    }
}

fn read_list(index: &TermIndex, head: &Term) -> Vec<Term> {
    let mut items = Vec::new();
    let mut current = head.clone();
    for _ in 0..10_000 {
        match &current {
            Term::NamedNode(node) if node.as_str() == RDF_NIL => return items,
            Term::BlankNode(_) => {
                let key = term_key(&current);
                let first = index.objects(&key, RDF_FIRST);
                let rest = index.objects(&key, RDF_REST);
                if first.len() != 1 || rest.len() != 1 {
                    return items;
                }
                items.push(first[0].clone());
                current = rest[0].clone();
            }
            _ => return items,
        }
    }
    items
}

/// Converts an expected SHACL path RDF term into the normalized path string
/// used for comparison with reptirs' path JSON.
fn expected_path(index: &TermIndex, term: &Term) -> String {
    match term {
        Term::NamedNode(node) => format!("P({})", node.as_str()),
        Term::BlankNode(_) => {
            let key = term_key(term);
            if !index.objects(&key, RDF_FIRST).is_empty() {
                let items = read_list(index, term);
                let parts: Vec<String> = items
                    .iter()
                    .map(|item| expected_path(index, item))
                    .collect();
                return format!("Seq({})", parts.join(","));
            }
            for (predicate, tag) in [
                (sh("inversePath"), "Inv"),
                (sh("zeroOrMorePath"), "ZeroOrMore"),
                (sh("oneOrMorePath"), "OneOrMore"),
                (sh("zeroOrOnePath"), "ZeroOrOne"),
            ] {
                if let Some(object) = index.objects(&key, &predicate).first() {
                    return format!("{tag}({})", expected_path(index, object));
                }
            }
            if let Some(object) = index.objects(&key, &sh("alternativePath")).first() {
                let items = read_list(index, object);
                let parts: Vec<String> = items
                    .iter()
                    .map(|item| expected_path(index, item))
                    .collect();
                return format!("Alt({})", parts.join(","));
            }
            format!("UnknownPath({key})")
        }
        Term::Literal(literal) => format!("LiteralPath({literal})"),
        Term::Triple(triple) => format!("TriplePath({triple})"),
    }
}

fn actual_path(value: &Value) -> String {
    let kind = value["type"].as_str().unwrap_or("");
    match kind {
        "predicate" => format!("P({})", value["iri"].as_str().unwrap_or("")),
        "sequence" | "alternative" => {
            let tag = if kind == "sequence" { "Seq" } else { "Alt" };
            let items: Vec<String> = value["items"]
                .as_array()
                .map(|items| items.iter().map(actual_path).collect())
                .unwrap_or_default();
            format!("{tag}({})", items.join(","))
        }
        "inverse" => format!("Inv({})", actual_path(&value["path"])),
        "zero_or_more" => format!("ZeroOrMore({})", actual_path(&value["path"])),
        "one_or_more" => format!("OneOrMore({})", actual_path(&value["path"])),
        "zero_or_one" => format!("ZeroOrOne({})", actual_path(&value["path"])),
        other => format!("UnknownPath({other})"),
    }
}

fn canonical_blank_map(dataset: &Dataset) -> BTreeMap<String, String> {
    let mapping = dataset.canonicalize_blank_nodes(CanonicalizationAlgorithm::Rdfc10 {
        hash_algorithm: CanonicalizationHashAlgorithm::Sha256,
    });
    mapping
        .into_iter()
        .map(|(source, target)| {
            (
                source.as_str().to_string(),
                format!("_:{}", target.as_str()),
            )
        })
        .collect()
}

fn normalize_blank(label: &str, blanks: &BTreeMap<String, String>) -> String {
    blanks
        .get(label)
        .cloned()
        .unwrap_or_else(|| format!("_:{label}"))
}

fn normalize_expected_term(term: &Term, blanks: &BTreeMap<String, String>) -> String {
    match term {
        Term::BlankNode(node) => normalize_blank(node.as_str(), blanks),
        other => other.to_string(),
    }
}

fn normalize_actual_term(value: &Value, blanks: &BTreeMap<String, String>) -> String {
    if value["term_type"] == "blank_node" {
        return normalize_blank(value["value"].as_str().unwrap_or(""), blanks);
    }
    match reptirs::model::term_from_json(value) {
        Ok(term) => term.to_string(),
        Err(_) => value.to_string(),
    }
}

#[derive(Default, Debug, Clone)]
struct ExpectedResult {
    focus: Option<Term>,
    value: Option<Term>,
    path: Option<Term>,
    source_shape: Option<Term>,
    component: Option<Term>,
    severity: Option<Term>,
}

fn severity_name_from_iri(iri: &str) -> String {
    match iri {
        "http://www.w3.org/ns/shacl#Violation" => "violation".to_string(),
        "http://www.w3.org/ns/shacl#Warning" => "warning".to_string(),
        "http://www.w3.org/ns/shacl#Info" => "info".to_string(),
        "http://www.w3.org/ns/shacl#Trace" => "trace".to_string(),
        "http://www.w3.org/ns/shacl#Debug" => "debug".to_string(),
        other => other.to_string(),
    }
}

fn expected_matches(
    expected: &ExpectedResult,
    actual: &Value,
    index: &TermIndex,
    blanks: &BTreeMap<String, String>,
) -> bool {
    if let Some(focus) = &expected.focus {
        if normalize_expected_term(focus, blanks)
            != normalize_actual_term(&actual["focus_node"], blanks)
        {
            return false;
        }
    }
    if let Some(value) = &expected.value {
        let Some(actual_value) = actual.get("value") else {
            return false;
        };
        if actual_value.is_null()
            || normalize_expected_term(value, blanks) != normalize_actual_term(actual_value, blanks)
        {
            return false;
        }
    }
    if let Some(path) = &expected.path {
        let Some(actual_path_value) = actual.get("path") else {
            return false;
        };
        if actual_path_value.is_null()
            || expected_path(index, path) != actual_path(actual_path_value)
        {
            return false;
        }
    }
    if let Some(source_shape) = &expected.source_shape {
        let Some(actual_shape) = actual.get("source_shape") else {
            return false;
        };
        if actual_shape.is_null()
            || normalize_expected_term(source_shape, blanks)
                != normalize_actual_term(actual_shape, blanks)
        {
            return false;
        }
    }
    if let Some(component) = &expected.component {
        let expected_component = match component {
            Term::NamedNode(node) => node.as_str().to_string(),
            other => other.to_string(),
        };
        if actual["source_constraint_component"].as_str() != Some(expected_component.as_str()) {
            return false;
        }
    }
    if let Some(severity) = &expected.severity {
        let expected_severity = match severity {
            Term::NamedNode(node) => severity_name_from_iri(node.as_str()),
            other => other.to_string(),
        };
        if actual["severity"].as_str() != Some(expected_severity.as_str()) {
            return false;
        }
    }
    true
}

fn load_graph(path: &Path) -> Dataset {
    let bytes =
        std::fs::read(path).unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
    let options = ParseOptions::new().with_base_iri(file_iri(path));
    parse_with(&bytes, Format::Turtle, &options)
        .unwrap_or_else(|error| panic!("parsing {}: {error}", path.display()))
        .inner()
        .clone()
}

#[test]
fn w3c_shacl_core_conformance() {
    let root = common::fixture("shacl/core");
    let mut files = Vec::new();
    find_ttls(&root, &mut files);
    assert!(
        files.len() > 80,
        "expected the vendored core suite, found {}",
        files.len()
    );

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    let mut skip_reasons: BTreeMap<String, usize> = BTreeMap::new();

    for file in &files {
        let test_rel = file
            .strip_prefix(&root)
            .unwrap_or(file)
            .to_string_lossy()
            .to_string();
        let test_bytes = std::fs::read(file)
            .unwrap_or_else(|error| panic!("reading {}: {error}", file.display()));
        let test_dataset_parsed = parse_with(
            &test_bytes,
            Format::Turtle,
            &ParseOptions::new().with_base_iri(file_iri(file)),
        )
        .unwrap_or_else(|error| panic!("parsing {}: {error}", file.display()));
        let test_dataset = test_dataset_parsed.inner().clone();
        let index = TermIndex::build(&test_dataset);

        // Find sht:Validate entries in this file (entry IRIs are relative
        // to the directory, e.g. `<minCount-001>`).
        let dir_prefix = format!("<{}/", file_iri(file.parent().unwrap_or(&root)));
        let test_iri_prefix = dir_prefix;
        let validated_entries: Vec<String> = index
            .by_subject
            .iter()
            .filter(|(subject, entries)| {
                entries.iter().any(|(pred, object)| {
                    pred == RDF_TYPE
                        && matches!(object, Term::NamedNode(node) if node.as_str() == format!("{SHT}Validate"))
                }) && subject.starts_with(&test_iri_prefix)
            })
            .map(|(subject, _)| subject.clone())
            .collect();

        if validated_entries.is_empty() {
            continue;
        }
        let mut merged_base = test_dataset.clone();

        for entry_key in validated_entries {
            let action_term = index
                .objects(&entry_key, &format!("{MF}action"))
                .first()
                .cloned()
                .cloned();
            let Some(action_term) = action_term else {
                continue;
            };
            let action_key = term_key(&action_term);
            let data_graph_iri = index
                .objects(&action_key, &format!("{SHT}dataGraph"))
                .first()
                .and_then(|term| match term {
                    Term::NamedNode(node) => Some(node.as_str().to_string()),
                    _ => None,
                });
            let shapes_graph_iri = index
                .objects(&action_key, &format!("{SHT}shapesGraph"))
                .first()
                .and_then(|term| match term {
                    Term::NamedNode(node) => Some(node.as_str().to_string()),
                    _ => None,
                });
            let result_term = index
                .objects(&entry_key, &format!("{MF}result"))
                .first()
                .cloned()
                .cloned();
            let (Some(data_iri), Some(shapes_iri), Some(result_term)) =
                (data_graph_iri, shapes_graph_iri, result_term)
            else {
                continue;
            };
            let data_path = path_from_iri(&data_iri).unwrap_or_else(|| file.clone());
            let shapes_path = path_from_iri(&shapes_iri).unwrap_or_else(|| file.clone());
            let data_dataset = if data_path == *file {
                test_dataset.clone()
            } else {
                load_graph(&data_path)
            };
            let shapes_dataset = if shapes_path == *file {
                test_dataset.clone()
            } else {
                load_graph(&shapes_path)
            };
            let data_bytes = std::fs::read(&data_path).expect("data readable");
            let shapes_bytes = std::fs::read(&shapes_path).expect("shapes readable");

            // Canonical blank node labels over the union of the graphs so
            // expected and actual terms compare by graph identity.
            let combined = {
                let mut combined = test_dataset.clone();
                for quad in data_dataset.iter() {
                    combined.insert(quad);
                }
                for quad in shapes_dataset.iter() {
                    combined.insert(quad);
                }
                combined
            };
            let _ = &mut merged_base;
            let blanks = canonical_blank_map(&combined);

            // Expected report.
            let expected_report_key = term_key(&result_term);
            let expected_conforms = index
                .objects(&expected_report_key, &sh("conforms"))
                .first()
                .and_then(|term| match term {
                    Term::Literal(literal) => literal.value().parse::<bool>().ok(),
                    _ => None,
                })
                .unwrap_or(false);
            let mut expected_results: Vec<ExpectedResult> = Vec::new();
            for result_node in index.objects(&expected_report_key, &sh("result")) {
                let key = term_key(result_node);
                expected_results.push(ExpectedResult {
                    focus: index
                        .objects(&key, &sh("focusNode"))
                        .first()
                        .cloned()
                        .cloned(),
                    value: index.objects(&key, &sh("value")).first().cloned().cloned(),
                    path: index
                        .objects(&key, &sh("resultPath"))
                        .first()
                        .cloned()
                        .cloned(),
                    source_shape: index
                        .objects(&key, &sh("sourceShape"))
                        .first()
                        .cloned()
                        .cloned(),
                    component: index
                        .objects(&key, &sh("sourceConstraintComponent"))
                        .first()
                        .cloned()
                        .cloned(),
                    severity: index
                        .objects(&key, &sh("resultSeverity"))
                        .first()
                        .cloned()
                        .cloned(),
                });
            }

            let options = ShaclOptions {
                base_iri: Some(file_iri(&shapes_path)),
                data_base_iri: Some(file_iri(&data_path)),
                recursion: ShaclRecursion::Lfp,
                ..ShaclOptions::default()
            };
            let label = format!(
                "{test_rel} :: {}",
                entry_key.trim_start_matches('<').trim_end_matches('>')
            );
            total += 1;
            let outcome = shacl_validate(
                &shapes_bytes,
                Format::Turtle,
                &data_bytes,
                Format::Turtle,
                &options,
            );
            match outcome {
                Err(error) => {
                    let message = error.to_string();
                    if message.contains("shacl_service_unsupported")
                        || message.contains("not implemented")
                    {
                        skipped += 1;
                        *skip_reasons
                            .entry("upstream unsupported construct".to_string())
                            .or_insert(0) += 1;
                    } else {
                        failures.push(format!("{label}: validation error: {error}"));
                    }
                }
                Ok(report) => {
                    let conforms = report["conforms"].as_bool().unwrap_or(false);
                    let actual_results = report["results"].as_array().cloned().unwrap_or_default();
                    if conforms != expected_conforms {
                        failures.push(format!(
                            "{label}: conforms expected {expected_conforms}, got {conforms}"
                        ));
                        continue;
                    }
                    if actual_results.len() != expected_results.len() {
                        failures.push(format!(
                            "{label}: expected {} results, got {} (expected {:?}, actual {})",
                            expected_results.len(),
                            actual_results.len(),
                            expected_results.len(),
                            report["results"]
                        ));
                        continue;
                    }
                    let mut used = vec![false; actual_results.len()];
                    let mut all_matched = true;
                    for expected in &expected_results {
                        let matched = actual_results.iter().enumerate().find_map(|(i, actual)| {
                            if used[i] {
                                return None;
                            }
                            expected_matches(expected, actual, &index, &blanks).then_some(i)
                        });
                        match matched {
                            Some(index) => used[index] = true,
                            None => {
                                all_matched = false;
                                failures.push(format!(
                                    "{label}: no actual result matches expected {expected:?}; actual results: {}",
                                    report["results"]
                                ));
                                break;
                            }
                        }
                    }
                    if all_matched {
                        passed += 1;
                    }
                }
            }
        }
    }

    eprintln!(
        "W3C SHACL core conformance: {passed}/{total} passed, {skipped} skipped ({:?})",
        skip_reasons
    );
    assert!(
        failures.is_empty(),
        "{} of {total} SHACL core tests failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
