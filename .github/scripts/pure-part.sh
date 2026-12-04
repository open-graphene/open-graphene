#!/usr/bin/env bash
# Keeps the rule of the pure part: with the `session` feature off, each chain's API (and what it
# needs) builds without a network client, a clock, a runtime, threads or the C secp256k1, natively
# and for wasm32-unknown-unknown. See open-graphene-packages/rust/graphene-chain-api/README.md.
#
# Three checks per chain: the pure feature set is linted and tested natively and built for
# wasm32; its dependency tree holds none of the forbidden crates (native and wasm32); and the
# source it compiles uses none of the forbidden calls (check_pure_source.py).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
rust_dir="${repo_root}/open-graphene-packages/rust"

# Crates that bring a runtime, sockets, TLS, the C curve, OS randomness or a JavaScript host.
forbidden_crates='^(tokio|tokio-tungstenite|tungstenite|mio|socket2|hyper|reqwest|native-tls|openssl|openssl-sys|rustls|ring|secp256k1|secp256k1-sys|getrandom|rand|rand_core|async-std|smol|js-sys|web-sys|wasm-bindgen)$'

# chain directory and the features of its pure set
pure_sets=(
  "graphene-chain-mirrornet/graphene-chain-mirrornet-api bitshares7,low-s"
  "graphene-chain-bitshares/graphene-chain-bitshares-api bitshares7"
  "graphene-chain-rsquared/graphene-chain-rsquared-api "
)

check_tree() {
  local crate_dir="$1" features="$2" target="$3"
  local found
  found="$(cd "${rust_dir}/${crate_dir}" &&
    cargo tree -e normal --no-default-features --features "${features}" --target "${target}" \
      --prefix none --format '{p}' |
    awk '{print $1}' | sort -u | grep -E "${forbidden_crates}" || true)"

  if [[ -n "${found}" ]]; then
    echo "the pure part of ${crate_dir} (${target}) depends on: ${found}" >&2
    return 1
  fi
}

host_target="$(rustc -vV | awk '/^host:/ {print $2}')"

for pure_set in "${pure_sets[@]}"; do
  read -r crate_dir features <<<"${pure_set}"
  echo "::group::${crate_dir} without session (features: ${features:-none})"

  cd "${rust_dir}/${crate_dir}"
  cargo clippy --no-default-features --features "${features}" --all-targets -- -D warnings
  cargo test --no-default-features --features "${features}"
  cargo build --no-default-features --features "${features}" --target wasm32-unknown-unknown

  check_tree "${crate_dir}" "${features}" "${host_target}"
  check_tree "${crate_dir}" "${features}" wasm32-unknown-unknown

  echo "::endgroup::"
done

echo "::group::graphene-fc without signing"
cd "${rust_dir}/graphene-fc"
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features
cargo build --no-default-features --target wasm32-unknown-unknown
echo "::endgroup::"

python3 "${repo_root}/.github/scripts/check_pure_source.py" "${rust_dir}"
echo "the pure part builds without network, clock, runtime, threads and the C curve"
