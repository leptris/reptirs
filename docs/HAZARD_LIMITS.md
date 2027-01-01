# Hazard vectors and limit-name mapping (moxml/conformance#5)

`tests/hazard_vectors.rs` consumes the RDF-relevant subset of the shared
hazard manifest from
[moxml/conformance](https://github.com/moxml/conformance) (`corpus_version`
`0.1.0`, commit `68d0f3d11bd80bd5bd244aa8ce1a019b7ef5cbb8`), vendored under
`tests/fixtures/hazard` with provenance in `tests/fixtures/PROVENANCE.md`.
The manifest's limit codes are the canon line's names; the engine reports
reptirs limit names/codes. This table is the normative mapping:

| Vector | Manifest limit/refusal | reptirs outcome | Test |
| --- | --- | --- | --- |
| `hazard/jsonld-depth-bomb` | `CANON_MAX_JSONLD_DEPTH` (`jsonld_depth`) | `limit_exceeded`, limit `max_depth` (JSON-LD expansion and toRdf, rejected before serde recursion) | `hazard_jsonld_depth_bomb_is_bounded` |
| `hazard/xml-size-limit` | `CANON_MAX_FILE_SIZE` (`file_size`) | `limit_exceeded`, limit `max_input_bytes` (slice before parse and streaming `BoundedReader`); the 5 MiB upstream input is generated in the test rather than vendored | `hazard_size_limit_maps_to_max_input_bytes` |
| `hazard/stream-max-buffer-bytes` | `MOXML_MAX_BUFFER_BYTES` (`stream_buffer`) | streaming parsers enforce `max_input_bytes` while reading (`BoundedReader`) | `core::streaming_parser_is_bounded_and_enforces_limits`, `hazard_size_limit_maps_to_max_input_bytes` |
| `hazard/xml-billion-laughs` | `CANON_MAX_ENTITY_EXPANSION` (`entity_expansion`) | no expansion: `parse` / `dtd_not_allowed` by default, bounded parse error with `allow_dtd: true` | `hazard_rdfxml_entity_vectors_are_refused` |
| `hazard/xml-external-dtd`, `hazard/xml-external-entity` | canon resolves external DTD per XML rules; engine policy is stricter | `parse` / `external_entity` with `allow_dtd: true`, `parse` / `dtd_not_allowed` by default — never fetched | `hazard_rdfxml_entity_vectors_are_refused` |
| `hazard/xml-invalid-utf8` | `invalid_utf8` refusal | `parse` structured error (`syntax`) | `hazard_rdfxml_entity_vectors_are_refused` |
| `hazard/xml-depth-bomb` | `CANON_MAX_DEPTH` (`document_depth`) | bounded structured parse error (never panics/hangs); sizing via `max_input_bytes` | `hazard_xml_depth_bomb_is_bounded` |
| `hazard/rdfc-deep-blank-node-chain` | `CANON_MAX_RDFC_DEPTH` (`rdfc_depth`) | RDFC-1.0 canonicalization is not an engine operation exposed by reptirs (it belongs to canon/canon-rs); the vector's N-Quads parse is exercised under `max_input_bytes`/`max_quads` | `hazard_rdfc_deep_blank_node_chain_parses_bounded` |

Other shared vectors (CBOR, YAML, TOML, HTML, package/zip, JSON duplicate
keys) target formats outside reptirs' scope. RDF-specific limits beyond the
shared manifest are covered by `tests/core.rs`,
`tests/shacl_shex.rs` and `tests/fuzz_smoke.rs`:
`max_quads`, `max_nodes`, `max_context_depth`, `max_recursion`,
`max_validation_results`, `max_time_ms`, plus the ShEx `max_steps` budget.

## Engine limit names

The manifest (`data/engine-manifest.json`) and `reptirs_default_limits_json()`
declare: `max_input_bytes`, `max_depth_default`, `max_quads_default`,
`max_nodes_default`, `max_context_depth_default`, `max_recursion_default`,
`max_validation_results_default`, `max_time_ms_default`. Refusals carry
`code: "limit_exceeded"`, `kind` and `limit` set to the limit name and
`limit_value` to the configured value.
