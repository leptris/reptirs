#![allow(dead_code)]

use std::path::{Path, PathBuf};

use oxrdf::dataset::{CanonicalizationAlgorithm, CanonicalizationHashAlgorithm};
use oxrdf::Dataset;

/// Canonical N-Quads (RDFC-1.0) of a dataset, lines sorted.
///
/// Two datasets are isomorphic iff their canonical N-Quads are equal.
pub fn canonical_nquads(dataset: &Dataset) -> String {
    let mut copy = dataset.clone();
    copy.canonicalize(CanonicalizationAlgorithm::Rdfc10 {
        hash_algorithm: CanonicalizationHashAlgorithm::Sha256,
    });
    let mut lines: Vec<String> = copy.iter().map(|quad| quad.to_string()).collect();
    lines.sort();
    lines.join("\n")
}

/// Dataset isomorphism via RDFC-1.0 canonicalization.
pub fn datasets_isomorphic(a: &Dataset, b: &Dataset) -> bool {
    canonical_nquads(a) == canonical_nquads(b)
}

/// Root of the repository fixtures directory.
pub fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(relative)
}

/// Reads a fixture file as bytes.
pub fn read_fixture(relative: &str) -> Vec<u8> {
    let path = fixture(relative);
    std::fs::read(&path).unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

/// Reads a fixture file as UTF-8 text.
pub fn read_fixture_str(relative: &str) -> String {
    String::from_utf8(read_fixture(relative)).expect("fixture is UTF-8")
}
