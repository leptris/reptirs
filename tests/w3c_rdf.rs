//! W3C RDF test-suite conformance (vendored subset, see
//! `tests/fixtures/w3c-rdf/PROVENANCE.md`): RDF 1.1 and RDF 1.2
//! N-Quads, N-Triples, Turtle, TriG and RDF/XML syntax and evaluation
//! tests.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use reptirs::model::{GraphName, NamedNode, OxDataset, Quad, RdfDataset, Term};
use reptirs::{parse_str, parse_with, Format, ParseOptions};

const MANIFEST_BASE: &str = "http://example.org/manifest/";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const MF_ACTION: &str = "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#action";
const MF_RESULT: &str = "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#result";
const MF_NAME: &str = "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#name";
const MF_ASSUMED_BASE: &str =
    "http://www.w3.org/2001/sw/DataAccess/tests/test-manifest#assumedTestBase";
const RDFT_PREFIX: &str = "http://www.w3.org/ns/rdftest#Test";

#[derive(Debug, Default, Clone)]
struct Entry {
    id: String,
    types: Vec<String>,
    action: Option<String>,
    result: Option<String>,
    name: Option<String>,
}

#[derive(Debug, Default)]
struct Manifest {
    entries: BTreeMap<String, Entry>,
    assumed_base: Option<String>,
}

fn corpus_root() -> PathBuf {
    common::fixture("w3c-rdf/rdf")
}

fn find_manifests(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut children: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .collect();
    children.sort();
    for path in children {
        if path.is_dir() {
            find_manifests(&path, out);
        } else if path.file_name().and_then(|name| name.to_str()) == Some("manifest.ttl") {
            out.push(path);
        }
    }
}

fn suite_format(manifest_path: &Path) -> Format {
    let text = manifest_path.to_string_lossy();
    if text.contains("/rdf-n-quads/") {
        Format::NQuads
    } else if text.contains("/rdf-n-triples/") {
        Format::NTriples
    } else if text.contains("/rdf-turtle/") {
        Format::Turtle
    } else if text.contains("/rdf-trig/") {
        Format::TriG
    } else if text.contains("/rdf-xml/") {
        Format::RdfXml
    } else {
        panic!("unknown suite for {text}");
    }
}

fn format_for_extension(path: &Path) -> Format {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("nt") => Format::NTriples,
        Some("nq") => Format::NQuads,
        Some("ttl") => Format::Turtle,
        Some("trig") => Format::TriG,
        Some("rdf") | Some("xml") => Format::RdfXml,
        Some("jsonld") => Format::JsonLd,
        other => panic!("unknown result extension {other:?} for {}", path.display()),
    }
}

fn parse_manifest(path: &Path) -> Manifest {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("reading manifest {}: {error}", path.display()));
    let options = ParseOptions::new().with_base_iri(MANIFEST_BASE);
    let dataset = parse_with(text.as_bytes(), Format::Turtle, &options)
        .unwrap_or_else(|error| panic!("parsing manifest {}: {error}", path.display()));
    let mut manifest = Manifest::default();
    for quad in dataset.quads() {
        let subject = match &quad.subject {
            reptirs::NamedOrBlankNode::NamedNode(node) => node.as_str().to_string(),
            _ => continue,
        };
        let predicate = quad.predicate.as_str();
        if predicate == RDF_TYPE {
            if let Term::NamedNode(object) = &quad.object {
                if object.as_str().starts_with(RDFT_PREFIX) {
                    let type_name = object.as_str().to_string();
                    manifest
                        .entries
                        .entry(subject.clone())
                        .or_default()
                        .types
                        .push(type_name);
                }
            }
        } else if predicate == MF_ASSUMED_BASE {
            if let Term::NamedNode(object) = &quad.object {
                manifest.assumed_base = Some(object.as_str().to_string());
            }
        } else if predicate == MF_ACTION {
            if let Term::NamedNode(object) = &quad.object {
                let entry = manifest.entries.entry(subject).or_default();
                entry.action = Some(object.as_str().to_string());
            }
        } else if predicate == MF_RESULT {
            if let Term::NamedNode(object) = &quad.object {
                let entry = manifest.entries.entry(subject).or_default();
                entry.result = Some(object.as_str().to_string());
            }
        } else if predicate == MF_NAME {
            if let Term::Literal(literal) = &quad.object {
                let entry = manifest.entries.entry(subject).or_default();
                entry.name = Some(literal.value().to_string());
            }
        }
    }
    for (id, entry) in &mut manifest.entries {
        entry.id = id.clone();
    }
    manifest
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                out.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn resolve_action(manifest_path: &Path, iri: &str) -> PathBuf {
    let manifest_dir = manifest_path.parent().expect("manifest dir");
    let relative = iri
        .strip_prefix(MANIFEST_BASE)
        .unwrap_or_else(|| panic!("action IRI {iri} outside manifest base"));
    manifest_dir.join(percent_decode(relative))
}

