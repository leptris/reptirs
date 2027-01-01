# reptirs

Rust-native RDF 1.2 engine for the leptris family — RDF dataset model,
N-Quads/N-Triples/Turtle/TriG/RDF-XML/JSON-LD parsing and serialization,
SHACL/ShEx validation, behind the engine SPI (leptris/leptris#2687).

reptirs is the Rust-implementation pilot of the engine SPI. It exposes one
implementation through three surfaces:

- **Rust crate** (`reptirs`) for moxml-rs and other Rust consumers,
- **C ABI** (`libreptirs`, `include/reptirs.h`) for canon/binding integration,
- **wasm** (wasm-bindgen, feature `wasm`) for moxml-ts and browsers.

## Status

| Issue | Scope | State |
| --- | --- | --- |
| [#1](https://github.com/leptris/reptirs/issues/1) | Bootstrap: crate, model, C ABI, wasm, manifest, CI, notices/SBOM | delivered (PR 1) |
| [#2](https://github.com/leptris/reptirs/issues/2) | Syntaxes: N-Quads, N-Triples, Turtle, TriG, RDF/XML, JSON-LD 1.1 | delivered (PR 1) |
| [#3](https://github.com/leptris/reptirs/issues/3) | SHACL and ShEx parsing, validation, introspection | delivered (PR 2) |
| [#4](https://github.com/leptris/reptirs/issues/4) | Conformance, differential, fuzz and benchmark gates | delivered (PR 3) |

## Formats

| Syntax | Spec | Parse | Serialize | Named graphs | Streaming | Triple terms | Per-statement spans |
| --- | --- | --- | --- | --- | --- | --- | --- |
| N-Quads | RDF 1.2 N-Quads | yes | yes | yes | yes | yes | yes (exact line) |
| N-Triples | RDF 1.2 N-Triples | yes | yes | refused | yes | yes | yes (exact line) |
| Turtle | RDF 1.2 Turtle | yes | yes | refused | yes | yes | errors only |
| TriG | RDF 1.2 TriG | yes | yes | yes | yes | yes | errors only |
| RDF/XML | RDF 1.2 XML Syntax | yes | yes | refused | yes | yes | approximate statement span |
| JSON-LD | JSON-LD 1.1 | yes (toRdf) | yes (streaming JSON-LD) | yes | yes | — (see gaps) | errors only |

RDF 1.2 features served by the Oxigraph 0.3 line with the default `rdf-12`
feature: triple terms (`<<( s p o )>>`, `Term::Triple`), `rdf:reifies`
reification (helper `reptirs::reify`), directional language-tagged strings
(`"v"@en--ltr`, `BaseDirection`). Blank-node labels are scoped to the
document (shared across graphs of one TriG/N-Quads document, separate per
parse call).

## Quick start (Rust)

```rust
use reptirs::{parse_str, serialize_str, Format, ParseOptions, SerializeOptions};

let input = r#"
@prefix ex: <http://example.org/> .
ex:s ex:p "hello"@en ; ex:q 42 .
"#;
let dataset = parse_str(input, Format::Turtle).expect("valid Turtle");
assert_eq!(dataset.len(), 2);
let nquads = serialize_str(&dataset, Format::NQuads, &SerializeOptions::default()).unwrap();
```

Streaming (bounded memory) and located parsing:

```rust
use reptirs::{parse_located, parse_stream, Format, ParseOptions};

let options = ParseOptions::default();
for quad in parse_stream(std::io::Cursor::new(bytes), Format::NQuads, &options)? {
    let quad = quad?; // Result<Quad, Error> with structured errors
}
let located = parse_located(&bytes, Format::NTriples, &options)?; // quad + SourceSpan
```

JSON-LD expansion and toRdf with the safe no-network defaults:

```rust
use reptirs::jsonld::{self, JsonLdOptions, LoadedDocument, LoaderHook};
use reptirs::Limits;

let expanded = jsonld::expand(input, &JsonLdOptions::default(), Some("https://example.org/doc"), &Limits::default())?;
let dataset = jsonld::to_rdf(input, &JsonLdOptions::default(), Some("https://example.org/doc"), &Limits::default())?;
```

Remote contexts are never fetched. They resolve only from
`JsonLdOptions::contexts` (absolute URL → context JSON text) or an explicit
`DocumentLoader` hook:

```rust
use reptirs::jsonld::{JsonLdOptions, LoaderHook, LoadedDocument, DocumentLoader};

struct MyLoader;
impl DocumentLoader for MyLoader {
    fn load(&self, url: &str) -> Result<LoadedDocument, String> {
        // Only your code ever dereferences a URL.
        Err(format!("not available: {url}"))
    }
}
let options = JsonLdOptions::default().with_loader(LoaderHook::new(MyLoader));
```

## SHACL and ShEx

Both validation engines expose the same three phases — parse, introspect,
validate — through the Rust crate, the C ABI and wasm.

```rust
use reptirs::shacl::{shacl_introspect, shacl_validate, ShaclOptions};
use reptirs::shex::{shex_introspect, shex_validate, ShexOptions};
use reptirs::Format;

let shapes = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <http://example.org/> .
ex:PersonShape a sh:NodeShape ;
  sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:datatype <http://www.w3.org/2001/XMLSchema#string> ] .
"#;
let data = "@prefix ex: <http://example.org/> .\nex:bob a ex:Person .\n";

let report = shacl_validate(
    shapes.as_bytes(), Format::Turtle,
    data.as_bytes(), Format::Turtle,
    &ShaclOptions::default(),
)?;
assert_eq!(report["conforms"], false);
assert_eq!(report["results"][0]["source_constraint_component"],
    "http://www.w3.org/ns/shacl#MinCountConstraintComponent");

let shapes_json = shacl_introspect(shapes.as_bytes(), Format::Turtle, &ShaclOptions::default())?;
assert_eq!(shapes_json["shape_count"], 2);

let schema = "prefix : <http://example.org/>\nprefix xsd: <http://www.w3.org/2001/XMLSchema#>\n:Person { :name xsd:string }\n";
let shex_report = shex_validate(
    schema.as_bytes(),
    b"@prefix : <http://example.org/> .\n:alice :name \"Alice\" .\n",
    Format::Turtle,
    ":alice@:Person",
    &ShexOptions::default(),
)?;
assert_eq!(shex_report["conforms"], true);
let shex_json = shex_introspect(schema.as_bytes(), &ShexOptions::default())?;
# Ok::<(), reptirs::Error>(())
```

Both validators report a structured document:

```json
{
  "format": "shacl", "version": "1.2", "conforms": false,
  "counts": {"violations": 1},
  "results": [{
    "severity": "violation",
    "focus_node": {"term_type": "named_node", "value": "http://example.org/bob"},
    "path": {"type": "predicate", "iri": "http://example.org/name"},
    "source_constraint_component": "http://www.w3.org/ns/shacl#MinCountConstraintComponent",
    "message": [{"value": "Less than 1 values"}],
    "source_span": null
  }]
}
```

ShEx reports have the same envelope (`format: "shex"`, `version: "2.1"`,
`conforms`, `counts`, `results`) with per-result `focus_node`, `shape`,
`status` (`conformant` / `nonconformant` / `pending` / `inconsistent`),
`severity` (`info` / `violation`), `message`, `source_shape`, `app_info`
(engine evidence), and `value` / `path` / `source_constraint_component` /
`source_span` as `null` (the ShEx engine validates graphs, not source
positions).

### Introspection

`shacl_introspect` / `reptirs_shacl_introspect` / `shaclIntrospect` return
the shapes graph as JSON: `format`, `version`, `shape_count`, `prefixes`,
and a deterministically ordered `shapes` array (blank-node labels are
canonicalized with RDFC-1.0 so the output is identical across parses and
surfaces). Each shape carries its `shape_kind` (`node_shape` /
`property_shape`), `targets` (`target_node`, `target_class`,
`target_subjects_of`, `target_objects_of`), `severity`, `messages`, and its
constraints: property `path` (predicate / inverse / sequence / alternative /
zero-or-more / one-or-more / zero-or-one), `min_count`, `max_count`,
`datatype`, `class`, `node_kind`, `in`, `pattern` / `pattern_flags`,
`closed` / `ignored_properties`, `node_shape`, `property_shapes`,
`not_shape`, `and_shapes`, `or_shapes`, `xone_shapes`, qualified value
shapes, `min_inclusive`/`max_inclusive`/`min_exclusive`/`max_exclusive`,
`min_length`/`max_length`, `has_value`, `unique_lang`, `language_in`,
`equals`/`disjoint`/`less_than`/`less_than_or_equals`, and cyclic references
as `{"id": ..., "ref": true}`.

`shex_introspect` / `reptirs_shex_introspect` / `shexIntrospect` return
`format`, `version`, `shape_count`, `start`, `prefixes`, and a sorted
`shapes` array with the ShExJ form (`shape_expr`) plus a normalized
`summary`: `closed`, `extra`, `extends`, and flattened `constraints`
(`predicate`, `inverse`, `negated`, `min`/`max`/`cardinality`, and a
`value_expr` with `node_kind`, `datatype`, `pattern`/`flags`, a normalized
value set `in` as `{"kind":"iri","iri":...}` / literal objects, `facets`,
`shape_or`/`shape_and`/`shape_not`/`ref`).

### Options and safe defaults

- `ShaclOptions`: `base_iri`, `data_base_iri`, `limits`, `allow_sparql`
  (default `true`: SHACL-SPARQL constraints evaluate in memory against the
  graph), `include_details`, and `recursion` (`none` | `lfp` | `gfp`).
- `ShexOptions`: `base_iri`, `data_base_iri`, `syntax` (`shexc` | `shexj`),
  `limits`, optional `max_steps`, `include_conformant` (default `true`).
- **No network**: SHACL `sh:import` is refused
  (`shacl_import_unsupported`), `SERVICE` is disabled (`allow_service:
  false`), and ShEx `IMPORT` / `EXTERNAL` shapes are refused
  (`shex_import_unsupported`, `shex_external_shape_unsupported`).
- **Single graph**: datasets with named graphs are refused
  (`named_graphs_not_supported_for_shacl` /
  `named_graphs_not_supported_for_shex`) rather than validating one graph
  silently.
- **Unsupported constructs are loud**: `sh:import`, disabled `sh:sparql`,
  ShEx semantic actions (parsed but not executed; entries with
  `extensionResults` are not asserted by the conformance runner), and
  external shape references all produce structured errors or are documented
  skips — never silent conformance.
- **Hazard limits**: `max_input_bytes`, `max_depth`, `max_quads`,
  `max_recursion`, `max_validation_results` and `max_time_ms` apply; a
  result count above `max_validation_results` is a `limit_exceeded` error,
  never a silent truncation. ShEx also accepts `max_steps` (engine step
  budget; `null` = unlimited).
- **Source spans**: validation results carry `source_span: null` (engines
  validate RDF graphs, not token streams). ShExC syntax errors carry a
  1-based line/column span. See "Known gaps" for the source span limitation.

## RDF/XML DTD policy

- **No DTD by default**: any `DOCTYPE` declaration is refused with a
  structured error (`code: "parse"`, `kind: "dtd_not_allowed"`, span at the
  declaration).
- `ParseOptions::allow_dtd = true` accepts an internal DTD subset
  (`<!DOCTYPE rdf:RDF [ <!ENTITY ...> ]>`) with internal entities.
- **External entities are always refused**: `SYSTEM` / `PUBLIC` identifiers
  in the DOCTYPE (with or without `allow_dtd`) produce `kind:
  "external_entity"` before any parsing.

## Hazard limits

Every parser, serializer and validator runs under `Limits` (defaults shown;
`0` disables a limit except where noted). Limit names match the manifest's
`limits` object and the conformance hazard vectors.

| Limit | Default | Applies to |
| --- | --- | --- |
| `max_input_bytes` | 67,108,864 (64 MiB) | all parse/validate inputs (slice and streaming) |
| `max_depth` | 128 | JSON-LD nesting depth, validation recursion |
| `max_quads` | 5,000,000 | quads produced by a parse/stream |
| `max_nodes` | 10,000,000 | JSON-LD values visited by expansion |
| `max_context_depth` | 16 | JSON-LD remote-context chaining (expansion) |
| `max_recursion` | 64 | SHACL/ShEx recursive shape evaluation |
| `max_validation_results` | 10,000 | SHACL/ShEx result cap |
| `max_time_ms` | 0 (unlimited) | wall-clock budget of a parse/validation |

Limit refusals are structured errors: `code: "limit_exceeded"`, `kind` and
`limit` set to the limit name, `limit_value` to the configured value.
Streaming parsers enforce `max_input_bytes` while reading and `max_quads` /
`max_time_ms` per item, so a hostile stream stops after the first offending
quad.

## Structured errors and spans

All surfaces produce the same error object:

```json
{
  "code": "parse",
  "kind": "syntax",
  "message": "The object of a triple must be an IRI, a blank node or a literal",
  "format": "n-quads",
  "span": {
    "start": {"line": 2, "column": 54, "offset": 117},
    "end": {"line": 2, "column": 56, "offset": 119}
  }
}
```

`line` and `column` are 1-based (column counted in Unicode scalar values);
`offset` is the 0-based byte offset. `limit`/`limit_value` appear on limit
refusals. `Error::to_json()` is the wire shape used by the C ABI last-error
slot and the wasm `Error.message` (JSON.parse-able).

- Errors from N-Triples, N-Quads, Turtle, TriG and JSON-LD carry exact
  upstream spans; RDF/XML errors carry the byte offset reached by the
  parser converted to line/column.
- Per-node spans: `parse_located` returns `LocatedQuad { quad, span }` with
  exact line spans for N-Triples / N-Quads and parser-consumed byte ranges
  for RDF/XML; Turtle, TriG and JSON-LD report `span: None` because the
  upstream parsers do not expose per-statement token positions.

## C ABI

The header is [`include/reptirs.h`](include/reptirs.h); the smoke test is
[`tests/c/smoke.c`](tests/c/smoke.c).

```sh
tests/c/run.sh   # builds libreptirs (release) and runs the C smoke test
```

The C ABI exposes: `reptirs_abi_version`, `reptirs_version`,
`reptirs_engine_name`, `reptirs_manifest_json`,
`reptirs_default_limits_json`, `reptirs_error_code_name`, opaque
`reptirs_dataset` / `reptirs_result` handles, `reptirs_parse`,
`reptirs_dataset_serialize`, `reptirs_dataset_to_json`,
`reptirs_jsonld_expand`, `reptirs_shacl_validate`, `reptirs_shacl_introspect`,
`reptirs_shex_validate`, `reptirs_shex_introspect`, the result accessors, and
the thread-local `reptirs_last_error` / `reptirs_last_error_json` (structured
error JSON, freed with `reptirs_string_free`). Every entry point is
panic-safe and rejects NULL/bad lengths with `REPTIRS_ERROR_INVALID_ARGUMENT`.

## wasm

```sh
wasm-pack build --target web --out-dir pkg -- --features wasm
node scripts/wasm-smoke.mjs
```

Exports: `version`, `abi_version`, `manifest_json`, `default_limits_json`,
`parse(format, input, optionsJson?) -> RdfDataset`, `parseToNquads`,
`parseToJson`, `parseBytes(format, Uint8Array, optionsJson?)`,
`serializeDatasetJson`, `jsonldExpand`, `jsonldToRdf`, `jsonldToNquads`,
`shaclValidate(shapes, shapesFormat, data, dataFormat, optionsJson?)`,
`shaclIntrospect(shapes, shapesFormat, optionsJson?)`,
`shexValidate(schema, data, dataFormat, shapemap, optionsJson?)`,
`shexIntrospect(schema, optionsJson?)`, and the `RdfDataset` class (`len`,
`isEmpty`, `toJson`, `prefixesJson`, `serialize(format, optionsJson?)`,
`nquads()`). Thrown JS `Error` messages are the structured error JSON.

## Capability manifest

`data/engine-manifest.json` (schema `moxml.engine-manifest/1`) is embedded
in the crate and served by `reptirs::manifest_json()`, the C ABI
`reptirs_manifest_json()` and the wasm `manifest_json()`.
`EngineManifest::parse` validates schema, SPI version 1, ABI version 1,
engine name/implementation and format uniqueness, and the test suite pins
it. The manifest declares the RDF syntaxes, JSON-LD, SHACL (`shacl`, SHACL
1.2 Core features) and ShEx (`shex`, ShEx 2.1 features) faces, plus the
engine features (`rdf`, `jsonld`, `streaming`, `spans`, `limits`,
`reject-doctype`, `reject-external-entities`, `no-network-default`,
`rdf-12`, `shacl`, `shex`, `introspection`). The `corpus_tag` names the
pinned conformance corpora
(`w3c-rdf-tests-d50a268+jsonld-api-fd4f7eb+data-shapes-4a16a16+shexTest-1d01117+moxml-conformance-0.1.0`,
see `tests/fixtures/PROVENANCE.md`).

## Conformance

Vendored fixtures and pins: [`tests/fixtures/PROVENANCE.md`](tests/fixtures/PROVENANCE.md).

- **W3C RDF 1.1/1.2 syntax + eval suites** (`cargo test --test w3c_rdf`):
  1258 / 1262 tests pass. 4 documented skips: `xml-canon-test001`,
  `xml-canon-test002`, `rdf12-xml-an-13`, `rdf12-xml-an-14` expect
  exclusive-C14N namespace pruning of `rdf:parseType="Literal"` XMLLiterals,
  which upstream `oxrdfxml` 0.2 does not implement.
- **W3C JSON-LD 1.1 expansion suite** (`cargo test --test jsonld_w3c`):
  371 / 371 runnable tests pass; 18 JSON-LD 1.0 processing-mode tests are
  skipped (expansion implements JSON-LD 1.1). Negative tests are rejected;
  4 use a more general error kind than the suite's specific error-code name
  while still carrying a rejecting structured error.
- Runs the full upstream JSON-LD suite when
  `REPTIRS_JSONLD_W3C_TESTS=/path/to/json-ld-api/tests`.
- **Differential tests** (`cargo test --test differential`): compares
  RDFC-1.0 canonical datasets from `reptirs::parse_with` with the upstream
  `oxttl`/`oxrdfxml`/`oxjsonld` parsers invoked directly on inline samples
  (RDF 1.2 triple terms, directional language tags, named graphs, JSON-LD
  `@graph`) and vendored W3C files; compares SHACL results with the direct
  rudof `ShaclParser` + `GraphValidation` pipeline and ShEx results with the
  direct `shex_ast` + `shex_validation` pipeline. It also pins the two
  documented divergences (RDF 1.2 `VERSION` directive handling and malformed
  input refusal parity).
- **Hazard vectors** (`cargo test --test hazard_vectors`): consumes the
  RDF-relevant subset of the moxml/conformance#5 hazard manifest
  (`tests/fixtures/hazard`, corpus `0.1.0`, commit `68d0f3d`); the
  canon-limit → reptirs-limit mapping is in `docs/HAZARD_LIMITS.md`.
- **Fuzz** (`cargo test --test fuzz_smoke`): deterministic mutation smoke
  over all six syntaxes, dataset operations, JSON-LD expansion, SHACL and
  ShEx with strict limits — every result is a bounded structured value or
  error; no panics or hangs. Coverage-guided cargo-fuzz targets and seed corpus
  live in `fuzz/` (`cargo +nightly fuzz run parse|dataset_ops|shacl|shex`).
- **Benchmarks** (`cargo bench --bench reptirs_bench` and
  `python3 scripts/bench_gate.py`): parse/serialize large N-Quads/Turtle and
  SHACL/ShEx validation; the recorded baseline is
  `benchmarks/baseline.json` (gate: every measurement within
  `gate.max_slowdown` of baseline and wasm bundle under 32 MiB / 2x
  baseline).
- **W3C SHACL core test suite** (`cargo test --test shacl_conformance`):
  98 / 98 approved `sht:Validate` entries pass (vendored
  `data-shapes-test-suite/tests/core`, commit `4a16a16`).
- **ShExTest validation suite** (`cargo test --test shex_conformance`):
  1131 / 1309 entries pass; 178 documented skips (reported in the test
  output): 110 non-approved (`mf:proposed`), 27 semantic actions (parsed
  but not executed), 18 `IMPORT` entries (refused by the no-network
  default), 9 entries with no single shape label, 6 with a structured
  literal-focus object, 6 whose Turtle data uses syntactically valid but
  non-well-formed BCP47 language tags (`@fr-be-fbcl`, `@en-fr-jura`; upstream
  `oxttl` validates BCP47 well-formedness), and 2 non-IRI shape labels.
  Every remaining entry runs and agrees with the expected conformance. Set
  `REPTIRS_SHEX_TEST_DIR=/path/to/shexTest` to run the full upstream suite,
  `REPTIRS_SHEX_TEST_FILTER=<name>` to focus one entry, and
  `REPTIRS_SHEX_MAX_STEPS=n` to exercise the engine step budget.

## Known gaps and upstream limits

- JSON-LD 1.2 processing mode and JSON-LD 1.2 triple-term syntax are not
  supported by `oxjsonld` 0.2.8; the manifest declares JSON-LD 1.1.
  RDF 1.2 triple terms, reification and directional language tags are
  supported in the five RDF syntaxes (and directional literals are emitted
  by JSON-LD `toRdf` via `@direction`).
- JSON-LD 1.0 processing mode is honored by `toRdf`; `expand` implements
  JSON-LD 1.1 and refuses `processing_mode: "1.0"` loudly.
- JSON-LD expansion output is JSON-LD 1.1 expanded form; streaming JSON-LD
  output comes from `oxjsonld`'s streaming serializer.
- N-Triples/N-Quads RDF 1.2 `VERSION "1.2"` announcements are accepted (the
  upstream line parsers do not yet consume them; reptirs blanks the
  directive line preserving byte offsets).
- RDF/XML serializer cannot express all graphs (invalid QNames) and refuses
  named graphs; N-Triples/Turtle/RDF/XML serializers refuse named-graph
  datasets rather than silently dropping them.
- SHACL: `sh:import` is refused (`shacl_import_unsupported`), SPARQL
  `SERVICE` is disabled, SHACL-SPARQL shapes are refused when
  `allow_sparql: false`, and named-graph datasets are refused. The
  SHACL-SPARQL and SHACL-AF test suites are not vendored or claimed; only
  the SHACL core suite (98 tests) gates conformance. SHACL-SPARQL
  constraints run in memory with `allow_service: false`; custom constraint
  components and `sh:js` are not implemented.
- ShEx: `IMPORT` and `EXTERNAL` shapes are refused (no remote fetch);
  semantic actions are parsed but not executed; validation results carry
  `value` / `path` / `source_constraint_component` / `source_span` as
  `null` and attach engine evidence under `app_info` (the ShEx engine
  tracks conformance per `(node, shape)`, not a per-constraint value path).
  Shape-map files are not read from disk by the conformance runner (inline
  shape maps only).
- Validation results carry `source_span: null` on every surface: both
  engines validate RDF graphs, which do not retain source positions.
  Syntax errors in ShExC and all six RDF syntaxes carry spans.
- Vendored `rbe` patch (`vendor/rbe/PATCHES.md`): `rbe` 0.3.59 recursed
  once per cardinality-rejected cartesian-product candidate, overflowing the
  stack on shapes with repeated predicates (e.g. `8dot5a2b1c` in
  ShExTest); reptirs patches `IterCartesianProduct::next` to iterate. The
  crate is pinned via `[patch.crates-io]`; drop the patch when an upstream
  release contains the iterative fix.
- MSRV: the crate requires Rust 1.88 because the rudof/shacl crate family
  uses edition-2024 let-chains (the Oxigraph RDF 1.2 line and the rest of
  reptirs build on 1.87). `cargo +1.88.0 test --locked` is the MSRV gate.
- RDFC-1.0 poison-graph hazard vectors (moxml/conformance#5) target the
  canonicalization operation, which reptirs does not expose; syntax /
  validation hazard vectors are consumed in `tests/hazard_vectors.rs` and
  mapped in `docs/HAZARD_LIMITS.md`. SHACL introspection internally
  canonicalizes blank-node labels with RDFC-1.0; it runs under
  `max_input_bytes`/`max_quads` but does not yet have an RDFC work-budget
  limit (tracked as a follow-up with moxml/conformance#5).
- Benchmark numbers are machine-dependent; `benchmarks/baseline.json` holds
  the recorded baseline and the gate allows `gate.max_slowdown` (10x)
  headroom for shared CI runners. The cargo-fuzz targets require nightly and
  are run manually (the deterministic `tests/fuzz_smoke.rs` is the CI gate).

## Development

```sh
cargo test                    # unit, ABI, conformance, differential, hazard, fuzz-smoke suites
cargo fmt --check
cargo clippy --all-targets -- -D warnings
tests/c/run.sh                # C ABI smoke
python3 scripts/check_licenses.py
python3 scripts/generate_notices.py
python3 scripts/sbom.py --output sbom.cdx.json
cargo bench --bench reptirs_bench   # release benchmark
python3 scripts/bench_gate.py       # benchmark + wasm-size gate
cargo +nightly fuzz run parse       # optional coverage-guided fuzzing (fuzz/README.md)
```

MSRV: Rust 1.88 (`rust-version = "1.88"` in `Cargo.toml`, proven by the
`msrv` CI lane). The core RDF/JSON-LD engine builds on 1.87, but the
SHACL/ShEx crates (`shacl`, `shex_ast`, `shex_validation`, `rudof_*` 0.3.59)
use edition-2024 let-chains, so the crate MSRV is 1.88.

## License

MIT (`LICENSE`). Third-party notices: `THIRD_PARTY_LICENSES.md`; supply-chain
policy and SBOM notes: `docs/SBOM.md`; release checklist: `docs/RELEASE.md`.
