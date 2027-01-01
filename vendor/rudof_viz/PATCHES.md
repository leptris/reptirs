# Vendored `rudof_viz` 0.3.59 (reptirs patch)

Upstream crate: <https://crates.io/crates/rudof_viz> (MIT OR Apache-2.0,
from the rudof project, <https://github.com/rudof-project/rudof>). This
directory is an unmodified copy of the published `rudof_viz` 0.3.59 sources
except for two let-chain rewrites, selected via `[patch.crates-io]` in the
root `Cargo.toml`:

- `src/backends/markup.rs`: the `<U+HEX>` parsing branch uses a nested
  `if let` instead of `if let ... && let ...` (let-chains require Rust 1.88;
  this crate's MSRV is 1.87).
- `src/backends/web.rs`: the nested triple-part traversal uses a nested
  `if let` instead of `if let ... && let ...`.

Semantics are unchanged; the rest of the crate is byte-identical to the
published release. The vendored `Cargo.toml` is trimmed of test/bench
targets and dev-dependencies.
