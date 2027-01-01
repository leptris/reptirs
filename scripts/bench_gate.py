#!/usr/bin/env python3
"""Benchmark gate: compares a current reptirs bench run with
benchmarks/baseline.json.

Runs `cargo bench --locked --bench reptirs_bench` (or reads --current JSON),
checks every baseline measurement is present and no slower than
baseline * max_slowdown (default from baseline["gate"]["max_slowdown"], 10x),
and checks the wasm bundle size when pkg/reptirs_bg.wasm exists.

Usage:
    python3 scripts/bench_gate.py [--baseline PATH] [--current PATH]
                                  [--max-slowdown X] [--skip-bench]
"""

import argparse
import json
import os
import subprocess
import sys


def load(path):
    with open(path, encoding="utf-8") as handle:
        return json.load(handle)


def run_bench():
    result = subprocess.run(
        ["cargo", "bench", "--locked", "--bench", "reptirs_bench"],
        check=True,
        stdout=subprocess.PIPE,
        stderr=sys.stderr,
        text=True,
    )
    return json.loads(result.stdout)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--baseline", default="benchmarks/baseline.json")
    parser.add_argument("--current", help="previously captured bench JSON")
    parser.add_argument("--max-slowdown", type=float)
    parser.add_argument("--skip-bench", action="store_true")
    args = parser.parse_args()

    baseline = load(args.baseline)
    failures = []
    if args.current:
        current = load(args.current)
    elif args.skip_bench:
        print("bench gate: benchmark run skipped; checking wasm size only")
        current = None
    else:
        current = run_bench()

    if current is not None:
        max_slowdown = args.max_slowdown
        if max_slowdown is None:
            max_slowdown = float(baseline.get("gate", {}).get("max_slowdown", 10.0))

        base_measurements = baseline["measurements"]
        cur_measurements = current.get("measurements", {})
        for name, base_ms in base_measurements.items():
            if name not in cur_measurements:
                failures.append(f"missing measurement {name}")
                continue
            cur_ms = float(cur_measurements[name])
            limit = float(base_ms) * max_slowdown
            status = "ok" if cur_ms <= limit else "FAIL"
            print(
                f"{name}: {cur_ms:.2f} ms (baseline {base_ms:.2f} ms, "
                f"limit {limit:.2f} ms) {status}"
            )
            if cur_ms > limit:
                failures.append(
                    f"{name}: {cur_ms:.2f} ms exceeds baseline*{max_slowdown:g} ({limit:.2f} ms)"
                )

        # Corpus shape must match the baseline.
        if current.get("corpus") != baseline.get("corpus"):
            failures.append(
                f"bench corpus changed: {current.get('corpus')} != {baseline.get('corpus')}"
            )

    # wasm size sanity (when the bundle is built).
    wasm = baseline.get("wasm", {})
    wasm_path = "pkg/reptirs_bg.wasm"
    if wasm and os.path.exists(wasm_path):
        size = os.path.getsize(wasm_path)
        max_abs = int(wasm.get("max_size_bytes", 32 * 1024 * 1024))
        max_ratio = float(wasm.get("max_size_ratio", 2.0))
        base_size = int(wasm.get("size_bytes", size))
        limit = min(max_abs, int(base_size * max_ratio))
        print(f"wasm_size: {size} bytes (baseline {base_size}, limit {limit})")
        if size > limit:
            failures.append(f"wasm size {size} bytes exceeds gate limit {limit}")
    else:
        print("wasm_size: pkg/reptirs_bg.wasm not built; skipped")

    if failures:
        for failure in failures:
            print(f"FAIL: {failure}", file=sys.stderr)
        return 1
    print("bench gate passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
