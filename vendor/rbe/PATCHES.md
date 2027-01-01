# Vendored `rbe` 0.3.59 (reptirs patch)

Upstream crate: <https://crates.io/crates/rbe> (MIT OR Apache-2.0, from the
rudof project, <https://github.com/rudof-project/rudof>). This directory is an
unmodified copy of the published `rbe` 0.3.59 sources except for one change,
selected via `[patch.crates-io]` in the root `Cargo.toml`:

- `src/rbe_table.rs`, `IterCartesianProduct::next`: iterate over the
  cartesian-product candidates instead of recursing (`self.next()`) for every
  candidate rejected by `match_bag_interval`. A shape with repeated
  predicates (for example `<S> { :a .; :a .; :a .; :a . }`) over a data graph
  with several values rejects thousands of candidates in a row and the
  recursive call overflowed default thread stacks, aborting the process
  non-deterministically. The loop has the same semantics: it records each
  rejected candidate in `failed_cardinality`, preserves `is_first`, and returns
  the first accepted bag. No other behaviour changed.

The vendored `Cargo.toml` is trimmed of test/bench targets and dev-dependencies
(the library dependency graph is unchanged).

`[patch.crates-io]` is honoured only when this repository (or a workspace
whose root declares it) is the Cargo root. Downstream builds that depend on
`reptirs` from crates.io resolve the upstream registry `rbe 0.3.59`; until
upstream ships the iterative fix (or reptirs moves to a published fork),
those consumers inherit the stack-depth hazard on shapes with many repeated
predicates. This is recorded as a release risk in the PR description.
