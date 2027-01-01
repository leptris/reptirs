# Test corpus provenance

reptirs vendors two public W3C test-suite subsets under `tests/fixtures`.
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

## Other fixtures

- `tests/fixtures/limits/nquads_huge.nq` — generated 100-quad N-Quads
  document used by the hazard-limit tests (no third-party provenance).
- `tests/fixtures/shacl` and `tests/fixtures/shex` — documented in PR 2
  (SHACL/ShEx) with their own upstream commits and licenses.
