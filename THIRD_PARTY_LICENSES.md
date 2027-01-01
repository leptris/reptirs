# Third-party license notices

reptirs is distributed under the MIT License (see `LICENSE`).

The Rust dependencies recorded in `Cargo.lock` are listed below with their
declared licenses and source repositories. The license gate
(`scripts/check_licenses.py`) verifies every runtime dependency is on the
permissive allowlist; `scripts/sbom.py` emits a CycloneDX SBOM for releases.

## Source attributions

- The JSON-LD 1.1 expansion implementation under `src/jsonld/vendor/` is
  derived from `moxml/canon-rs` (`src/jsonld`), MIT License,
  Copyright (c) 2026 Ribose Inc., adapted to return the expanded JSON
  document.
- The vendored W3C test-suite subsets under `tests/fixtures/w3c-rdf/` and
  `tests/fixtures/jsonld/` retain their upstream licenses (W3C Test Suite
  License / W3C 3-clause BSD License / W3C Software and Document License);
  see the `LICENSE.md` file in each directory and
  `tests/fixtures/PROVENANCE.md`.

## Dependencies

| Crate | Version | License | Repository |
| --- | --- | --- | --- |
| block-buffer | 0.12.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| digest | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| hex | 0.4.3 | MIT OR Apache-2.0 | https://github.com/KokaKiwi/rust-hex |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array |
| itoa | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| js-sys | 0.3.109 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| json-event-parser | 0.2.3 | MIT OR Apache-2.0 | https://github.com/oxigraph/json-event-parser |
| libc | 0.2.192 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| memchr | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| oxilangtag | 0.1.6 | MIT | https://github.com/oxigraph/oxilangtag |
| oxiri | 0.2.11 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxiri |
| oxjsonld | 0.2.8 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/master/lib/oxjsonld |
| oxrdf | 0.3.6 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/main/lib/oxrdf |
| oxrdfio | 0.2.8 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/master/lib/oxrdfxml |
| oxrdfxml | 0.2.6 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/master/lib/oxrdfxml |
| oxsdatatypes | 0.2.5 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/main/lib/oxsdatatypes |
| oxttl | 0.2.6 | MIT OR Apache-2.0 | https://github.com/oxigraph/oxigraph/tree/master/lib/oxttl |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| proc-macro2 | 1.0.113 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| quick-xml | 0.42.0 | MIT | https://github.com/tafia/quick-xml |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| rand | 0.10.5 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | https://github.com/rust-random/rand_core |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| ryu-js | 1.0.4 | Apache-2.0 OR BSL-1.0 | https://github.com/boa-dev/ryu-js |
| serde | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json | 1.0.158 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| sha2 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| syn | 3.0.15 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| thiserror | 2.0.30 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.30 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| tokio | 1.55.1 | MIT | https://github.com/tokio-rs/tokio |
| typenum | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| wasip2 | 1.0.4+wasi-0.2.12 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wasi-rs |
| wasm-bindgen | 0.2.132 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen |
| wasm-bindgen-macro | 0.2.132 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| wasm-bindgen-macro-support | 0.2.132 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| wasm-bindgen-shared | 0.2.132 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| wit-bindgen | 0.57.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wit-bindgen |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij |
