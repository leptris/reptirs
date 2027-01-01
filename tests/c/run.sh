#!/usr/bin/env bash
# Build libreptirs (the reptirs cdylib) and run the C smoke test against
# include/reptirs.h.
#
# Usage: tests/c/run.sh [--no-build]
set -euo pipefail

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "${script_dir}/../.." && pwd)"
cd "${repo_root}"

build=1
for arg in "$@"; do
  case "${arg}" in
    --no-build) build=0 ;;
    *)
      echo "unknown argument: ${arg}" >&2
      exit 2
      ;;
  esac
done

if [ "${build}" -eq 1 ]; then
  cargo build --release
fi

lib_dir="${repo_root}/target/release"
out_dir="${repo_root}/target/c-smoke"
mkdir -p "${out_dir}"

cc -std=c11 -Wall -Wextra -Werror -I "${repo_root}/include" \
  "${script_dir}/smoke.c" \
  -L "${lib_dir}" -lreptirs \
  -Wl,-rpath,"${lib_dir}" \
  -o "${out_dir}/smoke"

"${out_dir}/smoke"
