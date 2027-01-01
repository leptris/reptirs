# Release checklist

Releases are cut from a tagged commit on `main`; never hand-bump versions in
a feature branch — the release commit is the only place the version changes
(release-plz convention).

## Pre-release gates (all must be green on the tagged commit)

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test` on macOS and Linux (core, ABI, W3C RDF conformance,
      JSON-LD conformance, W3C SHACL core 98/98, ShExTest validation)
- [ ] `cargo test` on the MSRV lane (Rust 1.88; `rust-version = "1.88"` —
      required by the SHACL/ShEx rudof crates' edition-2024 let-chains)
- [ ] C ABI smoke: `tests/c/run.sh` on macOS and Linux (links
      `libreptirs` against `include/reptirs.h`)
- [ ] wasm bundle: `wasm-pack build --target web --out-dir pkg -- --features wasm`
      and `node scripts/wasm-smoke.mjs`
- [ ] `python3 scripts/check_licenses.py` and
      `python3 scripts/generate_notices.py` produce no diff (includes the
      vendored `rbe` patch under `vendor/rbe`; see `vendor/rbe/PATCHES.md`)
- [ ] Differential tests pass (`cargo test --test differential`)
- [ ] Hazard vectors pass (`cargo test --test hazard_vectors`; mapping in
      `docs/HAZARD_LIMITS.md`)
- [ ] Fuzz smoke clean (`cargo test --test fuzz_smoke`); optional cargo-fuzz
      runs in `fuzz/README.md` clean
- [ ] Benchmark gate passes (`python3 scripts/bench_gate.py`); baseline in
      `benchmarks/baseline.json`; wasm bundle size below the gate
- [ ] Capability manifest `data/engine-manifest.json`:
      - `engine_version_min` equals the crate version being released
      - `abi_version` matches `REPTIRS_ABI_VERSION` in `include/reptirs.h`
      - `corpus_tag` names the pinned conformance corpora (see
        `tests/fixtures/PROVENANCE.md`)
      - formats/features/limits reflect what this release serves
      - the manifest validates (`EngineManifest::parse` test)

## Release artifacts

- [ ] Crate `reptirs` published (Cargo.toml `license = "MIT"`).
- [ ] Per-platform C ABI archives (`libreptirs` shared/static library +
      `reptirs.h`) attached to the GitHub release.
- [ ] wasm bundle (`pkg/`) attached to the GitHub release for moxml-ts.
- [ ] `sbom.cdx.json` (`python3 scripts/sbom.py --output sbom.cdx.json`)
      and `THIRD_PARTY_LICENSES.md` attached to the GitHub release.
- [ ] Downstream pins updated in the same wave: moxml-rs
      (`data/engines/`), moxml/canon RDF integration, moxml-ts wasm bundle.

## Post-release

- [ ] `main` tag matches the released commit (`git ls-tree` check).
- [ ] Conformance report (pass counts and documented skips) updated in the
      README.
