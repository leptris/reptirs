# Test corpus provenance

reptirs vendors public W3C / community test-suite subsets under `tests/fixtures`.
Both are unmodified copies of the referenced upstream files (reports,
archives and canonicalization-only directories omitted).

## `tests/fixtures/w3c-rdf` — W3C RDF test suite

- Upstream: <https://github.com/w3c/rdf-tests>
- Commit pinned: `d50a26826f57e04c356d5c30f47fc03125d2a370` (2026-12-21,
  "Add mf:followLinkTypeRedirect for testing Link-header redirects. (#428)")
- Corpus pin tag (manifest `corpus_tag`): `w3c-rdf-tests-d50a268`
- License: W3C Test Suite License and W3C 3-clause BSD License; see
  `tests/fixtures/w3c-rdf/LICENSE.md` (copied from the upstream repository).
- Subset: RDF 1.1 and RDF 1.2 suites for N-Quads, N-Triples, Turtle, TriG
  and RDF/XML (`rdf/rdf11/<suite>/` and `rdf/rdf12/<suite>/`), keeping the
  `manifest.ttl` files and test documents, excluding `reports/`, `c14n/`
  (RDFC-1.0 canonicalization suites are out of reptirs' syntax scope) and
  archive files (`TESTS.zip`, `TESTS.tar.gz`).
- Runner: `tests/w3c_rdf.rs`. Expected/actual datasets are compared by
  RDFC-1.0 canonical N-Quads (blank-node isomorphism).

## `tests/fixtures/jsonld` — W3C JSON-LD 1.1 expansion test suite

- Upstream: <https://github.com/w3c/json-ld-api>
- Commit pinned: `fd4f7eb41f679fb73a54923143c473c3a1d06093` (2026-11-18)
- Corpus pin tag (manifest `corpus_tag`): `jsonld-api-fd4f7eb`
- License: W3C Software and Document License / W3C Test Suite License;
  see `tests/fixtures/jsonld/LICENSE.md` (copied from upstream).
- Subset: `tests/expand/` (389 expansion test cases and their context
  documents), `tests/expand-manifest.jsonld` and `tests/context.jsonld`.
- Runner: `tests/jsonld_w3c.rs`. Runs the `jld:ExpandTest` entries with
  the JSON-LD 1.1 processing mode (JSON-LD 1.0 processing-mode tests are
  skipped and reported); remote contexts are served from a static offline
  map built from the vendored context files (no network).
- `REPTIRS_JSONLD_W3C_TESTS=/path/to/json-ld-api/tests` runs the full
  upstream suite instead of the vendored subset.

## `tests/fixtures/shacl` — W3C SHACL core test suite

- Upstream: <https://github.com/w3c/data-shapes>
  (`data-shapes-test-suite/tests/core`)
- Commit pinned: `4a16a16a2844c7e743efb2830d9a94c3f92900c4`
- Corpus pin tag (manifest `corpus_tag`): `data-shapes-4a16a16`
- License: W3C Software and Document License; see
  `tests/fixtures/shacl/LICENSE.md` (copied from the upstream repository).
- Subset: the `data-shapes-test-suite/tests/core/` tree unmodified
  (`manifests`, `complex`, `misc`, `node`, `path`, `property`, `targets`,
  `validation-reports`), 121 files. The SHACL-SPARQL and SHACL-AF suites
  are not vendored: the SHACL engine runs the core language plus in-memory
  SHACL-SPARQL constraints, and refuses `sh:import` and `SERVICE`.
- Runner: `tests/shacl_conformance.rs`. Each approved `sht:Validate` entry
  is parsed from its Turtle test case; the data graph is validated and the
  structured report compared against the expected report (`conforms`,
  result count, focus node, value, path, source shape, source constraint
  component, severity).

## `tests/fixtures/shex` — ShExTest validation suite

- Upstream: <https://github.com/shexSpec/shexTest>
- Commit pinned: `1d01117871400459f1115fadf053145f6759020b`
- Corpus pin tag (manifest `corpus_tag`): `shexTest-1d01117`
- License: W3C Software and Document License; see
  `tests/fixtures/shex/LICENSE` (copied from upstream).
- Subset: `validation/manifest.jsonld` (all 1309 entries) plus every
  schema and data file referenced by its actions under `schemas/` and
  `validation/` (695 files); syntax, negative-syntax, structure, AST and
  contrib suites and `context.jsonld` are not vendored.
- Runner: `tests/shex_conformance.rs`. Runs `sht:ValidationTest` /
  `sht:ValidationFailure` entries at the entry's focus node and shape,
  comparing conformance. Documented skips: non-approved (`mf:proposed`)
  entries, semantic-action entries (parsed but not executed), `Import` /
  `ExternalShape` / `ShapeMap` entries (refused loudly by the safe
  no-network defaults), shape-map-file actions and non-IRI shape labels.
- `REPTIRS_SHEX_TEST_DIR=/path/to/shexTest` runs the full upstream suite.

## `tests/fixtures/hazard` — moxml/conformance hazard vectors

- Upstream: <https://github.com/moxml/conformance> (`manifests/hazard.json`
  and `vectors/hazard/`)
- Commit pinned: `68d0f3d11bd80bd5bd244aa8ce1a019b7ef5cbb8` (2027-01-02),
  corpus version `0.1.0`
- Corpus pin tag (manifest `corpus_tag`): `moxml-conformance-0.1.0`
- License: BSD-3-Clause tooling/schemas/vectors; see
  `tests/fixtures/hazard/LICENSE.md` (copied from upstream).
- Subset: the RDF-relevant vectors of the shared hazard manifest — the
  full case entries and inputs for `jsonld-depth-bomb`,
  `rdfc-deep-blank-node-chain`, `xml-billion-laughs`, `xml-depth-bomb`,
  `xml-external-dtd`, `xml-external-entity` and `xml-invalid-utf8`. The
  5 MiB `xml-size-limit` input is omitted to keep the repository small; the
  test generates an equivalent 5,242,888-byte payload and cites the vector.
  Copies are byte-identical to upstream; the subset manifest keeps the
  upstream manifest metadata and those seven cases.
- Runner: `tests/hazard_vectors.rs`. Limit-name mapping (canon codes →
  reptirs limits) is documented in `docs/HAZARD_LIMITS.md`.

## Other fixtures

- `tests/fixtures/limits/nquads_huge.nq` — generated 100-quad N-Quads
  document used by the hazard-limit tests (no third-party provenance).
