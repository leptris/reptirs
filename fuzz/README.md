# Fuzz targets

Coverage-guided fuzz targets for `reptirs` (cargo-fuzz / libFuzzer):

| target | surface |
| --- | --- |
| `parse` | all six syntaxes: `parse_with` under bounded limits, then serialization to every format |
| `dataset_ops` | N-Quads dataset model, JSON view, graph queries and every serializer |
| `shacl` | SHACL shapes introspection and validation under bounded limits |
| `shex` | ShEx schema introspection and validation under bounded limits and `max_steps` |

Seeds live in `fuzz/corpus/<target>/` (small valid documents plus the hazard
inputs). Run locally with:

```sh
cargo install cargo-fuzz
cargo +nightly fuzz run parse          -- -max_total_time=60
cargo +nightly fuzz run dataset_ops    -- -max_total_time=60
cargo +nightly fuzz run shacl          -- -max_total_time=60
cargo +nightly fuzz run shex           -- -max_total_time=60
```

The always-on CI lane is the deterministic mutation smoke in
`tests/fuzz_smoke.rs` (`cargo test --test fuzz_smoke`), which checks the same
surfaces for panics, hangs and non-structured errors without requiring
nightly Rust.

The `fuzz/` workspace is standalone tooling (`[workspace]` in
`fuzz/Cargo.toml`); its `libfuzzer-sys` dependency is not part of the
`reptirs` crate graph or release SBOM.
