#!/usr/bin/env python3
"""Generate THIRD_PARTY_LICENSES.md from cargo metadata.

Usage: python3 scripts/generate_notices.py [--output THIRD_PARTY_LICENSES.md]
"""

import argparse
import json
import subprocess

HEADER = """# Third-party license notices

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
"""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", default="THIRD_PARTY_LICENSES.md")
    args = parser.parse_args()
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked"], text=True
        )
    )
    rows = []
    for package in metadata["packages"]:
        if package["name"] == "reptirs":
            continue
        license_text = (package.get("license") or "UNKNOWN").replace("|", "\\|")
        repository = package.get("repository") or ""
        rows.append((package["name"], package["version"], license_text, repository))
    rows.sort(key=lambda row: (row[0].lower(), row[1]))
    output = HEADER
    for name, version, license_text, repository in rows:
        output += f"| {name} | {version} | {license_text} | {repository} |\n"
    with open(args.output, "w", encoding="utf-8") as handle:
        handle.write(output)
    print(f"wrote {args.output} ({len(rows)} packages)")


if __name__ == "__main__":
    main()
