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
| [#3](https://github.com/leptris/reptirs/issues/3) | SHACL and ShEx parsing, validation, introspection | PR 2 |
| [#4](https://github.com/leptris/reptirs/issues/4) | Conformance, differential, fuzz and benchmark gates | PR 3 |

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
| `max_recursion` | 64 | SHACL/ShEx recursive shape evaluation (PR 2) |
| `max_validation_results` | 10,000 | SHACL/ShEx result cap (PR 2) |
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
`reptirs_jsonld_expand`, the result accessors, and the thread-local
`reptirs_last_error` / `reptirs_last_error_json` (structured error JSON,
freed with `reptirs_string_free`). Every entry point is panic-safe and
rejects NULL/bad lengths with `REPTIRS_ERROR_INVALID_ARGUMENT`.

## wasm

```sh
wasm-pack build --target web --out-dir pkg -- --features wasm
node scripts/wasm-smoke.mjs
```

Exports: `version`, `abi_version`, `manifest_json`, `default_limits_json`,
`parse(format, input, optionsJson?) -> RdfDataset`, `parseToNquads`,
`parseToJson`, `parseBytes(format, Uint8Array, optionsJson?)`,
`serializeDatasetJson`, `jsonldExpand`, `jsonldToRdf`, `jsonldToNquads`,
and the `RdfDataset` class (`len`, `isEmpty`, `toJson`, `prefixesJson`,
`serialize(format, optionsJson?)`, `nquads()`). Thrown JS `Error` messages
are the structured error JSON.

## Capability manifest

`data/engine-manifest.json` (schema `moxml.engine-manifest/1`) is embedded
in the crate and served by `reptirs::manifest_json()`, the C ABI
`reptirs_manifest_json()` and the wasm `manifest_json()`.
`EngineManifest::parse` validates schema, SPI version 1, ABI version 1,
engine name/implementation and format uniqueness, and the test suite pins
it. The `corpus_tag` names the pinned conformance corpora
(`w3c-rdf-tests-d50a268+jsonld-api-fd4f7eb`, see
`tests/fixtures/PROVENANCE.md`).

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
- SHACL/ShEx faces are added in PR 2; fuzz/benchmark/differential gates in
  PR 3.

## Development

```sh
cargo test                    # unit, ABI, conformance suites
cargo fmt --check
cargo clippy --all-targets -- -D warnings
tests/c/run.sh                # C ABI smoke
python3 scripts/check_licenses.py
python3 scripts/generate_notices.py
python3 scripts/sbom.py --output sbom.cdx.json
```

MSRV: Rust 1.87 (`rust-version = "1.87"` in `Cargo.toml`, proven by the
`msrv` CI lane).

## License

MIT (`LICENSE`). Third-party notices: `THIRD_PARTY_LICENSES.md`; supply-chain
policy and SBOM notes: `docs/SBOM.md`; release checklist: `docs/RELEASE.md`.