fn parse_result_file(path: &Path) -> RdfDataset {
    let format = format_for_extension(path);
    let bytes = std::fs::read(path)
        .unwrap_or_else(|error| panic!("reading result {}: {error}", path.display()));
    parse_with(&bytes, format, &ParseOptions::new())
        .unwrap_or_else(|error| panic!("parsing result {} as {format}: {error}", path.display()))
}

#[test]
fn w3c_rdf_syntax_and_eval_conformance() {
    let mut manifests = Vec::new();
    find_manifests(&corpus_root(), &mut manifests);
    assert!(
        manifests.len() >= 10,
        "expected the vendored W3C RDF manifests, found {}",
        manifests.len()
    );

    let mut total = 0usize;
    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();
    let mut skipped = 0usize;
    let mut skipped_reasons: Vec<String> = Vec::new();
    let mut per_suite: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    for manifest_path in &manifests {
        let manifest = parse_manifest(manifest_path);
        let suite_format = suite_format(manifest_path);
        let suite_name = {
            let text = manifest_path.to_string_lossy();
            let root = corpus_root();
            let relative = text
                .strip_prefix(root.to_string_lossy().as_ref())
                .unwrap_or(&text)
                .trim_start_matches('/')
                .to_string();
            relative
        };
        let assumed_base = manifest
            .assumed_base
            .clone()
            .unwrap_or_else(|| "http://example.org/".to_string());
        for entry in manifest.entries.values() {
            if entry.types.is_empty() {
                continue;
            }
            let Some(action_iri) = &entry.action else {
                continue;
            };
            let action_path = resolve_action(manifest_path, action_iri);
            let action_bytes = std::fs::read(&action_path).unwrap_or_else(|error| {
                panic!(
                    "reading action {} for {}: {error}",
                    action_path.display(),
                    entry.id
                )
            });
            let suite_counts = per_suite.entry(suite_name.clone()).or_insert((0, 0));
            let kind = entry
                .types
                .iter()
                .find_map(|type_iri| type_iri.strip_prefix(RDFT_PREFIX))
                .unwrap_or("Unknown");
            let is_negative = kind.contains("Negative");
            let is_eval = kind.contains("Eval");

            // Relative IRIs resolve against the action document IRI
            // (assumedTestBase + the action's relative path).
            let action_base = {
                let mut base = assumed_base.clone();
                if !base.ends_with('/') {
                    base.push('/');
                }
                let relative = action_iri
                    .strip_prefix(MANIFEST_BASE)
                    .unwrap_or(action_iri.as_str());
                format!("{base}{relative}")
            };
            // RDF/XML DTD policy: the W3C tests never use DOCTYPE; keep the
            // safe default (no DTD).
            let options = ParseOptions::new().with_base_iri(action_base);
            let outcome = parse_with(&action_bytes, suite_format, &options);

            total += 1;
            suite_counts.0 += 1;
            let label = format!(
                "{} [{}] {}",
                suite_name,
                kind,
                entry.name.as_deref().unwrap_or(&entry.id)
            );
            let result = if is_negative {
                match outcome {
                    Err(_) => Ok(()),
                    Ok(dataset) => Err(format!(
                        "expected a syntax error, parsed {} quads",
                        dataset.len()
                    )),
                }
            } else if is_eval {
                match (&entry.result, outcome) {
                    (None, _) => Err("eval test has no mf:result".to_string()),
                    (Some(_), Err(error)) => Err(format!("unexpected parse error: {error}")),
                    (Some(result_iri), Ok(actual)) => {
                        let result_path = resolve_action(manifest_path, result_iri);
                        let expected = parse_result_file(&result_path);
                        let actual_canonical = common::canonical_nquads(actual.inner());
                        let expected_canonical = common::canonical_nquads(expected.inner());
                        if actual_canonical == expected_canonical {
                            Ok(())
                        } else {
                            Err(format!(
                                "dataset mismatch\n  expected: {}\n  actual:   {}",
                                preview(&expected_canonical),
                                preview(&actual_canonical)
                            ))
                        }
                    }
                }
            } else {
                match outcome {
                    Ok(_) => Ok(()),
                    Err(error) => Err(format!("unexpected parse error: {error}")),
                }
            };
            match result {
                Ok(()) => {
                    passed += 1;
                    suite_counts.1 += 1;
                }
                Err(_reason) if known_upstream_gap(&label).is_some() => {
                    skipped += 1;
                    skipped_reasons.push(format!(
                        "{label}: {}",
                        known_upstream_gap(&label).unwrap_or_default()
                    ));
                }
                Err(reason) => failures.push(format!("{label}: {reason}")),
            }
        }
    }

    eprintln!(
        "W3C RDF conformance: {passed}/{total} passed, {skipped} skipped (documented upstream gaps), across {} manifests",
        manifests.len()
    );
    for reason in &skipped_reasons {
        eprintln!("  skipped: {reason}");
    }
    for (suite, (suite_total, suite_passed)) in &per_suite {
        eprintln!("  {suite}: {suite_passed}/{suite_total}");
    }
    assert!(
        failures.is_empty(),
        "{} of {total} W3C RDF tests failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Documented upstream gaps (not reptirs semantics): W3C XML literal tests
/// expect exclusive-C14N canonicalization of `rdf:parseType="Literal"`
/// values, which `oxrdfxml` 0.2 does not implement (it preserves the
/// in-scope namespace declarations of the literal element).
fn known_upstream_gap(label: &str) -> Option<String> {
    const XML_LITERAL_REASON: &str =
        "upstream oxrdfxml 0.2 emits rdf:parseType=Literal XMLLiterals without exclusive-C14N namespace pruning";
    let xml_literal_tests = [
        "xml-canon-test001",
        "xml-canon-test002",
        "rdf12-xml-an-13",
        "rdf12-xml-an-14",
    ];
    if xml_literal_tests.iter().any(|test| label.ends_with(test)) {
        return Some(XML_LITERAL_REASON.to_string());
    }
    None
}

fn preview(text: &str) -> String {
    let mut out: String = text.chars().take(600).collect();
    if text.chars().count() > 600 {
        out.push_str(" ...");
    }
    out.replace('\n', " | ")
}

/// Exercises the dataset model types directly to keep imports honest.
#[test]
fn corpus_is_present() {
    let manifest = corpus_root().join("rdf11/rdf-turtle/manifest.ttl");
    assert!(manifest.exists(), "missing {}", manifest.display());
    let dataset = parse_str(
        "<http://example.org/s> <http://example.org/p> \"o\" .",
        Format::NTriples,
    )
    .expect("parse");
    let _: Quad = dataset.quads().next().expect("quad");
    let _: NamedNode = NamedNode::new("http://example.org/s").expect("nn");
    let _ = GraphName::DefaultGraph;
    let _ = OxDataset::new();
}
