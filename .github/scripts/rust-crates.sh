#!/usr/bin/env bash
# Formats, lints and tests every Rust crate of the repository with its default features.
#
# There is no root Cargo workspace: each crate builds on its own (see 51e3932), so the checks run
# per manifest. Run from anywhere; set CARGO_TARGET_DIR to share one build directory.
set -uo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "${repo_root}"

failed=()
while IFS= read -r manifest; do
  crate_dir="$(dirname "${manifest}")"
  echo "::group::${crate_dir}"

  (cd "${crate_dir}" && cargo fmt --check) || failed+=("fmt ${crate_dir}")
  (cd "${crate_dir}" && cargo clippy --all-targets -- -D warnings) || failed+=("clippy ${crate_dir}")
  (cd "${crate_dir}" && cargo test) || failed+=("test ${crate_dir}")

  echo "::endgroup::"
done < <(git ls-files '*Cargo.toml')

if ((${#failed[@]} > 0)); then
  printf 'FAILED: %s\n' "${failed[@]}"
  exit 1
fi
echo "every crate is formatted, lint-free and tested"
