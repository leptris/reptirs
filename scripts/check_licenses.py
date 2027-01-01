#!/usr/bin/env python3
"""Dependency license gate for reptirs.

Reads `cargo metadata --locked` and evaluates every dependency's SPDX
license expression against the permissive allowlist. Exits non-zero on any
disallowed or missing license.

Allowlist (all permissive; MPL-2.0 is weak file-level copyleft and is
disclosed separately in docs/SBOM.md and THIRD_PARTY_LICENSES.md):

  MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0,
  CC0-1.0, Unlicense, BSL-1.0, CDLA-Permissive-2.0, MPL-2.0, LLVM-exception
"""

import json
import subprocess
import sys

ALLOWED = {
    "MIT",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "Unicode-3.0",
    "CC0-1.0",
    "Unlicense",
    "BSL-1.0",
    "CDLA-Permissive-2.0",
    "MPL-2.0",
    "LLVM-exception",
}

FIRST_PARTY = {"reptirs"}


def tokenize(expression):
    out = []
    current = ""
    for ch in expression:
        if ch in "()/":
            if current:
                out.append(current)
                current = ""
            if ch == "/":
                out.append("OR")
            else:
                out.append(ch)
        elif ch.isspace():
            if current:
                out.append(current)
                current = ""
        else:
            current += ch
    if current:
        out.append(current)
    # Normalize `A WITH B` keeps tokens; `AND`/`OR`/`WITH` keywords are words.
    return out


class Parser:
    def __init__(self, tokens):
        self.tokens = tokens
        self.pos = 0
        self.bad = []

    def peek(self):
        return self.tokens[self.pos] if self.pos < len(self.tokens) else None

    def take(self):
        token = self.peek()
        self.pos += 1
        return token

    def parse(self):
        value = self.parse_or()
        return value

    def parse_or(self):
        value = self.parse_and()
        while self.peek() == "OR":
            self.take()
            rhs = self.parse_and()
            value = value or rhs
        return value

    def parse_and(self):
        value = self.parse_atom()
        while self.peek() == "AND":
            self.take()
            rhs = self.parse_atom()
            value = value and rhs
        return value

    def parse_atom(self):
        token = self.take()
        if token == "(":
            inner = self.parse_or()
            if self.peek() == ")":
                self.take()
            return inner
        if token is None:
            self.bad.append("missing license identifier")
            return False
        if token == "WITH":
            # `WITH exception` applies to the previous atom; the exception
            # identifier itself is allowlisted (LLVM-exception).
            exception = self.take()
            if exception not in ALLOWED:
                self.bad.append(exception)
            return True
        if token in ("AND", "OR", ")"):
            self.bad.append(token)
            return False
        # A WITH can follow an atom; skip the exception identifier.
        if self.peek() == "WITH":
            self.take()
            exception = self.take()
            if exception not in ALLOWED:
                self.bad.append(exception)
        if token not in ALLOWED:
            self.bad.append(token)
            return False
        return True


def evaluate(expression):
    parser = Parser(tokenize(expression))
    ok = parser.parse()
    return ok, parser.bad


def main():
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked"],
            text=True,
        )
    )
    failures = []
    checked = 0
    for package in metadata["packages"]:
        name = package["name"]
        if name in FIRST_PARTY:
            continue
        expression = package.get("license")
        if not expression:
            failures.append(f"{name} {package['version']}: missing license field")
            continue
        ok, bad = evaluate(expression)
        checked += 1
        if not ok:
            failures.append(
                f"{name} {package['version']}: disallowed license {expression!r} ({bad})"
            )
    if failures:
        print("License gate FAILED:", file=sys.stderr)
        for failure in failures:
            print(f"  {failure}", file=sys.stderr)
        return 1
    print(f"License gate passed: {checked} third-party packages use allowlisted licenses")
    return 0


if __name__ == "__main__":
    sys.exit(main())
