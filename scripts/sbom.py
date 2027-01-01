#!/usr/bin/env python3
"""Emit a CycloneDX 1.5 SBOM for reptirs from cargo metadata.

Usage: python3 scripts/sbom.py [--output sbom.cdx.json]
"""

import argparse
import json
import subprocess


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--output", default="-")
    args = parser.parse_args()
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked"], text=True
        )
    )
    root = next(p for p in metadata["packages"] if p["name"] == "reptirs")
    components = []
    for package in metadata["packages"]:
        if package["name"] == "reptirs":
            continue
        license_expression = package.get("license")
        licenses = []
        if license_expression:
            for part in license_expression.replace("/", " OR ").split(" OR "):
                part = part.strip()
                if part:
                    licenses.append({"expression": license_expression})
                    break
        component = {
            "type": "library",
            "bom-ref": f"pkg:cargo/{package['name']}@{package['version']}",
            "name": package["name"],
            "version": package["version"],
            "purl": f"pkg:cargo/{package['name']}@{package['version']}",
        }
        if licenses:
            component["licenses"] = licenses
        if package.get("repository"):
            component["externalReferences"] = [
                {"type": "vcs", "url": package["repository"]}
            ]
        components.append(component)
    components.sort(key=lambda c: (c["name"].lower(), c["version"]))
    sbom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {
                "type": "library",
                "bom-ref": f"pkg:cargo/reptirs@{root['version']}",
                "name": "reptirs",
                "version": root["version"],
                "licenses": [{"license": {"id": "MIT"}}],
                "externalReferences": [
                    {"type": "vcs", "url": "https://github.com/leptris/reptirs"}
                ],
            }
        },
        "components": components,
    }
    text = json.dumps(sbom, indent=2, sort_keys=True) + "\n"
    if args.output == "-":
        print(text, end="")
    else:
        with open(args.output, "w", encoding="utf-8") as handle:
            handle.write(text)
        print(f"wrote {args.output} ({len(components)} components)")


if __name__ == "__main__":
    main()
